//! Moments routes. Reads use the `read` scope. Writes use `send` and require
//! an idempotency key, the same as message sends. A non-zero service code is
//! returned as `moments_rejected` with `serviceCode`.
use super::*;
use axum::extract::DefaultBodyLimit;
use axum::response::IntoResponse;
use serde::de::DeserializeOwned;
use wechat_error::codes;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .api_route("/v1/accounts/{a}/moments/preview", post(preview_moment))
        .api_route("/v1/accounts/{a}/moments", get(list).post(post_moment))
        .api_route(
            "/v1/accounts/{a}/moments/{id}",
            get(get_moment).delete(delete_moment),
        )
        .api_route(
            "/v1/accounts/{a}/moments/{id}/likes",
            post(like).delete(unlike),
        )
        .api_route("/v1/accounts/{a}/moments/{id}/comments", post(comment))
        .api_route(
            "/v1/accounts/{a}/moment-mutations/by-idempotency-key",
            get(by_key),
        )
        .layer(DefaultBodyLimit::max(14 * 1024 * 1024))
}

#[cfg(test)]
#[path = "moments_tests.rs"]
mod tests;

/// Query for a Moments write looked up by its idempotency key.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MomentKeyQuery {
    /// The `Idempotency-Key` of the original post, like, unlike or comment.
    key: String,
}

enum MomentCall {
    Failed(anyhow::Error),
    Worker,
}

async fn moment_work<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> std::result::Result<T, MomentCall> {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(MomentCall::Failed(error)),
        Err(_) => Err(MomentCall::Worker),
    }
}

fn moment_failure(error: anyhow::Error) -> Response {
    if let Some(failure) = wechat_protocol::moments::MomentsFailure::find(&error) {
        return moments_error(failure).into_response();
    }
    let service_code = wechat_protocol::moments::MomentsRejected::find(&error)
        .map(|rejected| rejected.code)
        .or_else(|| wechat_protocol::ServiceRejected::find(&error).map(|rejected| rejected.code));
    if let Some(service_code) = service_code {
        let body = json!({
            "error": {
                "code": codes::MOMENTS_REJECTED.as_str(),
                "failure": "server",
                "serviceCode": service_code,
                "ret": service_code,
            }
        });
        return (StatusCode::BAD_GATEWAY, Json(body)).into_response();
    }
    ApiError::from(error).into_response()
}

fn moments_error(failure: &wechat_protocol::moments::MomentsFailure) -> (StatusCode, Json<Value>) {
    let code = if failure.ret == Some(207) {
        codes::MOMENTS_NOT_VISIBLE.as_str()
    } else {
        failure.code()
    };
    let mut error = json!({
        "code": code,
        "cgi": failure.cgi,
        "cgiId": failure.cgi_id,
        "failure": failure.failure(),
    });
    if let Some(ret) = failure.ret {
        error["ret"] = json!(ret);
        error["serviceCode"] = json!(ret);
    } else if let Some(ret) = failure.envelope_ret {
        error["serviceCode"] = json!(ret);
    }
    if let Some(ret) = failure.envelope_ret {
        error["envelopeRet"] = json!(ret);
    }
    if let Some(status) = failure.http_status {
        error["httpStatus"] = json!(status);
    }
    if let Some(message) = &failure.err_msg {
        error["errMsg"] = json!(message);
    }
    (StatusCode::BAD_GATEWAY, Json(json!({ "error": error })))
}

fn json_reply<T: Serialize + DeserializeOwned>(
    status: StatusCode,
    result: std::result::Result<T, MomentCall>,
) -> Response {
    let value = match result {
        Ok(value) => value,
        Err(MomentCall::Worker) => {
            return ApiError(StatusCode::INTERNAL_SERVER_ERROR, "worker_failed").into_response();
        }
        Err(MomentCall::Failed(error)) => return moment_failure(error),
    };
    match serde_json::to_value(&value) {
        Ok(body) => match checked::<T>(body) {
            Ok(json) => (status, json).into_response(),
            Err(error) => error.into_response(),
        },
        Err(error) => ApiError::from(anyhow::Error::from(error)).into_response(),
    }
}

async fn list(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Query(query): Query<wechat_core::MomentQuery>,
) -> Response {
    if let Err(error) = claims.require(Some(&account), "read") {
        return error.into_response();
    }
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.list_moments(&account, query)).await,
    )
}

async fn get_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
) -> Response {
    if let Err(error) = claims.require(Some(&account), "read") {
        return error.into_response();
    }
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.get_moment(&account, &id)).await,
    )
}

fn owned_key(headers: &HeaderMap) -> std::result::Result<String, Box<Response>> {
    idempotency_key(headers)
        .map(str::to_owned)
        .map_err(|error| Box::new(error.into_response()))
}

fn allow(claims: &Claims, account: &str, scope: &str) -> std::result::Result<(), Box<Response>> {
    claims
        .require(Some(account), scope)
        .map_err(|error| Box::new(error.into_response()))
}

async fn preview_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Json(input): Json<wechat_core::PostMomentRequest>,
) -> Response {
    if let Err(error) = allow(&claims, &account, "read") {
        return *error;
    }
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || {
            core.store.account(&account)?;
            input.preview()
        })
        .await,
    )
}

async fn post_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    headers: HeaderMap,
    Json(input): Json<wechat_core::PostMomentRequest>,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let key = match owned_key(&headers) {
        Ok(key) => key,
        Err(error) => return *error,
    };
    let core = app.core.clone();
    json_reply(
        StatusCode::CREATED,
        moment_work(move || core.post_moment(&account, &key, input)).await,
    )
}

async fn delete_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let key = match owned_key(&headers) {
        Ok(key) => key,
        Err(error) => return *error,
    };
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.delete_moment(&account, &key, &id)).await,
    )
}

async fn like(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let key = match owned_key(&headers) {
        Ok(key) => key,
        Err(error) => return *error,
    };
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.like_moment(&account, &key, &id)).await,
    )
}

async fn unlike(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let key = match owned_key(&headers) {
        Ok(key) => key,
        Err(error) => return *error,
    };
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.unlike_moment(&account, &key, &id)).await,
    )
}

async fn comment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<wechat_core::MomentCommentRequest>,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let key = match owned_key(&headers) {
        Ok(key) => key,
        Err(error) => return *error,
    };
    let core = app.core.clone();
    json_reply(
        StatusCode::CREATED,
        moment_work(move || core.comment_moment(&account, &key, &id, input)).await,
    )
}

async fn by_key(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Query(query): Query<MomentKeyQuery>,
) -> Response {
    if let Err(error) = allow(&claims, &account, "send") {
        return *error;
    }
    let core = app.core.clone();
    json_reply(
        StatusCode::OK,
        moment_work(move || core.moment_by_key(&account, &query.key)).await,
    )
}
