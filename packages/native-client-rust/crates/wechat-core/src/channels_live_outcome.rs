//! Probe errors and the empty report. No cookies, ids, or addresses.
use super::Kind;
use crate::ChannelsLiveFlagsReport;
use std::fmt;
use wechat_error::codes;
use wechat_protocol::{ChannelsLiveFlags, FinderRoute};

/// Ticket and page are different WeChat requests, so one probe call fetches only one of them.
/// `fetched` is what this call stored. `next` is what the following call uses.
#[derive(Debug)]
pub struct ChannelsLiveNotReady {
    /// `ticket`, `page`, or `none`.
    pub fetched: &'static str,
    /// `page`, `transfer`, or `live-info`.
    pub next: &'static str,
}

impl fmt::Display for ChannelsLiveNotReady {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(codes::CHANNELS_LIVE_NOT_READY.as_str())
    }
}

impl std::error::Error for ChannelsLiveNotReady {}

/// A probe request was sent and failed. The body and any secret in the error text are omitted.
#[derive(Debug)]
pub struct ChannelsLiveCallFailed {
    /// `build`, `transport`, `mmtls`, `cgi`, `transfer`, or `json`.
    pub stage: &'static str,
    /// Short-link HTTP status, when that was the failure.
    pub http_status: Option<u16>,
    /// CGI or transfer code, when the service returned one.
    pub cgi_ret: Option<i32>,
    /// Payload size at this stage, when it was known.
    pub payload_bytes: Option<u32>,
}

impl fmt::Display for ChannelsLiveCallFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(codes::CHANNELS_LIVE_CALL_FAILED.as_str())
    }
}

impl std::error::Error for ChannelsLiveCallFailed {}

pub(super) fn empty_report(
    kind: Kind,
    route: FinderRoute,
    flags: ChannelsLiveFlags,
    names: Option<Vec<String>>,
) -> super::ChannelsLiveProbeReport {
    super::ChannelsLiveProbeReport {
        kind: kind.name().to_owned(),
        route: route.route.to_owned(),
        cmdid: route.cmdid,
        scope: route.scope.to_owned(),
        base_ret: None,
        transfer_status: None,
        json_ret: None,
        keys: Vec::new(),
        flags: flags_report(flags),
        live_element_names: names.filter(|names| !names.is_empty()),
        object_count: None,
        live_info_count: None,
        live_status: None,
        live_statuses: None,
        stream_scheme: None,
        stream_qualities: None,
        has_userver_for_h5: None,
        userver_for_h5_zero: None,
        myacct_count: None,
        has_wx_username_for_h5: None,
        alias_info_count: None,
        current_alias_role_type: None,
    }
}

pub(super) fn report_from(
    kind: Kind,
    route: FinderRoute,
    material: &wechat_protocol::ChannelsLiveMaterial,
    names: Option<Vec<String>>,
) -> super::ChannelsLiveProbeReport {
    empty_report(kind, route, material.flags(), names)
}

pub(super) fn flags_report(flags: ChannelsLiveFlags) -> ChannelsLiveFlagsReport {
    ChannelsLiveFlagsReport {
        has_live_info: flags.has_live_info,
        has_stream_url: flags.has_stream_url,
        stream_https: flags.stream_https,
        has_live_cookies: flags.has_live_cookies,
        live_status_present: flags.live_status_present,
    }
}
