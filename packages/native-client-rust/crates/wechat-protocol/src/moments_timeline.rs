//! One read of the account's Moments timeline.
//!
//! The first page asks for the newest posts (`MaxId` 0, empty `FirstPageMd5`).
//! The reply summary is a count and whether any post id is present. Post text,
//! names and media are not retained.

use crate::protobuf as p;
use crate::{wire, AccountState};
use anyhow::{bail, ensure, Result};

pub(crate) const CGI: u16 = 211;
pub(crate) const PATH: &str = "/cgi-bin/micromsg-bin/mmsnstimeline";

/// Counts from one timeline reply. No post body, name or media.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelinePage {
    /// `BaseResponse` return code. Zero means the service accepted the read.
    pub service_code: i32,
    /// Posts the service said were in this page.
    pub object_count: u32,
    /// A later page can be requested: this page included a post id.
    pub has_next_page: bool,
}

pub(crate) fn request(state: &AccountState) -> Result<Vec<u8>> {
    state.validate()?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::bytes(2, b""),
        p::uint(3, 0),
        p::uint(4, 0),
        p::uint(5, 0),
        p::uint(6, 0),
    ])
}

pub(crate) fn decode(bytes: &[u8]) -> Result<TimelinePage> {
    let fields = p::decode(bytes)?;
    let raw = p::scalar(&p::decode(p::data(&fields, 1)?)?, 1)?;
    let service_code = raw as u32 as i32;
    ensure!(
        raw <= u64::from(u32::MAX) || raw == service_code as i64 as u64,
        "Invalid timeline status"
    );
    let (listed, has_id) = posts(&fields)?;
    let object_count = match p::optional(&fields, 3)? {
        Some(p::Value::Varint(count)) => u32::try_from(*count).unwrap_or(u32::MAX),
        None => listed,
        Some(_) => bail!("Invalid timeline count"),
    };
    Ok(TimelinePage {
        service_code,
        object_count,
        has_next_page: listed > 0 && has_id,
    })
}

fn posts(fields: &[p::Field]) -> Result<(u32, bool)> {
    let mut listed = 0u32;
    let mut has_id = false;
    for field in fields.iter().filter(|field| field.number == 4) {
        let p::Value::Bytes(body) = &field.value else {
            bail!("Invalid timeline post");
        };
        listed = listed.saturating_add(1);
        let inner = p::decode(body)?;
        match p::optional(&inner, 1)? {
            Some(p::Value::Varint(id)) if *id != 0 => has_id = true,
            Some(p::Value::Varint(_)) | None => {}
            Some(_) => bail!("Invalid timeline post id"),
        }
    }
    Ok((listed, has_id))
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
    fn first_page_request_is_empty_and_carries_no_account_name() {
        assert_eq!(CGI, 211);
        assert_eq!(PATH, "/cgi-bin/micromsg-bin/mmsnstimeline");
        let body = request(&state()).unwrap();
        assert!(!body
            .windows(b"synthetic".len())
            .any(|chunk| chunk == b"synthetic"));
        let fields = p::decode(&body).unwrap();
        assert_eq!(
            fields.iter().map(|field| field.number).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6]
        );
        assert!(p::data(&fields, 2).unwrap().is_empty());
        assert_eq!(p::scalar(&fields, 3).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 4).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 5).unwrap(), 0);
        assert_eq!(p::scalar(&fields, 6).unwrap(), 0);
        let base = p::decode(p::data(&fields, 1).unwrap()).unwrap();
        assert_eq!(p::scalar(&base, 2).unwrap(), 42);
    }

    #[test]
    fn response_fixture_counts_posts_and_drops_names() {
        // Built as bytes, not by the request encoder: status 0, one post, id 9,
        // and a name that must not appear in the summary.
        let mut bytes = vec![0x0a, 0x02, 0x08, 0x00, 0x18, 0x01];
        let post = [p::uint(1, 9), p::bytes(2, b"wxid_secret")].concat();
        bytes.extend(p::bytes(4, &post));
        let page = decode(&bytes).unwrap();
        assert_eq!(
            page,
            TimelinePage {
                service_code: 0,
                object_count: 1,
                has_next_page: true,
            }
        );
        assert!(!format!("{page:?}").contains("wxid_secret"));
        let empty = decode(&[0x0a, 0x02, 0x08, 0x00]).unwrap();
        assert_eq!(empty.object_count, 0);
        assert!(!empty.has_next_page);
        let rejected = decode(&p::bytes(1, &p::int32(1, 1))).unwrap();
        assert_eq!(rejected.service_code, 1);
        assert!(!rejected.has_next_page);
    }

    #[test]
    fn a_broken_status_is_rejected() {
        assert!(decode(&[]).is_err());
        assert!(decode(&p::uint(1, 0)).is_err());
    }
}
