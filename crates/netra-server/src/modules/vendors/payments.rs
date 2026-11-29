//! Versioned, encrypted vendor payment methods and the maker-checker change workflow.
//!
//! Every payment method, including a vendor's first, enters through a change request:
//!
//! ```text
//!  create (ManageVendors) ──► verification_pending ──verify──► awaiting_approval ──approve──► approved
//!                                  │      (VerifyVendorChanges,       │   (VerifyVendorChanges,
//!                                  │       ≠ requester, via a contact │    ≠ requester, ≠ verifier)
//!                                  │       verified BEFORE the request│
//!                                  │       + details read back)       │
//!                                  └──── reject / cancel / expire ◄───┘
//! ```
//!
//! - The proposed method is stored `pending_verification`; the current verified method stays
//!   `active` until the approval transaction commits, which supersedes it and activates the new
//!   version atomically (row locks + `row_version` + partial unique indexes).
//! - Account numbers / UPI IDs are AES-256-GCM encrypted (crate::crypto) and fingerprinted with a
//!   separate HMAC key. API responses carry only masked values; decryption happens only inside the
//!   verification (read-back comparison) and approval (integrity check) flows.
//! - NETRA records employees' attestations. It never contacts a bank and never claims an account was
//!   externally verified.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::normalise as norm;
use super::routes::{begin, record, verification_event};
use super::{
    CHANGE_REQUEST_TTL_DAYS, map_db, opt_text, require_any, sha256_field, vault, vendor_status,
};
use crate::crypto::{FieldVault, Sealed, fingerprints_equal, payment_method_aad};
use crate::error::{ApiError, FieldError};
use crate::extract::{ApiJson, ApiQuery, PathIds};
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::{self, Permission};
use crate::modules::businesses::BusinessScope;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-methods",
            get(list_methods),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-methods/{method_id}/revoke",
            post(revoke_method),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-change-requests",
            get(list_vendor_requests).post(create_request),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests",
            get(list_business_requests),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests/{request_id}",
            get(get_request),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests/{request_id}/verify",
            post(verify_request),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests/{request_id}/approve",
            post(approve_request),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests/{request_id}/reject",
            post(reject_request),
        )
        .route(
            "/businesses/{business_id}/payment-change-requests/{request_id}/cancel",
            post(cancel_request),
        )
}

pub const REQUEST_CHANNELS: [&str; 7] = [
    "email",
    "phone",
    "letter",
    "in_person",
    "messaging_app",
    "vendor_portal",
    "other",
];
pub const CHANGE_VERIFICATION_METHODS: [&str; 4] = [
    "callback_known_number",
    "verified_email_thread",
    "in_person",
    "video_call",
];

// ------------------------------------------------------------------------------------------ views

/// A payment-method version. Never contains the account number, UPI ID, ciphertext or fingerprint.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MethodView {
    pub id: Uuid,
    pub vendor_id: Uuid,
    pub lineage_id: Uuid,
    pub version: i32,
    pub supersedes_id: Option<Uuid>,
    pub method_type: String,
    pub purpose: String,
    pub is_primary: bool,
    pub status: String,
    pub beneficiary_name: String,
    pub bank_name: Option<String>,
    pub ifsc: Option<String>,
    /// e.g. `XXXXXXXX9012` or `ra****@okbank`.
    pub display_masked: String,
    pub created_by: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub verified_by: Option<Uuid>,
    pub verified_by_name: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub approved_by: Option<Uuid>,
    pub approved_by_name: Option<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub effective_at: Option<DateTime<Utc>>,
    pub superseded_at: Option<DateTime<Utc>>,
    pub status_reason: Option<String>,
    pub evidence_sha256: Option<String>,
}

const METHOD_SELECT: &str = "SELECT m.id, m.vendor_id, m.lineage_id, m.version, m.supersedes_id, m.method_type, m.purpose,
        m.is_primary, m.status, m.beneficiary_name, m.bank_name, m.ifsc, m.display_masked, m.created_by,
        cb.name AS created_by_name, m.created_at, m.verified_by, vb.name AS verified_by_name, m.verified_at,
        m.approved_by, ab.name AS approved_by_name, m.approved_at, m.effective_at, m.superseded_at,
        m.status_reason, m.evidence_sha256
   FROM vendor_payment_methods m
   JOIN users cb ON cb.id = m.created_by
   LEFT JOIN users vb ON vb.id = m.verified_by
   LEFT JOIN users ab ON ab.id = m.approved_by";

async fn fetch_methods(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Option<Uuid>,
    ids: Option<&[Uuid]>,
) -> Result<Vec<MethodView>, ApiError> {
    Ok(sqlx::query_as::<_, MethodView>(sqlx::AssertSqlSafe(format!(
        "{METHOD_SELECT} WHERE m.business_id = $1 AND ($2::uuid IS NULL OR m.vendor_id = $2)
            AND ($3::uuid[] IS NULL OR m.id = ANY($3))
          ORDER BY (m.status = 'active') DESC, m.lineage_id, m.version DESC"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct RequestRow {
    id: Uuid,
    vendor_id: Uuid,
    vendor_display_name: String,
    change_type: String,
    /// Effective status (an open request past `expires_at` reads as `expired`).
    status: String,
    reason: String,
    request_channel: String,
    evidence_sha256: Option<String>,
    evidence_note: Option<String>,
    requested_by: Uuid,
    requested_by_name: String,
    requested_at: DateTime<Utc>,
    verified_by: Option<Uuid>,
    verified_by_name: Option<String>,
    verified_at: Option<DateTime<Utc>>,
    verification_method: Option<String>,
    verification_contact_id: Option<Uuid>,
    verification_contact_label: Option<String>,
    verification_notes: Option<String>,
    details_confirmed: bool,
    decided_by: Option<Uuid>,
    decided_by_name: Option<String>,
    decided_at: Option<DateTime<Utc>>,
    decision_reason: Option<String>,
    expires_at: DateTime<Utc>,
    row_version: i32,
    proposed_payment_method_id: Uuid,
    previous_payment_method_id: Option<Uuid>,
}

/// What the current viewer may do with a request (the server re-checks on every action).
#[derive(Debug, Serialize)]
struct ViewerActions {
    can_verify: bool,
    can_approve: bool,
    can_reject: bool,
    can_cancel: bool,
    /// Why the viewer cannot approve/verify, when relevant.
    note: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct ChangeRequestView {
    #[serde(flatten)]
    row: RequestRow,
    proposed: Option<MethodView>,
    previous: Option<MethodView>,
    viewer: ViewerActions,
    /// Approval records an employee's attestation; it is not a bank's confirmation.
    disclaimer: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<&'static str>,
}

const DISCLAIMER: &str = "Approval records that authorised people in your business verified this change through a previously trusted channel. NETRA does not contact banks and has not confirmed who owns this account.";

const REQUEST_SELECT: &str = "SELECT r.id, r.vendor_id, v.display_name AS vendor_display_name, r.change_type,
        CASE WHEN r.status IN ('verification_pending', 'awaiting_approval') AND r.expires_at <= now()
             THEN 'expired' ELSE r.status END AS status,
        r.reason, r.request_channel, r.evidence_sha256, r.evidence_note, r.requested_by,
        rb.name AS requested_by_name, r.requested_at, r.verified_by, vb.name AS verified_by_name, r.verified_at,
        r.verification_method, r.verification_contact_id,
        CASE WHEN c.id IS NULL THEN NULL ELSE coalesce(c.contact_name || ' — ', '') || c.value END
            AS verification_contact_label,
        r.verification_notes, r.details_confirmed, r.decided_by, db.name AS decided_by_name, r.decided_at,
        r.decision_reason, r.expires_at, r.row_version, r.proposed_payment_method_id, r.previous_payment_method_id
   FROM vendor_payment_change_requests r
   JOIN vendors v ON v.business_id = r.business_id AND v.id = r.vendor_id
   JOIN users rb ON rb.id = r.requested_by
   LEFT JOIN users vb ON vb.id = r.verified_by
   LEFT JOIN users db ON db.id = r.decided_by
   LEFT JOIN vendor_contacts c ON c.business_id = r.business_id AND c.id = r.verification_contact_id";

fn viewer(scope: &BusinessScope, r: &RequestRow) -> ViewerActions {
    let verifier_role = rbac::allows(scope.role, Permission::VerifyVendorChanges);
    let me = scope.user_id;
    let open = r.status == "verification_pending" || r.status == "awaiting_approval";
    let is_requester = r.requested_by == me;
    let is_verifier = r.verified_by == Some(me);
    let note = if !open {
        None
    } else if is_requester {
        Some("You requested this change, so other authorised people must verify and approve it.")
    } else if !verifier_role {
        Some("Your role cannot verify or approve payment changes.")
    } else if r.status == "awaiting_approval" && is_verifier {
        Some("You recorded the verification, so a different authorised person must approve it.")
    } else {
        None
    };
    ViewerActions {
        can_verify: r.status == "verification_pending" && verifier_role && !is_requester,
        can_approve: r.status == "awaiting_approval"
            && verifier_role
            && !is_requester
            && !is_verifier,
        can_reject: open && verifier_role && !is_requester,
        can_cancel: open && is_requester,
        note,
    }
}

async fn build_views(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    rows: Vec<RequestRow>,
) -> Result<Vec<ChangeRequestView>, ApiError> {
    let ids: Vec<Uuid> = rows
        .iter()
        .flat_map(|r| {
            [
                Some(r.proposed_payment_method_id),
                r.previous_payment_method_id,
            ]
        })
        .flatten()
        .collect();
    let methods = if ids.is_empty() {
        Vec::new()
    } else {
        fetch_methods(conn, scope.business_id, None, Some(&ids)).await?
    };
    let find = |id: Option<Uuid>| id.and_then(|id| methods.iter().find(|m| m.id == id).cloned());
    Ok(rows
        .into_iter()
        .map(|row| ChangeRequestView {
            proposed: find(Some(row.proposed_payment_method_id)),
            previous: find(row.previous_payment_method_id),
            viewer: viewer(scope, &row),
            disclaimer: DISCLAIMER,
            warnings: Vec::new(),
            row,
        })
        .collect())
}

async fn fetch_request_view(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    request_id: Uuid,
) -> Result<ChangeRequestView, ApiError> {
    let row = sqlx::query_as::<_, RequestRow>(sqlx::AssertSqlSafe(format!(
        "{REQUEST_SELECT} WHERE r.business_id = $1 AND r.id = $2"
    )))
    .bind(scope.business_id)
    .bind(request_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)?;
    build_views(conn, scope, vec![row])
        .await?
        .pop()
        .ok_or(ApiError::NotFound)
}

// ---------------------------------------------------------------------------------- list / revoke

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MethodQuery {
    status: Option<String>,
}

async fn list_methods(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiQuery(q): ApiQuery<MethodQuery>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut methods = fetch_methods(&mut tx, scope.business_id, Some(vendor_id), None).await?;
    tx.commit().await?;
    if let Some(s) = q.status.filter(|s| !s.is_empty()) {
        methods.retain(|m| m.status == s);
    }
    Ok(Json(json!({ "payment_methods": methods })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonRequest {
    reason: String,
}

/// Withdraw an active method (protective; either duty). History is kept.
async fn revoke_method(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, method_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(req): ApiJson<ReasonRequest>,
) -> Result<Json<MethodView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    require_any(
        scope.role,
        &[Permission::ManageVendors, Permission::VerifyVendorChanges],
    )?;
    let mut errors = Vec::new();
    let Some(reason) = opt_text(Some(req.reason), "reason", 500, &mut errors) else {
        return Err(ApiError::validation("reason", "required", "Give a reason."));
    };
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let n = sqlx::query(
        "UPDATE vendor_payment_methods SET status = 'revoked', status_reason = $4
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3 AND status = 'active'",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(method_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?
    .rows_affected();
    if n != 1 {
        vendor_status(&mut tx, scope.business_id, vendor_id).await?;
        return Err(ApiError::Conflict(
            "Only an active payment method can be revoked.",
        ));
    }
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        "payment_method",
        method_id,
        "revoked",
        None,
        None,
        None,
        Some(&reason),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_method_revoked",
        "vendor_payment_method",
        method_id,
        vendor_id,
        json!({}),
    )
    .await?;
    let view = fetch_methods(&mut tx, scope.business_id, None, Some(&[method_id]))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestQuery {
    /// `open` (default), `verification_pending`, `awaiting_approval`, `closed` or `all`.
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list_requests(
    state: &AppState,
    session: &AuthSession,
    business_id: Uuid,
    vendor_id: Option<Uuid>,
    q: RequestQuery,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(state, session, business_id, Permission::ViewBusiness).await?;
    if let Some(v) = vendor_id {
        vendor_status(&mut tx, scope.business_id, v).await?;
    }
    let filter = q.status.unwrap_or_else(|| "open".to_owned());
    let clause = match filter.as_str() {
        "open" => {
            "AND r.status IN ('verification_pending', 'awaiting_approval') AND r.expires_at > now()"
        }
        "verification_pending" => "AND r.status = 'verification_pending' AND r.expires_at > now()",
        "awaiting_approval" => "AND r.status = 'awaiting_approval' AND r.expires_at > now()",
        "closed" => {
            "AND (r.status NOT IN ('verification_pending', 'awaiting_approval') OR r.expires_at <= now())"
        }
        "all" => "",
        _ => {
            return Err(ApiError::validation(
                "status",
                "invalid_choice",
                "Use open, verification_pending, awaiting_approval, closed or all.",
            ));
        }
    };
    let page = super::Page {
        limit: q.limit,
        offset: q.offset,
    };
    let rows = sqlx::query_as::<_, RequestRow>(sqlx::AssertSqlSafe(format!(
        "{REQUEST_SELECT} WHERE r.business_id = $1 AND ($2::uuid IS NULL OR r.vendor_id = $2) {clause}
          ORDER BY r.requested_at DESC, r.id DESC LIMIT $3 OFFSET $4"
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(page.limit())
    .bind(page.offset())
    .fetch_all(&mut *tx)
    .await?;
    let views = build_views(&mut tx, &scope, rows).await?;
    tx.commit().await?;
    Ok(Json(
        json!({ "change_requests": views, "limit": page.limit(), "offset": page.offset() }),
    ))
}

async fn list_vendor_requests(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiQuery(q): ApiQuery<RequestQuery>,
) -> Result<Json<Value>, ApiError> {
    list_requests(&state, &session, business_id, Some(vendor_id), q).await
}

async fn list_business_requests(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds(business_id): PathIds<Uuid>,
    ApiQuery(q): ApiQuery<RequestQuery>,
) -> Result<Json<Value>, ApiError> {
    list_requests(&state, &session, business_id, None, q).await
}

async fn get_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, request_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<ChangeRequestView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let view = fetch_request_view(&mut tx, &scope, request_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

// ------------------------------------------------------------------------------------------ create

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateChangeRequest {
    change_type: String,
    previous_payment_method_id: Option<Uuid>,
    method_type: String,
    beneficiary_name: String,
    bank_name: Option<String>,
    ifsc: Option<String>,
    account_number: Option<String>,
    upi_id: Option<String>,
    purpose: Option<String>,
    reason: String,
    request_channel: String,
    evidence_sha256: Option<String>,
    evidence_note: Option<String>,
}

/// Validated proposed method. `secret` is the normalised account number or UPI ID (never logged).
pub(crate) struct ProposedSecret {
    pub method_type: &'static str,
    pub secret: String,
    pub ifsc: Option<String>,
    pub display_masked: String,
    pub account_last4: Option<String>,
    pub account_length: Option<i16>,
    pub upi_handle: Option<String>,
}

impl std::fmt::Debug for ProposedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ProposedSecret({}, {})",
            self.method_type, self.display_masked
        )
    }
}

pub(crate) fn proposed_secret(
    method_type: &str,
    account_number: Option<&str>,
    ifsc: Option<&str>,
    upi_id: Option<&str>,
    errors: &mut Vec<FieldError>,
) -> Option<ProposedSecret> {
    fn present(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    match method_type {
        "bank_account" => {
            if present(upi_id).is_some() {
                errors.push(FieldError::new(
                    "upi_id",
                    "not_allowed",
                    "A bank account method has no UPI ID.",
                ));
            }
            let account = match present(account_number) {
                Some(a) => norm::normalise_account_number(a)
                    .map_err(|m| errors.push(FieldError::new("account_number", "invalid", m)))
                    .ok(),
                None => {
                    errors.push(FieldError::new(
                        "account_number",
                        "required",
                        "Enter the account number.",
                    ));
                    None
                }
            };
            let ifsc = match present(ifsc) {
                Some(i) => norm::normalise_ifsc(i)
                    .map_err(|m| errors.push(FieldError::new("ifsc", "invalid", m)))
                    .ok(),
                None => {
                    errors.push(FieldError::new("ifsc", "required", "Enter the IFSC."));
                    None
                }
            };
            let (account, ifsc) = (account?, ifsc?);
            Some(ProposedSecret {
                method_type: "bank_account",
                display_masked: norm::mask_account(&account),
                account_last4: Some(account[account.len() - 4..].to_owned()),
                account_length: i16::try_from(account.len()).ok(),
                upi_handle: None,
                ifsc: Some(ifsc),
                secret: account,
            })
        }
        "upi" => {
            if present(account_number).is_some() || present(ifsc).is_some() {
                errors.push(FieldError::new(
                    "account_number",
                    "not_allowed",
                    "A UPI method has no account number or IFSC.",
                ));
            }
            let upi = match present(upi_id) {
                Some(u) => norm::normalise_upi(u)
                    .map_err(|m| errors.push(FieldError::new("upi_id", "invalid", m)))
                    .ok(),
                None => {
                    errors.push(FieldError::new("upi_id", "required", "Enter the UPI ID."));
                    None
                }
            }?;
            Some(ProposedSecret {
                method_type: "upi",
                display_masked: norm::mask_upi(&upi),
                account_last4: None,
                account_length: None,
                upi_handle: Some(norm::upi_handle(&upi).to_owned()),
                ifsc: None,
                secret: upi,
            })
        }
        _ => {
            errors.push(FieldError::new(
                "method_type",
                "invalid_choice",
                "Use bank_account or upi.",
            ));
            None
        }
    }
}

#[derive(sqlx::FromRow)]
struct ExistingMethod {
    id: Uuid,
    lineage_id: Uuid,
    version: i32,
    method_type: String,
    purpose: String,
    is_primary: bool,
    status: String,
}

async fn create_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<CreateChangeRequest>,
) -> Result<(StatusCode, Json<ChangeRequestView>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ManageVendors).await?;
    let vault = vault(&state)?;
    let vendor = vendor_status(&mut tx, scope.business_id, vendor_id).await?;

    let mut errors = Vec::new();
    let secret = proposed_secret(
        &req.method_type,
        req.account_number.as_deref(),
        req.ifsc.as_deref(),
        req.upi_id.as_deref(),
        &mut errors,
    );
    let beneficiary = req.beneficiary_name.trim().to_owned();
    if !(2..=140).contains(&beneficiary.chars().count())
        || beneficiary.chars().any(char::is_control)
    {
        errors.push(FieldError::new(
            "beneficiary_name",
            "invalid",
            "Beneficiary name must be 2 to 140 characters.",
        ));
    }
    let bank_name = opt_text(req.bank_name, "bank_name", 120, &mut errors);
    let reason = req.reason.trim().to_owned();
    if !(5..=1000).contains(&reason.chars().count()) {
        errors.push(FieldError::new(
            "reason",
            "invalid",
            "Describe the reason for the change (5 to 1000 characters).",
        ));
    }
    if !REQUEST_CHANNELS.contains(&req.request_channel.as_str()) {
        errors.push(FieldError::new(
            "request_channel",
            "invalid_choice",
            "Choose how the change request arrived.",
        ));
    }
    let purpose = req
        .purpose
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "vendor_payments".to_owned());
    if !(3..=40).contains(&purpose.len())
        || !purpose.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        errors.push(FieldError::new(
            "purpose",
            "invalid",
            "Purpose: 3 to 40 lowercase letters or underscores.",
        ));
    }
    let evidence_sha256 = sha256_field(req.evidence_sha256, &mut errors);
    let evidence_note = opt_text(req.evidence_note, "evidence_note", 500, &mut errors);
    match (req.change_type.as_str(), req.previous_payment_method_id) {
        ("add_payment_method", None) | ("replace_payment_method", Some(_)) => {}
        ("add_payment_method", Some(_)) => errors.push(FieldError::new(
            "previous_payment_method_id",
            "not_allowed",
            "Adding a method does not replace one; use replace_payment_method.",
        )),
        ("replace_payment_method", None) => errors.push(FieldError::new(
            "previous_payment_method_id",
            "required",
            "Choose the active payment method being replaced.",
        )),
        _ => errors.push(FieldError::new(
            "change_type",
            "invalid_choice",
            "Use add_payment_method or replace_payment_method.",
        )),
    }
    let Some(secret) = secret.filter(|_| errors.is_empty()) else {
        return Err(ApiError::Validation(errors));
    };
    if vendor != "active" {
        return Err(ApiError::Conflict(
            "Payment changes can only be requested for an active vendor.",
        ));
    }

    // Lineage: a replacement continues the previous version's lineage.
    let previous = match req.previous_payment_method_id {
        Some(pid) => {
            let p = sqlx::query_as::<_, ExistingMethod>(
                "SELECT id, lineage_id, version, method_type, purpose, is_primary, status
                   FROM vendor_payment_methods WHERE business_id = $1 AND vendor_id = $2 AND id = $3 FOR UPDATE",
            )
            .bind(scope.business_id)
            .bind(vendor_id)
            .bind(pid)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| {
                ApiError::validation(
                    "previous_payment_method_id",
                    "not_found",
                    "That payment method does not belong to this vendor.",
                )
            })?;
            if p.status != "active" {
                return Err(ApiError::Conflict(
                    "Only the currently active payment method can be replaced.",
                ));
            }
            if p.method_type != secret.method_type {
                return Err(ApiError::validation(
                    "method_type",
                    "mismatch",
                    "A replacement must be the same type; add a new method instead.",
                ));
            }
            Some(p)
        }
        None => None,
    };
    let purpose = previous.as_ref().map_or(purpose, |p| p.purpose.clone());

    let fingerprint = vault.fingerprint(scope.business_id, secret.method_type, &secret.secret);
    let fp_version = i16::try_from(vault.fingerprint_version()).unwrap_or(i16::MAX);
    let matches: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT vendor_id, status FROM vendor_payment_methods
          WHERE business_id = $1 AND secret_fingerprint = $2 AND fingerprint_key_version = $3",
    )
    .bind(scope.business_id)
    .bind(fingerprint.as_slice())
    .bind(fp_version)
    .fetch_all(&mut *tx)
    .await?;
    if matches
        .iter()
        .any(|(v, s)| *v == vendor_id && s == "active")
    {
        return Err(ApiError::Conflict(
            "These details are already this vendor's active payment method.",
        ));
    }
    let mut warnings = Vec::new();
    if matches
        .iter()
        .any(|(v, s)| *v == vendor_id && s == "rejected")
    {
        warnings.push("matches_previously_rejected_details");
    }
    if matches
        .iter()
        .any(|(v, s)| *v != vendor_id && s == "active")
    {
        warnings.push("beneficiary_active_for_another_vendor");
    }

    let method_id = Uuid::now_v7();
    // Versions are numbered per lineage and never reused (a rejected v2 stays v2; the next is v3).
    let (lineage_id, version, supersedes) = match &previous {
        Some(p) => {
            let max: i32 = sqlx::query_scalar(
                "SELECT coalesce(max(version), 0) FROM vendor_payment_methods WHERE business_id = $1 AND lineage_id = $2",
            )
            .bind(scope.business_id)
            .bind(p.lineage_id)
            .fetch_one(&mut *tx)
            .await?;
            (p.lineage_id, max.max(p.version) + 1, Some(p.id))
        }
        None => (method_id, 1, None),
    };
    let is_primary = match &previous {
        Some(p) => p.is_primary,
        None => !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM vendor_payment_methods WHERE business_id = $1 AND vendor_id = $2
                              AND purpose = $3 AND status = 'active' AND is_primary)",
        )
        .bind(scope.business_id)
        .bind(vendor_id)
        .bind(&purpose)
        .fetch_one(&mut *tx)
        .await?,
    };
    let sealed = vault
        .seal(
            secret.secret.as_bytes(),
            &payment_method_aad(scope.business_id, vendor_id, method_id, secret.method_type),
        )
        .map_err(|e| ApiError::Internal(format!("payment detail encryption failed: {e}")))?;
    let key_version = i16::try_from(sealed.key_version).unwrap_or(i16::MAX);
    sqlx::query(
        "INSERT INTO vendor_payment_methods
           (id, business_id, vendor_id, lineage_id, version, supersedes_id, method_type, purpose, is_primary,
            beneficiary_name, bank_name, ifsc, secret_ciphertext, secret_nonce, secret_key_version,
            secret_fingerprint, fingerprint_key_version, display_masked, account_last4, account_length,
            upi_handle, evidence_sha256, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23)",
    )
    .bind(method_id)
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(lineage_id)
    .bind(version)
    .bind(supersedes)
    .bind(secret.method_type)
    .bind(&purpose)
    .bind(is_primary)
    .bind(&beneficiary)
    .bind(&bank_name)
    .bind(&secret.ifsc)
    .bind(&sealed.ciphertext)
    .bind(sealed.nonce.as_slice())
    .bind(key_version)
    .bind(fingerprint.as_slice())
    .bind(fp_version)
    .bind(&secret.display_masked)
    .bind(&secret.account_last4)
    .bind(secret.account_length)
    .bind(&secret.upi_handle)
    .bind(&evidence_sha256)
    .bind(scope.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        map_db(
            e,
            "Another pending replacement for this payment method already exists.",
        )
    })?;
    let request_id: Uuid = sqlx::query_scalar(
        "INSERT INTO vendor_payment_change_requests
           (business_id, vendor_id, change_type, proposed_payment_method_id, previous_payment_method_id, reason,
            request_channel, evidence_sha256, evidence_note, requested_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, now() + make_interval(days => $11::int))
         RETURNING id",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(&req.change_type)
    .bind(method_id)
    .bind(supersedes)
    .bind(&reason)
    .bind(&req.request_channel)
    .bind(&evidence_sha256)
    .bind(&evidence_note)
    .bind(scope.user_id)
    .bind(CHANGE_REQUEST_TTL_DAYS)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        map_db(
            e,
            "This vendor already has an open payment change request. Resolve it first.",
        )
    })?;
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        "payment_change_request",
        request_id,
        "requested",
        None,
        None,
        evidence_sha256.as_deref(),
        None,
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_change_requested",
        "vendor_payment_change_request",
        request_id,
        vendor_id,
        json!({"change_type": req.change_type, "method_type": secret.method_type,
               "payment_method_id": method_id, "previous_payment_method_id": supersedes,
               "evidence_sha256": evidence_sha256, "warnings": warnings}),
    )
    .await?;
    let mut view = fetch_request_view(&mut tx, &scope, request_id).await?;
    view.warnings = warnings;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(view)))
}

// ------------------------------------------------------------------------------ state transitions

#[derive(sqlx::FromRow)]
struct LockedRequest {
    vendor_id: Uuid,
    status: String,
    requested_by: Uuid,
    requested_at: DateTime<Utc>,
    verified_by: Option<Uuid>,
    expires_at: DateTime<Utc>,
    row_version: i32,
    proposed_payment_method_id: Uuid,
    previous_payment_method_id: Option<Uuid>,
}

async fn lock_request(
    conn: &mut PgConnection,
    business_id: Uuid,
    request_id: Uuid,
) -> Result<LockedRequest, ApiError> {
    sqlx::query_as::<_, LockedRequest>(
        "SELECT vendor_id, status, requested_by, requested_at, verified_by, expires_at, row_version,
                proposed_payment_method_id, previous_payment_method_id
           FROM vendor_payment_change_requests WHERE business_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(business_id)
    .bind(request_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)
}

fn is_open(status: &str) -> bool {
    status == "verification_pending" || status == "awaiting_approval"
}

/// Expire an open request past its deadline. Returns true when it was expired now (the caller
/// commits and reports a conflict).
async fn expire_if_due(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    request_id: Uuid,
    r: &LockedRequest,
) -> Result<bool, ApiError> {
    if !(is_open(&r.status) && r.expires_at <= Utc::now()) {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE vendor_payment_change_requests SET status = 'expired', row_version = row_version + 1
          WHERE business_id = $1 AND id = $2",
    )
    .bind(scope.business_id)
    .bind(request_id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE vendor_payment_methods SET status = 'cancelled', status_reason = 'change request expired'
          WHERE business_id = $1 AND id = $2 AND status = 'pending_verification'",
    )
    .bind(scope.business_id)
    .bind(r.proposed_payment_method_id)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        scope,
        "vendor.payment_change_expired",
        "vendor_payment_change_request",
        request_id,
        r.vendor_id,
        json!({}),
    )
    .await?;
    Ok(true)
}

const EXPIRED: ApiError = ApiError::Conflict(
    "This change request has expired. Submit a new request if the change is still needed.",
);
const STALE: ApiError =
    ApiError::Conflict("This request was changed by someone else. Reload and try again.");

#[derive(sqlx::FromRow)]
struct SealedRow {
    vendor_id: Uuid,
    method_type: String,
    secret_ciphertext: Vec<u8>,
    secret_nonce: Vec<u8>,
    secret_key_version: i16,
    secret_fingerprint: Vec<u8>,
    fingerprint_key_version: i16,
}

/// Decrypt a stored method (authenticating its AAD) for an INTERNAL comparison. The plaintext never
/// leaves this module and is wiped on drop.
async fn open_method(
    conn: &mut PgConnection,
    vault: &FieldVault,
    business_id: Uuid,
    method_id: Uuid,
) -> Result<(crate::crypto::Plaintext, SealedRow), ApiError> {
    let row = sqlx::query_as::<_, SealedRow>(
        "SELECT vendor_id, method_type, secret_ciphertext, secret_nonce, secret_key_version, secret_fingerprint,
                fingerprint_key_version
           FROM vendor_payment_methods WHERE business_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(business_id)
    .bind(method_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)?;
    let nonce: [u8; 12] = row
        .secret_nonce
        .as_slice()
        .try_into()
        .map_err(|_| ApiError::Internal("stored nonce has the wrong length".into()))?;
    let sealed = Sealed {
        ciphertext: row.secret_ciphertext.clone(),
        nonce,
        key_version: u16::try_from(row.secret_key_version).unwrap_or(0),
    };
    let aad = payment_method_aad(business_id, row.vendor_id, method_id, &row.method_type);
    let plain = vault
        .open(&sealed, &aad)
        .map_err(|e| ApiError::Internal(format!("payment method integrity check failed: {e}")))?;
    Ok((plain, row))
}

/// `(kind, verification_status, verified_at, review_due_at)` of a vendor contact.
type TrustedContact = (String, String, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyRequest {
    method: String,
    /// A contact of this vendor that was verified BEFORE the change request was made.
    trusted_contact_id: Uuid,
    /// The account number / UPI ID as read back by the vendor over the trusted channel.
    confirmed_account_number: Option<String>,
    confirmed_upi_id: Option<String>,
    notes: Option<String>,
    row_version: i32,
}

async fn verify_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, request_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<VerifyRequest>,
) -> Result<Json<ChangeRequestView>, ApiError> {
    let (mut tx, scope) = begin(
        &state,
        &session,
        business_id,
        Permission::VerifyVendorChanges,
    )
    .await?;
    let vault = vault(&state)?;
    let mut errors = Vec::new();
    let notes = opt_text(req.notes, "notes", 1000, &mut errors);
    if !CHANGE_VERIFICATION_METHODS.contains(&req.method.as_str()) {
        errors.push(FieldError::new(
            "method",
            "invalid_choice",
            "Choose how the change was confirmed with the vendor.",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let r = lock_request(&mut tx, scope.business_id, request_id).await?;
    if expire_if_due(&mut tx, &scope, request_id, &r).await? {
        tx.commit().await?;
        return Err(EXPIRED);
    }
    if r.requested_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "You requested this change, so someone else must verify it.",
        ));
    }
    if r.status != "verification_pending" {
        return Err(ApiError::Conflict(
            "This request is not waiting for verification.",
        ));
    }
    if r.row_version != req.row_version {
        return Err(STALE);
    }
    // The verification channel must have been trusted before the request existed.
    let contact: Option<TrustedContact> = sqlx::query_as(
        "SELECT kind, verification_status, verified_at, review_due_at FROM vendor_contacts
              WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
    )
    .bind(scope.business_id)
    .bind(r.vendor_id)
    .bind(req.trusted_contact_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((kind, status, verified_at, review_due)) = contact else {
        return Err(ApiError::validation(
            "trusted_contact_id",
            "not_found",
            "Choose a contact registered for this vendor.",
        ));
    };
    let trusted = status == "verified"
        && review_due.is_none_or(|d| d > Utc::now())
        && verified_at.is_some_and(|t| t < r.requested_at);
    if !trusted {
        return Err(ApiError::validation(
            "trusted_contact_id",
            "untrusted_channel",
            "Use a contact that was already verified before this request was made. Details supplied with the request itself cannot verify it.",
        ));
    }
    let kind_ok = match req.method.as_str() {
        "callback_known_number" => kind == "phone",
        "verified_email_thread" => kind == "email",
        _ => true,
    };
    if !kind_ok {
        return Err(ApiError::validation(
            "method",
            "mismatch",
            "A call-back needs a verified phone contact; an email confirmation needs a verified email contact.",
        ));
    }
    // Read-back check: compare what the vendor confirmed with the stored (encrypted) proposal.
    let (plain, row) = open_method(
        &mut tx,
        vault,
        scope.business_id,
        r.proposed_payment_method_id,
    )
    .await?;
    let mut field_errors = Vec::new();
    let confirmed = match row.method_type.as_str() {
        "bank_account" => req.confirmed_account_number.as_deref().map(|a| {
            norm::normalise_account_number(a)
                .map_err(|m| {
                    field_errors.push(FieldError::new("confirmed_account_number", "invalid", m))
                })
                .ok()
        }),
        _ => req.confirmed_upi_id.as_deref().map(|u| {
            norm::normalise_upi(u)
                .map_err(|m| field_errors.push(FieldError::new("confirmed_upi_id", "invalid", m)))
                .ok()
        }),
    };
    let field = if row.method_type == "bank_account" {
        "confirmed_account_number"
    } else {
        "confirmed_upi_id"
    };
    let Some(Some(confirmed)) = confirmed else {
        if field_errors.is_empty() {
            field_errors.push(FieldError::new(
                field,
                "required",
                "Ask the vendor to read back the full details over the trusted channel and enter them.",
            ));
        }
        return Err(ApiError::Validation(field_errors));
    };
    if !fingerprints_equal(confirmed.as_bytes(), plain.expose()) {
        drop(plain);
        verification_event(
            &mut tx,
            &scope,
            r.vendor_id,
            "payment_change_request",
            request_id,
            "confirmation_mismatch",
            Some(&req.method),
            Some(req.trusted_contact_id),
            None,
            notes.as_deref(),
        )
        .await?;
        record(
            &mut tx,
            &scope,
            "vendor.payment_change_confirmation_mismatch",
            "vendor_payment_change_request",
            request_id,
            r.vendor_id,
            json!({"method": req.method}),
        )
        .await?;
        tx.commit().await?;
        return Err(ApiError::validation(
            field,
            "mismatch",
            "The details confirmed by the vendor do not match the requested change. Do not approve it; consider rejecting it.",
        ));
    }
    drop(plain);
    let n = sqlx::query(
        "UPDATE vendor_payment_change_requests
            SET status = 'awaiting_approval', verified_by = $3, verified_at = now(), verification_method = $4,
                verification_contact_id = $5, verification_notes = $6, details_confirmed = true,
                row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $7 AND status = 'verification_pending'",
    )
    .bind(scope.business_id)
    .bind(request_id)
    .bind(scope.user_id)
    .bind(&req.method)
    .bind(req.trusted_contact_id)
    .bind(&notes)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?
    .rows_affected();
    if n != 1 {
        return Err(STALE);
    }
    verification_event(
        &mut tx,
        &scope,
        r.vendor_id,
        "payment_change_request",
        request_id,
        "verified",
        Some(&req.method),
        Some(req.trusted_contact_id),
        None,
        notes.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_change_verified",
        "vendor_payment_change_request",
        request_id,
        r.vendor_id,
        json!({"method": req.method, "trusted_contact_id": req.trusted_contact_id}),
    )
    .await?;
    let view = fetch_request_view(&mut tx, &scope, request_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveRequest {
    row_version: i32,
    note: Option<String>,
}

async fn approve_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, request_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<ApproveRequest>,
) -> Result<Json<ChangeRequestView>, ApiError> {
    let (mut tx, scope) = begin(
        &state,
        &session,
        business_id,
        Permission::VerifyVendorChanges,
    )
    .await?;
    let vault = vault(&state)?;
    let mut errors = Vec::new();
    let note = opt_text(req.note, "note", 1000, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let r = lock_request(&mut tx, scope.business_id, request_id).await?;
    if expire_if_due(&mut tx, &scope, request_id, &r).await? {
        tx.commit().await?;
        return Err(EXPIRED);
    }
    // Identity rules first: a requester can never approve, whatever the state.
    if r.requested_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "You cannot approve a payment change you requested.",
        ));
    }
    if r.status == "approved" {
        return Err(ApiError::Conflict(
            "This request has already been approved.",
        ));
    }
    if r.status != "awaiting_approval" {
        return Err(ApiError::Conflict(
            "Only a verified request awaiting approval can be approved.",
        ));
    }
    let Some(verified_by) = r.verified_by else {
        return Err(ApiError::Conflict(
            "The request has no recorded verification.",
        ));
    };
    if verified_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "You recorded the verification; a different authorised person must approve.",
        ));
    }
    if r.row_version != req.row_version {
        return Err(STALE);
    }
    if vendor_status(&mut tx, scope.business_id, r.vendor_id).await? != "active" {
        return Err(ApiError::Conflict(
            "The vendor is not active; payment changes cannot be approved.",
        ));
    }

    // Integrity: the ciphertext still authenticates for this row and matches its fingerprint.
    let (plain, row) = open_method(
        &mut tx,
        vault,
        scope.business_id,
        r.proposed_payment_method_id,
    )
    .await?;
    if u16::try_from(row.fingerprint_key_version).ok() == Some(vault.fingerprint_version()) {
        let recomputed = vault.fingerprint(
            scope.business_id,
            &row.method_type,
            std::str::from_utf8(plain.expose()).unwrap_or_default(),
        );
        if !fingerprints_equal(&recomputed, &row.secret_fingerprint) {
            return Err(ApiError::Internal(
                "payment method fingerprint does not match its ciphertext".into(),
            ));
        }
    }
    drop(plain);

    // Atomic switch: supersede the previous active version (it must still be active), then activate.
    if let Some(prev) = r.previous_payment_method_id {
        let n = sqlx::query(
            "UPDATE vendor_payment_methods SET status = 'superseded', superseded_at = now(),
                    status_reason = 'replaced by an approved change request'
              WHERE business_id = $1 AND id = $2 AND status = 'active'",
        )
        .bind(scope.business_id)
        .bind(prev)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_db(e, "conflict"))?
        .rows_affected();
        if n != 1 {
            return Err(ApiError::Conflict(
                "The payment method this request replaces is no longer active. Reject this request and submit a new one.",
            ));
        }
    }
    let n = sqlx::query(
        "UPDATE vendor_payment_methods
            SET status = 'active', verified_by = $3, verified_at = $4, approved_by = $5, approved_at = now(),
                effective_at = now()
          WHERE business_id = $1 AND id = $2 AND status = 'pending_verification'",
    )
    .bind(scope.business_id)
    .bind(r.proposed_payment_method_id)
    .bind(verified_by)
    .bind(
        sqlx::query_scalar::<_, DateTime<Utc>>(
            "SELECT verified_at FROM vendor_payment_change_requests WHERE business_id = $1 AND id = $2",
        )
        .bind(scope.business_id)
        .bind(request_id)
        .fetch_one(&mut *tx)
        .await?,
    )
    .bind(scope.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        map_db(
            e,
            "Activating this method would create two active primary methods or duplicate an active one.",
        )
    })?
    .rows_affected();
    if n != 1 {
        return Err(ApiError::Conflict(
            "The proposed method is no longer pending.",
        ));
    }
    let n = sqlx::query(
        "UPDATE vendor_payment_change_requests
            SET status = 'approved', decided_by = $3, decided_at = now(), decision_reason = $4,
                row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $5 AND status = 'awaiting_approval'",
    )
    .bind(scope.business_id)
    .bind(request_id)
    .bind(scope.user_id)
    .bind(&note)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?
    .rows_affected();
    if n != 1 {
        return Err(STALE);
    }
    verification_event(
        &mut tx,
        &scope,
        r.vendor_id,
        "payment_change_request",
        request_id,
        "approved",
        None,
        None,
        None,
        note.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_change_approved",
        "vendor_payment_change_request",
        request_id,
        r.vendor_id,
        json!({"activated_payment_method_id": r.proposed_payment_method_id,
               "superseded_payment_method_id": r.previous_payment_method_id}),
    )
    .await?;
    let view = fetch_request_view(&mut tx, &scope, request_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionRequest {
    reason: String,
    row_version: i32,
}

async fn close_request(
    state: &AppState,
    session: &AuthSession,
    (business_id, request_id): (Uuid, Uuid),
    req: DecisionRequest,
    reject: bool,
) -> Result<Json<ChangeRequestView>, ApiError> {
    let (mut tx, scope) = begin(state, session, business_id, Permission::ViewBusiness).await?;
    let mut errors = Vec::new();
    let reason = opt_text(Some(req.reason), "reason", 1000, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let r = lock_request(&mut tx, scope.business_id, request_id).await?;
    if expire_if_due(&mut tx, &scope, request_id, &r).await? {
        tx.commit().await?;
        return Err(EXPIRED);
    }
    if !is_open(&r.status) {
        return Err(ApiError::Conflict("This request is already closed."));
    }
    if reject {
        require_any(scope.role, &[Permission::VerifyVendorChanges])?;
        if r.requested_by == scope.user_id {
            return Err(ApiError::Forbidden(
                "You requested this change; cancel it instead of rejecting it.",
            ));
        }
        if reason.is_none() {
            return Err(ApiError::validation(
                "reason",
                "required",
                "Give a reason for rejecting the change.",
            ));
        }
    } else if r.requested_by != scope.user_id {
        return Err(ApiError::Forbidden(
            "Only the person who requested a change can cancel it. Authorised reviewers can reject it.",
        ));
    }
    if r.row_version != req.row_version {
        return Err(STALE);
    }
    let (req_status, method_status, action, audit_action) = if reject {
        (
            "rejected",
            "rejected",
            "rejected",
            "vendor.payment_change_rejected",
        )
    } else {
        (
            "cancelled",
            "cancelled",
            "cancelled",
            "vendor.payment_change_cancelled",
        )
    };
    let n = sqlx::query(
        "UPDATE vendor_payment_change_requests
            SET status = $3, decided_by = $4, decided_at = now(), decision_reason = $5,
                row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $6
            AND status IN ('verification_pending', 'awaiting_approval')",
    )
    .bind(scope.business_id)
    .bind(request_id)
    .bind(req_status)
    .bind(scope.user_id)
    .bind(&reason)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?
    .rows_affected();
    if n != 1 {
        return Err(STALE);
    }
    // Only the pending proposal changes; the current active method is untouched.
    sqlx::query(
        "UPDATE vendor_payment_methods SET status = $3, status_reason = $4
          WHERE business_id = $1 AND id = $2 AND status = 'pending_verification'",
    )
    .bind(scope.business_id)
    .bind(r.proposed_payment_method_id)
    .bind(method_status)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    verification_event(
        &mut tx,
        &scope,
        r.vendor_id,
        "payment_change_request",
        request_id,
        action,
        None,
        None,
        None,
        reason.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        audit_action,
        "vendor_payment_change_request",
        request_id,
        r.vendor_id,
        json!({"previous_status": r.status}),
    )
    .await?;
    let view = fetch_request_view(&mut tx, &scope, request_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn reject_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds(ids): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<DecisionRequest>,
) -> Result<Json<ChangeRequestView>, ApiError> {
    close_request(&state, &session, ids, req, true).await
}

async fn cancel_request(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds(ids): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<DecisionRequest>,
) -> Result<Json<ChangeRequestView>, ApiError> {
    close_request(&state, &session, ids, req, false).await
}
