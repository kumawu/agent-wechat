//! Routes and redacted readers for the Channels live probe.
//!
//! The route table is the published Channels web client's pc routes named in
//! the probe. Request builders use only keys that brief states or that the
//! published route table supports. Live ids, cookies and stream addresses stay
//! in [`zeroize::Zeroizing`] and never appear in [`Debug`].
use super::channels::{self, ChannelsPage, ChannelsPost, ChannelsTicket};
use super::p;
use anyhow::{ensure, Result};
use serde_json::Value;
use std::fmt;
use std::time::Duration;
use zeroize::Zeroizing;

#[path = "channels_live_shape.rs"]
mod shape;
pub use shape::{
    channels_live_failure, ChannelsLiveFailure, ChannelsLiveMarked, ChannelsLiveSchemaKey,
};

/// One Channels H5 transfer route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinderRoute {
    /// CGI path sent as the inner message's first field.
    pub route: &'static str,
    /// Command id sent as the inner message's third field.
    pub cmdid: u64,
    /// Scope sent as the outer message's seventh field.
    pub scope: &'static str,
}

macro_rules! finder_route {
    ($name:literal, $cmdid:literal, $scope:literal) => {
        FinderRoute {
            route: concat!("/cgi-bin/micromsg-bin/", $name),
            cmdid: $cmdid,
            scope: $scope,
        }
    };
}

/// Post detail. The existing playback request uses this route and scope.
pub const FINDER_GET_COMMENT_DETAIL: FinderRoute =
    finder_route!("pc_findergetcommentdetail", 5259, "finderLive");
/// Live info for one live id.
pub const FINDER_GET_LIVE_INFO: FinderRoute =
    finder_route!("pc_findergetliveinfo", 10064, "finderLive");
/// Join one live. A probe sends it only when join is explicitly allowed.
pub const FINDER_JOIN_LIVE: FinderRoute = finder_route!("pc_finderjoinlive", 4233, "finderLive");
/// One live message pull. The probe does not poll.
pub const FINDER_GET_LIVE_MSG: FinderRoute =
    finder_route!("pc_findergetlivemsg", 5257, "finderLive");
/// Online member list. Present so its scope is accepted; the probe does not call it.
pub const FINDER_GET_LIVE_ONLINE_MEMBER: FinderRoute =
    finder_route!("pc_findergetliveonlinemember", 5925, "finderLive");
/// Live user page. Present so its scope is accepted; the probe does not call it.
pub const FINDER_LIVE_USER_PAGE: FinderRoute =
    finder_route!("pc_finderliveuserpage", 8336, "finderLive");
/// User page. Present so its scope is accepted; the probe does not call it.
pub const FINDER_USER_PAGE: FinderRoute = finder_route!("pc_finderuserpage", 6624, "finderLive");
/// Comment list. Its scope is `finderInteraction`.
pub const FINDER_GET_COMMENT_LIST: FinderRoute =
    finder_route!("pc_findergetcommentlist", 10753, "finderInteraction");
/// Live like. The body keys are not in the route notes, so the probe does not send it.
pub const FINDER_LIKE_LIVE: FinderRoute = finder_route!("pc_finderlikelive", 5255, "finderLive");
/// Live comment. The body keys are not in the route notes, so the probe does not send it.
pub const FINDER_POST_LIVE_MSG: FinderRoute =
    finder_route!("pc_finderpostlivemsg", 4145, "finderLive");
/// Live square. `pc_finderstream` is not part of this table.
pub const FINDER_GET_PC_RECOMMEND: FinderRoute =
    finder_route!("pc_findergetpcrecommend", 6638, "finderLive");

/// Every route the probe may name. No other cmd id is added.
pub const FINDER_ROUTES: &[FinderRoute] = &[
    FINDER_GET_COMMENT_DETAIL,
    FINDER_GET_LIVE_INFO,
    FINDER_JOIN_LIVE,
    FINDER_GET_LIVE_MSG,
    FINDER_GET_LIVE_ONLINE_MEMBER,
    FINDER_LIVE_USER_PAGE,
    FINDER_USER_PAGE,
    FINDER_GET_COMMENT_LIST,
    FINDER_LIKE_LIVE,
    FINDER_POST_LIVE_MSG,
    FINDER_GET_PC_RECOMMEND,
];

pub(super) fn scope_known(scope: &[u8]) -> bool {
    FINDER_ROUTES
        .iter()
        .any(|route| route.scope.as_bytes() == scope)
}

/// Comment fields named by the published web client. `msg.type` is 1 for a comment.
pub const LIVE_COMMENT_KNOWN_KEYS: &[&str] = &["client_msg_id", "msg.content", "msg.type"];

/// The rest of the live comment body is not named, so the probe does not send one.
pub const LIVE_COMMENT_MISSING_KEYS: &[&str] = &["msg"];

const HOME_PAGE: &str = "https://channels.weixin.qq.com/web/pages/home";
const SCHEMA_DEPTH: usize = 8;
const SCHEMA_CAP: usize = 300;
/// Live recommend scene `MMFinder_Recommend_PC_Live` (Feed = 1, Tag = 2, Live = 3).
const RECOMMEND_SCENE_LIVE: u64 = 3;

/// Which page address a single geta8key request should authenticate.
#[derive(Clone, Debug)]
pub enum ChannelsPageTarget {
    /// The post card's own page.
    Post(ChannelsPost),
    /// The Channels home page named by the published web app.
    Home,
}

/// One probe network call. Each variant is a single request.
pub enum ChannelsLiveCall {
    /// H5 ticket (CGI 5805).
    Ticket,
    /// Authenticated page address (CGI 233).
    Page(ChannelsPageTarget),
    /// One H5 transfer (CGI 6673).
    Transfer {
        /// Route, command and scope.
        route: FinderRoute,
        /// Finder JSON. May contain ids or cookies.
        json: Zeroizing<String>,
        /// Cached ticket.
        ticket: ChannelsTicket,
        /// Cached page.
        page: ChannelsPage,
        /// Transport deadline. `None` keeps the client's deadline.
        timeout: Option<Duration>,
    },
}

impl fmt::Debug for ChannelsLiveCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ticket => f.write_str("ChannelsLiveCall::Ticket"),
            Self::Page(ChannelsPageTarget::Home) => f.write_str("ChannelsLiveCall::Page(Home)"),
            Self::Page(ChannelsPageTarget::Post(_)) => f.write_str("ChannelsLiveCall::Page(Post)"),
            Self::Transfer { route, .. } => f
                .debug_struct("ChannelsLiveCall::Transfer")
                .field("cmdid", &route.cmdid)
                .field("scope", &route.scope)
                .field("json", &"<redacted>")
                .finish(),
        }
    }
}

/// The one reply of [`ChannelsLiveCall`].
pub enum ChannelsLiveReply {
    /// A new ticket.
    Ticket(ChannelsTicket),
    /// A new page address.
    Page(ChannelsPage),
    /// A transfer whose JSON stays inside the value.
    Transfer(ChannelsLiveTransfer),
}

impl fmt::Debug for ChannelsLiveReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ticket(_) => f.write_str("ChannelsLiveReply::Ticket(<redacted>)"),
            Self::Page(_) => f.write_str("ChannelsLiveReply::Page(<redacted>)"),
            Self::Transfer(reply) => f
                .debug_tuple("ChannelsLiveReply::Transfer")
                .field(reply)
                .finish(),
        }
    }
}

/// Status codes and the transfer JSON. The JSON is redacted in [`Debug`].
pub struct ChannelsLiveTransfer {
    /// Outer base response code.
    pub base_ret: i32,
    /// Inner transfer status.
    pub transfer_status: i32,
    json: Zeroizing<Vec<u8>>,
    /// Transfer fields other than the status and the JSON body. Lengths only.
    pub wire: Vec<ChannelsLiveSchemaKey>,
}

impl fmt::Debug for ChannelsLiveTransfer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelsLiveTransfer")
            .field("base_ret", &self.base_ret)
            .field("transfer_status", &self.transfer_status)
            .field("json", &"<redacted>")
            .finish()
    }
}

impl ChannelsLiveTransfer {
    /// Borrow the JSON. Callers must not copy it into a report.
    pub fn json(&self) -> &[u8] {
        &self.json
    }

    /// A synthetic transfer for tests.
    #[doc(hidden)]
    pub fn for_tests(base_ret: i32, transfer_status: i32, json: &[u8]) -> Self {
        Self {
            base_ret,
            transfer_status,
            json: Zeroizing::new(json.to_vec()),
            wire: Vec::new(),
        }
    }
}

/// Bool flags derived from a reply. No ids, names or addresses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelsLiveFlags {
    /// A live info object or a live id was present.
    pub has_live_info: bool,
    /// A stream address was present.
    pub has_stream_url: bool,
    /// That address uses `https`.
    pub stream_https: bool,
    /// Live cookies were present.
    pub has_live_cookies: bool,
    /// A live status field was present.
    pub live_status_present: bool,
}

/// Live id, cookies and stream address from one reply.
pub struct ChannelsLiveMaterial {
    live_id: Zeroizing<String>,
    live_cookies: Zeroizing<String>,
    stream_url: Zeroizing<String>,
    flags: ChannelsLiveFlags,
    live_status: Option<i64>,
    scheme: Option<&'static str>,
    qualities: Option<u32>,
}

impl fmt::Debug for ChannelsLiveMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelsLiveMaterial")
            .field("live_id", &"<redacted>")
            .field("live_cookies", &"<redacted>")
            .field("stream_url", &"<redacted>")
            .field("flags", &self.flags)
            .finish()
    }
}

impl ChannelsLiveMaterial {
    /// Read flags and secret strings. Values stay in this value.
    pub fn from_json(bytes: &[u8]) -> Self {
        let mut material = Self {
            live_id: Zeroizing::new(String::new()),
            live_cookies: Zeroizing::new(String::new()),
            stream_url: Zeroizing::new(String::new()),
            flags: ChannelsLiveFlags::default(),
            live_status: None,
            scheme: None,
            qualities: None,
        };
        if let Ok(value) = serde_json::from_slice::<Value>(bytes) {
            walk_material(&value, &mut material);
            material.live_status = shape::live_status_at(&value);
            let (scheme, qualities) = shape::stream_facts(&value);
            material.scheme = scheme;
            material.qualities = qualities;
        }
        material.flags.has_live_info = material.flags.has_live_info || !material.live_id.is_empty();
        material.flags.has_live_cookies = !material.live_cookies.is_empty();
        material.flags.has_stream_url = !material.stream_url.is_empty();
        material.flags.stream_https = material.stream_url.starts_with("https://");
        material
    }

    /// Flags only.
    pub fn flags(&self) -> ChannelsLiveFlags {
        self.flags
    }
    /// Live id, or empty.
    pub fn live_id(&self) -> &str {
        &self.live_id
    }
    /// Live cookies, or empty.
    pub fn live_cookies(&self) -> &str {
        &self.live_cookies
    }
    /// Stream address, or empty.
    pub fn stream_url(&self) -> &str {
        &self.stream_url
    }
    /// Numeric `live_status` from the reply. The number is the published enum.
    pub fn live_status(&self) -> Option<i64> {
        self.live_status
    }
    /// `https`, `http`, or `other` when a stream address was present.
    pub fn stream_scheme(&self) -> Option<&'static str> {
        self.scheme
    }
    /// Entries in `live_sdk_info.sdk_params.channel_params_desc`, when that list was present.
    pub fn stream_qualities(&self) -> Option<u32> {
        self.qualities
    }
}

fn walk_material(value: &Value, material: &mut ChannelsLiveMaterial) {
    let Value::Object(map) = value else {
        return;
    };
    for (key, child) in map {
        match key.as_str() {
            "live_id" | "liveId" if material.live_id.is_empty() => {
                if let Some(text) = json_text(child) {
                    material.live_id = Zeroizing::new(text);
                }
            }
            "live_cookies" | "liveCookies" if material.live_cookies.is_empty() => {
                if let Some(text) = json_text(child) {
                    material.live_cookies = Zeroizing::new(text);
                }
            }
            "stream_url" | "streamUrl" if material.stream_url.is_empty() => {
                if let Some(text) = json_text(child) {
                    material.stream_url = Zeroizing::new(text);
                }
            }
            "live_status" | "liveStatus" => material.flags.live_status_present = true,
            "live_info" | "liveInfo" if child.is_object() => {
                material.flags.has_live_info = true;
                walk_material(child, material);
            }
            _ if child.is_object() => walk_material(child, material),
            _ if child.is_array() => {
                if let Some(first) = child.as_array().and_then(|items| items.first()) {
                    walk_material(first, material);
                }
            }
            _ => {}
        }
    }
}

fn json_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => number.as_u64().map(|n| n.to_string()),
        _ => None,
    }
}

/// One live-square object, kept only so a later probe can address it.
pub struct ChannelsSquareHit {
    live_id: Zeroizing<String>,
    object_id: Option<u64>,
    nonce: Zeroizing<String>,
    finder_username: Zeroizing<String>,
    live_status: Option<i64>,
    online_count: Option<i64>,
    has_stream_url: bool,
}

impl fmt::Debug for ChannelsSquareHit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChannelsSquareHit(<redacted>)")
    }
}

impl ChannelsSquareHit {
    /// Live id, or empty.
    pub fn live_id(&self) -> &str {
        &self.live_id
    }
    /// Object id when it was a decimal integer.
    pub fn object_id(&self) -> Option<u64> {
        self.object_id
    }
    /// Nonce text, or empty.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }
    /// Finder username, or empty.
    pub fn finder_username(&self) -> &str {
        &self.finder_username
    }
    /// Numeric `live_status` for this object.
    pub fn live_status(&self) -> Option<i64> {
        self.live_status
    }
    /// Numeric `online_cnt` when the object names one.
    pub fn online_count(&self) -> Option<i64> {
        self.online_count
    }
    /// Whether this object carried a stream address. The address is not kept.
    pub fn has_stream_url(&self) -> bool {
        self.has_stream_url
    }
}

/// Counts from a live-square reply, plus the cached hits.
pub struct ChannelsSquareSummary {
    /// How many objects were in the list.
    pub object_count: u64,
    /// How many of those have live info.
    pub live_info_count: u64,
    /// Numeric live status for each object, in list order.
    pub live_statuses: Vec<Option<i64>>,
    hits: Vec<ChannelsSquareHit>,
}

impl fmt::Debug for ChannelsSquareSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelsSquareSummary")
            .field("object_count", &self.object_count)
            .field("live_info_count", &self.live_info_count)
            .field("hits", &self.hits.len())
            .finish()
    }
}

impl ChannelsSquareSummary {
    /// Hits in list order. Empty when the reply had no object list.
    pub fn hits(&self) -> &[ChannelsSquareHit] {
        &self.hits
    }
}

/// Count objects and live info, and keep ids inside [`ChannelsSquareHit`].
pub fn square_summary(bytes: &[u8]) -> ChannelsSquareSummary {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return ChannelsSquareSummary {
            object_count: 0,
            live_info_count: 0,
            live_statuses: Vec::new(),
            hits: Vec::new(),
        };
    };
    let objects = object_list(&value);
    let mut live_info_count = 0u64;
    let mut hits = Vec::with_capacity(objects.len());
    for object in objects {
        if has_live_info(object) {
            live_info_count += 1;
        }
        hits.push(square_hit(object));
    }
    let live_statuses = hits.iter().map(|hit| hit.live_status()).collect();
    ChannelsSquareSummary {
        object_count: hits.len() as u64,
        live_info_count,
        live_statuses,
        hits,
    }
}

fn object_list(value: &Value) -> Vec<&Value> {
    let Some(object) = value.get("object").or_else(|| value.get("objects")) else {
        return Vec::new();
    };
    if let Some(items) = object.as_array() {
        return items.iter().collect();
    }
    if object.is_object() {
        return vec![object];
    }
    Vec::new()
}

fn has_live_info(object: &Value) -> bool {
    matches!(object.get("live_info").or_else(|| object.get("liveInfo")), Some(value) if !value.is_null())
}

fn square_hit(object: &Value) -> ChannelsSquareHit {
    let live_info = object
        .get("live_info")
        .or_else(|| object.get("liveInfo"))
        .filter(|value| value.is_object());
    let live_id = text_key(object, &["live_id", "liveId"])
        .or_else(|| live_info.and_then(|info| text_key(info, &["live_id", "liveId"])))
        .unwrap_or_default();
    let object_id =
        text_key(object, &["id", "object_id", "objectid"]).and_then(|text| canonical_u64(&text));
    let nonce = text_key(object, &["object_nonce_id", "objectNonceId"]).unwrap_or_default();
    let finder_username =
        text_key(object, &["finder_username", "finderUsername", "username"]).unwrap_or_default();
    ChannelsSquareHit {
        live_id: Zeroizing::new(live_id),
        object_id,
        nonce: Zeroizing::new(nonce),
        finder_username: Zeroizing::new(finder_username),
        live_status: shape::live_status_at(object),
        online_count: number_key(object, &["online_cnt", "onlineCnt"])
            .or_else(|| live_info.and_then(|info| number_key(info, &["online_cnt", "onlineCnt"]))),
        has_stream_url: stream_present(object) || live_info.is_some_and(stream_present),
    }
}

fn number_key(value: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|key| {
        let raw = value.get(*key)?;
        raw.as_i64()
            .or_else(|| raw.as_str().and_then(|text| text.parse().ok()))
    })
}

fn stream_present(value: &Value) -> bool {
    ["stream_url", "streamUrl"].iter().any(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
    })
}

fn text_key(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(json_text))
}

fn canonical_u64(text: &str) -> Option<u64> {
    let number = text.parse::<u64>().ok()?;
    (number.to_string() == text).then_some(number)
}

/// Paths and JSON types. Arrays contribute their first element only.
/// Depth stops at 8 and the list stops at 300. A base64 string is typed
/// `base64` with its text length. Values are not copied.
pub fn json_key_schema(bytes: &[u8]) -> Vec<ChannelsLiveSchemaKey> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk_schema(&value, String::new(), 0, &mut out);
    out
}

fn walk_schema(value: &Value, path: String, depth: usize, out: &mut Vec<ChannelsLiveSchemaKey>) {
    if out.len() >= SCHEMA_CAP {
        return;
    }
    if !path.is_empty() {
        if depth > SCHEMA_DEPTH {
            return;
        }
        out.push(shape::schema_key(path.clone(), value));
        if depth == SCHEMA_DEPTH {
            return;
        }
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if out.len() >= SCHEMA_CAP {
                    return;
                }
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk_schema(child, child_path, depth + 1, out);
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                walk_schema(first, format!("{path}[0]"), depth + 1, out);
            }
        }
        _ => {}
    }
}

/// Live-object detail. `pull_scene` is 1 and `finder_basereq.scene` is 142.
pub fn live_object_json(post: &ChannelsPost, millis: u64) -> Result<String> {
    channels::finder_post_json(post, millis, 1, 142)
}

/// Live info. The body is only `live_id`.
pub fn live_info_json(live_id: &str) -> Zeroizing<String> {
    Zeroizing::new(serde_json::json!({ "live_id": live_id }).to_string())
}

/// Join request. Keys are exactly those named for join.
pub fn join_live_json(
    live_id: &str,
    object_id: u64,
    object_nonce_id: &str,
    finder_username: &str,
    live_cookies: &str,
) -> Zeroizing<String> {
    live_session_json(
        live_id,
        object_id,
        object_nonce_id,
        finder_username,
        live_cookies,
    )
}

/// One live message pull. Same keys as join. No polling fields.
pub fn live_msg_json(
    live_id: &str,
    object_id: u64,
    object_nonce_id: &str,
    finder_username: &str,
    live_cookies: &str,
) -> Zeroizing<String> {
    live_session_json(
        live_id,
        object_id,
        object_nonce_id,
        finder_username,
        live_cookies,
    )
}

fn live_session_json(
    live_id: &str,
    object_id: u64,
    object_nonce_id: &str,
    finder_username: &str,
    live_cookies: &str,
) -> Zeroizing<String> {
    Zeroizing::new(
        serde_json::json!({
            "live_id": live_id,
            "object_id": object_id.to_string(),
            "object_nonce_id": object_nonce_id,
            "finder_username": finder_username,
            "scene": 2,
            "live_cookies": live_cookies,
            "offline": false,
        })
        .to_string(),
    )
}

/// Live square. No `is_security_check`: that native field is unknown.
pub fn live_square_json(millis: u64) -> Result<String> {
    let request_id = channels::request_id(millis)?;
    Ok(serde_json::json!({
        "scene": RECOMMEND_SCENE_LIVE,
        "finder_basereq": {
            "expt_flag": 1,
            "request_id": request_id.to_string(),
        },
        "last_buffer": "",
        "session_buffer": "",
    })
    .to_string())
}

/// Live like. `finder_username` is omitted: that key is only for the anchor.
/// `count` and `accumulate_like_count` are decimal strings. Keys are written as
/// evidenced; a key that already starts with an uppercase letter is not rewritten.
pub fn live_like_json(
    live_id: &str,
    object_id: u64,
    live_cookies: &str,
    count: u32,
) -> Zeroizing<String> {
    let count = count.to_string();
    Zeroizing::new(
        serde_json::json!({
            "accumulate_like_count": count,
            "count": count,
            "finder_basereq": {"expt_flag": 1},
            "live_cookies": live_cookies,
            "live_id": live_id,
            "object_id": object_id.to_string(),
            "optype": 1,
            "scene": 1,
        })
        .to_string(),
    )
}

/// Refuses. `text` is not copied into the error. Known keys are
/// [`LIVE_COMMENT_KNOWN_KEYS`]; the rest of `msg` is [`LIVE_COMMENT_MISSING_KEYS`].
pub fn live_comment_json(
    text: &str,
) -> Result<Zeroizing<String>, (&'static [&'static str], &'static [&'static str])> {
    let _ = text;
    Err((LIVE_COMMENT_KNOWN_KEYS, LIVE_COMMENT_MISSING_KEYS))
}

pub(super) fn page_url(target: &ChannelsPageTarget) -> Result<String> {
    match target {
        ChannelsPageTarget::Post(post) => post.page_url(),
        ChannelsPageTarget::Home => Ok(HOME_PAGE.to_owned()),
    }
}

pub(super) fn transfer_report(bytes: &[u8]) -> Result<ChannelsLiveTransfer> {
    let fields = p::decode(bytes)?;
    let base_ret = p::base_code(&fields).unwrap_or(0);
    let inner = channels::bytes_field(&fields, 2).and_then(|raw| p::decode(raw).ok());
    let wire = inner
        .as_ref()
        .map(|fields| shape::wire_keys(fields))
        .unwrap_or_default();
    let (transfer_status, json) = if let Some(inner) = inner.as_ref() {
        let status = inner
            .iter()
            .find_map(|field| match (field.number, &field.value) {
                (1, p::Value::Varint(raw)) => Some(*raw as u32 as i32),
                _ => None,
            })
            .unwrap_or(0);
        let json = channels::bytes_field(inner, 3).unwrap_or_default().to_vec();
        (status, json)
    } else {
        (0, Vec::new())
    };
    ensure!(
        json.len() <= channels::MAX_DETAIL_JSON,
        "channels_detail_unreadable"
    );
    Ok(ChannelsLiveTransfer {
        base_ret,
        transfer_status,
        json: Zeroizing::new(json),
        wire,
    })
}

/// Business `Ret` from a transfer JSON body, when that field is an integer.
pub fn json_business_ret(bytes: &[u8]) -> Option<i64> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    value
        .pointer("/BaseResponse/Ret")
        .or_else(|| value.pointer("/base_response/ret"))
        .and_then(Value::as_i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountState, DeviceProfile};

    fn post() -> ChannelsPost {
        ChannelsPost {
            object_id: 18_446_744_073_709_551_000,
            nonce: "12345678901234567890_SENTINEL_NONCE".into(),
        }
    }

    fn state() -> AccountState {
        AccountState {
            schema: 1,
            device: DeviceProfile {
                device_id: b"0123456789abcdef".to_vec(),
                device_type: "UnifiedPCLinux x86_64".into(),
                client_version: -227271398,
            },
            uin: 123_456,
            own_username: "synthetic_user".into(),
            cookie: vec![],
            session_key: vec![1; 16],
            request_key: vec![2; 24],
            response_key: vec![3; 24],
            auto_auth_key: vec![4; 16],
            key_info: vec![],
            database_password: vec![],
            auth_snapshot: Default::default(),
            long_host: "long.weixin.qq.com".into(),
            short_host: "short.weixin.qq.com".into(),
        }
    }

    fn ticket() -> ChannelsTicket {
        ChannelsTicket::for_tests(b"ticket")
    }

    fn page() -> ChannelsPage {
        ChannelsPage::for_tests(b"https://channels.weixin.qq.com/web/pages/feed?x")
    }

    fn nest(index: usize) -> Value {
        if index == 10 {
            return serde_json::json!({ "leaf": 1 });
        }
        serde_json::json!({ format!("k{index}"): nest(index + 1) })
    }

    #[test]
    fn each_route_selects_its_cmd_and_scope() {
        let state = state();
        let ticket = ticket();
        let page = page();
        assert_eq!(FINDER_ROUTES.len(), 11);
        for route in FINDER_ROUTES {
            let bytes =
                channels::transfer_request(&state, &ticket, &page, *route, r#"{"k":1}"#).unwrap();
            let fields = p::decode(&bytes).unwrap();
            assert_eq!(p::data(&fields, 7).unwrap(), route.scope.as_bytes());
            let inner = p::decode(p::data(&fields, 2).unwrap()).unwrap();
            assert_eq!(p::data(&inner, 1).unwrap(), route.route.as_bytes());
            assert_eq!(p::scalar(&inner, 3).unwrap(), route.cmdid);
            let body: Value = serde_json::from_slice(p::data(&inner, 2).unwrap()).unwrap();
            assert_eq!(body["k"], 1);
        }
        assert_eq!(FINDER_GET_COMMENT_LIST.scope, "finderInteraction");
        assert!(FINDER_ROUTES
            .iter()
            .filter(|route| route.cmdid != FINDER_GET_COMMENT_LIST.cmdid)
            .all(|route| route.scope == "finderLive"));
    }

    #[test]
    fn live_object_changes_only_the_two_scene_fields() {
        let body: Value =
            serde_json::from_str(&live_object_json(&post(), 1_700_000_000_000).unwrap()).unwrap();
        assert_eq!(body["pull_scene"], 1);
        assert_eq!(body["finder_basereq"]["scene"], 142);
        assert_eq!(body["scene"], 146);
        assert_eq!(body["objectid"], "18446744073709551000");
        assert!(!body.to_string().contains("SENTINEL_NONCE"));
    }

    #[test]
    fn join_and_live_msg_use_only_the_named_keys() {
        let join = join_live_json("L", 9, "8", "U", "C");
        let msg = live_msg_json("L", 9, "8", "U", "C");
        for body in [join, msg] {
            let value: Value = serde_json::from_str(&body).unwrap();
            let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(
                keys,
                [
                    "finder_username",
                    "live_cookies",
                    "live_id",
                    "object_id",
                    "object_nonce_id",
                    "offline",
                    "scene",
                ]
            );
            assert_eq!(value["scene"], 2);
            assert_eq!(value["offline"], false);
        }
    }

    #[test]
    fn live_square_omits_the_unknown_security_field() {
        let body = live_square_json(1_700_000_000_000).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["scene"], 3);
        assert_eq!(value["finder_basereq"]["expt_flag"], 1);
        assert!(
            value["finder_basereq"]["request_id"]
                .as_str()
                .unwrap()
                .len()
                > 8
        );
        assert_eq!(value["last_buffer"], "");
        assert_eq!(value["session_buffer"], "");
        assert!(value.get("is_security_check").is_none());
        assert!(!body.contains("is_security_check"));
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            ["finder_basereq", "last_buffer", "scene", "session_buffer"]
        );
    }

    #[test]
    fn like_request_bytes_use_the_evidenced_json_and_omit_the_anchor() {
        let json = live_like_json("SENTINEL_LIVE", 42, "SENTINEL_COOKIES", 2);
        let value: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["count"], "2");
        assert_eq!(value["accumulate_like_count"], "2");
        assert_eq!(value["scene"], 1);
        assert_eq!(value["optype"], 1);
        assert_eq!(value["finder_basereq"]["expt_flag"], 1);
        assert_eq!(value["object_id"], "42");
        assert!(value.get("finder_username").is_none());
        assert!(value.get("FinderBasereq").is_none());
        let bytes =
            channels::transfer_request(&state(), &ticket(), &page(), FINDER_LIKE_LIVE, &json)
                .unwrap();
        let fields = p::decode(&bytes).unwrap();
        assert_eq!(p::data(&fields, 7).unwrap(), b"finderLive");
        let inner = p::decode(p::data(&fields, 2).unwrap()).unwrap();
        assert_eq!(
            p::data(&inner, 1).unwrap(),
            b"/cgi-bin/micromsg-bin/pc_finderlikelive"
        );
        assert_eq!(p::scalar(&inner, 3).unwrap(), 5255);
        let debug = format!("{:?}", ChannelsLiveMaterial::from_json(json.as_bytes()));
        assert!(!debug.contains("SENTINEL_"));
        let (known, missing) = live_comment_json("SENTINEL_COMMENT").unwrap_err();
        assert_eq!(known, LIVE_COMMENT_KNOWN_KEYS);
        assert_eq!(missing, LIVE_COMMENT_MISSING_KEYS);
        assert!(!format!("{known:?}{missing:?}").contains("SENTINEL_COMMENT"));
    }

    #[test]
    fn key_schema_is_paths_and_types_with_caps() {
        let body = br#"{"a":["SENTINEL_A",{"v":"SENTINEL_B"}],"n":1,"ok":true,"z":null}"#;
        let schema = json_key_schema(body);
        let rendered = format!("{schema:?}");
        assert!(!rendered.contains("SENTINEL_"));
        assert!(schema
            .iter()
            .any(|key| key.path == "a" && key.key_type == "array"));
        assert!(schema
            .iter()
            .any(|key| key.path == "a[0]" && key.key_type == "string"));
        assert!(!schema.iter().any(|key| key.path.contains("SENTINEL_B")));
        let deep = json_key_schema(&serde_json::to_vec(&nest(0)).unwrap());
        assert!(deep.iter().any(|key| key.path == "k0.k1.k2.k3.k4.k5.k6.k7"));
        assert!(!deep.iter().any(|key| key.path.contains("k8")));
        let wide: serde_json::Map<String, Value> = (0..400)
            .map(|n| (format!("f{n}"), Value::from(n)))
            .collect();
        assert_eq!(
            json_key_schema(&serde_json::to_vec(&Value::Object(wide)).unwrap()).len(),
            300
        );
        assert!(json_key_schema(b"not json").is_empty());
    }

    #[test]
    fn material_and_square_debug_hide_sentinels() {
        let json = serde_json::json!({
            "live_id": "SENTINEL_LIVE",
            "live_cookies": "SENTINEL_COOKIES",
            "stream_url": "https://SENTINEL_URL/a",
            "live_status": 1,
            "nickname": "SENTINEL_NAME",
        });
        let material = ChannelsLiveMaterial::from_json(&serde_json::to_vec(&json).unwrap());
        assert!(material.flags().has_stream_url && material.flags().stream_https);
        assert!(material.flags().has_live_cookies && material.flags().live_status_present);
        let debug = format!("{material:?}");
        for secret in [
            "SENTINEL_LIVE",
            "SENTINEL_COOKIES",
            "SENTINEL_URL",
            "SENTINEL_NAME",
        ] {
            assert!(!debug.contains(secret), "{debug}");
        }
        let http = ChannelsLiveMaterial::from_json(br#"{"stream_url":"http://SENTINEL_URL"}"#);
        assert!(http.flags().has_stream_url && !http.flags().stream_https);
        let square = square_summary(
            &serde_json::to_vec(&serde_json::json!({
                "object": [
                    {
                        "id": "7",
                        "live_info": {
                            "live_id": "SENTINEL_LIVE",
                            "live_status": 2,
                            "online_cnt": 18,
                            "stream_url": "https://SENTINEL_URL/a"
                        },
                        "nickname": "SENTINEL_NAME"
                    },
                    {"id": "SENTINEL_OBJECT", "username": "SENTINEL_USER"}
                ]
            }))
            .unwrap(),
        );
        assert_eq!((square.object_count, square.live_info_count), (2, 1));
        assert_eq!(square.hits()[0].object_id(), Some(7));
        assert!(square.hits()[1].object_id().is_none());
        assert_eq!(square.hits()[0].live_status(), Some(2));
        assert_eq!(square.hits()[0].online_count(), Some(18));
        assert!(square.hits()[0].has_stream_url());
        assert_eq!(square.hits()[1].online_count(), None);
        assert!(!square.hits()[1].has_stream_url());
        assert!(!format!("{square:?}").contains("SENTINEL_"));
        assert!(!format!("{:?}", square.hits()[0]).contains("SENTINEL_LIVE"));
        assert!(!format!("{:?}", square.hits()[0]).contains("SENTINEL_URL"));
    }
}
