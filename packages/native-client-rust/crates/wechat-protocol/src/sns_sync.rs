//! One read of Moments sync. The reply key is not stored and is not sent again.
//!
//! Public request fields are BaseRequest (1), Selector (2) and KeyBuf (3).
//! Selector 509 is the value those sources use for this call. The chat sync
//! selector is a different request and is not sent here. KeyBuf is empty because
//! this build does not keep a previous sync key.

use crate::protobuf as p;
use crate::{wire, AccountState};
use anyhow::Result;

pub(crate) const CGI: u16 = 214;
pub(crate) const PATH: &str = "/cgi-bin/micromsg-bin/mmsnssync";
const SELECTOR: u64 = 509;

pub(crate) fn request(state: &AccountState) -> Result<Vec<u8>> {
    state.validate()?;
    p::message(&[
        p::bytes(1, &wire::base_request(&state.device, state.uin, 0)?),
        p::uint(2, SELECTOR),
        p::bytes(3, &p::buffer(&[])),
    ])
}

/// Field numbers of one sync request. Byte contents are not included.
///
/// Field 1 uses a stand-in device id. Its device type and version are the Linux
/// values this build logs in with, and those bytes match a timeline read.
pub fn preview_sync() -> Result<serde_json::Value> {
    let state = preview_state();
    let body = request(&state)?;
    let timeline = crate::sns::timeline_request(&state, 0)?;
    let fields = p::decode(&body)?;
    let timeline_fields = p::decode(&timeline)?;
    let same_base = p::data(&fields, 1)? == p::data(&timeline_fields, 1)?;
    let key = p::decode(p::data(&fields, 3)?)?;
    Ok(serde_json::json!({
        "cgi": "mmsnssync",
        "cgiId": CGI,
        "selector": SELECTOR,
        "keyBufLength": p::data(&key, 2)?.len(),
        "baseRequestMatchesTimeline": same_base,
        "deviceType": state.device.device_type,
        "clientVersionHex": format!("0x{:08x}", state.device.client_version as u32),
        "fields": fields.iter().map(|field| field.number).collect::<Vec<_>>(),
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
    fn the_sync_request_is_three_fields_and_an_empty_key() {
        assert_eq!(CGI, 214);
        assert_eq!(PATH, "/cgi-bin/micromsg-bin/mmsnssync");
        let body = request(&state()).unwrap();
        assert!(!body.windows(6).any(|chunk| chunk == b"wxid_"));
        assert!(!body
            .windows(b"synthetic".len())
            .any(|chunk| chunk == b"synthetic"));
        let fields = p::decode(&body).unwrap();
        assert_eq!(
            fields.iter().map(|field| field.number).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(p::scalar(&fields, 2).unwrap(), SELECTOR);
        let key = p::decode(p::data(&fields, 3).unwrap()).unwrap();
        assert_eq!(p::scalar(&key, 1).unwrap(), 0);
        assert!(p::data(&key, 2).unwrap().is_empty());
        let preview = preview_sync().unwrap();
        assert_eq!(preview["baseRequestMatchesTimeline"], true);
        assert_eq!(preview["selector"], 509);
        assert_eq!(preview["keyBufLength"], 0);
        assert_eq!(preview["deviceType"], "UnifiedPCLinux x86_64");
        assert_eq!(preview["clientVersionHex"], "0xf2741d1a");
        assert!(!preview.to_string().contains("synthetic"));
    }
}
