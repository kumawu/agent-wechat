//! One read-only Moments sync probe. Lengths only; the key and commands are not kept.

use crate::moments_shape::MomentsFieldShape;
use crate::moments_shape::MomentsShapeReport;
use crate::Core;
use anyhow::Result;
use std::time::Instant;
use wechat_protocol::moments::MomentsFailure;
use wechat_protocol::protobuf::{self, Value};
use wechat_protocol::sns::reply_status;

const CGI: &str = "mmsnssync";
const CGI_ID: u16 = 214;

impl Core {
    /// Read Moments sync once. The result is field numbers and lengths.
    ///
    /// A simulator has nothing to read and reports that without sending. The
    /// reply key is not stored and is not added to a post.
    pub fn probe_moments_sync(&self, account: &str) -> Result<MomentsShapeReport> {
        let started = Instant::now();
        if !self.upstream.uses_account_owner() {
            return Ok(empty(Some("decode".into()), elapsed(started)));
        }
        let mut state = match self.account_state(account) {
            Ok(state) => state,
            Err(error) => {
                return Ok(from_failure(
                    &MomentsFailure::capture(CGI, CGI_ID, &error),
                    elapsed(started),
                ))
            }
        };
        match self.native_request(account, &mut state, async move |call| {
            call.read_moments_sync().await
        }) {
            Ok(bytes) => Ok(from_body(&bytes, elapsed(started))),
            Err(error) => Ok(from_failure(
                &MomentsFailure::capture(CGI, CGI_ID, &error),
                elapsed(started),
            )),
        }
    }
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn from_body(bytes: &[u8], elapsed_ms: u64) -> MomentsShapeReport {
    let status = reply_status(bytes);
    let (ret, err_msg, failure) = match status {
        Some((0, message)) => (Some(0), message, None),
        Some((code, message)) => (Some(code), message, Some("server".to_owned())),
        None => (None, None, Some("decode".to_owned())),
    };
    MomentsShapeReport {
        cgi: CGI.to_owned(),
        cgi_id: CGI_ID,
        failure,
        ret,
        envelope_ret: None,
        http_status: None,
        err_msg,
        fields: outline(bytes),
        elapsed_ms,
    }
}

fn from_failure(failure: &MomentsFailure, elapsed_ms: u64) -> MomentsShapeReport {
    MomentsShapeReport {
        cgi: failure.cgi.to_owned(),
        cgi_id: failure.cgi_id,
        failure: Some(failure.failure().to_owned()),
        ret: failure.ret,
        envelope_ret: failure.envelope_ret,
        http_status: failure.http_status,
        err_msg: failure.err_msg.clone(),
        fields: Vec::new(),
        elapsed_ms,
    }
}

fn empty(failure: Option<String>, elapsed_ms: u64) -> MomentsShapeReport {
    MomentsShapeReport {
        cgi: CGI.to_owned(),
        cgi_id: CGI_ID,
        failure,
        ret: None,
        envelope_ret: None,
        http_status: None,
        err_msg: None,
        fields: Vec::new(),
        elapsed_ms,
    }
}

/// Top-level fields only. A top-level varint is a flag, not a key. Nested bytes
/// stay a length, so a key or command is not copied.
fn outline(bytes: &[u8]) -> Vec<MomentsFieldShape> {
    let Ok(fields) = protobuf::decode(bytes) else {
        return Vec::new();
    };
    fields
        .iter()
        .map(|field| match &field.value {
            Value::Varint(value) => shape(field.number, "varint", None, Some(value.to_string())),
            Value::Fixed32(_) => shape(field.number, "fixed32", Some(4), None),
            Value::Fixed64(_) => shape(field.number, "fixed64", Some(8), None),
            Value::Bytes(body) => shape(
                field.number,
                "bytes",
                Some(u32::try_from(body.len()).unwrap_or(u32::MAX)),
                None,
            ),
        })
        .collect()
}

fn shape(number: u32, wire: &str, len: Option<u32>, varint: Option<String>) -> MomentsFieldShape {
    MomentsFieldShape {
        number,
        wire: wire.to_owned(),
        len,
        varint,
        fields: Vec::new(),
        tags: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outline_keeps_lengths_and_drops_nested_bytes() {
        let secret = b"wxid_hidden https://example.invalid/a";
        let mut body = protobuf::bytes(2, secret);
        body.extend(protobuf::uint(3, 1));
        let fields = outline(&body);
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].number, 2);
        assert_eq!(fields[0].len, Some(secret.len() as u32));
        assert!(fields[0].fields.is_empty());
        assert!(fields[0].varint.is_none());
        assert_eq!(fields[1].wire, "varint");
        assert_eq!(fields[1].varint.as_deref(), Some("1"));
        let rendered = serde_json::to_string(&fields).unwrap();
        assert!(!rendered.contains("wxid"));
        assert!(!rendered.contains("https://"));
    }
}
