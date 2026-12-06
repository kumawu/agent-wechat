//! Field numbers and lengths from one Moments read. Byte contents are not kept.

use crate::Core;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::time::Instant;
use wechat_protocol::moments::MomentsFailure;
use wechat_protocol::protobuf::{self, Value};
use wechat_protocol::sns::{reply_status, MomentsReadKind};

const MAX_DEPTH: u8 = 6;
const MAX_NODES: usize = 128;

/// Which read the diagnostic performs.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "camelCase")]
pub enum MomentsShapeKind {
    /// The account timeline.
    Timeline,
    /// One person's posts. The name is sent and is not returned.
    User,
    /// One post.
    Detail,
}

/// What to read. Names and post text are not part of the result.
#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MomentsShapeRequest {
    /// `timeline`, `user` or `detail`.
    pub kind: MomentsShapeKind,
    /// Page cursor for a timeline or a user page. Zero when omitted.
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
    /// Person for a user page. Not copied into the result.
    #[serde(default)]
    #[ts(optional)]
    pub username: Option<String>,
    /// Post id for a detail read.
    #[serde(default)]
    #[ts(optional)]
    pub id: Option<String>,
}

/// One field. Byte fields contribute a length and nested fields, never their bytes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct MomentsFieldShape {
    /// Field number.
    pub number: u32,
    /// `varint`, `bytes`, `fixed32` or `fixed64`.
    pub wire: String,
    /// Byte length of a length-delimited field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub len: Option<u32>,
    /// Decimal value of a varint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub varint: Option<String>,
    /// Nested fields when the bytes are themselves a message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<MomentsFieldShape>,
}

/// Structure of one Moments reply. No post text, account name or media address.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct MomentsShapeReport {
    /// Short CGI name.
    pub cgi: String,
    /// CGI number.
    #[ts(type = "number")]
    pub cgi_id: u16,
    /// `server`, `decode` or `transport` when the read did not yield a normal body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failure: Option<String>,
    /// `BaseResponse` return code when the body had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ret: Option<i32>,
    /// Outer envelope return code when that layer rejected the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub envelope_ret: Option<i32>,
    /// HTTP status when the short link did not return 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub http_status: Option<u16>,
    /// Server error text, when it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub err_msg: Option<String>,
    /// Top-level fields and their nested lengths.
    pub fields: Vec<MomentsFieldShape>,
    /// Milliseconds until this result.
    #[ts(type = "number")]
    pub elapsed_ms: u64,
}

struct Budget {
    left: usize,
}

impl Core {
    /// Describe one Moments reply. The result has no post text, name or address.
    ///
    /// A simulator has nothing to read and reports that without sending.
    pub fn moments_shape(
        &self,
        account: &str,
        request: MomentsShapeRequest,
    ) -> Result<MomentsShapeReport> {
        let started = Instant::now();
        let (kind, cgi, cgi_id, id) = prepared(&request)?;
        if !self.upstream.uses_account_owner() {
            return Ok(empty(cgi, cgi_id, Some("decode".into()), elapsed(started)));
        }
        let username = request.username.clone();
        let mut state = match self.account_state(account) {
            Ok(state) => state,
            Err(error) => {
                return Ok(from_failure(
                    &MomentsFailure::capture(cgi, cgi_id, &error),
                    elapsed(started),
                ))
            }
        };
        match self.native_request(account, &mut state, async move |call| {
            call.read_moments_reply(kind, username.as_deref(), id).await
        }) {
            Ok(bytes) => Ok(from_body(cgi, cgi_id, &bytes, elapsed(started))),
            Err(error) => Ok(from_failure(
                &MomentsFailure::capture(cgi, cgi_id, &error),
                elapsed(started),
            )),
        }
    }
}

fn prepared(request: &MomentsShapeRequest) -> Result<(MomentsReadKind, &'static str, u16, u64)> {
    let cursor = match request.cursor.as_deref() {
        None => 0,
        Some(value) => value
            .parse()
            .map_err(|_| anyhow::anyhow!(wechat_error::codes::INVALID_CURSOR))?,
    };
    Ok(match request.kind {
        MomentsShapeKind::Timeline => (MomentsReadKind::Timeline, "mmsnstimeline", 211, cursor),
        MomentsShapeKind::User => {
            let name = request.username.as_deref().unwrap_or("");
            anyhow::ensure!(
                !name.is_empty(),
                wechat_error::codes::INVALID_MOMENT_REQUEST
            );
            (MomentsReadKind::UserPage, "mmsnsuserpage", 212, cursor)
        }
        MomentsShapeKind::Detail => {
            let id = request
                .id
                .as_deref()
                .unwrap_or("")
                .parse()
                .map_err(|_| anyhow::anyhow!(wechat_error::codes::INVALID_MOMENT_REQUEST))?;
            (MomentsReadKind::Detail, "mmsnsobjectdetail", 210, id)
        }
    })
}

fn from_body(cgi: &str, cgi_id: u16, bytes: &[u8], elapsed_ms: u64) -> MomentsShapeReport {
    let (ret, err_msg) = reply_status(bytes).unwrap_or((0, None));
    let failure = (ret != 0).then(|| "server".to_owned());
    let mut budget = Budget { left: MAX_NODES };
    MomentsShapeReport {
        cgi: cgi.to_owned(),
        cgi_id,
        failure,
        ret: Some(ret),
        envelope_ret: None,
        http_status: None,
        err_msg,
        fields: walk(bytes, 0, &mut budget),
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

fn empty(cgi: &str, cgi_id: u16, failure: Option<String>, elapsed_ms: u64) -> MomentsShapeReport {
    MomentsShapeReport {
        cgi: cgi.to_owned(),
        cgi_id,
        failure,
        ret: None,
        envelope_ret: None,
        http_status: None,
        err_msg: None,
        fields: Vec::new(),
        elapsed_ms,
    }
}

fn walk(bytes: &[u8], depth: u8, budget: &mut Budget) -> Vec<MomentsFieldShape> {
    if depth > MAX_DEPTH || budget.left == 0 {
        return Vec::new();
    }
    let Ok(fields) = protobuf::decode(bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for field in fields {
        if budget.left == 0 {
            break;
        }
        budget.left -= 1;
        out.push(one(field.number, &field.value, depth, budget));
    }
    out
}

fn one(number: u32, value: &Value, depth: u8, budget: &mut Budget) -> MomentsFieldShape {
    match value {
        Value::Varint(value) => MomentsFieldShape {
            number,
            wire: "varint".into(),
            len: None,
            varint: Some(value.to_string()),
            fields: Vec::new(),
        },
        Value::Fixed32(_) => MomentsFieldShape {
            number,
            wire: "fixed32".into(),
            len: Some(4),
            varint: None,
            fields: Vec::new(),
        },
        Value::Fixed64(_) => MomentsFieldShape {
            number,
            wire: "fixed64".into(),
            len: Some(8),
            varint: None,
            fields: Vec::new(),
        },
        Value::Bytes(bytes) => {
            let nested = walk(bytes, depth + 1, budget);
            MomentsFieldShape {
                number,
                wire: "bytes".into(),
                len: Some(u32::try_from(bytes.len()).unwrap_or(u32::MAX)),
                varint: None,
                fields: nested,
            }
        }
    }
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shape_keeps_numbers_and_drops_text() {
        let xml = b"<TimelineObject><contentDesc>secret text</contentDesc></TimelineObject>";
        let mut object = vec![0x08, 0x07, 0x12, 0x02, b'a', b'b'];
        object.push(0x2a);
        object.push(xml.len() as u8);
        object.extend_from_slice(xml);
        let mut page = vec![0x0a, 0x02, 0x08, 0x00, 0x18, 0x01, 0x22];
        page.push(object.len() as u8);
        page.extend(object);
        let report = from_body("mmsnstimeline", 211, &page, 1);
        let text = serde_json::to_string(&report).unwrap();
        assert!(!text.contains("secret"));
        assert!(!text.contains("TimelineObject"));
        assert!(text.contains("\"number\":4"));
        assert!(text.contains("\"varint\":\"7\""));
        assert_eq!(report.ret, Some(0));
        assert!(report.failure.is_none());
    }
}
