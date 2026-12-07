//! Moments reads: the account timeline, one person's posts, and one post.
//!
//! A non-zero service code is [`crate::moments::MomentsRejected`] and is not
//! replaced. These requests do not publish, like, comment or upload.

use crate::protobuf as p;
use crate::sns_object;
use crate::{wire, AccountState};
use anyhow::{bail, ensure, Result};

pub use crate::sns_object::{SnsComment, SnsImage, SnsLike, SnsPost};
pub use crate::sns_sync::preview_sync;
pub use crate::sns_write::{
    post_client_id, preview_post, timeline_xml, UploadedImage, COMMENT_ACTION, DELETE_OP,
    LIKE_ACTION, UNLIKE_OP,
};

pub(crate) const TIMELINE_CGI: u16 = 211;
pub(crate) const TIMELINE_PATH: &str = "/cgi-bin/micromsg-bin/mmsnstimeline";
pub(crate) const USER_PAGE_CGI: u16 = 212;
pub(crate) const USER_PAGE_PATH: &str = "/cgi-bin/micromsg-bin/mmsnsuserpage";
pub(crate) const DETAIL_CGI: u16 = 210;
pub(crate) const DETAIL_PATH: &str = "/cgi-bin/micromsg-bin/mmsnsobjectdetail";

/// Which Moments read to send. The reply body is not interpreted here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MomentsReadKind {
    /// The account timeline.
    Timeline,
    /// One person's posts.
    UserPage,
    /// One post.
    Detail,
}

/// Posts from one timeline or user-page reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnsPage {
    /// Posts in the reply, newest first as the service listed them.
    pub items: Vec<SnsPost>,
}

/// First or later page of the account's timeline. `max_id` zero asks for the newest.
pub(crate) fn timeline_request(state: &AccountState, max_id: u64) -> Result<Vec<u8>> {
    state.validate()?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, b""),
        p::uint(3, max_id),
        p::uint(4, 0),
        p::uint(5, 0),
        p::uint(6, 0),
    ])
}

/// One page of `username`'s posts. `max_id` zero asks for the newest.
pub(crate) fn user_page_request(
    state: &AccountState,
    username: &str,
    max_id: u64,
) -> Result<Vec<u8>> {
    state.validate()?;
    plain_name(username)?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, b""),
        p::bytes(3, username.as_bytes()),
        p::uint(4, max_id),
        p::uint(5, 0),
        p::uint(6, 0),
        p::uint(7, 0),
    ])
}

/// One post by id.
pub(crate) fn detail_request(state: &AccountState, id: u64) -> Result<Vec<u8>> {
    state.validate()?;
    ensure!(id != 0, "invalid_moment_request");
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::uint(2, id),
    ])
}

pub(crate) fn decode_page(bytes: &[u8]) -> Result<SnsPage> {
    let fields = p::decode(bytes)?;
    accepted(&fields)?;
    Ok(SnsPage {
        items: sns_object::posts(&fields, 4)?,
    })
}

pub(crate) fn decode_detail(bytes: &[u8]) -> Result<SnsPost> {
    let fields = p::decode(bytes)?;
    accepted(&fields)?;
    let mut items = sns_object::posts(&fields, 2)?;
    match items.len() {
        1 => Ok(items.remove(0)),
        0 => bail!("moment_not_found"),
        _ => bail!("Invalid moments post"),
    }
}

/// Return code and server error text from a Moments body, when it has a base response.
pub fn reply_status(bytes: &[u8]) -> Option<(i32, Option<String>)> {
    let fields = p::decode(bytes).ok()?;
    base_status(&fields).ok()
}

pub(crate) fn accepted(fields: &[p::Field]) -> Result<()> {
    let (ret, err_msg) = base_status(fields)?;
    if ret == 0 {
        Ok(())
    } else {
        Err(crate::moments::MomentsBusiness { ret, err_msg }.into())
    }
}

fn base_status(fields: &[p::Field]) -> Result<(i32, Option<String>)> {
    let base = p::decode(p::data(fields, 1)?)?;
    let ret = p::scalar(&base, 1)? as u32 as i32;
    Ok((ret, err_text(&base)))
}

fn err_text(base: &[p::Field]) -> Option<String> {
    let bytes = p::optional_data(base, 2).ok().flatten()?;
    if let Some(text) = text_of(bytes) {
        return Some(text);
    }
    let inner = p::decode(bytes).ok()?;
    for number in [1, 2] {
        if let Some(bytes) = p::optional_data(&inner, number).ok().flatten() {
            if let Some(text) = text_of(bytes) {
                return Some(text);
            }
        }
    }
    None
}

fn text_of(bytes: &[u8]) -> Option<String> {
    crate::moments::clean_err_msg(std::str::from_utf8(bytes).ok()?)
}

fn plain_name(username: &str) -> Result<()> {
    ensure!(
        !username.is_empty()
            && username.len() <= 256
            && !username
                .chars()
                .any(|item| item.is_control() || item.is_whitespace()),
        "invalid_moment_request"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
            own_username: "synthetic_user_should_not_appear".into(),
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
    fn timeline_and_user_page_requests_carry_the_cursor_only() {
        let timeline = timeline_request(&state(), 99).unwrap();
        assert!(!timeline.windows(9).any(|chunk| chunk == b"synthetic"));
        let fields = p::decode(&timeline).unwrap();
        assert_eq!(p::scalar(&fields, 3).unwrap(), 99);
        assert!(p::data(&fields, 2).unwrap().is_empty());
        let page = user_page_request(&state(), "ab", 5).unwrap();
        let fields = p::decode(&page).unwrap();
        assert_eq!(p::data(&fields, 3).unwrap(), b"ab");
        assert_eq!(p::scalar(&fields, 4).unwrap(), 5);
        assert!(!page.windows(9).any(|chunk| chunk == b"synthetic"));
        let detail = detail_request(&state(), 7).unwrap();
        let fields = p::decode(&detail).unwrap();
        assert_eq!(p::scalar(&fields, 2).unwrap(), 7);
        assert!(user_page_request(&state(), "a b", 0).is_err());
        assert!(detail_request(&state(), 0).is_err());
    }

    #[test]
    fn a_hand_built_page_parses_text_privacy_and_a_comment() {
        // Written as bytes, not by the request encoder. Status 0, count 1,
        // post 7 from "ab" at time 5, private text "hi", comment 4 saying "yo".
        let xml =
            b"<TimelineObject><contentDesc>hi</contentDesc><private>1</private></TimelineObject>";
        assert!(xml.len() < 128);
        let comment = [
            0x0a, 0x02, b'a', b'b', 0x2a, 0x02, b'y', b'o', 0x30, 0x03, 0x38, 0x04,
        ];
        let mut object = vec![0x08, 0x07, 0x12, 0x02, b'a', b'b', 0x20, 0x05, 0x2a];
        object.push(xml.len() as u8);
        object.extend_from_slice(xml);
        object.push(0x62);
        object.push(comment.len() as u8);
        object.extend_from_slice(&comment);
        assert!(object.len() < 128);
        let mut page = vec![0x0a, 0x02, 0x08, 0x00, 0x18, 0x01, 0x22];
        page.push(object.len() as u8);
        page.extend(object);
        let parsed = decode_page(&page).unwrap();
        let post = &parsed.items[0];
        assert_eq!(post.id, 7);
        assert_eq!(post.username, "ab");
        assert_eq!(post.created_at, 5);
        assert_eq!(post.text, "hi");
        assert!(post.private);
        assert_eq!(post.comments.len(), 1);
        assert_eq!(post.comments[0].id, 4);
        assert_eq!(post.comments[0].text, "yo");
        assert_eq!(post.comments[0].username, "ab");
        assert_eq!(post.comments[0].created_at, 3);
        assert!(post.comments[0].reply_to.is_none());
    }

    #[test]
    fn a_non_zero_code_is_returned_unchanged_and_detail_uses_field_two() {
        let rejected = decode_page(&[0x0a, 0x02, 0x08, 0x02]).unwrap_err();
        let business = rejected
            .downcast_ref::<crate::moments::MomentsBusiness>()
            .unwrap();
        assert_eq!(business.ret, 2);
        assert!(business.err_msg.is_none());
        // Hand-built: ret 3 and a nested error string, not produced by a request encoder.
        let mut inner = vec![0x08, 0x03, 0x12, 0x06, 0x0a, 0x04];
        inner.extend_from_slice(b"nope");
        let mut page = vec![0x0a, inner.len() as u8];
        page.extend(inner);
        let rejected = decode_page(&page).unwrap_err();
        let business = rejected
            .downcast_ref::<crate::moments::MomentsBusiness>()
            .unwrap();
        assert_eq!(business.ret, 3);
        assert_eq!(business.err_msg.as_deref(), Some("nope"));
        let xml = b"<TimelineObject><contentDesc></contentDesc><mediaList><media><id>p</id><type>2</type><url>https://example.invalid/a.jpg</url><thumb>https://example.invalid/a-thumb.jpg</thumb></media></mediaList></TimelineObject>";
        let object = [
            p::uint(1, 11),
            p::bytes(2, b"ab"),
            p::uint(4, 9),
            p::bytes(5, &p::buffer(xml)),
            p::bytes(
                9,
                &p::message(&[p::bytes(1, b"ab"), p::uint(6, 8)]).unwrap(),
            ),
        ]
        .concat();
        let bytes = [p::bytes(1, &p::int32(1, 0)), p::bytes(2, &object)].concat();
        let post = decode_detail(&bytes).unwrap();
        assert_eq!(post.id, 11);
        assert_eq!(post.images.len(), 1);
        assert_eq!(post.images[0].content_type, "image/jpeg");
        assert_eq!(post.images[0].url, "https://example.invalid/a.jpg");
        assert_eq!(
            post.images[0].thumb_url,
            "https://example.invalid/a-thumb.jpg"
        );
        assert_eq!(post.likes.len(), 1);
        assert_eq!(post.likes[0].created_at, 8);
        assert!(decode_detail(&[0x0a, 0x02, 0x08, 0x00]).is_err());
    }
}
