//! Moments writes: one image upload, a post, a comment or like, and an object
//! operation. A non-zero service code is [`crate::moments::MomentsRejected`].

use crate::protobuf as p;
use crate::sns::{self, SnsPost};
use crate::{wire, AccountState};
use anyhow::{bail, ensure, Result};

pub(crate) const UPLOAD_CGI: u16 = 207;
pub(crate) const UPLOAD_PATH: &str = "/cgi-bin/micromsg-bin/mmsnsupload";
pub(crate) const POST_CGI: u16 = 209;
pub(crate) const POST_PATH: &str = "/cgi-bin/micromsg-bin/mmsnspost";
pub(crate) const COMMENT_CGI: u16 = 213;
pub(crate) const COMMENT_PATH: &str = "/cgi-bin/micromsg-bin/mmsnscomment";
pub(crate) const OBJECT_OP_CGI: u16 = 218;
pub(crate) const OBJECT_OP_PATH: &str = "/cgi-bin/micromsg-bin/mmsnsobjectop";

/// Like action. A text comment uses [`COMMENT_ACTION`].
pub const LIKE_ACTION: u64 = 1;
/// Text comment action.
pub const COMMENT_ACTION: u64 = 2;
/// Object operation that removes this account's like.
pub const UNLIKE_OP: u64 = 5;
/// Object operation that deletes the post.
pub const DELETE_OP: u64 = 1;

/// An uploaded image address. The bytes are not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadedImage {
    /// Remote image address.
    pub url: String,
    /// Preview address. Empty when the reply had only one address.
    pub thumb_url: String,
}

pub(crate) fn upload_request(
    state: &AccountState,
    bytes: &[u8],
    client_id: &str,
) -> Result<Vec<u8>> {
    state.validate()?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= 1024 * 1024,
        "invalid_moment_request"
    );
    plain_id(client_id)?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::uint(2, 2),
        p::uint(3, 0),
        p::uint(4, bytes.len() as u64),
        p::bytes(5, &p::buffer(bytes)),
        p::bytes(6, client_id.as_bytes()),
    ])
}

pub(crate) fn decode_upload(bytes: &[u8]) -> Result<UploadedImage> {
    let fields = p::decode(bytes)?;
    sns::accepted(&fields)?;
    let urls = urls_in(&fields);
    let Some(url) = urls.first() else {
        bail!("moments_upload_failed");
    };
    Ok(UploadedImage {
        url: url.clone(),
        thumb_url: urls.get(1).cloned().unwrap_or_default(),
    })
}

pub(crate) fn post_request(
    state: &AccountState,
    xml: &str,
    private: bool,
    client_id: &str,
) -> Result<Vec<u8>> {
    state.validate()?;
    plain_id(client_id)?;
    ensure!(xml.len() <= 128 * 1024, "invalid_moment_request");
    // With-user count is 3, the list is 4, privacy is 5, and the client id is 7.
    // A string in the privacy field is rejected before the business body.
    // Counts are explicit zeros. Group id lists are omitted: public field numbers
    // for those lists disagree, and an empty repeated field is not sent.
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, &p::buffer(xml.as_bytes())),
        p::uint(3, 0),
        p::uint(5, u64::from(private)),
        p::uint(6, 0),
        p::bytes(7, client_id.as_bytes()),
        p::uint(8, 0),
        p::uint(9, 0),
        p::uint(11, 0),
    ])
}

pub(crate) fn decode_post(bytes: &[u8]) -> Result<SnsPost> {
    let fields = p::decode(bytes)?;
    sns::accepted(&fields)?;
    if let Some(post) = crate::sns_object::posts(&fields, 2)?.into_iter().next() {
        return Ok(post);
    }
    for field in fields.iter().filter(|field| field.number != 1) {
        let p::Value::Bytes(body) = &field.value else {
            continue;
        };
        let wrapped = [p::Field {
            number: 4,
            value: p::Value::Bytes(body.clone()),
        }];
        if let Some(post) = crate::sns_object::posts(&wrapped, 4)?.into_iter().next() {
            return Ok(post);
        }
    }
    bail!("moment_needs_review")
}

pub(crate) fn comment_request(
    state: &AccountState,
    id: u64,
    action: u64,
    text: &str,
    reply_id: u64,
    created_at: u32,
) -> Result<Vec<u8>> {
    state.validate()?;
    ensure!(id != 0, "invalid_moment_request");
    ensure!(
        action == LIKE_ACTION || action == COMMENT_ACTION,
        "invalid_moment_request"
    );
    let current = p::message(&[
        p::bytes(1, state.own_username.as_bytes()),
        p::bytes(2, b""),
        p::uint(5, action),
        p::uint(6, 0),
        p::uint(7, u64::from(created_at)),
        p::bytes(8, text.as_bytes()),
        p::uint(9, reply_id),
    ])?;
    let group = p::message(&[p::uint(1, id), p::uint(2, 0), p::bytes(3, &current)])?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, &group),
    ])
}

pub(crate) fn object_op_request(state: &AccountState, id: u64, op_type: u64) -> Result<Vec<u8>> {
    state.validate()?;
    ensure!(id != 0, "invalid_moment_request");
    ensure!(
        op_type == UNLIKE_OP || op_type == DELETE_OP,
        "invalid_moment_request"
    );
    let op = p::message(&[p::uint(1, id), p::uint(2, op_type)])?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::uint(2, 1),
        p::bytes(3, &op),
    ])
}

pub(crate) fn decode_ack(bytes: &[u8]) -> Result<()> {
    sns::accepted(&p::decode(bytes)?)
}

/// Description XML for one new post. `private` is only the author.
///
/// A text post follows the element order read from a real timeline object.
/// `id` is 0 and `username` is empty; the service fills both.
pub fn timeline_xml(text: &str, private: bool, images: &[(String, String)]) -> String {
    let mut xml = format!(
        "<TimelineObject><id>0</id><username></username><createTime>0</createTime>\
<contentDesc>{}</contentDesc><contentDescShowType>0</contentDescShowType>\
<contentDescScene>0</contentDescScene><private>{}</private>\
<sightFolded>0</sightFolded><showFlag>0</showFlag>",
        escape(text),
        u8::from(private)
    );
    xml.push_str(
        "<appInfo><version></version><appName></appName><installUrl></installUrl>\
<fromUrl></fromUrl><isForceUpdate>0</isForceUpdate><isHidden>0</isHidden></appInfo>",
    );
    xml.push_str("<sourceUserName></sourceUserName><sourceNickName></sourceNickName>");
    xml.push_str(
        "<publicPhotoAccountUserName></publicPhotoAccountUserName>\
<publicPhotoAccountNickName></publicPhotoAccountNickName>\
<publicBrandContactType>0</publicBrandContactType><snsCoverOffset>0</snsCoverOffset>\
<publicFinderUserName></publicFinderUserName><statisticsData></statisticsData>\
<statExtStr></statExtStr>",
    );
    if images.is_empty() {
        xml.push_str(
            "<ContentObject><contentStyle>2</contentStyle><title></title>\
<description></description><mediaList></mediaList><contentUrl></contentUrl></ContentObject>",
        );
    } else {
        xml.push_str("<ContentObject><contentStyle>1</contentStyle><title></title><description></description><mediaList>");
        for (url, thumb) in images {
            xml.push_str(
                "<media><id>0</id><type>2</type><userData></userData><subType>0</subType><url>",
            );
            xml.push_str(&escape(url));
            xml.push_str("</url><thumb>");
            xml.push_str(&escape(thumb));
            xml.push_str("</thumb></media>");
        }
        xml.push_str("</mediaList><contentUrl></contentUrl></ContentObject>");
    }
    xml.push_str("</TimelineObject>");
    xml
}

/// Client id sent with a post: 32 lowercase hex characters.
///
/// It is a deduplication token, not a documented fixed pattern. A duplicate is a
/// different service code from an argument error.
pub fn post_client_id(text: &str, private: bool, image_ids: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.update([u8::from(private)]);
    for id in image_ids {
        hasher.update(id.as_bytes());
    }
    format!("{:x}", hasher.finalize())
        .chars()
        .take(32)
        .collect()
}

/// Field numbers and lengths of one post body. Byte contents are not included.
///
/// Field 1 uses a stand-in device id, so its length is not the signed-in account's.
/// Its version and device type are the Linux values this build logs in with, and
/// its subfields are the same six the timeline request sends. The client id length
/// is the live length. Post text is omitted.
pub fn preview_post(text: &str, private: bool) -> Result<serde_json::Value> {
    let state = preview_state();
    let xml = timeline_xml(text, private, &[]);
    let client_id = post_client_id(text, private, &[]);
    let body = post_request(&state, &xml, private, &client_id)?;
    let timeline = crate::sns::timeline_request(&state, 0)?;
    let post_fields = p::decode(&body)?;
    let timeline_fields = p::decode(&timeline)?;
    let same_base = p::data(&post_fields, 1)? == p::data(&timeline_fields, 1)?;
    let mut out = Vec::new();
    for field in post_fields {
        out.push(preview_field(field.number, &field.value, true));
    }
    Ok(serde_json::json!({
        "baseRequestMatchesTimeline": same_base,
        "deviceType": state.device.device_type,
        "clientVersion": state.device.client_version,
        "clientVersionHex": format!("0x{:08x}", state.device.client_version as u32),
        "clientIdLength": client_id.len(),
        "clientIdCharset": "lowercase-hex",
        "fields": out,
    }))
}

fn preview_state() -> AccountState {
    AccountState {
        schema: 1,
        device: crate::DeviceProfile {
            device_id: vec![1; 16],
            device_type: "UnifiedPCLinux x86_64".into(),
            client_version: -227271398,
        },
        uin: 1,
        own_username: "preview".into(),
        cookie: vec![],
        session_key: vec![2; 16],
        request_key: vec![3; 24],
        response_key: vec![4; 24],
        auto_auth_key: vec![],
        key_info: vec![],
        database_password: vec![],
        auth_snapshot: Default::default(),
        long_host: "long.weixin.qq.com".into(),
        short_host: "short.weixin.qq.com".into(),
    }
}

fn preview_field(number: u32, value: &p::Value, top: bool) -> serde_json::Value {
    match value {
        p::Value::Varint(value) => serde_json::json!({
            "number": number,
            "wire": "varint",
            "varint": value.to_string(),
        }),
        p::Value::Fixed32(_) => serde_json::json!({"number": number, "wire": "fixed32", "len": 4}),
        p::Value::Fixed64(_) => serde_json::json!({"number": number, "wire": "fixed64", "len": 8}),
        p::Value::Bytes(bytes) => {
            if top && number == 1 {
                let children = p::decode(bytes).ok().map(|fields| {
                    fields
                        .iter()
                        .map(|field| base_subfield(field.number, &field.value))
                        .collect::<Vec<_>>()
                });
                let mut item = serde_json::json!({
                    "number": number,
                    "wire": "bytes",
                    "len": bytes.len(),
                });
                if let Some(fields) = children.filter(|fields| !fields.is_empty()) {
                    item["fields"] = serde_json::Value::Array(fields);
                }
                return item;
            }
            if let Some(tags) = preview_tags(bytes) {
                return serde_json::json!({
                    "number": number,
                    "wire": "bytes",
                    "len": bytes.len(),
                    "tags": tags,
                });
            }
            let nested = p::decode(bytes).ok().map(|fields| {
                fields
                    .iter()
                    .map(|field| preview_field(field.number, &field.value, false))
                    .collect::<Vec<_>>()
            });
            let mut item = serde_json::json!({
                "number": number,
                "wire": "bytes",
                "len": bytes.len(),
            });
            if let Some(fields) = nested.filter(|fields| !fields.is_empty()) {
                item["fields"] = serde_json::Value::Array(fields);
            }
            item
        }
    }
}

fn base_subfield(number: u32, value: &p::Value) -> serde_json::Value {
    match value {
        p::Value::Varint(value) if number == 4 || number == 6 => serde_json::json!({
            "number": number,
            "wire": "varint",
            "varint": value.to_string(),
        }),
        p::Value::Varint(_) => serde_json::json!({"number": number, "wire": "varint"}),
        p::Value::Bytes(bytes) if number == 5 => {
            let mut item = serde_json::json!({
                "number": number,
                "wire": "bytes",
                "len": bytes.len(),
            });
            if let Ok(text) = std::str::from_utf8(bytes) {
                if !text.is_empty() && text.chars().all(|c| !c.is_control()) {
                    item["text"] = serde_json::Value::String(text.to_owned());
                }
            }
            item
        }
        p::Value::Bytes(bytes) => {
            serde_json::json!({"number": number, "wire": "bytes", "len": bytes.len()})
        }
        p::Value::Fixed32(_) => serde_json::json!({"number": number, "wire": "fixed32", "len": 4}),
        p::Value::Fixed64(_) => serde_json::json!({"number": number, "wire": "fixed64", "len": 8}),
    }
}

fn preview_tags(bytes: &[u8]) -> Option<Vec<String>> {
    let text = std::str::from_utf8(bytes).ok()?.trim_start();
    if !text.starts_with('<') {
        return None;
    }
    let mut tags = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if rest.starts_with(['/', '!', '?']) {
            rest = rest.split_once('>').map(|(_, tail)| tail).unwrap_or("");
            continue;
        }
        let end = rest
            .find(|item: char| item == '>' || item.is_whitespace() || item == '/')
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if name.is_empty()
            || !name
                .chars()
                .all(|item| item.is_ascii_alphanumeric() || matches!(item, '_' | '-' | ':'))
        {
            return None;
        }
        let local = name.rsplit(':').next().unwrap_or(name);
        if tags.iter().all(|tag| tag != local) {
            tags.push((*local).to_owned());
        }
        if tags.len() == 40 {
            break;
        }
        rest = rest.split_once('>').map(|(_, tail)| tail).unwrap_or("");
    }
    (!tags.is_empty()).then_some(tags)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for item in text.chars() {
        match item {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(item),
        }
    }
    out
}

fn plain_id(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "invalid_moment_request"
    );
    Ok(())
}

fn urls_in(fields: &[p::Field]) -> Vec<String> {
    let mut out = Vec::new();
    walk(fields, &mut out);
    out
}

fn walk(fields: &[p::Field], out: &mut Vec<String>) {
    for field in fields {
        let p::Value::Bytes(bytes) = &field.value else {
            continue;
        };
        if let Some(url) = remote_url(bytes) {
            out.push(url);
            continue;
        }
        if let Ok(inner) = p::decode(bytes) {
            walk(&inner, out);
        }
    }
}

fn remote_url(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    if text.len() > 2048 || text.chars().any(char::is_whitespace) {
        return None;
    }
    if text.starts_with("https://") || text.starts_with("http://") {
        Some(text.to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moments::MomentsBusiness;
    use crate::DeviceProfile;

    fn state() -> AccountState {
        AccountState {
            schema: 1,
            device: DeviceProfile {
                device_id: b"0123456789abcdef".to_vec(),
                device_type: "UnifiedPCLinux x86_64".into(),
                client_version: -227271398,
            },
            uin: 42,
            own_username: "ab".into(),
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

    #[test]
    fn a_private_post_sets_the_privacy_flag_and_escapes_text() {
        let xml = timeline_xml("a<b>&c", true, &[]);
        assert!(xml.contains("<id>0</id><username></username>"));
        assert!(xml.contains("<private>1</private>"));
        assert!(xml.contains("a&lt;b&gt;&amp;c"));
        assert!(xml.contains("<contentStyle>2</contentStyle>"));
        assert!(xml.contains("<appInfo>"));
        assert_eq!(xml.matches("<private>").count(), 1);
        let body = post_request(&state(), &xml, true, "client1").unwrap();
        let fields = p::decode(&body).unwrap();
        assert_eq!(p::scalar(&fields, 3).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 5).unwrap(), 1);
        assert_eq!(p::scalar(&fields, 8).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 9).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 11).unwrap(), 0);
        assert_eq!(p::data(&fields, 7).unwrap(), b"client1");
        assert!(p::optional(&fields, 4).unwrap().is_none());
        assert!(p::optional(&fields, 10).unwrap().is_none());
        let inner = p::unbuffer(p::data(&fields, 2).unwrap()).unwrap();
        assert!(std::str::from_utf8(&inner)
            .unwrap()
            .contains("<private>1</private>"));
        let preview = preview_post("a<b>&c", true).unwrap();
        let rendered = preview.to_string();
        assert!(!rendered.contains("a<b>&c"));
        assert!(!rendered.contains("a&lt;"));
        assert!(rendered.contains("TimelineObject"));
        assert!(rendered.contains("appInfo"));
        assert!(rendered.contains("contentStyle"));
        assert_eq!(preview["baseRequestMatchesTimeline"], true);
        assert_eq!(preview["deviceType"], "UnifiedPCLinux x86_64");
        assert_eq!(preview["clientVersion"], -227271398);
        assert_eq!(preview["clientVersionHex"], "0xf2741d1a");
        assert_eq!(preview["clientIdLength"], 32);
        assert_eq!(preview["clientIdCharset"], "lowercase-hex");
        let first = &preview["fields"][0];
        assert_eq!(first["number"], 1);
        assert!(first.get("tags").is_none());
        let base_numbers: Vec<u64> = first["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["number"].as_u64().unwrap())
            .collect();
        assert_eq!(base_numbers, vec![1, 2, 3, 4, 5, 6]);
        // Protobuf int32 sign-extends. The low 32 bits are 0xf2741d1a.
        assert_eq!(first["fields"][3]["varint"], "18446744073482280218");
        assert_eq!(first["fields"][4]["text"], "UnifiedPCLinux x86_64");
        assert_eq!(first["fields"][5]["varint"], "0");
        assert!(first["fields"][1].get("varint").is_none());
        let client = preview["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["number"] == 7)
            .unwrap();
        assert_eq!(client["len"], 32);
        let friends = post_request(&state(), &xml, false, "client1").unwrap();
        assert_eq!(p::scalar(&p::decode(&friends).unwrap(), 5).unwrap(), 0);
    }

    #[test]
    fn several_images_keep_the_single_image_media_element_in_order() {
        let first = (
            "https://example.invalid/a".to_owned(),
            "https://example.invalid/a-thumb".to_owned(),
        );
        let second = (
            "https://example.invalid/b".to_owned(),
            "https://example.invalid/b-thumb".to_owned(),
        );
        let one = timeline_xml("caption", true, std::slice::from_ref(&first));
        let two = timeline_xml("caption", true, &[first, second]);
        let media_start = one.find("<media>").unwrap();
        let media_end = one.find("</media>").unwrap() + "</media>".len();
        assert_eq!(one.matches("<media>").count(), 1);
        assert!(one.contains("<contentStyle>1</contentStyle>"));
        assert!(one.contains("<type>2</type>"));
        assert_eq!(two.matches("<media>").count(), 2);
        assert!(two.contains(&one[media_start..media_end]));
        let first_at = two.find("https://example.invalid/a<").unwrap();
        let second_at = two.find("https://example.invalid/b<").unwrap();
        assert!(first_at < second_at);
        assert!(two.contains("<private>1</private>"));
    }

    #[test]
    fn an_upload_reply_written_as_bytes_yields_the_address() {
        // Not produced by the upload request encoder.
        let url = b"https://example.invalid/up.jpg";
        let mut bytes = vec![0x0a, 0x02, 0x08, 0x00, 0x12];
        bytes.push(url.len() as u8);
        bytes.extend_from_slice(url);
        let uploaded = decode_upload(&bytes).unwrap();
        assert_eq!(uploaded.url, "https://example.invalid/up.jpg");
        assert!(uploaded.thumb_url.is_empty());
        let rejected = decode_upload(&[0x0a, 0x02, 0x08, 0x04]).unwrap_err();
        assert_eq!(rejected.downcast_ref::<MomentsBusiness>().unwrap().ret, 4);
        assert!(decode_upload(&[0x0a, 0x02, 0x08, 0x00]).is_err());
    }

    #[test]
    fn comment_and_delete_requests_carry_the_action() {
        let comment = comment_request(&state(), 9, COMMENT_ACTION, "yo", 3, 10).unwrap();
        let fields = p::decode(&comment).unwrap();
        let group = p::decode(p::data(&fields, 2).unwrap()).unwrap();
        assert_eq!(p::scalar(&group, 1).unwrap(), 9);
        let action = p::decode(p::data(&group, 3).unwrap()).unwrap();
        assert_eq!(p::data(&action, 1).unwrap(), b"ab");
        assert_eq!(p::scalar(&action, 5).unwrap(), COMMENT_ACTION);
        assert_eq!(p::data(&action, 8).unwrap(), b"yo");
        assert_eq!(p::scalar(&action, 9).unwrap(), 3);
        let delete = object_op_request(&state(), 9, DELETE_OP).unwrap();
        let fields = p::decode(&delete).unwrap();
        assert_eq!(p::scalar(&fields, 2).unwrap(), 1);
        let op = p::decode(p::data(&fields, 3).unwrap()).unwrap();
        assert_eq!(p::scalar(&op, 1).unwrap(), 9);
        assert_eq!(p::scalar(&op, 2).unwrap(), DELETE_OP);
        assert!(decode_ack(&[0x0a, 0x02, 0x08, 0x00]).is_ok());
    }
}
