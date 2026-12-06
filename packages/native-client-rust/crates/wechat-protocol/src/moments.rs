//! Moments (朋友圈, SNS).
//!
//! This crate does not contain the SNS request layout, field numbers or upload
//! codec. Those details are not kept in this repository. Chat image upload
//! ([`crate::media_send`], [`crate::file_upload`]) is a different CGI and CDN,
//! and sending a picture that way does not publish a Moments post.
//!
//! [`unavailable`] is what the built-in client returns. It builds no request
//! and hands nothing to a transport. The account layer calls it until a codec
//! implements the Moments operation trait beside the other account operations.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_names_the_code_and_builds_no_request() {
        let error = unavailable();
        assert_eq!(error.to_string(), "moments_protocol_unavailable");
        assert!(error.downcast_ref::<MomentsProtocolUnavailable>().is_some());
    }
}
