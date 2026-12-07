//! Channels live probe. One WeChat request per call, secrets only in memory.
#[path = "channels_live_card.rs"]
mod card;
#[path = "channels_live_memory.rs"]
mod memory;

use crate::Core;
use anyhow::{bail, Result};
use std::fmt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wechat_error::codes;
use wechat_protocol::{
    live_info_json, live_like_json, live_msg_json, live_object_json, live_square_json,
    post_fields_json, square_summary, ChannelsLiveCall, ChannelsLiveFlags, ChannelsLiveMaterial,
    ChannelsLiveReply, ChannelsPageTarget, FinderRoute, FINDER_GET_COMMENT_DETAIL,
    FINDER_GET_LIVE_INFO, FINDER_GET_LIVE_MSG, FINDER_GET_PC_RECOMMEND, FINDER_JOIN_LIVE,
    FINDER_LIKE_LIVE, LIVE_COMMENT_KNOWN_KEYS, LIVE_COMMENT_MISSING_KEYS,
};
use zeroize::Zeroizing;

const LIKE_CAP: u32 = 5;
const TEXT_CAP: usize = 50;
const LIVE_MSG_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// What the probe should read or attempt.
#[derive(Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelsLiveProbeRequest {
    /// `post-fields`, `live-object`, `live-info`, `live-stream`, `live-join`, `live-msg`,
    /// `live-like`, `live-comment`, or `live-square`.
    pub kind: String,
    /// Chat id of a stored Channels card. Omit for `live-square` and `fromSquare`.
    #[serde(default)]
    pub chat_id: Option<String>,
    /// Message id of a stored Channels card.
    #[serde(default)]
    pub message_id: Option<String>,
    /// Required before `live-join` is sent.
    #[serde(default)]
    pub allow_join: bool,
    /// Required before `live-like` or `live-comment` is considered.
    #[serde(default)]
    pub allow_write: bool,
    /// Comment text, at most 50 characters. It is never returned.
    #[serde(default)]
    pub text: Option<String>,
    /// Like count. A value above 5 is refused.
    #[serde(default)]
    pub count: Option<u32>,
    /// Index into live ids cached by the last `live-square` in this process.
    #[serde(default)]
    pub from_square: Option<u32>,
}

/// One JSON path and its type. Values are not included.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsLiveKey {
    /// Path such as `object.live_info`.
    pub path: String,
    /// JSON type, or `base64` / `bytes` for a field whose value is not printed.
    #[serde(rename = "type")]
    pub key_type: String,
    /// Length of base64 text or raw bytes. Omitted for other types.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_length: Option<u32>,
}

/// Bool flags. No ids, names, cookies, or addresses.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsLiveFlagsReport {
    /// A live info object or a live id was present.
    pub has_live_info: bool,
    /// A stream address was present.
    pub has_stream_url: bool,
    /// That address uses https.
    pub stream_https: bool,
    /// Live cookies were present.
    pub has_live_cookies: bool,
    /// A live status field was present.
    pub live_status_present: bool,
}

/// Redacted probe result.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsLiveProbeReport {
    /// Probe kind.
    pub kind: String,
    /// CGI path for this kind.
    pub route: String,
    /// Command id from the route table.
    pub cmdid: u64,
    /// H5 scope for this route.
    pub scope: String,
    /// Outer base response code. Null when this call sent no transfer.
    pub base_ret: Option<i32>,
    /// Inner transfer status. Null when this call sent no transfer.
    pub transfer_status: Option<i32>,
    /// Business Ret from the JSON body, when it is an integer.
    pub json_ret: Option<i64>,
    /// Paths and types from the JSON body.
    pub keys: Vec<ChannelsLiveKey>,
    /// Derived flags.
    pub flags: ChannelsLiveFlagsReport,
    /// Child element names under `finderLive`. Omitted for other cards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_element_names: Option<Vec<String>>,
    /// Objects in a live-square reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_count: Option<u64>,
    /// How many of those objects have live info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_info_count: Option<u64>,
    /// Numeric live status from this reply. The number is the published enum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_status: Option<i64>,
    /// Live status of each live-square object, in list order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_statuses: Option<Vec<Option<i64>>>,
    /// `https`, `http`, or `other`. The address itself is not returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_scheme: Option<String>,
    /// Qualities named by `live_sdk_info.sdk_params`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_qualities: Option<u32>,
    /// One row per live-square object. Numbers and a stream flag only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub square_items: Option<Vec<ChannelsLiveSquareItem>>,
}

/// One live-square row safe to show. No ids, cookies, or addresses.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChannelsLiveSquareItem {
    /// Numeric `live_status`, when the object had one.
    pub live_status: Option<i64>,
    /// Numeric `online_cnt`, when the object had one.
    pub online_count: Option<i64>,
    /// Whether a stream address was present. The address is not included.
    pub has_stream_url: bool,
}

/// A live comment was not sent. Names only: evidenced keys, then the ones still missing.
#[derive(Debug)]
pub struct ChannelsLiveKeysMissing {
    /// Keys the published client names. `msg.type` is 1 for a comment.
    pub known: &'static [&'static str],
    /// The rest of the body, which the notes do not name.
    pub missing: &'static [&'static str],
}

impl fmt::Display for ChannelsLiveKeysMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(codes::CHANNELS_LIVE_KEYS_MISSING.as_str())
    }
}

impl std::error::Error for ChannelsLiveKeysMissing {}

#[path = "channels_live_outcome.rs"]
mod outcome;
use outcome::{empty_report, report_from};
pub use outcome::{ChannelsLiveCallFailed, ChannelsLiveNotReady};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    PostFields,
    LiveObject,
    LiveInfo,
    LiveStream,
    LiveJoin,
    LiveMsg,
    LiveLike,
    LiveComment,
    LiveSquare,
}

impl Kind {
    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "post-fields" => Self::PostFields,
            "live-object" => Self::LiveObject,
            "live-info" => Self::LiveInfo,
            "live-stream" => Self::LiveStream,
            "live-join" => Self::LiveJoin,
            "live-msg" => Self::LiveMsg,
            "live-like" => Self::LiveLike,
            "live-comment" => Self::LiveComment,
            "live-square" => Self::LiveSquare,
            _ => bail!(codes::CHANNELS_LIVE_BAD_REQUEST),
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::PostFields => "post-fields",
            Self::LiveObject => "live-object",
            Self::LiveInfo => "live-info",
            Self::LiveStream => "live-stream",
            Self::LiveJoin => "live-join",
            Self::LiveMsg => "live-msg",
            Self::LiveLike => "live-like",
            Self::LiveComment => "live-comment",
            Self::LiveSquare => "live-square",
        }
    }
}

struct Plan {
    route: FinderRoute,
    json: Zeroizing<String>,
    target: ChannelsPageTarget,
    timeout: Option<std::time::Duration>,
    square: bool,
    live_object: bool,
    join: bool,
    like: bool,
    /// Set when this transfer used the cached home page for a square entry.
    used_home: bool,
    object_id: Option<u64>,
    names: Option<Vec<String>>,
}

impl Core {
    /// Run one Channels live probe. At most one WeChat request is sent.
    pub fn channels_live_probe(
        &self,
        account: &str,
        mut request: ChannelsLiveProbeRequest,
    ) -> Result<ChannelsLiveProbeReport> {
        let kind = Kind::parse(&request.kind)?;
        if kind == Kind::LiveComment {
            return self.refuse_comment(account, &mut request);
        }
        if kind == Kind::LiveLike {
            self.gate_like(account, &request)?;
        }
        if kind == Kind::LiveJoin && !request.allow_join {
            if request.from_square.is_none() {
                let _ = self.read_required(account, &request)?;
            }
            bail!(codes::CHANNELS_LIVE_JOIN_REFUSED);
        }
        if kind == Kind::LiveStream {
            if let Some(index) = request.from_square {
                return self.stream_from_square(account, index);
            }
            let card = self.read_required(account, &request)?;
            return self.stream_report(account, &card);
        }
        // connect.js getLiveMsg returns without a request when liveCookies is empty
        // (char 217457). joinLive stores u.liveCookies (char 212108), which is
        // live_cookies after hump2Underline (vsir.js char 269708).
        if kind == Kind::LiveMsg && join_cookies(self, account, kind).is_empty() {
            bail!(codes::CHANNELS_LIVE_COOKIES_REQUIRED);
        }
        let plan = self.plan(account, &request, kind)?;
        self.one_request(account, kind, plan)
    }

    fn refuse_comment(
        &self,
        account: &str,
        request: &mut ChannelsLiveProbeRequest,
    ) -> Result<ChannelsLiveProbeReport> {
        self.gate_write(account, request, Kind::LiveComment)?;
        Err(ChannelsLiveKeysMissing {
            known: LIVE_COMMENT_KNOWN_KEYS,
            missing: LIVE_COMMENT_MISSING_KEYS,
        }
        .into())
    }

    fn gate_like(&self, account: &str, request: &ChannelsLiveProbeRequest) -> Result<()> {
        self.gate_write(account, request, Kind::LiveLike)
    }

    fn gate_write(
        &self,
        account: &str,
        request: &ChannelsLiveProbeRequest,
        kind: Kind,
    ) -> Result<()> {
        if !request.allow_write {
            bail!(codes::CHANNELS_LIVE_WRITE_REFUSED);
        }
        if kind == Kind::LiveLike
            && !request
                .count
                .is_some_and(|count| (1..=LIKE_CAP).contains(&count))
        {
            bail!(codes::CHANNELS_LIVE_COUNT_REJECTED);
        }
        if kind == Kind::LiveComment {
            let text = Zeroizing::new(request.text.clone().unwrap_or_default());
            let chars = text.chars().count();
            drop(text);
            if chars == 0 || chars > TEXT_CAP {
                bail!(codes::CHANNELS_LIVE_TEXT_REJECTED);
            }
        }
        let now = Instant::now();
        memory::with_slot(&self.ownership_generation, account, now, |slot| {
            if !memory::has_join_cookies(slot) {
                bail!(codes::CHANNELS_LIVE_COOKIES_REQUIRED);
            }
            memory::note_use(slot, now);
            if memory::writes_used(slot, memory::today()) >= memory::WRITE_CAP {
                bail!(codes::CHANNELS_LIVE_WRITE_CAP);
            }
            Ok(())
        })
    }

    fn read_required(
        &self,
        account: &str,
        request: &ChannelsLiveProbeRequest,
    ) -> Result<card::Card> {
        let (Some(chat), Some(message)) =
            (request.chat_id.as_deref(), request.message_id.as_deref())
        else {
            bail!(codes::CHANNELS_LIVE_BAD_REQUEST);
        };
        card::read_card(self, account, chat, message)
    }

    fn stream_report(&self, account: &str, card: &card::Card) -> Result<ChannelsLiveProbeReport> {
        let now = Instant::now();
        memory::with_slot(&self.ownership_generation, account, now, |slot| {
            if !memory::saw_live_object(slot) {
                bail!(codes::CHANNELS_LIVE_NOT_READY);
            }
            memory::note_use(slot, now);
            Ok(empty_report(
                Kind::LiveStream,
                FINDER_GET_COMMENT_DETAIL,
                memory::flags(slot),
                Some(card.names.clone()),
            ))
        })
    }

    fn plan(&self, account: &str, request: &ChannelsLiveProbeRequest, kind: Kind) -> Result<Plan> {
        if kind == Kind::LiveSquare {
            if request.from_square.is_some() || request.chat_id.is_some() {
                bail!(codes::CHANNELS_LIVE_BAD_REQUEST);
            }
            return Ok(Plan {
                route: FINDER_GET_PC_RECOMMEND,
                json: Zeroizing::new(live_square_json(unix_ms()?)?),
                target: ChannelsPageTarget::Home,
                timeout: None,
                square: true,
                live_object: false,
                join: false,
                like: false,
                used_home: false,
                object_id: None,
                names: None,
            });
        }
        if let Some(index) = request.from_square {
            return self.plan_from_square(account, kind, index, request.count);
        }
        let card = self.read_required(account, request)?;
        let cookies = join_cookies(self, account, kind);
        plan_from_card(kind, &card, &cookies, request.count)
    }

    fn plan_from_square(
        &self,
        account: &str,
        kind: Kind,
        index: u32,
        count: Option<u32>,
    ) -> Result<Plan> {
        let now = Instant::now();
        memory::with_slot(&self.ownership_generation, account, now, |slot| {
            let hit = memory::square(slot, index, now)?.clone();
            let cookies = memory::cookies(slot).to_owned();
            let rejected = hit
                .object_id
                .is_some_and(|id| memory::home_was_rejected(slot, id));
            plan_from_hit(kind, &hit, &cookies, count, rejected)
        })
    }

    fn one_request(
        &self,
        account: &str,
        kind: Kind,
        plan: Plan,
    ) -> Result<ChannelsLiveProbeReport> {
        let names = plan.names.clone();
        let now = Instant::now();
        let call = memory::with_slot(&self.ownership_generation, account, now, |slot| {
            memory::admit(slot, now)?;
            if memory::ticket(slot).is_none() {
                memory::mark_request(slot, now);
                return Ok(ChannelsLiveCall::Ticket);
            }
            if memory::page(slot, &plan.target).is_none() {
                memory::mark_request(slot, now);
                return Ok(ChannelsLiveCall::Page(plan.target.clone()));
            }
            let page = memory::page(slot, &plan.target).unwrap().clone();
            let ticket = memory::ticket(slot).unwrap().clone();
            memory::mark_request(slot, now);
            Ok(ChannelsLiveCall::Transfer {
                route: plan.route,
                json: plan.json.clone(),
                ticket,
                page,
                timeout: plan.timeout,
            })
        })?;
        let reply = self.send(account, call)?;
        let now = Instant::now();
        match reply {
            ChannelsLiveReply::Ticket(ticket) => {
                memory::with_slot(&self.ownership_generation, account, now, |slot| {
                    memory::set_ticket(slot, ticket, now);
                    Ok(())
                })?;
                Err(ChannelsLiveNotReady {
                    fetched: "ticket",
                    next: "page",
                }
                .into())
            }
            ChannelsLiveReply::Page(page) => {
                memory::with_slot(&self.ownership_generation, account, now, |slot| {
                    memory::set_page(slot, &plan.target, page, now);
                    Ok(())
                })?;
                Err(ChannelsLiveNotReady {
                    fetched: "page",
                    next: "transfer",
                }
                .into())
            }
            ChannelsLiveReply::Transfer(transfer) => {
                self.finish(account, kind, &plan, &transfer, names)
            }
        }
    }

    fn send(&self, account: &str, call: ChannelsLiveCall) -> Result<ChannelsLiveReply> {
        let mut state = self.account_state(account)?;
        let upstream = self.account_upstream(account)?;
        let reply =
            upstream
                .channels_live_call(&mut state, call)
                .map_err(|error| -> anyhow::Error {
                    let failure = wechat_protocol::channels_live_failure(&error);
                    ChannelsLiveCallFailed {
                        stage: failure.stage,
                        http_status: failure.http_status,
                        cgi_ret: failure.cgi_ret,
                        payload_bytes: failure.payload_bytes,
                    }
                    .into()
                })?;
        self.save_state(account, &state)?;
        Ok(reply)
    }

    fn finish(
        &self,
        account: &str,
        kind: Kind,
        plan: &Plan,
        transfer: &wechat_protocol::ChannelsLiveTransfer,
        names: Option<Vec<String>>,
    ) -> Result<ChannelsLiveProbeReport> {
        let json = transfer.json();
        let material = ChannelsLiveMaterial::from_json(json);
        let summary = square_summary(json);
        let now = Instant::now();
        let rejected = plan.used_home
            && (transfer.base_ret != 0
                || transfer.transfer_status != 0
                || wechat_protocol::json_business_ret(json).is_some_and(|code| code != 0));
        memory::with_slot(&self.ownership_generation, account, now, |slot| {
            memory::store_material(slot, &material, plan.join, plan.live_object, now);
            if plan.square {
                memory::store_square(slot, summary.hits(), now);
            }
            if rejected {
                if let Some(object_id) = plan.object_id {
                    memory::reject_home(slot, object_id);
                }
            }
            if plan.like {
                memory::record_write(slot, memory::today());
            }
            memory::note_stream(
                slot,
                plan.object_id,
                material.stream_scheme(),
                material.stream_qualities(),
                material.live_status(),
                now,
            );
            Ok(())
        })?;
        let mut report = report_from(kind, plan.route, &material, names);
        report.base_ret = Some(transfer.base_ret);
        report.transfer_status = Some(transfer.transfer_status);
        report.json_ret = wechat_protocol::json_business_ret(json);
        report.live_status = material.live_status();
        report.stream_scheme = material.stream_scheme().map(str::to_owned);
        report.stream_qualities = material.stream_qualities();
        report.keys = wechat_protocol::json_key_schema(json)
            .into_iter()
            .chain(transfer.wire.iter().cloned())
            .map(|key| ChannelsLiveKey {
                path: key.path,
                key_type: key.key_type.to_owned(),
                byte_length: key.byte_length,
            })
            .collect();
        if plan.square {
            report.object_count = Some(summary.object_count);
            report.live_info_count = Some(summary.live_info_count);
            report.live_statuses = Some(summary.live_statuses.clone());
            report.flags.has_live_info = summary.live_info_count > 0;
            report.square_items = Some(
                summary
                    .hits()
                    .iter()
                    .map(|hit| ChannelsLiveSquareItem {
                        live_status: hit.live_status(),
                        online_count: hit.online_count(),
                        has_stream_url: hit.has_stream_url(),
                    })
                    .collect(),
            );
        }
        Ok(report)
    }

    fn stream_from_square(&self, account: &str, index: u32) -> Result<ChannelsLiveProbeReport> {
        let now = Instant::now();
        memory::with_slot(&self.ownership_generation, account, now, |slot| {
            let hit = memory::square(slot, index, now)?.clone();
            if hit.stream_scheme.is_none() && hit.stream_qualities.is_none() {
                return Err(ChannelsLiveNotReady {
                    fetched: "none",
                    next: "live-info",
                }
                .into());
            }
            let mut report = empty_report(
                Kind::LiveStream,
                FINDER_GET_LIVE_INFO,
                ChannelsLiveFlags::default(),
                None,
            );
            report.stream_scheme = hit.stream_scheme;
            report.stream_qualities = hit.stream_qualities;
            report.live_status = hit.live_status;
            Ok(report)
        })
    }
}

fn join_cookies(core: &Core, account: &str, kind: Kind) -> String {
    if !matches!(kind, Kind::LiveJoin | Kind::LiveMsg) {
        return String::new();
    }
    memory::with_slot(
        &core.ownership_generation,
        account,
        Instant::now(),
        |slot| Ok(memory::cookies(slot).to_owned()),
    )
    .unwrap_or_default()
}

fn plan_from_card(
    kind: Kind,
    card: &card::Card,
    cookies: &str,
    count: Option<u32>,
) -> Result<Plan> {
    let post = card
        .post
        .clone()
        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
    let built = match kind {
        Kind::PostFields => Built {
            route: FINDER_GET_COMMENT_DETAIL,
            json: Zeroizing::new(post_fields_json(&post, unix_ms()?)?),
            live_object: false,
            join: false,
        },
        Kind::LiveObject => Built {
            route: FINDER_GET_COMMENT_DETAIL,
            json: Zeroizing::new(live_object_json(&post, unix_ms()?)?),
            live_object: true,
            join: false,
        },
        Kind::LiveInfo => {
            if card.live_id.is_empty() {
                bail!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE);
            }
            Built {
                route: FINDER_GET_LIVE_INFO,
                json: live_info_json(&card.live_id),
                live_object: false,
                join: false,
            }
        }
        Kind::LiveJoin | Kind::LiveMsg => {
            session_plan(kind, &card.live_id, &post, &card.finder_username, cookies)?
        }
        Kind::LiveLike => like_built(&card.live_id, post.object_id, cookies, count)?,
        _ => bail!(codes::CHANNELS_LIVE_BAD_REQUEST),
    };
    let Built {
        route,
        json,
        live_object,
        join,
    } = built;
    let names = (!card.names.is_empty()).then(|| card.names.clone());
    let object_id = post.object_id;
    Ok(Plan {
        route,
        json,
        target: ChannelsPageTarget::Post(post),
        timeout: if kind == Kind::LiveMsg {
            Some(LIVE_MSG_TIMEOUT)
        } else {
            None
        },
        square: false,
        live_object,
        join,
        like: kind == Kind::LiveLike,
        used_home: false,
        object_id: Some(object_id),
        names,
    })
}

struct Built {
    route: FinderRoute,
    json: Zeroizing<String>,
    live_object: bool,
    join: bool,
}

fn session_plan(
    kind: Kind,
    live_id: &str,
    post: &wechat_protocol::ChannelsPost,
    finder_username: &str,
    cookies: &str,
) -> Result<Built> {
    if live_id.is_empty() || finder_username.is_empty() {
        bail!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE);
    }
    let nonce = post.nonce_number()?.to_string();
    let json = if kind == Kind::LiveJoin {
        wechat_protocol::join_live_json(live_id, post.object_id, &nonce, finder_username, cookies)
    } else {
        live_msg_json(live_id, post.object_id, &nonce, finder_username, cookies)
    };
    let route = if kind == Kind::LiveJoin {
        FINDER_JOIN_LIVE
    } else {
        FINDER_GET_LIVE_MSG
    };
    Ok(Built {
        route,
        json,
        live_object: false,
        join: kind == Kind::LiveJoin,
    })
}

fn like_built(live_id: &str, object_id: u64, cookies: &str, count: Option<u32>) -> Result<Built> {
    if live_id.is_empty() || cookies.is_empty() {
        bail!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE);
    }
    let count = count.ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_COUNT_REJECTED))?;
    Ok(Built {
        route: FINDER_LIKE_LIVE,
        json: live_like_json(live_id, object_id, cookies, count),
        live_object: false,
        join: false,
    })
}

fn square_page(
    post: Option<wechat_protocol::ChannelsPost>,
    rejected: bool,
) -> Result<ChannelsPageTarget> {
    if rejected {
        Ok(ChannelsPageTarget::Post(post.ok_or_else(|| {
            anyhow::anyhow!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE)
        })?))
    } else {
        Ok(ChannelsPageTarget::Home)
    }
}

fn plan_from_hit(
    kind: Kind,
    hit: &memory::CachedLive,
    cookies: &str,
    count: Option<u32>,
    home_rejected: bool,
) -> Result<Plan> {
    let post = match (hit.object_id, hit.nonce.is_empty()) {
        (Some(object_id), false) => Some(wechat_protocol::ChannelsPost {
            object_id,
            nonce: hit.nonce.to_string(),
        }),
        _ => None,
    };
    match kind {
        Kind::LiveInfo => {
            if hit.live_id.is_empty() {
                bail!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE);
            }
            Ok(Plan {
                route: FINDER_GET_LIVE_INFO,
                json: live_info_json(&hit.live_id),
                target: ChannelsPageTarget::Home,
                timeout: None,
                square: false,
                live_object: false,
                join: false,
                like: false,
                used_home: true,
                object_id: hit.object_id,
                names: None,
            })
        }
        Kind::LiveObject | Kind::LiveJoin | Kind::LiveMsg | Kind::LiveLike => {
            let post_for_page = post.clone();
            let built = match kind {
                Kind::LiveObject => {
                    let post = post
                        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE))?;
                    Built {
                        route: FINDER_GET_COMMENT_DETAIL,
                        json: Zeroizing::new(live_object_json(&post, unix_ms()?)?),
                        live_object: true,
                        join: false,
                    }
                }
                Kind::LiveLike => {
                    let object_id = hit
                        .object_id
                        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE))?;
                    like_built(&hit.live_id, object_id, cookies, count)?
                }
                Kind::LiveJoin | Kind::LiveMsg => {
                    let post = post
                        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE))?;
                    session_plan(kind, &hit.live_id, &post, &hit.finder_username, cookies)?
                }
                _ => bail!(codes::CHANNELS_LIVE_BAD_REQUEST),
            };
            let target = square_page(post_for_page, home_rejected)?;
            Ok(Plan {
                route: built.route,
                json: built.json,
                used_home: matches!(target, ChannelsPageTarget::Home),
                target,
                timeout: if kind == Kind::LiveMsg {
                    Some(LIVE_MSG_TIMEOUT)
                } else {
                    None
                },
                square: false,
                live_object: built.live_object,
                join: built.join,
                like: kind == Kind::LiveLike,
                object_id: hit.object_id,
                names: None,
            })
        }
        _ => bail!(codes::CHANNELS_LIVE_BAD_REQUEST),
    }
}

#[cfg(test)]
#[path = "channels_live_tests.rs"]
mod tests;

fn unix_ms() -> Result<u64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| anyhow::anyhow!(codes::CHANNELS_LIVE_BAD_REQUEST))?;
    Ok(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}
