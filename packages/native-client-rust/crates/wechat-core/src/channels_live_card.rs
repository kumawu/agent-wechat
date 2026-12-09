//! Read a stored Channels card. Element names only for a live card; values stay local.
use crate::app_subtypes;
use crate::Core;
use anyhow::{bail, Result};
use wechat_error::codes;
use wechat_protocol::ChannelsPost;
use zeroize::Zeroizing;

pub(super) struct Card {
    pub names: Vec<String>,
    pub post: Option<ChannelsPost>,
    pub live_id: Zeroizing<String>,
    pub finder_username: Zeroizing<String>,
}

pub(super) fn read_card(core: &Core, account: &str, chat: &str, message: &str) -> Result<Card> {
    let reader = core.profile_reader_owned(account)?;
    let id = crate::source_message_id(message)?;
    let msg = reader.message(&id, None)?;
    if msg.peer.as_deref() != Some(chat) {
        bail!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE);
    }
    let local = msg
        .local_type
        .parse::<i64>()
        .map_err(|_| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
    let message_type = local & 0x7fff_ffff;
    let subtype = (local >> 32) as i32;
    if message_type != app_subtypes::MESSAGE_TYPE {
        bail!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE);
    }
    if subtype != app_subtypes::CHANNELS_VIDEO && subtype != app_subtypes::CHANNELS_LIVE {
        bail!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE);
    }
    let text = msg.content.text.as_deref().unwrap_or("");
    let text = crate::message_summary::strip_group_sender_prefix(
        msg.peer.as_deref(),
        msg.sender.as_deref(),
        text,
    );
    parse_card(text, subtype)
}

pub(super) fn parse_card(text: &str, subtype: i32) -> Result<Card> {
    let start = text.find('<').unwrap_or(0);
    let doc = roxmltree::Document::parse(&text[start..])
        .map_err(|_| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
    let app = find_child(doc.root_element(), "appmsg")
        .or_else(|| find_child(doc.root_element(), "msg").and_then(|msg| find_child(msg, "appmsg")))
        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
    let xml_type = child_text(app, "type").and_then(|value| value.parse::<i32>().ok());
    if xml_type != Some(subtype) {
        bail!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE);
    }
    if subtype == app_subtypes::CHANNELS_VIDEO {
        let feed = find_child(app, "finderFeed")
            .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
        return Ok(Card {
            names: Vec::new(),
            post: post_from(
                child_text(feed, "objectId"),
                child_text(feed, "objectNonceId"),
            ),
            live_id: Zeroizing::new(String::new()),
            finder_username: Zeroizing::new(child_text(feed, "finderUsername").unwrap_or_default()),
        });
    }
    let live = find_child(app, "finderLive")
        .ok_or_else(|| anyhow::anyhow!(codes::CHANNELS_LIVE_UNSUPPORTED_MESSAGE))?;
    Ok(Card {
        names: element_names(live),
        post: post_from(
            child_text(live, "finderObjectId").or_else(|| child_text(live, "objectId")),
            child_text(live, "objectNonceId"),
        ),
        live_id: Zeroizing::new(
            child_text(live, "finderLiveID")
                .or_else(|| child_text(live, "liveId"))
                .unwrap_or_default(),
        ),
        finder_username: Zeroizing::new(child_text(live, "finderUsername").unwrap_or_default()),
    })
}

fn post_from(object_id: Option<String>, nonce: Option<String>) -> Option<ChannelsPost> {
    let object_id = object_id.and_then(|text| {
        let number = text.parse::<u64>().ok()?;
        (number.to_string() == text && number != 0).then_some(number)
    })?;
    let nonce = nonce.filter(|text| !text.is_empty())?;
    Some(ChannelsPost { object_id, nonce })
}

fn element_names(node: roxmltree::Node<'_, '_>) -> Vec<String> {
    let mut names = Vec::new();
    for child in node.children().filter(|child| child.is_element()) {
        let name = child.tag_name().name();
        if !name.is_empty() && !names.iter().any(|seen| seen == name) {
            names.push(name.to_owned());
        }
    }
    names
}

fn find_child<'a, 'b>(
    node: roxmltree::Node<'a, 'b>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'b>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    let child = find_child(node, name)?;
    let text = child.text()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
