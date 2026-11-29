//! HTTP tests for the advisory endpoint with a MOCK inference worker (the real model is exercised
//! by the worker's own tests and the end-to-end demo). Requires the local test database.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use common::{Req, TestApp, app_pool, first_business_id};
use netra_server::config::{BecWorkerConfig, Secret};
use netra_server::modules::auth::AuthSettings;
use netra_server::modules::risk_engine::advisory::BecWorkerClient;
use netra_server::modules::risk_engine::contracts::taxonomy_v2::INDICATORS;
use netra_server::state::AppState;
use serde_json::{Value, json};

const TOKEN: &str = "worker-token-worker-token-worker-token-42";

#[derive(Clone, Copy)]
enum Mode {
    Good,
    Malformed,
}

fn response(request_id: &str) -> Value {
    json!({
        "schema_version": "netra.bec.v1", "request_id": request_id, "advisory": true, "authoritative": false,
        "model": {"id": "netra-bec", "version": "0.3.2", "onnx_sha256": "ab", "registry_status": "evaluated",
                  "preprocessing": "netra-text-1", "backbone": "mock"},
        "phishing": {"label": "phishing", "score": 0.93, "threshold": 0.6, "threshold_basis": "mock",
                     "calibrated_probability": false, "near_threshold": false},
        "intent": {"label": "supplier_bank_detail_change", "probability": 0.81, "alternatives": [], "low_confidence": false},
        "indicators": INDICATORS.iter().map(|l| json!({"label": l, "probability": 0.2, "threshold": 0.5, "present": false})).collect::<Vec<_>>(),
        "explanation": null, "limitations": ["mock"], "timing_ms": 5
    })
}

async fn mock_worker(mode: Mode) -> String {
    let app = Router::new().route(
        "/v1/infer",
        post(
            move |headers: axum::http::HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
                assert_eq!(body["schema_version"], "netra.bec.v1");
                let mut r = response(body["request_id"].as_str().unwrap());
                if let Mode::Malformed = mode {
                    r["intent"]["label"] = json!("approve_payment");
                }
                Json(r)
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn app_with_worker(url: Option<String>) -> TestApp {
    let pool = app_pool().await;
    let client = url.and_then(|u| {
        BecWorkerClient::from_config(&BecWorkerConfig {
            enabled: true,
            worker_url: Some(u),
            worker_token: Some(Secret::new(TOKEN)),
        })
    });
    let router = netra_server::app::router(
        AppState::new(pool.clone(), AuthSettings::for_tests()).with_bec_worker(client),
        Duration::from_secs(30),
    );
    TestApp { router, pool }
}

fn body() -> Value {
    json!({"from_name": "Arjun Mehta", "from_address": "accounts@nilgiripack-india.example",
           "subject": "Change of bank details", "body": "SECRET-BODY please pay to our new account today"})
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn advisory_is_returned_separated_and_audited_without_content() {
    let app = app_with_worker(Some(mock_worker(Mode::Good).await)).await;
    let owner = app.register("Owner", Some("Kaveri Precision Works")).await;
    let id = first_business_id(
        &app.as_client(&owner, Method::GET, "/api/v1/auth/me", None)
            .await,
    );
    let uri = format!("/api/v1/businesses/{id}/advisory/message");
    let res = app
        .as_client(&owner, Method::POST, &uri, Some(body()))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    let a = &res.json["model_advisory"];
    assert_eq!(a["authoritative"], false);
    assert_eq!(a["model"]["registry_status"], "evaluated");
    assert_eq!(a["phishing"]["calibrated_probability"], false);
    assert_eq!(a["intent"]["label"], "supplier_bank_detail_change");
    // No vendor records exist in this business: context is evaluated but insufficient, never "clean".
    assert_eq!(res.json["business_context"]["status"], "evaluated");
    assert_eq!(
        res.json["business_context"]["outcome"],
        "insufficient_context"
    );
    assert_eq!(
        res.json["business_context"]["model_signals_used_in_outcome"],
        false
    );
    assert_eq!(res.json["risk_assessment"]["status"], "rules_only");
    assert_eq!(res.json["risk_assessment"]["model_signals_used"], false);

    // every role has UploadEvidence; a finance operator may use it
    let fin = app
        .add_member(&owner, &id, "Finance", "finance_operator")
        .await;
    assert_eq!(
        app.as_client(&fin, Method::POST, &uri, Some(body()))
            .await
            .status,
        StatusCode::OK
    );

    let logs = app
        .as_client(
            &owner,
            Method::GET,
            &format!("/api/v1/businesses/{id}/audit-logs"),
            None,
        )
        .await;
    let text = logs.json.to_string();
    assert!(text.contains("model_advisory.requested"));
    assert!(
        !text.contains("SECRET-BODY"),
        "message content must never be audited"
    );

    // tenant isolation, authentication, CSRF
    let outsider = app.register("Outsider", Some("Tapti Textiles")).await;
    assert_eq!(
        app.as_client(&outsider, Method::POST, &uri, Some(body()))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.post_anon(&uri, body()).await.status,
        StatusCode::UNAUTHORIZED
    );
    let no_csrf = app
        .send(
            Method::POST,
            &uri,
            Req {
                cookie: Some(&owner.cookie),
                origin: Some(common::ORIGIN),
                body: Some(body()),
                ..Req::default()
            },
        )
        .await;
    assert_eq!(no_csrf.status, StatusCode::FORBIDDEN);

    // validation
    let bad = app
        .as_client(&owner, Method::POST, &uri, Some(json!({"body": "  "})))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = app
        .as_client(
            &owner,
            Method::POST,
            &uri,
            Some(json!({"body": "x", "approve": true})),
        )
        .await;
    assert!(unknown.status.is_client_error());
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn worker_failures_never_produce_fake_predictions() {
    for (url, want) in [
        (None, StatusCode::SERVICE_UNAVAILABLE), // disabled
        (
            Some("http://127.0.0.1:9".to_owned()),
            StatusCode::SERVICE_UNAVAILABLE,
        ), // nothing listening
        (
            Some(mock_worker(Mode::Malformed).await),
            StatusCode::INTERNAL_SERVER_ERROR,
        ), // invalid labels rejected
    ] {
        let app = app_with_worker(url).await;
        let owner = app.register("Owner", Some("Kaveri Precision Works")).await;
        let id = first_business_id(
            &app.as_client(&owner, Method::GET, "/api/v1/auth/me", None)
                .await,
        );
        let res = app
            .as_client(
                &owner,
                Method::POST,
                &format!("/api/v1/businesses/{id}/advisory/message"),
                Some(body()),
            )
            .await;
        assert_eq!(res.status, want, "{}", res.json);
        assert!(res.json.get("model_advisory").is_none());
    }
}
