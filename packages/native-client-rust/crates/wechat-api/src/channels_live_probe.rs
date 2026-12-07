//! Gated Channels live probe. Registered always, and refused unless the daemon
//! was started with the probe enabled.
use super::*;
use wechat_core::{ChannelsLiveCallFailed, ChannelsLiveKeysMissing, ChannelsLiveNotReady};

pub(super) fn routes() -> Router<App> {
    Router::new().api_route("/v1/accounts/{a}/dev/channels-live-probe", post(probe))
}

async fn probe(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Json(request): Json<wechat_core::ChannelsLiveProbeRequest>,
) -> ApiResult<Response> {
    if !app.channels_live_probe {
        return Err(ApiError(StatusCode::NOT_FOUND, "not_found"));
    }
    claims.require(Some(&account), "admin")?;
    let core = app.core.clone();
    let joined = tokio::task::spawn_blocking(move || core.channels_live_probe(&account, request))
        .await
        .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "worker_failed"))?;
    match joined {
        Ok(report) => {
            let value = serde_json::to_value(report).map_err(anyhow::Error::from)?;
            Ok(checked::<wechat_core::ChannelsLiveProbeReport>(value)?.into_response())
        }
        Err(error) => {
            if let Some(missing) = error.downcast_ref::<ChannelsLiveKeysMissing>() {
                return Ok((
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": {
                            "code": "channels_live_keys_missing",
                            "knownKeys": missing.known,
                            "missingKeys": missing.missing,
                        }
                    })),
                )
                    .into_response());
            }
            if let Some(gap) = error.downcast_ref::<ChannelsLiveNotReady>() {
                return Ok((
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": {
                            "code": "channels_live_not_ready",
                            "fetched": gap.fetched,
                            "next": gap.next,
                        }
                    })),
                )
                    .into_response());
            }
            if let Some(failed) = error.downcast_ref::<ChannelsLiveCallFailed>() {
                return Ok((
                    StatusCode::BAD_GATEWAY,
                    Json(json!({
                        "error": {
                            "code": "channels_live_call_failed",
                            "stage": failed.stage,
                            "httpStatus": failed.http_status,
                            "cgiRet": failed.cgi_ret,
                            "payloadBytes": failed.payload_bytes,
                        }
                    })),
                )
                    .into_response());
            }
            Err(error.into())
        }
    }
}
