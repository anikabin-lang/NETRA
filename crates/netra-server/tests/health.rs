//! HTTP-level tests for the health endpoints and baseline middleware.
//!
//! Most tests run without a database: they point the lazy pool at a closed port,
//! so readiness must report `503`. Tests marked `#[ignore]` need the local
//! PostgreSQL test database (see tests/common/mod.rs):
//!
//! ```sh
//! docker compose up -d --wait && scripts/db/provision.sh
//! cargo test -p netra-server -- --include-ignored
//! ```

mod common;

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use netra_server::config::{DatabaseConfig, Secret};
use netra_server::modules::auth::AuthSettings;
use netra_server::state::AppState;
use netra_server::{app, db};
use serde_json::Value;
use tower::ServiceExt;

/// Nothing listens on port 1, so connections are refused immediately.
const UNREACHABLE_DB: &str = "postgres://netra:unused@127.0.0.1:1/netra";

fn router_with_db_url(url: &str) -> Router {
    let pool = db::connect_lazy(&DatabaseConfig {
        url: Secret::new(url),
        max_connections: 2,
        acquire_timeout: Duration::from_secs(1),
        run_migrations: false,
        migrator_url: None,
    })
    .expect("valid database URL");
    app::router(
        AppState::new(pool, AuthSettings::for_tests()),
        Duration::from_secs(10),
    )
}

async fn get(router: Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = router
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let json = serde_json::from_slice(&bytes).expect("response body is JSON");
    (status, headers, json)
}

#[tokio::test]
async fn live_returns_ok_without_database() {
    let (status, headers, body) = get(router_with_db_url(UNREACHABLE_DB), "/health/live").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["service"], "netra-server");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn ready_returns_503_when_database_unreachable() {
    let (status, _, body) = get(router_with_db_url(UNREACHABLE_DB), "/health/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["status"], "not_ready");
    assert_eq!(body["checks"]["database"], "down");
    // No internal error details are exposed.
    assert!(!body.to_string().contains("refused"));
}

#[tokio::test]
async fn responses_carry_a_request_id() {
    let (_, headers, _) = get(router_with_db_url(UNREACHABLE_DB), "/health/live").await;
    let id = headers.get("x-request-id").expect("x-request-id header");
    assert!(!id.is_empty());
}

#[tokio::test]
async fn client_request_id_is_propagated() {
    let response = router_with_db_url(UNREACHABLE_DB)
        .oneshot(
            Request::get("/health/live")
                .header("x-request-id", "test-req-123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["x-request-id"], "test-req-123");
}

#[tokio::test]
async fn unknown_route_returns_problem_json_404() {
    let (status, headers, body) = get(router_with_db_url(UNREACHABLE_DB), "/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(body["status"], 404);
    assert_eq!(body["title"], "Resource not found");
    assert!(body["type"].as_str().unwrap().ends_with("/not-found"));
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database (see tests/common/mod.rs)"]
async fn ready_returns_200_when_database_reachable() {
    common::app_pool().await;
    let (status, _, body) = get(
        router_with_db_url(&common::env("NETRA_TEST_DATABASE_URL")),
        "/health/ready",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {body}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["checks"]["database"], "up");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database (see tests/common/mod.rs)"]
async fn migrations_apply_as_migrator_and_are_idempotent() {
    let migrator = Secret::new(common::env("NETRA_TEST_MIGRATOR_DATABASE_URL"));
    db::run_migrations(&migrator)
        .await
        .expect("first migration run");
    db::run_migrations(&migrator)
        .await
        .expect("second migration run is a no-op");

    let pool = common::migrator_pool().await;
    let has_citext: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'citext')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(has_citext, "baseline migration should enable citext");
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(applied >= 2, "baseline and identity migrations applied");
}

#[tokio::test]
async fn responses_carry_defensive_security_headers() {
    for uri in ["/health/live", "/api/v1/does-not-exist"] {
        let (_, headers, _) = get(router_with_db_url(UNREACHABLE_DB), uri).await;
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{uri}");
        assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY", "{uri}");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer", "{uri}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{uri}");
    }
}
