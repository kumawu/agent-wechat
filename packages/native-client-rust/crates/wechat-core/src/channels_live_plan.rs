//! Card and square plans for one live probe call.
use super::{card, memory, unix_ms, Kind, Plan, LIVE_MSG_TIMEOUT};
use anyhow::{bail, Result};
use wechat_error::codes;
use wechat_protocol::{
    live_info_json, live_like_json, live_msg_json, live_object_json, post_fields_json,
    ChannelsPageTarget, FinderRoute, FINDER_GET_COMMENT_DETAIL, FINDER_GET_LIVE_INFO,
    FINDER_GET_LIVE_MSG, FINDER_JOIN_LIVE, FINDER_LIKE_LIVE,
};
use zeroize::Zeroizing;

pub(super) fn plan_from_card(
    kind: Kind,
    card: &card::Card,
    cookies: &str,
    count: Option<u32>,
    identity: Option<&memory::InitIdentity>,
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
        Kind::LiveJoin | Kind::LiveMsg => session_plan(
            kind,
            &card.live_id,
            &post,
            &card.finder_username,
            cookies,
            identity,
        )?,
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
    identity: Option<&memory::InitIdentity>,
) -> Result<Built> {
    if live_id.is_empty() || (kind != Kind::LiveJoin && finder_username.is_empty()) {
        bail!(codes::CHANNELS_LIVE_SQUARE_INCOMPLETE);
    }
    let nonce = post.nonce_number()?.to_string();
    let json = if kind == Kind::LiveJoin {
        let identity = identity.ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_NOT_READY))?;
        wechat_protocol::join_live_json(
            live_id,
            post.object_id,
            &nonce,
            &identity.username,
            &identity.userver_for_h5,
            identity.userver_is_number,
        )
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

pub(super) fn plan_from_hit(
    kind: Kind,
    hit: &memory::CachedLive,
    cookies: &str,
    count: Option<u32>,
    home_rejected: bool,
    identity: Option<&memory::InitIdentity>,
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
                    session_plan(
                        kind,
                        &hit.live_id,
                        &post,
                        &hit.finder_username,
                        cookies,
                        identity,
                    )?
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
