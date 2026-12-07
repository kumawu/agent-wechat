//! Read-only Moments timeline probe. Registered always, and refused unless the
//! daemon was started with the probe enabled. The body is a count, never a post.
use super::*;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .api_route("/v1/accounts/{a}/dev/moments-timeline-probe", post(probe))
        .api_route("/v1/accounts/{a}/dev/moments-sync-probe", post(sync_probe))
        .api_route("/v1/accounts/{a}/dev/moments-shape", post(shape))
}

async fn probe(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
) -> ApiResult<Json<Value>> {
    if !app.moments_probe {
        return Err(ApiError(StatusCode::NOT_FOUND, "not_found"));
    }
    claims.require(Some(&account), "admin")?;
    let core = app.core.clone();
    let report = work(move || core.probe_moments_timeline(&account)).await?;
    checked::<wechat_core::MomentsProbeReport>(
        serde_json::to_value(report).map_err(anyhow::Error::from)?,
    )
}

async fn sync_probe(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
) -> ApiResult<Json<Value>> {
    if !app.moments_probe {
        return Err(ApiError(StatusCode::NOT_FOUND, "not_found"));
    }
    claims.require(Some(&account), "admin")?;
    let core = app.core.clone();
    let report = work(move || core.probe_moments_sync(&account)).await?;
    checked::<wechat_core::MomentsShapeReport>(
        serde_json::to_value(report).map_err(anyhow::Error::from)?,
    )
}

async fn shape(
    State(app): State<App>,
    Extension(claims): Extension<Claims>,
    Path(account): Path<String>,
    Json(request): Json<wechat_core::MomentsShapeRequest>,
) -> ApiResult<Json<Value>> {
    if !app.moments_probe {
        return Err(ApiError(StatusCode::NOT_FOUND, "not_found"));
    }
    claims.require(Some(&account), "admin")?;
    let core = app.core.clone();
    let report = work(move || core.moments_shape(&account, request)).await?;
    checked::<wechat_core::MomentsShapeReport>(
        serde_json::to_value(report).map_err(anyhow::Error::from)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const OWNER: &str = "0123456789abcdef0123456789abcdef";

    fn app(enabled: bool) -> (tempfile::TempDir, Router) {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&temp.path().join("data")).unwrap());
        store.create_account("one").unwrap();
        let core = Core::new(store, None).unwrap();
        (temp, router_with_probe(core, OWNER, enabled))
    }

    async fn post(app: Router) -> (StatusCode, Value) {
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/accounts/one/dev/moments-timeline-probe")
                    .header("authorization", format!("Bearer {OWNER}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn the_probe_is_absent_until_enabled() {
        let (_temp, router) = app(false);
        let (status, body) = post(router).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "not_found");
    }

    #[tokio::test]
    async fn an_enabled_probe_reports_an_error_without_post_text() {
        let (_temp, router) = app(true);
        let (status, body) = post(router).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["elapsedMs"].as_u64().is_some());
        assert!(body.get("text").is_none());
        assert!(body.get("authorId").is_none());
        let rendered = body.to_string();
        assert!(!rendered.contains("wxid"));
    }

    #[tokio::test]
    async fn the_sync_probe_is_absent_until_enabled() {
        let (_temp, router) = app(false);
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/accounts/one/dev/moments-sync-probe")
                    .header("authorization", format!("Bearer {OWNER}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
