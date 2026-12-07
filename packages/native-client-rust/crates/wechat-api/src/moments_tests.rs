//! Moments routes against the in-memory stand-in, and the native refusal.
use super::*;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use tower::ServiceExt;
use wechat_core::upstream::{Upstream, UpstreamKind};
use wechat_core::{MemoryMoments, Moment, MomentVisibility, MomentVisibilityMode, MomentsWire};

const OWNER: &str = "0123456789abcdef0123456789abcdef";
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

struct StandIn {
    moments: std::sync::Arc<MemoryMoments>,
}

impl Upstream for StandIn {
    fn kind(&self) -> UpstreamKind {
        UpstreamKind::Native
    }
    fn moments(&self) -> std::sync::Arc<dyn MomentsWire> {
        self.moments.clone()
    }
}

fn setup(
    stand_in: bool,
) -> (
    tempfile::TempDir,
    Arc<Core>,
    std::sync::Arc<MemoryMoments>,
    Router,
) {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&temp.path().join("data")).unwrap());
    store.create_account("one").unwrap();
    let moments = std::sync::Arc::new(MemoryMoments::new());
    let core = if stand_in {
        Core::with_upstream(
            store,
            None,
            Arc::new(StandIn {
                moments: moments.clone(),
            }),
        )
        .unwrap()
    } else {
        Core::new(store, None).unwrap()
    };
    crate::test_accounts::profile(&core);
    crate::test_accounts::sign_in(&core);
    let app = router(core.clone(), OWNER);
    (temp, core, moments, app)
}

fn token(core: &Core, name: &str, scope: &str) -> String {
    let bearer = format!("{name:0>32}");
    core.store
        .issue_token(
            name,
            &format!("{:x}", Sha256::digest(bearer.as_bytes())),
            &["one".into()],
            &[scope.into()],
            None,
        )
        .unwrap();
    bearer
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    key: Option<&str>,
    bearer: &str,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {bearer}"));
    if let Some(key) = key {
        request = request.header("idempotency-key", key);
    }
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let body = body.map_or_else(Body::empty, |value| {
        Body::from(serde_json::to_vec(&value).unwrap())
    });
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn code(body: &Value) -> Option<&str> {
    body["error"]["code"].as_str()
}

fn moment(id: &str, author: &str, mode: MomentVisibilityMode) -> Moment {
    Moment {
        id: id.into(),
        author_id: author.into(),
        text: "from a friend".into(),
        images: Vec::new(),
        visibility: MomentVisibility {
            mode,
            usernames: Vec::new(),
        },
        created_at: 20,
        likes: Vec::new(),
        comments: Vec::new(),
    }
}

#[tokio::test]
async fn native_share_lists_are_refused_before_sending() {
    let (_temp, _core, _moments, app) = setup(false);
    let (status, body) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "hello", "visibility": {"mode": "shareWith", "usernames": ["ab"]}})),
        Some("native-post-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), Some("moments_visibility_unsupported"));
}

#[tokio::test]
async fn scopes_reject_the_wrong_token_before_the_body() {
    let (_temp, core, _moments, app) = setup(true);
    let read = token(&core, "reader", "read");
    let send = token(&core, "sender", "send");
    let (status, body) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "hello"})),
        Some("scope-post"),
        &read,
    )
    .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, Some("forbidden"))
    );
    let (status, body) = call(&app, "GET", "/v1/accounts/one/moments", None, None, &send).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, Some("forbidden"))
    );
}

#[tokio::test]
async fn a_preview_does_not_publish() {
    let (_temp, _core, _moments, app) = setup(true);
    let (status, body) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments/preview",
        Some(json!({"images": [{"contentType": "image/png", "dataBase64": PNG}]})),
        None,
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["imageCount"], 1);
    assert_eq!(body["images"][0]["width"], 1);
    assert_eq!(body["images"][0]["height"], 1);
    assert!(body["images"][0].get("dataBase64").is_none());
    assert_eq!(body["visibility"]["mode"], "private");
    let (status, listed) = call(&app, "GET", "/v1/accounts/one/moments", None, None, OWNER).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["items"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn post_like_comment_and_replay_the_same_key() {
    let (_temp, _core, moments, app) = setup(true);
    moments
        .insert(moment(
            "m0000000000000001",
            "wxid_friend",
            MomentVisibilityMode::Friends,
        ))
        .unwrap();
    moments
        .insert(moment(
            "m0000000000000002",
            "wxid_friend",
            MomentVisibilityMode::Private,
        ))
        .unwrap();

    let (status, posted) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "hello", "images": [{"contentType": "image/png", "dataBase64": PNG}]})),
        Some("post-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{posted}");
    let id = posted["id"].as_str().unwrap().to_owned();
    assert_eq!(posted["images"][0]["contentType"], "image/png");
    assert!(posted["images"][0]["byteLength"].as_u64().unwrap() > 0);
    assert!(posted["images"][0].get("dataBase64").is_none());

    let (status, again) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "hello", "images": [{"contentType": "image/png", "dataBase64": PNG}]})),
        Some("post-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(again["id"], id);

    let (status, body) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "different"})),
        Some("post-1"),
        OWNER,
    )
    .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::CONFLICT, Some("idempotency_conflict"))
    );

    let (status, liked) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments/m0000000000000001/likes",
        None,
        Some("like-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{liked}");
    assert_eq!(liked["likes"][0]["userId"], "profile");

    let (status, hidden) = call(
        &app,
        "GET",
        "/v1/accounts/one/moments/m0000000000000002",
        None,
        None,
        OWNER,
    )
    .await;
    assert_eq!(
        (status, code(&hidden)),
        (StatusCode::NOT_FOUND, Some("moment_not_found"))
    );

    let (status, commented) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments/m0000000000000001/comments",
        Some(json!({"text": "nice"})),
        Some("comment-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{commented}");
    let comment_id = commented["comments"][0]["id"].as_str().unwrap();
    let (status, reply) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments/m0000000000000001/comments",
        Some(json!({"text": "thanks", "replyTo": comment_id})),
        Some("reply-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    assert_eq!(reply["comments"][1]["replyTo"], comment_id);

    let (status, timeline) = call(
        &app,
        "GET",
        "/v1/accounts/one/moments?limit=10",
        None,
        None,
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{timeline}");
    let ids: Vec<&str> = timeline["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert!(ids.contains(&id.as_str()));
    assert!(ids.contains(&"m0000000000000001"));
    assert!(!ids.contains(&"m0000000000000002"));

    let (status, unliked) = call(
        &app,
        "DELETE",
        "/v1/accounts/one/moments/m0000000000000001/likes",
        None,
        Some("unlike-1"),
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unliked}");
    assert!(unliked["likes"].as_array().unwrap().is_empty());

    let (status, looked) = call(
        &app,
        "GET",
        "/v1/accounts/one/moment-mutations/by-idempotency-key?key=post-1",
        None,
        None,
        OWNER,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(looked["id"], id);
}

#[tokio::test]
async fn a_service_code_is_returned_unchanged() {
    let failure = wechat_protocol::moments::MomentsFailure::capture(
        "mmsnsuserpage",
        212,
        &anyhow::Error::new(wechat_protocol::moments::MomentsRejected { code: -7 }),
    );
    let response = moment_failure(anyhow::Error::new(failure));
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"]["code"], "moments_rejected");
    assert_eq!(body["error"]["failure"], "server");
    assert_eq!(body["error"]["cgi"], "mmsnsuserpage");
    assert_eq!(body["error"]["cgiId"], 212);
    assert_eq!(body["error"]["ret"], -7);
    assert_eq!(body["error"]["serviceCode"], -7);
    assert!(body.to_string().contains("mmsnsuserpage"));
}

#[tokio::test]
async fn a_blank_post_is_rejected() {
    let (_temp, _core, _moments, app) = setup(true);
    let (status, body) = call(
        &app,
        "POST",
        "/v1/accounts/one/moments",
        Some(json!({"text": "  "})),
        Some("blank"),
        OWNER,
    )
    .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::BAD_REQUEST, Some("invalid_moment_request"))
    );
}
