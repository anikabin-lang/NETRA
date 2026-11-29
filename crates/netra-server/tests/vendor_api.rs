//! Vendor Intelligence HTTP tests: vendors, contacts, domains, versioned encrypted payment methods,
//! maker-checker change requests, payment history, RBAC per role, tenant isolation, audit, and the
//! business-context section of the advisory endpoints (MOCK model/document workers).
//! All data is synthetic (`.example` domains, `TEST` IFSCs). Requires the local test database.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::routing::post;
use axum::{Json, Router};
use common::{Client, ORIGIN, TestApp, app_pool, first_business_id, migrator_pool};
use http_body_util::BodyExt;
use netra_server::config::{BecWorkerConfig, DocWorkerConfig, Secret};
use netra_server::crypto::FieldVault;
use netra_server::modules::auth::AuthSettings;
use netra_server::modules::extraction::DocWorkerClient;
use netra_server::modules::risk_engine::advisory::BecWorkerClient;
use netra_server::modules::risk_engine::contracts::taxonomy_v2::INDICATORS;
use netra_server::state::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const TOKEN: &str = "worker-token-worker-token-worker-token-42";
const GSTIN: &str = "29AAACN1234F1ZT";
const ACCOUNT_1: &str = "111122223333";
const ACCOUNT_2: &str = "999988887777";
const ACCOUNT_3: &str = "444455556666";

async fn spawn(router: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    format!("http://{a}")
}

/// Mock NETRA-BEC worker returning a fixed intent.
async fn bec_worker(intent: &'static str) -> String {
    spawn(Router::new().route("/v1/infer", post(move |Json(b): Json<Value>| async move {
        Json(json!({"schema_version": "netra.bec.v1", "request_id": b["request_id"], "advisory": true, "authoritative": false,
            "model": {"id": "netra-bec", "version": "0.3.2", "onnx_sha256": "ab", "registry_status": "evaluated", "preprocessing": "netra-text-1", "backbone": "mock"},
            "phishing": {"label": "benign", "score": 0.1, "threshold": 0.6, "threshold_basis": "mock", "calibrated_probability": false, "near_threshold": false},
            "intent": {"label": intent, "probability": 0.9, "alternatives": [], "low_confidence": false},
            "indicators": INDICATORS.iter().map(|l| json!({"label": l, "probability": 0.1, "threshold": 0.5, "present": false})).collect::<Vec<_>>(),
            "explanation": null, "limitations": ["mock"], "timing_ms": 3}))
    })))
    .await
}

/// Mock document worker: an OCR'd invoice with a MASKED account number ending in `last4`.
async fn doc_worker(last4: &'static str) -> String {
    spawn(Router::new().route("/v1/extract", post(move |h: axum::http::HeaderMap, body: axum::body::Bytes| async move {
        let sha: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        let masked = format!("XXXXXXXX{last4}");
        Json(json!({"schema_version": "netra.doc.v1", "request_id": h["x-request-id"].to_str().unwrap(), "sha256": sha,
            "bytes": body.len(), "detected_type": "pdf", "status": "requires_review",
            "pages": [{"page": 1, "source": "ocr", "lines": [{"text": "Invoice No: INV-2026-0042", "bbox": [0,0,9,9], "confidence": 0.97},
                                                            {"text": "IFSC: TEST0123456", "bbox": [0,0,9,9], "confidence": 0.97}],
                       "qr_codes": [], "mean_confidence": 0.97}],
            "text": "Invoice No: INV-2026-0042\nIFSC: TEST0123456",
            "field_candidates": [
                {"field": "account_number", "raw": masked, "normalized": masked, "page": 1, "bbox": [0,0,9,9], "source": "ocr",
                 "engine": "paddleocr", "confidence": 0.95, "verification_status": "requires_human_confirmation", "checks": {"digits": 12}},
                {"field": "invoice_number", "raw": "INV-2026-0042", "normalized": "INV-2026-0042", "page": 1, "bbox": [0,0,9,9], "source": "ocr",
                 "engine": "paddleocr", "confidence": 0.97, "verification_status": "unverified"}],
            "tables": [], "urls": [], "errors": [], "ocr_engine": {"engine": "paddleocr"}, "processing_ms": 9}))
    })))
    .await
}

async fn app_with(vault: bool, bec: Option<String>, doc: Option<String>) -> TestApp {
    let pool = app_pool().await;
    let cfg = |u: String| (Some(u), Some(Secret::new(TOKEN)));
    let bec = bec.and_then(|u| {
        let (worker_url, worker_token) = cfg(u);
        BecWorkerClient::from_config(&BecWorkerConfig {
            enabled: true,
            worker_url,
            worker_token,
        })
    });
    let doc = doc.and_then(|u| {
        let (worker_url, worker_token) = cfg(u);
        DocWorkerClient::from_config(&DocWorkerConfig {
            enabled: true,
            worker_url,
            worker_token,
        })
    });
    let state = AppState::new(pool.clone(), AuthSettings::for_tests())
        .with_vault(vault.then(|| FieldVault::ephemeral().unwrap()))
        .with_bec_worker(bec)
        .with_doc_worker(doc);
    TestApp {
        router: netra_server::app::router(state, Duration::from_secs(30)),
        pool,
    }
}

struct Team {
    business: String,
    owner: Client,
    admin: Client,
    finop: Client,
    approver: Client,
}

async fn team(app: &TestApp, name: &str) -> Team {
    let owner = app.register("Owner", Some(name)).await;
    let business = first_business_id(
        &app.as_client(&owner, Method::GET, "/api/v1/auth/me", None)
            .await,
    );
    let admin = app.add_member(&owner, &business, "Admin", "admin").await;
    let finop = app
        .add_member(&owner, &business, "Finance", "finance_operator")
        .await;
    let approver = app
        .add_member(&owner, &business, "Approver", "approver_auditor")
        .await;
    Team {
        business,
        owner,
        admin,
        finop,
        approver,
    }
}

async fn call(
    app: &TestApp,
    c: &Client,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let r = app.as_client(c, method, uri, body).await;
    (r.status, r.json)
}

fn v(t: &Team, rest: &str) -> String {
    format!("/api/v1/businesses/{}{rest}", t.business)
}

async fn create_vendor(
    app: &TestApp,
    t: &Team,
    by: &Client,
    legal: &str,
    gstin: Option<&str>,
) -> String {
    let (s, r) = call(
        app,
        by,
        Method::POST,
        &v(t, "/vendors"),
        Some(json!({"legal_name": legal, "gstin": gstin, "vendor_code": null})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    r["id"].as_str().unwrap().to_owned()
}

/// Vendor with a domain + phone contact added by finop and verified by admin (before any request).
async fn verified_vendor(app: &TestApp, t: &Team, legal: &str) -> (String, String) {
    let vid = create_vendor(app, t, &t.finop, legal, None).await;
    let (s, d) = call(
        app,
        &t.finop,
        Method::POST,
        &v(t, &format!("/vendors/{vid}/domains")),
        Some(json!({"domain": "AcmeSteel.Example."})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    let did = d["id"].as_str().unwrap();
    let (s, r) = call(app, &t.admin, Method::POST, &v(t, &format!("/vendors/{vid}/domains/{did}/verify")),
        Some(json!({"method": "callback_known_number", "notes": "Called the number on the signed contract"}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, c) = call(
        app,
        &t.finop,
        Method::POST,
        &v(t, &format!("/vendors/{vid}/contacts")),
        Some(json!({"kind": "phone", "value": "98765 43210", "contact_name": "Ravi (accounts)"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    let cid = c["id"].as_str().unwrap().to_owned();
    let (s, r) = call(
        app,
        &t.admin,
        Method::POST,
        &v(t, &format!("/vendors/{vid}/contacts/{cid}/verify")),
        Some(json!({"method": "existing_contract"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    (vid, cid)
}

async fn request_change(
    app: &TestApp,
    t: &Team,
    by: &Client,
    vid: &str,
    account: &str,
    previous: Option<&str>,
) -> (StatusCode, Value) {
    let mut body = json!({"method_type": "bank_account", "beneficiary_name": "Acme Steel Private Limited",
        "bank_name": "Test Bank", "ifsc": "TEST0123456", "account_number": account,
        "reason": "Vendor letter dated 2026-11-20 announcing a bank change", "request_channel": "email"});
    match previous {
        Some(p) => {
            body["change_type"] = json!("replace_payment_method");
            body["previous_payment_method_id"] = json!(p);
        }
        None => {
            body["change_type"] = json!("add_payment_method");
        }
    }
    call(
        app,
        by,
        Method::POST,
        &v(t, &format!("/vendors/{vid}/payment-change-requests")),
        Some(body),
    )
    .await
}

async fn verify(
    app: &TestApp,
    t: &Team,
    by: &Client,
    rid: &str,
    contact: &str,
    account: &str,
    row_version: i64,
) -> (StatusCode, Value) {
    call(
        app,
        by,
        Method::POST,
        &v(t, &format!("/payment-change-requests/{rid}/verify")),
        Some(
            json!({"method": "callback_known_number", "trusted_contact_id": contact,
                    "confirmed_account_number": account, "row_version": row_version}),
        ),
    )
    .await
}

async fn methods(app: &TestApp, t: &Team, vid: &str) -> Vec<Value> {
    let (s, r) = call(
        app,
        &t.approver,
        Method::GET,
        &v(t, &format!("/vendors/{vid}/payment-methods")),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    r["payment_methods"].as_array().unwrap().clone()
}

fn by_status<'a>(ms: &'a [Value], status: &str) -> Vec<&'a Value> {
    ms.iter().filter(|m| m["status"] == status).collect()
}

// ------------------------------------------------------------------------------------------ tests

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn vendor_registration_search_update_and_duplicates() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "Vendor Test Traders").await;
    let id = create_vendor(
        &app,
        &t,
        &t.finop,
        "Acme Steel Private Limited",
        Some("29aaacn1234f1zt"),
    )
    .await;
    let (_, got) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, &format!("/vendors/{id}")),
        None,
    )
    .await;
    assert_eq!(got["gstin"], GSTIN);
    assert_eq!(
        got["gstin_status"], "format_validated",
        "a checksum is not verification"
    );
    assert_eq!(got["onboarding_status"], "pending");

    // duplicates: GSTIN is a hard conflict; a same-name vendor needs explicit confirmation
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, "/vendors"),
        Some(json!({"legal_name": "Other Name", "gstin": GSTIN})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, "/vendors"),
        Some(json!({"legal_name": "ACME STEEL PVT. LTD."})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "similar legal names are not silently merged or duplicated"
    );
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, "/vendors"),
        Some(json!({"legal_name": "ACME STEEL PVT. LTD.", "confirm_not_duplicate": true})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, r) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, "/vendors"),
        Some(json!({"legal_name": "Bad GSTIN Co", "gstin": "29AAACN1234F1ZA"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, "/vendors"),
        Some(json!({"legal_name": "X Co", "role": "owner"})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unknown fields are rejected"
    );

    // optimistic concurrency on update
    let (s, u) = call(
        &app,
        &t.finop,
        Method::PATCH,
        &v(&t, &format!("/vendors/{id}")),
        Some(json!({"row_version": 1, "display_name": "Acme Steel"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{u}");
    assert_eq!(u["row_version"], 2);
    let (s, _) = call(
        &app,
        &t.finop,
        Method::PATCH,
        &v(&t, &format!("/vendors/{id}")),
        Some(json!({"row_version": 1, "notes": "late"})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // search, filter, pagination, summary from real rows
    let (_, list) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, "/vendors?q=acme&limit=1"),
        None,
    )
    .await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["vendors"].as_array().unwrap().len(), 1);
    let (_, list) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, "/vendors?q=100%25"),
        None,
    )
    .await;
    assert_eq!(list["total"], 0, "LIKE wildcards are escaped");
    let (s, _) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, "/vendors?status=bogus"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, list) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, "/vendors?verification=needs_verification"),
        None,
    )
    .await;
    assert_eq!(list["total"], 2);

    // status: suspend (either duty) needs a reason; lifting a suspension needs the verifier duty
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{id}/status")),
        Some(json!({"status": "suspended", "row_version": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{id}/status")),
        Some(json!({"status": "suspended", "reason": "Disputed invoice", "row_version": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{id}/status")),
        Some(json!({"status": "active", "row_version": 3})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(
        &app,
        &t.approver,
        Method::POST,
        &v(&t, &format!("/vendors/{id}/status")),
        Some(json!({"status": "active", "row_version": 3})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, sum) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, "/vendor-summary"),
        None,
    )
    .await;
    assert_eq!(sum["total_vendors"], 2);
    assert_eq!(sum["active_vendors"], 2);
    assert_eq!(sum["pending_onboarding"], 2);

    // onboarding: four-eyes
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, &format!("/vendors/{id}/onboarding/complete")),
        Some(json!({"method": "in_person", "row_version": 4})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "owner did not create this vendor");
    let (_, act) = call(
        &app,
        &t.finop,
        Method::GET,
        &v(&t, &format!("/vendors/{id}/activity")),
        None,
    )
    .await;
    let actions: Vec<&str> = act["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    for a in [
        "vendor.created",
        "vendor.updated",
        "vendor.status_changed",
        "vendor.onboarding_completed",
    ] {
        assert!(actions.contains(&a), "{a} missing from {actions:?}");
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn roles_contacts_and_domains() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "Role Test Industries").await;
    // create vendor: owner, admin, finance_operator yes; approver_auditor no
    for (c, ok) in [
        (&t.owner, true),
        (&t.admin, true),
        (&t.finop, true),
        (&t.approver, false),
    ] {
        let (s, _) = call(
            &app,
            c,
            Method::POST,
            &v(&t, "/vendors"),
            Some(json!({"legal_name": format!("Role Vendor {}", c.email)})),
        )
        .await;
        assert_eq!(s == StatusCode::CREATED, ok, "{}", c.email);
    }
    let vid = create_vendor(&app, &t, &t.finop, "Domain Test Supplies", None).await;
    // domain normalisation and refusal of public mail domains / suffixes
    let (s, d) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/domains")),
        Some(json!({"domain": " Bücher.Example. "})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{d}");
    assert_eq!(d["domain"], "xn--bcher-kva.example");
    assert_eq!(d["verification_status"], "unverified");
    for bad in ["gmail.com", "co.in", "https://x.example/a", "localhost"] {
        let (s, _) = call(
            &app,
            &t.finop,
            Method::POST,
            &v(&t, &format!("/vendors/{vid}/domains")),
            Some(json!({"domain": bad})),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/domains")),
        Some(json!({"domain": "xn--bcher-kva.example"})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "same normalised domain");
    let did = d["id"].as_str().unwrap();
    let verify_uri = v(&t, &format!("/vendors/{vid}/domains/{did}/verify"));
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &verify_uri,
        Some(json!({"method": "in_person"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "finance_operator cannot verify");
    let (s, _) = call(
        &app,
        &t.approver,
        Method::POST,
        &verify_uri,
        Some(json!({"method": "telepathy"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, r) = call(
        &app,
        &t.approver,
        Method::POST,
        &verify_uri,
        Some(json!({"method": "in_person"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["verified_by_name"], "Approver");
    // the creator of a record can never verify it, even with the verifier duty
    let (_, d2) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/domains")),
        Some(json!({"domain": "mail.domaintest.example"})),
    )
    .await;
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(
            &t,
            &format!(
                "/vendors/{vid}/domains/{}/verify",
                d2["id"].as_str().unwrap()
            ),
        ),
        Some(json!({"method": "in_person"})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // revoke (protective, either duty) keeps the record with history
    let (s, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/domains/{did}/status")),
        Some(json!({"status": "revoked", "reason": "Vendor moved domains"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["verification_status"], "revoked");
    let (_, ev) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, &format!("/vendors/{vid}/verification-events")),
        None,
    )
    .await;
    let acts: Vec<&str> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert!(
        acts.contains(&"verified") && acts.contains(&"revoked"),
        "{acts:?}"
    );
    // contacts
    let (s, c) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/contacts")),
        Some(json!({"kind": "email", "value": "Ravi <Ravi@DomainTest.Example>"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{c}");
    assert_eq!(c["normalized_value"], "ravi@domaintest.example");
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/contacts")),
        Some(json!({"kind": "fax", "value": "1"})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    // every role can view
    for c in [&t.owner, &t.admin, &t.finop, &t.approver] {
        let (s, _) = call(
            &app,
            c,
            Method::GET,
            &v(&t, &format!("/vendors/{vid}/contacts")),
            None,
        )
        .await;
        assert_eq!(s, StatusCode::OK);
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn payment_change_maker_checker_versioning_and_audit() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "Maker Checker Foods").await;
    let (vid, contact) = verified_vendor(&app, &t, "Acme Steel Private Limited").await;

    // 1. first method also goes through a change request; it starts pending
    let (s, r) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["status"], "verification_pending");
    assert_eq!(r["proposed"]["status"], "pending_verification");
    assert_eq!(r["proposed"]["display_masked"], "XXXXXXXX3333");
    assert!(
        !r.to_string().contains(ACCOUNT_1),
        "never return full account numbers"
    );
    let rid = r["id"].as_str().unwrap().to_owned();
    assert!(
        by_status(&methods(&app, &t, &vid).await, "active").is_empty(),
        "pending is not usable"
    );
    let (s, _) = request_change(&app, &t, &t.admin, &vid, ACCOUNT_3, None).await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "one open payment change per vendor"
    );

    // 2. verification: role, read-back mismatch, success
    let (s, _) = verify(&app, &t, &t.finop, &rid, &contact, ACCOUNT_1, 1).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "finance_operator cannot verify");
    let (s, r) = verify(&app, &t, &t.approver, &rid, &contact, "111122220000", 1).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert!(r.to_string().contains("mismatch"));
    let (s, _) = call(
        &app,
        &t.approver,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid}/approve")),
        Some(json!({"row_version": 1})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "approval requires a recorded verification"
    );
    let (s, r) = verify(&app, &t, &t.approver, &rid, &contact, "1111 2222 3333", 1).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["status"], "awaiting_approval");
    assert_eq!(r["details_confirmed"], true);
    assert_eq!(
        r["viewer"]["can_approve"], false,
        "the verifier cannot approve"
    );

    // 3. approval: verifier, stale version, success, replay
    let approve = v(&t, &format!("/payment-change-requests/{rid}/approve"));
    let (s, _) = call(
        &app,
        &t.approver,
        Method::POST,
        &approve,
        Some(json!({"row_version": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "verifier cannot approve");
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &approve,
        Some(json!({"row_version": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "stale row_version");
    let (s, r) = call(
        &app,
        &t.owner,
        Method::POST,
        &approve,
        Some(json!({"row_version": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["status"], "approved");
    assert_eq!(r["proposed"]["status"], "active");
    assert!(
        r["disclaimer"]
            .as_str()
            .unwrap()
            .contains("does not contact banks")
    );
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &approve,
        Some(json!({"row_version": 3})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT, "replayed approval is rejected");
    let m1 = by_status(&methods(&app, &t, &vid).await, "active")[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 4. replacement: previous stays active while pending; requester with verifier duty cannot self-verify/approve
    let (s, r) = request_change(&app, &t, &t.owner, &vid, ACCOUNT_2, Some(&m1)).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let rid2 = r["id"].as_str().unwrap().to_owned();
    assert_eq!(r["previous"]["id"], m1.as_str());
    assert_eq!(r["proposed"]["version"], 2);
    let ms = methods(&app, &t, &vid).await;
    assert_eq!(by_status(&ms, "active").len(), 1);
    assert_eq!(
        by_status(&ms, "active")[0]["id"],
        m1.as_str(),
        "old method remains active"
    );
    let (s, _) = verify(&app, &t, &t.owner, &rid2, &contact, ACCOUNT_2, 1).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "requester cannot verify own change"
    );
    // a contact verified AFTER the request cannot verify it
    let (_, c2) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/contacts")),
        Some(json!({"kind": "phone", "value": "+919812345678"})),
    )
    .await;
    let c2 = c2["id"].as_str().unwrap().to_owned();
    call(
        &app,
        &t.admin,
        Method::POST,
        &v(&t, &format!("/vendors/{vid}/contacts/{c2}/verify")),
        Some(json!({"method": "video_call"})),
    )
    .await;
    let (s, r) = verify(&app, &t, &t.approver, &rid2, &c2, ACCOUNT_2, 1).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert!(r.to_string().contains("untrusted_channel"));
    // rejection leaves the active method untouched
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid2}/reject")),
        Some(json!({"reason": "self", "row_version": 1})),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "requester cannot reject; they cancel"
    );
    let (s, r) = call(&app, &t.approver, Method::POST, &v(&t, &format!("/payment-change-requests/{rid2}/reject")), Some(json!({"reason": "Vendor denied sending this request on a call-back", "row_version": 1}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["proposed"]["status"], "rejected");
    let ms = methods(&app, &t, &vid).await;
    assert_eq!(by_status(&ms, "active")[0]["id"], m1.as_str());

    // 5. resubmitting rejected details is flagged; concurrent approvals are safe
    let (s, r) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_2, Some(&m1)).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert!(
        r["warnings"]
            .to_string()
            .contains("matches_previously_rejected_details")
    );
    let rid3 = r["id"].as_str().unwrap().to_owned();
    let (s, _) = verify(&app, &t, &t.approver, &rid3, &contact, ACCOUNT_2, 1).await;
    assert_eq!(s, StatusCode::OK);
    let a3 = v(&t, &format!("/payment-change-requests/{rid3}/approve"));
    let (r1, r2) = tokio::join!(
        app.as_client(&t.owner, Method::POST, &a3, Some(json!({"row_version": 2}))),
        app.as_client(&t.admin, Method::POST, &a3, Some(json!({"row_version": 2}))),
    );
    let mut statuses = [r1.status, r2.status];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CONFLICT],
        "exactly one approval wins"
    );
    let ms = methods(&app, &t, &vid).await;
    let active = by_status(&ms, "active");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["display_masked"], "XXXXXXXX7777");
    assert_eq!(active[0]["version"], 3);
    let old = ms.iter().find(|m| m["id"] == m1.as_str()).unwrap();
    assert_eq!(
        old["status"], "superseded",
        "old version preserved as history"
    );
    assert!(old["superseded_at"].is_string());
    assert_eq!(ms.len(), 3, "v1 superseded, v2 rejected, v3 active");

    // 6. storage: ciphertext only; nonce unique; audit trail without account numbers
    let mig = migrator_pool().await;
    let mut tx = mig.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.current_business_id', $1, true)")
        .bind(&t.business)
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<(Vec<u8>, Vec<u8>, i16)> = sqlx::query_as(
        "SELECT secret_ciphertext, secret_nonce, secret_key_version FROM vendor_payment_methods WHERE vendor_id = $1::uuid")
        .bind(&vid).fetch_all(&mut *tx).await.unwrap();
    drop(tx);
    assert_eq!(rows.len(), 3);
    for (ct, _, kv) in &rows {
        for a in [ACCOUNT_1, ACCOUNT_2] {
            assert!(
                !ct.windows(a.len()).any(|w| w == a.as_bytes()),
                "plaintext in ciphertext column"
            );
        }
        assert_eq!(*kv, 1);
    }
    assert!(
        rows[0].1 != rows[1].1 && rows[1].1 != rows[2].1,
        "nonces differ"
    );
    let logs = app
        .as_client(
            &t.owner,
            Method::GET,
            &format!("/api/v1/businesses/{}/audit-logs", t.business),
            None,
        )
        .await
        .json
        .to_string();
    for a in [
        "vendor.payment_change_requested",
        "vendor.payment_change_verified",
        "vendor.payment_change_approved",
        "vendor.payment_change_rejected",
        "vendor.payment_change_confirmation_mismatch",
    ] {
        assert!(logs.contains(a), "{a} missing");
    }
    for secret in [ACCOUNT_1, ACCOUNT_2, "XXXXXXXX3333"] {
        assert!(!logs.contains(secret), "audit log contains {secret}");
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cancel_expiry_and_missing_keys() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "Expiry Test Mills").await;
    let (vid, contact) = verified_vendor(&app, &t, "Expiry Vendor Limited").await;
    let (_, r) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    let rid = r["id"].as_str().unwrap().to_owned();
    let (s, _) = call(
        &app,
        &t.admin,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid}/cancel")),
        Some(json!({"reason": "not mine", "row_version": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "only the requester cancels");
    let (s, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid}/cancel")),
        Some(json!({"reason": "Entered by mistake", "row_version": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["proposed"]["status"], "cancelled");

    // expiry: age the request (trigger disabled only inside this transaction)
    let (_, r) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_2, None).await;
    let rid = r["id"].as_str().unwrap().to_owned();
    let mig = migrator_pool().await;
    let mut tx = mig.begin().await.unwrap();
    // FORCE RLS binds the table owner too: set the business context first.
    sqlx::query("SELECT set_config('app.current_business_id', $1, true)")
        .bind(&t.business)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE vendor_payment_change_requests DISABLE TRIGGER vpcr_guard")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE vendor_payment_change_requests SET requested_at = now() - interval '20 days', expires_at = now() - interval '6 days' WHERE id = $1::uuid")
        .bind(&rid).execute(&mut *tx).await.unwrap();
    sqlx::query("ALTER TABLE vendor_payment_change_requests ENABLE TRIGGER vpcr_guard")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (_, got) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, &format!("/payment-change-requests/{rid}")),
        None,
    )
    .await;
    assert_eq!(got["status"], "expired", "effective status");
    let (s, _) = verify(&app, &t, &t.approver, &rid, &contact, ACCOUNT_2, 1).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (_, got) = call(
        &app,
        &t.approver,
        Method::GET,
        &v(&t, &format!("/payment-change-requests/{rid}")),
        None,
    )
    .await;
    assert_eq!(got["proposed"]["status"], "cancelled");

    // without encryption keys, payment methods are unavailable (never stored unencrypted)
    let no_keys = app_with(false, None, None).await;
    let (s, _) = request_change(&no_keys, &t, &t.finop, &vid, ACCOUNT_3, None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn payment_history_records_corrections_and_duplicates() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "History Test Exports").await;
    let (vid, contact) = verified_vendor(&app, &t, "History Vendor Limited").await;
    let base = v(&t, &format!("/vendors/{vid}/payment-records"));
    let rec = json!({"amount_minor": 12_500_050, "paid_on": "2026-10-01", "invoice_reference": "INV/2026-001",
                     "transaction_reference": "UTR998877665544", "payment_status": "completed"});
    let (s, _) = call(&app, &t.approver, Method::POST, &base, Some(rec.clone())).await;
    assert_eq!(
        s,
        StatusCode::FORBIDDEN,
        "approver_auditor cannot record payments"
    );
    let (s, r) = call(&app, &t.finop, Method::POST, &base, Some(rec.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let p = &r["payment_record"];
    assert_eq!(p["transaction_reference_masked"], "XXXXXXXXXXX5544");
    assert_eq!(p["verification_status"], "unverified");
    assert_eq!(p["source"], "user_entered");
    let pid = p["id"].as_str().unwrap().to_owned();
    let mut dup = rec.clone();
    dup["invoice_reference"] = json!("inv 2026 001");
    let (s, _) = call(&app, &t.finop, Method::POST, &base, Some(dup.clone())).await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "duplicate invoice reference detected"
    );
    dup["confirm_duplicate_invoice"] = json!(true);
    let (s, r) = call(&app, &t.finop, Method::POST, &base, Some(dup)).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        r["duplicate_invoice_record_ids"].as_array().unwrap().len(),
        1
    );
    for bad in [
        json!({"amount_minor": -5, "paid_on": "2026-10-01", "payment_status": "completed"}),
        json!({"amount_minor": 100, "paid_on": "2099-01-01", "payment_status": "completed"}),
        json!({"amount_minor": 1.5, "paid_on": "2026-10-01", "payment_status": "completed"}),
    ] {
        let (s, _) = call(&app, &t.finop, Method::POST, &base, Some(bad)).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // a pending (unapproved) method cannot be referenced
    let (_, cr) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    let pending = cr["proposed"]["id"].as_str().unwrap();
    let mut withm = rec.clone();
    withm["invoice_reference"] = json!("INV-9");
    withm["payment_method_id"] = json!(pending);
    let (s, _) = call(&app, &t.finop, Method::POST, &base, Some(withm)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let _ = contact;
    // verification: not by the creator
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &format!("{base}/{pid}/verify"),
        Some(json!({})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "owner did not record it");
    // correcting a VERIFIED record needs the verifier duty; the original is preserved
    let corr = json!({"correction_reason": "Amount keyed incorrectly", "record": {"amount_minor": 12_000_000, "paid_on": "2026-10-01",
                      "invoice_reference": "INV/2026-001", "payment_status": "completed", "confirm_duplicate_invoice": true}});
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &format!("{base}/{pid}/correct"),
        Some(corr.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, r) = call(
        &app,
        &t.admin,
        Method::POST,
        &format!("{base}/{pid}/correct"),
        Some(corr.clone()),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["payment_record"]["corrects_id"], pid.as_str());
    let (s, _) = call(
        &app,
        &t.admin,
        Method::POST,
        &format!("{base}/{pid}/correct"),
        Some(corr),
    )
    .await;
    assert_eq!(
        s,
        StatusCode::CONFLICT,
        "a corrected record cannot be corrected again"
    );
    let (_, list) = call(&app, &t.approver, Method::GET, &base, None).await;
    assert_eq!(
        list["payment_records"].as_array().unwrap().len(),
        2,
        "current only"
    );
    let (_, list) = call(
        &app,
        &t.approver,
        Method::GET,
        &format!("{base}?include_history=true&invoice=INV-2026-001"),
        None,
    )
    .await;
    let recs = list["payment_records"].as_array().unwrap();
    assert_eq!(recs.len(), 3);
    assert!(recs.iter().any(|r| r["record_status"] == "corrected"));
    assert!(
        list["provenance"]
            .as_str()
            .unwrap()
            .contains("Not confirmed by any bank")
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cross_business_access_fails_safely() {
    let app = app_with(true, None, None).await;
    let t = team(&app, "Isolation A Pvt Ltd").await;
    let (vid, _) = verified_vendor(&app, &t, "Isolated Vendor Limited").await;
    let (_, r) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    let rid = r["id"].as_str().unwrap().to_owned();
    let other = app.register("Outsider", Some("Isolation B Pvt Ltd")).await;
    let other_b = first_business_id(
        &app.as_client(&other, Method::GET, "/api/v1/auth/me", None)
            .await,
    );
    // outsider using A's business id: 404 (membership)
    for uri in [
        format!("/vendors/{vid}"),
        format!("/vendors/{vid}/payment-methods"),
        format!("/payment-change-requests/{rid}"),
        "/vendors".into(),
    ] {
        let (s, _) = call(&app, &other, Method::GET, &v(&t, &uri), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri}");
    }
    // outsider using THEIR business id with A's resource ids: 404 (RLS), never 403
    let ob = |rest: &str| format!("/api/v1/businesses/{other_b}{rest}");
    for uri in [
        ob(&format!("/vendors/{vid}")),
        ob(&format!("/vendors/{vid}/contacts")),
        ob(&format!("/payment-change-requests/{rid}")),
        ob(&format!("/vendors/{vid}/payment-records")),
    ] {
        let (s, _) = call(&app, &other, Method::GET, &uri, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri}");
    }
    let (s, _) = call(
        &app,
        &other,
        Method::POST,
        &ob(&format!("/payment-change-requests/{rid}/approve")),
        Some(json!({"row_version": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(
        &app,
        &other,
        Method::POST,
        &ob(&format!("/vendors/{vid}/domains")),
        Some(json!({"domain": "x.example"})),
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, list) = call(&app, &other, Method::GET, &ob("/vendors"), None).await;
    assert_eq!(list["total"], 0);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn message_check_compares_with_verified_vendor_records() {
    let app = app_with(
        true,
        Some(bec_worker("general_business_communication").await),
        None,
    )
    .await;
    let t = team(&app, "Context Test Garments").await;
    let (vid, contact) = verified_vendor(&app, &t, "Acme Steel Private Limited").await;
    let uri = v(&t, "/advisory/message");
    let ask = |from: &str, body: String, vendor: Option<&str>| json!({"from_address": from, "subject": "Payment details", "body": body, "vendor_id": vendor});

    // no approved method yet: cannot compare
    let (s, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask(
            "ravi@acmesteel.example",
            format!("Pay to A/c {ACCOUNT_1} IFSC TEST0123456"),
            None,
        )),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let bc = &r["business_context"];
    assert_eq!(bc["status"], "evaluated");
    assert_eq!(bc["vendor"]["id"], vid.as_str());
    assert!(
        bc["findings"]
            .to_string()
            .contains("payment_method_history_unavailable")
    );

    // approve ACCOUNT_1
    let (_, cr) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    let rid = cr["id"].as_str().unwrap();
    verify(&app, &t, &t.approver, rid, &contact, ACCOUNT_1, 1).await;
    let (s, _) = call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid}/approve")),
        Some(json!({"row_version": 2})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    // lookalike domain + different account: requires verification, model output irrelevant
    let (_, r) = call(&app, &t.finop, Method::POST, &uri, Some(ask("accounts@acmesteel-payments.example",
        format!("We have changed our bank. New account A/c {ACCOUNT_2} IFSC TEST0999999. Please pay invoice INV-55 today."), None))).await;
    let bc = &r["business_context"];
    assert_eq!(bc["outcome"], "requires_verification", "{bc}");
    let f = bc["findings"].to_string();
    for code in [
        "sender_domain_mismatch",
        "payment_detail_change_detected",
        "proposed_beneficiary_unverified",
        "model_did_not_flag_change",
    ] {
        assert!(f.contains(code), "{code} missing: {f}");
    }
    assert!(bc["summary"].as_str().unwrap().starts_with("Requires verification. The payment instructions differ from the vendor's currently approved payment method"));
    assert_eq!(r["risk_assessment"]["status"], "rules_only");
    assert_eq!(r["risk_assessment"]["outcome"], "requires_verification");
    assert_eq!(r["model_advisory"]["authoritative"], false);
    let whole = r.to_string();
    assert!(
        !whole.contains(ACCOUNT_2) && !whole.contains(ACCOUNT_1),
        "no full account numbers in responses"
    );
    // the model finding never requires verification by itself
    let mf = bc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["source"] == "model")
        .unwrap();
    assert_eq!(mf["requires_human_verification"], false);

    // verified domain + approved account: no discrepancy (and no claim of safety)
    let (_, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask(
            "ravi@acmesteel.example",
            format!("Invoice attached. Pay to A/c {ACCOUNT_1} IFSC TEST0123456"),
            None,
        )),
    )
    .await;
    let bc = &r["business_context"];
    assert_eq!(bc["outcome"], "no_discrepancy_found", "{bc}");
    assert!(bc["summary"].as_str().unwrap().contains("does not prove"));

    // explicit vendor selection; another business's vendor id is rejected without leaking
    let (_, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask("someone@unrelated.example", "Hello".into(), Some(&vid))),
    )
    .await;
    assert_eq!(
        r["business_context"]["vendor"]["match_basis"][0],
        "selected_by_user"
    );
    let other = team(&app, "Context Other Co").await;
    let (ovid, _) = verified_vendor(&app, &other, "Other Vendor Limited").await;
    let (s, _) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask("a@b.example", "Hello".into(), Some(&ovid))),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask("x@nobody.example", "Hello there".into(), None)),
    )
    .await;
    assert_eq!(r["business_context"]["outcome"], "insufficient_context");

    // a pending change request is reported as not approved
    let m1 = by_status(&methods(&app, &t, &vid).await, "active")[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    request_change(&app, &t, &t.finop, &vid, ACCOUNT_3, Some(&m1)).await;
    let (_, r) = call(
        &app,
        &t.finop,
        Method::POST,
        &uri,
        Some(ask(
            "ravi@acmesteel.example",
            format!("Use A/c {ACCOUNT_3}"),
            None,
        )),
    )
    .await;
    assert!(
        r["business_context"]["findings"]
            .to_string()
            .contains("payment_method_pending_approval")
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn uploaded_evidence_compares_masked_ocr_fields_with_records() {
    let app = app_with(
        true,
        Some(bec_worker("invoice_submission").await),
        Some(doc_worker("7777").await),
    )
    .await;
    let t = team(&app, "Evidence Context Works").await;
    let (vid, contact) = verified_vendor(&app, &t, "Acme Steel Private Limited").await;
    let (_, cr) = request_change(&app, &t, &t.finop, &vid, ACCOUNT_1, None).await;
    let rid = cr["id"].as_str().unwrap();
    verify(&app, &t, &t.approver, rid, &contact, ACCOUNT_1, 1).await;
    call(
        &app,
        &t.owner,
        Method::POST,
        &v(&t, &format!("/payment-change-requests/{rid}/approve")),
        Some(json!({"row_version": 2})),
    )
    .await;
    // record a prior payment for the same invoice
    call(&app, &t.finop, Method::POST, &v(&t, &format!("/vendors/{vid}/payment-records")),
        Some(json!({"amount_minor": 5_000_000, "paid_on": "2026-11-01", "invoice_reference": "INV-2026-0042", "payment_status": "completed"}))).await;

    let boundary = "netraBOUNDARY";
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"vendor_id\"\r\n\r\n{vid}\r\n"
    )
    .into_bytes();
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"invoice.pdf\"\r\nContent-Type: application/pdf\r\n\r\n").as_bytes());
    body.extend(b"%PDF-1.7 synthetic test fixture invoice");
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let req = Request::builder()
        .method(Method::POST)
        .uri(v(&t, "/advisory/evidence"))
        .header(header::COOKIE, &t.finop.cookie)
        .header("x-csrf-token", &t.finop.csrf)
        .header(header::ORIGIN, ORIGIN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let r: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bc = &r["business_context"];
    assert_eq!(bc["outcome"], "requires_verification", "{bc}");
    let f = bc["findings"].to_string();
    for code in [
        "payment_detail_change_detected",
        "critical_fields_need_manual_confirmation",
        "duplicate_invoice_reference",
    ] {
        assert!(f.contains(code), "{code} missing: {f}");
    }
    let proposed = bc["proposed_payment_details"].as_array().unwrap();
    let acct = proposed
        .iter()
        .find(|p| p["kind"] == "bank_account")
        .unwrap();
    assert_eq!(acct["display"], "XXXXXXXX7777");
    assert_eq!(acct["needs_manual_confirmation"], true);
    assert_eq!(acct["source"], "field_candidate");
    assert!(bc["findings"].as_array().unwrap().iter().any(|f| {
        f["evidence_ref"]
            .as_str()
            .is_some_and(|e| e.starts_with("evidence:"))
    }));
}
