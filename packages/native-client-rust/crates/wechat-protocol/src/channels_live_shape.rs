//! Key types, stream shape and call-failure stages for the live probe.
//! Values, cookies and addresses are not copied into these facts.
use super::*;
use crate::errors::{Service, ServiceRejected};
use base64::Engine;
use std::fmt;
use zeroize::Zeroizing;

/// Init reply facts. The username and `userverForH5` stay out of [`Debug`].
pub struct ChannelsInitFacts {
    /// `userver_for_h5` was present as a number or a non-empty string.
    pub has_userver_for_h5: bool,
    /// The number was 0. `None` when the field was absent or not numeric.
    pub userver_for_h5_zero: Option<bool>,
    /// Length of `myacct` or `my_acct`.
    pub myacct_count: u64,
    /// `wx_username_for_h5` was a non-empty string. The text is not kept.
    pub has_wx_username_for_h5: bool,
    /// Length of `alias_info`.
    pub alias_info_count: u64,
    /// `current_alias_role_type`, when it was a number.
    pub current_alias_role_type: Option<i64>,
    /// The usable token was a JSON number, so join sends it as a number.
    userver_is_number: bool,
    userver_for_h5: Zeroizing<String>,
    username: Zeroizing<String>,
}

impl fmt::Debug for ChannelsInitFacts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelsInitFacts")
            .field("has_userver_for_h5", &self.has_userver_for_h5)
            .field("userver_for_h5_zero", &self.userver_for_h5_zero)
            .field("myacct_count", &self.myacct_count)
            .field("has_wx_username_for_h5", &self.has_wx_username_for_h5)
            .field("alias_info_count", &self.alias_info_count)
            .field("current_alias_role_type", &self.current_alias_role_type)
            .field("userver_for_h5", &"<redacted>")
            .field("username", &"<redacted>")
            .finish()
    }
}

impl ChannelsInitFacts {
    /// Cached `userverForH5`, or empty.
    pub fn userver_for_h5(&self) -> &str {
        &self.userver_for_h5
    }
    /// `myacct[0].username`, or empty.
    pub fn username(&self) -> &str {
        &self.username
    }
    /// True when the usable token was a JSON number.
    pub fn userver_is_number(&self) -> bool {
        self.userver_is_number
    }
}

/// Init body when the page URL adds no scene or context. `vsir.js` char 248628
/// posts `{name:"Init"}` with no data, and char 219265 fills an empty
/// `finderBasereq` unless the page supplies scene, context_id, or entrance_id.
pub fn live_init_json() -> Zeroizing<String> {
    Zeroizing::new(serde_json::json!({"finder_basereq": {}}).to_string())
}

/// Read Init flags. Usernames are not copied into the public fields.
pub fn init_facts(bytes: &[u8]) -> ChannelsInitFacts {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return ChannelsInitFacts {
            has_userver_for_h5: false,
            userver_for_h5_zero: None,
            myacct_count: 0,
            has_wx_username_for_h5: false,
            alias_info_count: 0,
            current_alias_role_type: None,
            userver_is_number: false,
            userver_for_h5: Zeroizing::new(String::new()),
            username: Zeroizing::new(String::new()),
        };
    };
    let (userver, userver_zero, has_userver, userver_is_number) = userver_fact(&value);
    let accounts = value
        .get("myacct")
        .or_else(|| value.get("my_acct"))
        .or_else(|| value.get("myAcct"))
        .and_then(Value::as_array);
    let myacct_count = accounts.map(Vec::len).unwrap_or(0) as u64;
    let username = accounts
        .and_then(|items| items.first())
        .and_then(|item| text_at(item, &["/username"]))
        .unwrap_or_default();
    let alias_info_count = value
        .get("alias_info")
        .or_else(|| value.get("aliasInfo"))
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0) as u64;
    ChannelsInitFacts {
        has_userver_for_h5: has_userver,
        userver_for_h5_zero: userver_zero,
        myacct_count,
        has_wx_username_for_h5: text_at(&value, &["/wx_username_for_h5", "/wxUsernameForH5"])
            .is_some(),
        alias_info_count,
        current_alias_role_type: value
            .get("current_alias_role_type")
            .or_else(|| value.get("currentAliasRoleType"))
            .and_then(Value::as_i64),
        userver_is_number,
        userver_for_h5: Zeroizing::new(userver),
        username: Zeroizing::new(username),
    }
}

/// `userver_for_h5` is copied as-is into `finderBasereq` (`vsir.js` char 248739).
/// A number 0 is present but falsy, so it is not a usable token.
fn userver_fact(value: &Value) -> (String, Option<bool>, bool, bool) {
    let Some(raw) = value
        .get("userver_for_h5")
        .or_else(|| value.get("userverForH5"))
    else {
        return (String::new(), None, false, false);
    };
    match raw {
        Value::Number(number) => {
            let zero = number.as_i64() == Some(0) || number.as_u64() == Some(0);
            let text = if zero {
                String::new()
            } else {
                number.to_string()
            };
            (text, Some(zero), true, !zero)
        }
        Value::String(text) if !text.is_empty() && text != "0" => {
            (text.clone(), Some(false), true, false)
        }
        Value::String(text) if text == "0" => (String::new(), Some(true), true, false),
        _ => (String::new(), None, false, false),
    }
}

/// One JSON or transfer field. `byte_length` is set for base64 text and raw bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelsLiveSchemaKey {
    /// Dotted path, or `field.<number>` for a transfer field beside the JSON.
    pub path: String,
    /// `object`, `array`, `string`, `base64`, `number`, `boolean`, `null`, `bytes`, `varint`, `fixed32`, or `fixed64`.
    pub key_type: &'static str,
    /// Length of the base64 text or the raw bytes. Not the decoded contents.
    pub byte_length: Option<u32>,
}

/// Why a probe call failed, without the response body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelsLiveFailure {
    /// `build`, `transport`, `mmtls`, `cgi`, `transfer`, or `json`.
    pub stage: &'static str,
    /// HTTP status when the short link returned one.
    pub http_status: Option<u16>,
    /// CGI or transfer code when the service returned one.
    pub cgi_ret: Option<i32>,
    /// Request or response size when this stage had the bytes.
    pub payload_bytes: Option<u32>,
}

/// Marks a probe failure that happened while building or reading the body.
#[derive(Debug)]
pub struct ChannelsLiveMarked {
    /// `build`, `json`, or `transfer`.
    pub stage: &'static str,
    /// Byte length of the payload at this stage.
    pub payload_bytes: Option<u32>,
}

impl fmt::Display for ChannelsLiveMarked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.stage)
    }
}

impl std::error::Error for ChannelsLiveMarked {}

pub(super) fn value_type(value: &Value) -> (&'static str, Option<u32>) {
    match value {
        Value::Object(_) => ("object", None),
        Value::Array(_) => ("array", None),
        Value::String(text) if looks_base64(text) => ("base64", u32::try_from(text.len()).ok()),
        Value::String(_) => ("string", None),
        Value::Number(_) => ("number", None),
        Value::Bool(_) => ("boolean", None),
        Value::Null => ("null", None),
    }
}

pub(super) fn schema_key(path: String, value: &Value) -> ChannelsLiveSchemaKey {
    let (key_type, byte_length) = value_type(value);
    ChannelsLiveSchemaKey {
        path,
        key_type,
        byte_length,
    }
}

pub(super) fn wire_keys(fields: &[crate::protobuf::Field]) -> Vec<ChannelsLiveSchemaKey> {
    fields
        .iter()
        .filter(|field| field.number != 1 && field.number != 3)
        .map(|field| {
            let (key_type, byte_length) = match &field.value {
                crate::protobuf::Value::Bytes(bytes) => ("bytes", u32::try_from(bytes.len()).ok()),
                crate::protobuf::Value::Varint(_) => ("varint", None),
                crate::protobuf::Value::Fixed32(_) => ("fixed32", Some(4)),
                crate::protobuf::Value::Fixed64(_) => ("fixed64", Some(8)),
            };
            ChannelsLiveSchemaKey {
                path: format!("field.{}", field.number),
                key_type,
                byte_length,
            }
        })
        .collect()
}

pub(super) fn live_status_at(value: &Value) -> Option<i64> {
    let direct = status_number(value);
    if direct.is_some() {
        return direct;
    }
    value
        .get("live_info")
        .or_else(|| value.get("liveInfo"))
        .and_then(status_number)
}

pub(super) fn stream_facts(value: &Value) -> (Option<&'static str>, Option<u32>) {
    let scheme = text_at(
        value,
        &[
            "/stream_url",
            "/streamUrl",
            "/live_info/stream_url",
            "/liveInfo/streamUrl",
            "/object/live_info/stream_url",
            "/object/liveInfo/streamUrl",
            "/object/0/live_info/stream_url",
            "/object/0/liveInfo/streamUrl",
        ],
    )
    .map(scheme_of);
    let qualities = find_text(value, &["sdk_params", "sdkParams"], 0).and_then(quality_count);
    (scheme, qualities)
}

/// Stage of a failed probe call. The original error text is not copied.
pub fn channels_live_failure(error: &anyhow::Error) -> ChannelsLiveFailure {
    if let Some(marked) = find_marked(error) {
        return ChannelsLiveFailure {
            stage: marked.stage,
            http_status: None,
            cgi_ret: None,
            payload_bytes: marked.payload_bytes,
        };
    }
    if let Some(rejected) = ServiceRejected::find(error) {
        let stage = match rejected.service {
            Service::Channels | Service::ChannelsDetail => "transfer",
            Service::NativeEnvelope | Service::ChannelsAuthorization | Service::ChannelsPage => {
                "cgi"
            }
            _ => "cgi",
        };
        return ChannelsLiveFailure {
            stage,
            http_status: None,
            cgi_ret: Some(rejected.code),
            payload_bytes: None,
        };
    }
    if let Some(status) = error.chain().find_map(|cause| {
        cause
            .to_string()
            .strip_prefix("Native shortlink HTTP status ")
            .and_then(|text| text.parse::<u16>().ok())
    }) {
        return ChannelsLiveFailure {
            stage: "transport",
            http_status: Some(status),
            cgi_ret: None,
            payload_bytes: None,
        };
    }
    if error.chain().any(|cause| {
        cause
            .downcast_ref::<crate::transport::TransportError>()
            .is_some()
    }) {
        return ChannelsLiveFailure {
            stage: "transport",
            http_status: None,
            cgi_ret: None,
            payload_bytes: None,
        };
    }
    ChannelsLiveFailure {
        stage: "mmtls",
        http_status: None,
        cgi_ret: None,
        payload_bytes: None,
    }
}

fn find_marked(error: &anyhow::Error) -> Option<&ChannelsLiveMarked> {
    error.downcast_ref::<ChannelsLiveMarked>().or_else(|| {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ChannelsLiveMarked>())
    })
}

fn status_number(value: &Value) -> Option<i64> {
    let raw = value
        .get("live_status")
        .or_else(|| value.get("liveStatus"))?;
    raw.as_i64()
        .or_else(|| raw.as_str().and_then(|text| text.parse().ok()))
}

fn text_at(value: &Value, pointers: &[&str]) -> Option<String> {
    pointers.iter().find_map(|pointer| {
        value
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    })
}

fn find_text(value: &Value, names: &[&str], depth: usize) -> Option<String> {
    if depth > SCHEMA_DEPTH {
        return None;
    }
    match value {
        Value::Object(map) => {
            for name in names {
                if let Some(text) = map.get(*name).and_then(Value::as_str) {
                    if !text.is_empty() {
                        return Some(text.to_owned());
                    }
                }
            }
            map.values()
                .find_map(|child| find_text(child, names, depth + 1))
        }
        Value::Array(items) => items
            .first()
            .and_then(|item| find_text(item, names, depth + 1)),
        _ => None,
    }
}

fn scheme_of(url: String) -> &'static str {
    if url.starts_with("https://") {
        "https"
    } else if url.starts_with("http://") {
        "http"
    } else {
        "other"
    }
}

fn quality_count(params: String) -> Option<u32> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(params.trim())
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(params.trim()))
        .ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let ladder = value
        .pointer("/channel_params/cdn_trans_info")
        .or_else(|| value.pointer("/channel_params_desc/0/channel_params/cdn_trans_info"))
        .and_then(Value::as_array)?;
    u32::try_from(ladder.len()).ok()
}

fn looks_base64(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 16 || !bytes.len().is_multiple_of(4) || bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    let pad = bytes.iter().rev().take_while(|byte| **byte == b'=').count();
    pad <= 2
        && bytes.iter().all(
            |byte| matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' | b'='),
        )
}

#[cfg(test)]
mod tests {
    use super::super::{json_key_schema, square_summary};
    use super::*;
    use crate::errors::{Service, ServiceRejected};
    
    #[test]
    fn base64_and_live_status_and_stream_shape_omit_values() {
        let params = base64::engine::general_purpose::STANDARD.encode(
            br#"{"channel_params":{"cdn_trans_info":[{"tag":1},{"tag":2}]},"channel_params_desc":[{"url":"https://SECRET"}]}"#,
        );
        let body = serde_json::json!({
            "live_cookies": params,
            "object": [{"live_info": {"live_status": 2, "stream_url": "https://secret.example/a"}}],
            "live_sdk_info": {"sdk_params": params},
        });
        let bytes = serde_json::to_vec(&body).unwrap();
        let schema = json_key_schema(&bytes);
        let cookies = schema
            .iter()
            .find(|key| key.path == "live_cookies")
            .unwrap();
        assert_eq!(cookies.key_type, "base64");
        assert!(cookies.byte_length.unwrap() >= 16);
        assert!(!format!("{schema:?}").contains("SECRET"));
        assert_eq!(live_status_at(&body), None);
        assert_eq!(
            live_status_at(body.get("object").unwrap().get(0).unwrap()),
            Some(2)
        );
        let (scheme, qualities) = stream_facts(&body);
        assert_eq!(scheme, Some("https"));
        assert_eq!(qualities, Some(2));
        let summary = square_summary(&bytes);
        assert_eq!(summary.live_statuses, vec![Some(2)]);
        let init = init_facts(
            br#"{"userver_for_h5":"SECRET_H5","myacct":[{"username":"SECRET_USER"},{"username":"other"}]}"#,
        );
        assert!(init.has_userver_for_h5);
        assert_eq!(init.myacct_count, 2);
        assert_eq!(init.userver_for_h5(), "SECRET_H5");
        assert_eq!(init.username(), "SECRET_USER");
        assert!(!format!("{init:?}").contains("SECRET_"));
        let numbered = init_facts(
            br#"{"userver_for_h5":42,"wx_username_for_h5":"SECRET_WX","myacct":[],"alias_info":[{"nickname":"SECRET_NICK","role_type":1}],"current_alias_role_type":1}"#,
        );
        assert!(numbered.has_userver_for_h5);
        assert_eq!(numbered.userver_for_h5_zero, Some(false));
        assert_eq!(numbered.userver_for_h5(), "42");
        assert!(numbered.userver_is_number());
        assert!(numbered.has_wx_username_for_h5);
        assert_eq!(numbered.myacct_count, 0);
        assert_eq!(numbered.alias_info_count, 1);
        assert_eq!(numbered.current_alias_role_type, Some(1));
        assert!(!format!("{numbered:?}").contains("SECRET_"));
        let zero = init_facts(br#"{"userver_for_h5":0}"#);
        assert!(zero.has_userver_for_h5);
        assert_eq!(zero.userver_for_h5_zero, Some(true));
        assert!(zero.userver_for_h5().is_empty());
        assert_eq!(live_init_json().as_str(), r#"{"finder_basereq":{}}"#);
    }

    #[test]
    fn a_call_failure_names_the_stage_and_code_only() {
        let rejected = ServiceRejected::new(Service::NativeEnvelope, -2);
        let failure = channels_live_failure(&anyhow::Error::new(rejected));
        assert_eq!(failure.stage, "cgi");
        assert_eq!(failure.cgi_ret, Some(-2));
        let http = channels_live_failure(&anyhow::anyhow!("Native shortlink HTTP status 503"));
        assert_eq!(http.stage, "transport");
        assert_eq!(http.http_status, Some(503));
        let marked = anyhow::anyhow!("secret body").context(ChannelsLiveMarked {
            stage: "json",
            payload_bytes: Some(40),
        });
        let parsed = channels_live_failure(&marked);
        assert_eq!(parsed.stage, "json");
        assert_eq!(parsed.payload_bytes, Some(40));
        assert!(!format!("{parsed:?}").contains("secret"));
    }
}
