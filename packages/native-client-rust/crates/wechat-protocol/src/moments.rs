//! Moments (朋友圈, SNS).
//!
//! Timeline, user-page and detail reads are implemented in [`crate::sns`].
//! [`unavailable`] is what an operation this build does not submit returns: it
//! builds no request and hands nothing to a transport. Chat image upload
//! ([`crate::media_send`], [`crate::file_upload`]) is a different CGI and does
//! not publish a Moments post.

use std::fmt;

/// The SNS codec is not in this crate, so the operation was not submitted.
#[derive(Debug)]
pub struct MomentsProtocolUnavailable;

impl fmt::Display for MomentsProtocolUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("moments_protocol_unavailable")
    }
}

impl std::error::Error for MomentsProtocolUnavailable {}

/// An error meaning no Moments request was built or handed to a transport.
pub fn unavailable() -> anyhow::Error {
    anyhow::Error::new(MomentsProtocolUnavailable)
}

/// A Moments reply whose service code was not zero. The code is the service's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MomentsRejected {
    /// Service return code, unchanged.
    pub code: i32,
}

impl MomentsRejected {
    /// Find this error anywhere in an error and its causes.
    pub fn find(error: &anyhow::Error) -> Option<Self> {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<Self>().copied())
    }
}

impl fmt::Display for MomentsRejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("moments_rejected")
    }
}

impl std::error::Error for MomentsRejected {}

/// Where a Moments call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MomentsFailureKind {
    /// The service returned a non-zero code.
    Server,
    /// The reply arrived but this build could not read it.
    Decode,
    /// The transport did not return a reply body.
    Transport,
}

/// A Moments call that did not return a usable reply.
///
/// The display text is the public error code. The fields name the CGI and the
/// status values. They do not include post text, account names or media addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MomentsFailure {
    /// Short CGI name, such as `mmsnsuserpage`.
    pub cgi: &'static str,
    /// CGI number sent with the request.
    pub cgi_id: u16,
    /// Whether the service, the decoder or the transport stopped the call.
    pub kind: MomentsFailureKind,
    /// `BaseResponse` return code when the body had one.
    pub ret: Option<i32>,
    /// Outer transport envelope return code when that layer rejected the call.
    pub envelope_ret: Option<i32>,
    /// HTTP status of the short-link request when it was not 200.
    pub http_status: Option<u16>,
    /// Server error text, when it was short and contained no address or account id.
    pub err_msg: Option<String>,
}

impl MomentsFailure {
    /// Classify `error` for one CGI. The original text is not copied.
    pub fn capture(cgi: &'static str, cgi_id: u16, error: &anyhow::Error) -> Self {
        let http_status = error
            .chain()
            .find_map(|cause| {
                cause
                    .downcast_ref::<crate::errors::ShortlinkHttpStatus>()
                    .copied()
            })
            .map(|status| status.status);
        let business = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<MomentsBusiness>().cloned());
        let envelope = crate::ServiceRejected::find(error).map(|rejected| rejected.code);
        let (kind, ret, envelope_ret, err_msg) = if http_status.is_some() {
            (MomentsFailureKind::Transport, None, None, None)
        } else if let Some(business) = business {
            (
                MomentsFailureKind::Server,
                Some(business.ret),
                envelope,
                business.err_msg,
            )
        } else if let Some(code) = envelope {
            (MomentsFailureKind::Server, None, Some(code), None)
        } else if let Some(rejected) = MomentsRejected::find(error) {
            (MomentsFailureKind::Server, Some(rejected.code), None, None)
        } else {
            (MomentsFailureKind::Decode, None, None, None)
        };
        Self {
            cgi,
            cgi_id,
            kind,
            ret,
            envelope_ret,
            http_status,
            err_msg,
        }
    }

    /// Find this error anywhere in an error and its causes.
    pub fn find(error: &anyhow::Error) -> Option<&Self> {
        error.chain().find_map(|cause| cause.downcast_ref::<Self>())
    }

    /// Public code for this failure.
    pub fn code(&self) -> &'static str {
        match self.kind {
            MomentsFailureKind::Server => "moments_rejected",
            MomentsFailureKind::Decode => "moments_decode_failed",
            MomentsFailureKind::Transport => "moments_transport_failed",
        }
    }

    /// `server`, `decode` or `transport`.
    pub fn failure(&self) -> &'static str {
        match self.kind {
            MomentsFailureKind::Server => "server",
            MomentsFailureKind::Decode => "decode",
            MomentsFailureKind::Transport => "transport",
        }
    }
}

impl fmt::Display for MomentsFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for MomentsFailure {}

/// A business body whose `BaseResponse` return code was not zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MomentsBusiness {
    pub ret: i32,
    pub err_msg: Option<String>,
}

impl fmt::Display for MomentsBusiness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("moments_rejected")
    }
}

impl std::error::Error for MomentsBusiness {}

/// Keep a short server error string that is not an address or an account id.
pub(crate) fn clean_err_msg(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 160 {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("http") || lower.contains("wxid") || text.contains("://") {
        return None;
    }
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_names_the_code_and_builds_no_request() {
        let error = unavailable();
        assert_eq!(error.to_string(), "moments_protocol_unavailable");
        assert!(error.downcast_ref::<MomentsProtocolUnavailable>().is_some());
    }

    #[test]
    fn a_rejected_read_keeps_the_service_code() {
        let error = anyhow::Error::new(MomentsRejected { code: -7 });
        assert_eq!(error.to_string(), "moments_rejected");
        assert_eq!(MomentsRejected::find(&error).unwrap().code, -7);
    }

    #[test]
    fn capture_separates_the_server_the_decoder_and_the_transport() {
        let business = anyhow::Error::new(MomentsBusiness {
            ret: -2,
            err_msg: Some("nope".into()),
        });
        let server = MomentsFailure::capture("mmsnsuserpage", 212, &business);
        assert_eq!(server.kind, MomentsFailureKind::Server);
        assert_eq!(server.ret, Some(-2));
        assert_eq!(server.err_msg.as_deref(), Some("nope"));
        assert_eq!(server.code(), "moments_rejected");
        let transport = anyhow::Error::new(crate::errors::ShortlinkHttpStatus { status: 503 });
        let failed = MomentsFailure::capture("mmsnspost", 209, &transport);
        assert_eq!(failed.kind, MomentsFailureKind::Transport);
        assert_eq!(failed.http_status, Some(503));
        assert_eq!(failed.code(), "moments_transport_failed");
        let decode = MomentsFailure::capture(
            "mmsnsuserpage",
            212,
            &anyhow::anyhow!("Invalid moments post"),
        );
        assert_eq!(decode.kind, MomentsFailureKind::Decode);
        assert!(decode.ret.is_none());
        assert!(clean_err_msg("https://example.invalid/a").is_none());
        assert_eq!(clean_err_msg("nope").as_deref(), Some("nope"));
    }
}
