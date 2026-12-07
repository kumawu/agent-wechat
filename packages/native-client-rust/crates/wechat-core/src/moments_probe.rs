//! One read-only Moments timeline probe. The summary never includes post text,
//! names or media. It does not publish, like, comment or upload.

use crate::Core;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::time::Instant;
use wechat_error::{codes, ErrorCode};
use wechat_protocol::moments_timeline::TimelinePage;
use wechat_protocol::ServiceRejected;

/// What one timeline probe may report. Strings here are error codes, not posts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MomentsProbeReport {
    /// Service return code when the server answered. Null when the read never got that far.
    pub service_code: Option<i32>,
    /// A short error code. Omitted when the service accepted the read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Posts in the page. Null when the reply could not be read.
    pub object_count: Option<u32>,
    /// Whether the page included a post id, so an older page could be requested.
    pub has_next_page: Option<bool>,
    /// Milliseconds from the start of the probe until this result.
    pub elapsed_ms: u64,
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn from_error(error: &anyhow::Error, elapsed_ms: u64) -> MomentsProbeReport {
    let (service_code, error) = if let Some(rejected) = ServiceRejected::find(error) {
        (Some(rejected.code), Some(rejected.code.to_string()))
    } else if let Some(code) = ErrorCode::of(error) {
        (None, Some(code.as_str().to_owned()))
    } else {
        (None, Some("request_failed".to_owned()))
    };
    MomentsProbeReport {
        service_code,
        error,
        object_count: None,
        has_next_page: None,
        elapsed_ms,
    }
}

fn from_page(page: TimelinePage, elapsed_ms: u64) -> MomentsProbeReport {
    MomentsProbeReport {
        error: (page.service_code != 0).then(|| page.service_code.to_string()),
        service_code: Some(page.service_code),
        object_count: Some(page.object_count),
        has_next_page: Some(page.has_next_page),
        elapsed_ms,
    }
}

impl Core {
    /// Read the first Moments timeline page and keep only the count.
    ///
    /// A simulator has no server to ask, so the report says so and sends nothing.
    pub fn probe_moments_timeline(&self, account: &str) -> Result<MomentsProbeReport> {
        self.store.account(account)?;
        let started = Instant::now();
        if self.upstream.kind() != crate::upstream::UpstreamKind::Native {
            return Ok(from_error(
                &anyhow::anyhow!(codes::UNSUPPORTED_SIMULATOR_OPERATION),
                elapsed(started),
            ));
        }
        let mut state = match self.account_state(account) {
            Ok(state) => state,
            Err(error) => return Ok(from_error(&error, elapsed(started))),
        };
        match self.native_request(account, &mut state, async |request| {
            request.probe_moments_timeline().await
        }) {
            Ok(page) => Ok(from_page(page, elapsed(started))),
            Err(error) => Ok(from_error(&error, elapsed(started))),
        }
    }
}
