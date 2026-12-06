//! Moments routes. Reads use the `read` scope. Writes use `send` and require
//! an idempotency key, the same as message sends.
use super::*;
use axum::extract::DefaultBodyLimit;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .api_route("/v1/accounts/{a}/moments", get(list).post(post_moment))
        .api_route("/v1/accounts/{a}/moments/{id}", get(get_moment))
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

async fn list(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Query(query): Query<wechat_core::MomentQuery>,
) -> ApiResult<Json<Value>> {
    claims.require(Some(&account), "read")?;
    let core = app.core.clone();
    let page = work(move || core.list_moments(&account, query)).await?;
    checked::<wechat_core::MomentPage>(serde_json::to_value(page).map_err(anyhow::Error::from)?)
}

async fn get_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    claims.require(Some(&account), "read")?;
    let core = app.core.clone();
    let moment = work(move || core.get_moment(&account, &id)).await?;
    checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)
}

async fn post_moment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    headers: HeaderMap,
    Json(input): Json<wechat_core::PostMomentRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    claims.require(Some(&account), "send")?;
    let key = idempotency_key(&headers)?.to_owned();
    let core = app.core.clone();
    let moment = work(move || core.post_moment(&account, &key, input)).await?;
    Ok((
        StatusCode::CREATED,
        checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)?,
    ))
}

async fn like(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    claims.require(Some(&account), "send")?;
    let key = idempotency_key(&headers)?.to_owned();
    let core = app.core.clone();
    let moment = work(move || core.like_moment(&account, &key, &id)).await?;
    checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)
}

async fn unlike(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    claims.require(Some(&account), "send")?;
    let key = idempotency_key(&headers)?.to_owned();
    let core = app.core.clone();
    let moment = work(move || core.unlike_moment(&account, &key, &id)).await?;
    checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)
}

async fn comment(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path((account, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<wechat_core::MomentCommentRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    claims.require(Some(&account), "send")?;
    let key = idempotency_key(&headers)?.to_owned();
    let core = app.core.clone();
    let moment = work(move || core.comment_moment(&account, &key, &id, input)).await?;
    Ok((
        StatusCode::CREATED,
        checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)?,
    ))
}

async fn by_key(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Query(query): Query<MomentKeyQuery>,
) -> ApiResult<Json<Value>> {
    claims.require(Some(&account), "send")?;
    let core = app.core.clone();
    let moment = work(move || core.moment_by_key(&account, &query.key)).await?;
    checked::<wechat_core::Moment>(serde_json::to_value(moment).map_err(anyhow::Error::from)?)
}
