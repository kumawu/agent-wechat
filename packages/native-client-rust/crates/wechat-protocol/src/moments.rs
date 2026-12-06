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
}
