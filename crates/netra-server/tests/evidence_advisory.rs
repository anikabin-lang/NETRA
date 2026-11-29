//! Evidence endpoint with MOCK document and model workers (the real workers are exercised by their own
//! tests and the end-to-end demo). Requires the local test database.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::routing::post;
use axum::{Json, Router};
use common::{ORIGIN, TestApp, app_pool, first_business_id};
use http_body_util::BodyExt;
use netra_server::config::{BecWorkerConfig, DocWorkerConfig, Secret};
use netra_server::modules::auth::AuthSettings;
use netra_server::modules::extraction::DocWorkerClient;
use netra_server::modules::risk_engine::advisory::BecWorkerClient;
use netra_server::modules::risk_engine::contracts::taxonomy_v2::INDICATORS;
use netra_server::state::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const TOKEN: &str = "worker-token-worker-token-worker-token-42";
const PDF: &[u8] = b"%PDF-1.7 SECRET-PDF-CONTENT synthetic test fixture";

fn doc_response(rid: &str, sha: &str, account_normalized: &str) -> Value {
    json!({"schema_version": "netra.doc.v1", "request_id": rid, "sha256": sha, "bytes": PDF.len(), "detected_type": "pdf",
           "status": "requires_review", "pages": [{"page": 1, "source": "ocr", "lines": [{"text": "Invoice No: NCL/1", "bbox": [0,0,9,9], "confidence": 0.97}],
           "qr_codes": [], "mean_confidence": 0.97}], "text": "Invoice No: NCL/1 please pay to our new account",
           "field_candidates": [{"field": "account_number", "raw": "XXXXXXXX9876", "normalized": account_normalized, "page": 1, "bbox": [0,0,9,9],
                                 "source": "ocr", "engine": "paddleocr", "confidence": 0.97, "verification_status": "requires_human_confirmation"}],
           "tables": [], "urls": [], "errors": [], "ocr_engine": {"engine": "paddleocr", "version": "3.7.0"}, "processing_ms": 12})
}

async fn spawn(router: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    format!("http://{a}")
}

async fn doc_worker(account_normalized: &'static str) -> String {
    spawn(Router::new().route(
        "/v1/extract",
        post(
            move |h: axum::http::HeaderMap, body: axum::body::Bytes| async move {
                assert_eq!(h["authorization"], format!("Bearer {TOKEN}"));
                let sha: String = Sha256::digest(&body)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                Json(doc_response(
                    h["x-request-id"].to_str().unwrap(),
                    &sha,
                    account_normalized,
                ))
            },
        ),
    ))
    .await
}

async fn bec_worker() -> String {
    spawn(Router::new().route("/v1/infer", post(|Json(b): Json<Value>| async move {
        Json(json!({"schema_version": "netra.bec.v1", "request_id": b["request_id"], "advisory": true, "authoritative": false,
            "model": {"id": "netra-bec", "version": "0.3.2", "onnx_sha256": "ab", "registry_status": "evaluated", "preprocessing": "netra-text-1", "backbone": "mock"},
            "phishing": {"label": "benign", "score": 0.1, "threshold": 0.6, "threshold_basis": "mock", "calibrated_probability": false, "near_threshold": false},
            "intent": {"label": "invoice_submission", "probability": 0.7, "alternatives": [], "low_confidence": false},
            "indicators": INDICATORS.iter().map(|l| json!({"label": l, "probability": 0.1, "threshold": 0.5, "present": false})).collect::<Vec<_>>(),
            "explanation": null, "limitations": ["mock"], "timing_ms": 3}))
    })))
    .await
}

async fn app(doc: Option<String>, bec: Option<String>) -> TestApp {
    let pool = app_pool().await;
    let d = doc.and_then(|u| {
        DocWorkerClient::from_config(&DocWorkerConfig {
            enabled: true,
            worker_url: Some(u),
            worker_token: Some(Secret::new(TOKEN)),
        })
    });
    let b = bec.and_then(|u| {
        BecWorkerClient::from_config(&BecWorkerConfig {
            enabled: true,
            worker_url: Some(u),
            worker_token: Some(Secret::new(TOKEN)),
        })
    });
    let router = netra_server::app::router(
        AppState::new(pool.clone(), AuthSettings::for_tests())
            .with_doc_worker(d)
            .with_bec_worker(b),
        Duration::from_secs(30),
    );
    TestApp { router, pool }
}

async fn upload(
    app: &TestApp,
    c: &common::Client,
    uri: &str,
    file: &[u8],
    name: &str,
    extra: Option<(&str, &str)>,
) -> (StatusCode, Value) {
    let boundary = "netraBOUNDARY";
    let mut body = Vec::new();
    if let Some((k, v)) = extra {
        body.extend(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend(file);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::COOKIE, &c.cookie)
        .header("x-csrf-token", &c.csrf)
        .header(header::ORIGIN, ORIGIN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn evidence_flows_through_extraction_and_model_with_honest_separation() {
    let app = app(
        Some(doc_worker("XXXXXXXX9876").await),
        Some(bec_worker().await),
    )
    .await;
    let owner = app.register("Owner", Some("Kaveri Precision Works")).await;
    let id = first_business_id(
        &app.as_client(&owner, Method::GET, "/api/v1/auth/me", None)
            .await,
    );
    let uri = format!("/api/v1/businesses/{id}/advisory/evidence");
    let (status, r) = upload(
        &app,
        &owner,
        &uri,
        PDF,
        "invoice.pdf",
        Some(("languages", "en,hi")),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(r["evidence"]["detected_type"], "pdf");
    assert_eq!(
        r["document"]["field_candidates"][0]["verification_status"],
        "requires_human_confirmation"
    );
    assert_eq!(r["model_advisory"]["status"], "ok");
    assert_eq!(r["model_advisory"]["advisory"]["authoritative"], false);
    // No vendor records exist in this business: context is evaluated but insufficient, never "clean".
    assert_eq!(r["business_context"]["status"], "evaluated");
    assert_eq!(r["business_context"]["outcome"], "insufficient_context");
    assert_eq!(
        r["business_context"]["model_signals_used_in_outcome"],
        false
    );
    assert_eq!(r["risk_assessment"]["status"], "rules_only");
    assert_eq!(r["risk_assessment"]["model_signals_used"], false);
    let logs = app
        .as_client(
            &owner,
            Method::GET,
            &format!("/api/v1/businesses/{id}/audit-logs"),
            None,
        )
        .await
        .json
        .to_string();
    assert!(logs.contains("evidence_advisory.requested"));
    assert!(
        !logs.contains("SECRET-PDF-CONTENT") && !logs.contains("NCL/1"),
        "no content in audit logs"
    );

    // spoofed type, unknown field, cross-tenant
    assert_eq!(
        upload(&app, &owner, &uri, b"MZ\x90\x00binary", "invoice.pdf", None)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        upload(&app, &owner, &uri, PDF, "a.pdf", Some(("approve", "yes")))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let outsider = app.register("Outsider", Some("Tapti Textiles")).await;
    assert_eq!(
        upload(&app, &outsider, &uri, PDF, "a.pdf", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn evidence_failures_are_explicit_never_fabricated() {
    // unmasked account number from the worker is rejected outright
    let leaky = app(
        Some(doc_worker("501002349876").await),
        Some(bec_worker().await),
    )
    .await;
    let owner = leaky
        .register("Owner", Some("Kaveri Precision Works"))
        .await;
    let id = first_business_id(
        &leaky
            .as_client(&owner, Method::GET, "/api/v1/auth/me", None)
            .await,
    );
    let (s, r) = upload(
        &leaky,
        &owner,
        &format!("/api/v1/businesses/{id}/advisory/evidence"),
        PDF,
        "a.pdf",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(r.get("document").is_none());
    // document worker disabled or down -> 503; model worker disabled -> extraction returned, advisory "unavailable"
    for (doc, want) in [
        (None, StatusCode::SERVICE_UNAVAILABLE),
        (
            Some("http://127.0.0.1:9".to_owned()),
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        let a = app(doc, None).await;
        let o = a.register("Owner", Some("Kaveri Precision Works")).await;
        let id = first_business_id(&a.as_client(&o, Method::GET, "/api/v1/auth/me", None).await);
        assert_eq!(
            upload(
                &a,
                &o,
                &format!("/api/v1/businesses/{id}/advisory/evidence"),
                PDF,
                "a.pdf",
                None
            )
            .await
            .0,
            want
        );
    }
    let a = app(Some(doc_worker("XXXXXXXX9876").await), None).await;
    let o = a.register("Owner", Some("Kaveri Precision Works")).await;
    let id = first_business_id(&a.as_client(&o, Method::GET, "/api/v1/auth/me", None).await);
    let (s, r) = upload(
        &a,
        &o,
        &format!("/api/v1/businesses/{id}/advisory/evidence"),
        PDF,
        "a.pdf",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["model_advisory"]["status"], "unavailable");
}
