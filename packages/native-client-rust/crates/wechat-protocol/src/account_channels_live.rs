//! One Channels live probe request on the account client.
use super::super::channels;
use super::super::channels_live::{
    transfer_report, ChannelsLiveCall, ChannelsLiveMarked, ChannelsLiveReply,
};
use anyhow::Result;
use std::borrow::Cow;

impl super::super::NativeClient {
    /// Send exactly one Channels live probe request.
    pub async fn channels_live_call(&self, call: ChannelsLiveCall) -> Result<ChannelsLiveReply> {
        let (handle, call) = match call {
            ChannelsLiveCall::Transfer {
                timeout: Some(timeout),
                route,
                json,
                ticket,
                page,
            } => {
                let mut options = self.options.clone();
                options.timeout = timeout;
                (
                    self.with_request_options(options)?,
                    ChannelsLiveCall::Transfer {
                        timeout: None,
                        route,
                        json,
                        ticket,
                        page,
                    },
                )
            }
            other => (self.clone(), other),
        };
        handle.dispatch_channels_live(call).await
    }

    async fn dispatch_channels_live(&self, call: ChannelsLiveCall) -> Result<ChannelsLiveReply> {
        match call {
            ChannelsLiveCall::Ticket => {
                let ticket = self
                    .account_single_rpc(
                        |state| {
                            Ok((
                                channels::H5_AUTH_CGI,
                                Cow::Borrowed(channels::H5_AUTH_PATH),
                                channels::h5_auth_request(state)?,
                            ))
                        },
                        |_, raw| channels::h5_auth_response(&raw),
                    )
                    .await?;
                Ok(ChannelsLiveReply::Ticket(ticket))
            }
            ChannelsLiveCall::Page(target) => {
                let page = self
                    .account_single_rpc(
                        move |state| {
                            let url = super::super::channels_live::page_url(&target)?;
                            Ok((
                                channels::PAGE_CGI,
                                Cow::Borrowed(channels::PAGE_PATH),
                                channels::page_request_url(state, &url)?,
                            ))
                        },
                        |_, raw| channels::page_response(&raw),
                    )
                    .await?;
                Ok(ChannelsLiveReply::Page(page))
            }
            ChannelsLiveCall::Transfer {
                route,
                json,
                ticket,
                page,
                ..
            } => {
                let reply = self
                    .account_single_rpc(
                        move |state| {
                            let mut body =
                                channels::transfer_request(state, &ticket, &page, route, &json)
                                    .map_err(|error| {
                                        error.context(ChannelsLiveMarked {
                                            stage: "build",
                                            payload_bytes: None,
                                        })
                                    })?;
                            Ok((
                                channels::TRANSFER_CGI,
                                Cow::Borrowed(channels::TRANSFER_PATH),
                                std::mem::take(&mut *body),
                            ))
                        },
                        |_, raw| {
                            let payload_bytes = u32::try_from(raw.len()).ok();
                            transfer_report(&raw).map_err(|error| {
                                error.context(ChannelsLiveMarked {
                                    stage: "json",
                                    payload_bytes,
                                })
                            })
                        },
                    )
                    .await?;
                Ok(ChannelsLiveReply::Transfer(reply))
            }
        }
    }
}
