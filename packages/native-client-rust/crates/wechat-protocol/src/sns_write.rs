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
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, &p::buffer(xml.as_bytes())),
        p::uint(3, 0),
        p::uint(5, u64::from(private)),
        p::uint(6, 0),
        p::bytes(7, client_id.as_bytes()),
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
pub fn timeline_xml(text: &str, private: bool, images: &[(String, String)]) -> String {
    let mut xml = format!(
        "<TimelineObject><id>0</id><contentDesc>{}</contentDesc><private>{}</private>",
        escape(text),
        u8::from(private)
    );
    if !images.is_empty() {
        xml.push_str("<ContentObject><contentStyle>1</contentStyle><mediaList>");
        for (url, thumb) in images {
            xml.push_str("<media><id>0</id><type>2</type><url>");
            xml.push_str(&escape(url));
            xml.push_str("</url><thumb>");
            xml.push_str(&escape(thumb));
            xml.push_str("</thumb></media>");
        }
        xml.push_str("</mediaList></ContentObject>");
    } else {
        xml.push_str("<ContentObject><contentStyle>2</contentStyle></ContentObject>");
    }
    xml.push_str("</TimelineObject>");
    xml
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
        assert!(xml.contains("<private>1</private>"));
        assert!(xml.contains("a&lt;b&gt;&amp;c"));
        assert!(xml.contains("<contentStyle>2</contentStyle>"));
        let body = post_request(&state(), &xml, true, "client1").unwrap();
        let fields = p::decode(&body).unwrap();
        assert_eq!(p::scalar(&fields, 3).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 5).unwrap(), 1);
        assert_eq!(p::data(&fields, 7).unwrap(), b"client1");
        assert!(p::optional(&fields, 4).unwrap().is_none());
        let inner = p::unbuffer(p::data(&fields, 2).unwrap()).unwrap();
        assert!(std::str::from_utf8(&inner)
            .unwrap()
            .contains("<private>1</private>"));
        let friends = post_request(&state(), &xml, false, "client1").unwrap();
        assert_eq!(p::scalar(&p::decode(&friends).unwrap(), 5).unwrap(), 0);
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
