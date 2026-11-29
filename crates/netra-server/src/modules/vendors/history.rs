//! Vendor payment history: observations recorded by authorised members. NETRA has no bank or
//! payment-provider integration, so nothing here is "bank-confirmed". A record is either
//! `unverified` (as entered) or `verified` (a second member checked it against their own records).
//!
//! Records are immutable: a correction creates a new record that points at the old one, which is
//! marked `corrected`; a void marks it `voided`. Both stay visible and audited.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::normalise as norm;
use super::routes::{begin, record, verification_event};
use super::{Page, map_db, opt_text, require_any, sha256_field, vendor_status};
use crate::error::{ApiError, FieldError};
use crate::extract::{ApiJson, ApiQuery, PathIds};
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::Permission;
use crate::modules::businesses::BusinessScope;
use crate::state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-records",
            get(list_records).post(create_record),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-records/{record_id}",
            get(get_record),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-records/{record_id}/verify",
            post(verify_record),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-records/{record_id}/correct",
            post(correct_record),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/payment-records/{record_id}/void",
            post(void_record),
        )
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct RecordView {
    pub id: Uuid,
    pub vendor_id: Uuid,
    pub amount_minor: i64,
    pub currency: String,
    pub paid_on: NaiveDate,
    pub invoice_reference: Option<String>,
    pub payment_method_id: Option<Uuid>,
    pub payment_method_display: Option<String>,
    pub payment_method_version: Option<i32>,
    pub transaction_reference_masked: Option<String>,
    pub payment_status: String,
    /// `user_entered` (the only source today) or `imported`. Never bank-confirmed.
    pub source: String,
    pub verification_status: String,
    pub verified_by: Option<Uuid>,
    pub verified_by_name: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub record_status: String,
    pub corrects_id: Option<Uuid>,
    pub correction_reason: Option<String>,
    pub status_reason: Option<String>,
    pub evidence_sha256: Option<String>,
    pub notes: Option<String>,
    pub created_by: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
}

const RECORD_SELECT: &str = "SELECT p.id, p.vendor_id, p.amount_minor, p.currency::text AS currency, p.paid_on,
        p.invoice_reference, p.payment_method_id, m.display_masked AS payment_method_display,
        m.version AS payment_method_version, p.transaction_reference_masked, p.payment_status, p.source,
        p.verification_status, p.verified_by, vb.name AS verified_by_name, p.verified_at, p.record_status,
        p.corrects_id, p.correction_reason, p.status_reason, p.evidence_sha256, p.notes, p.created_by,
        cb.name AS created_by_name, p.created_at
   FROM vendor_payment_records p
   JOIN users cb ON cb.id = p.created_by
   LEFT JOIN users vb ON vb.id = p.verified_by
   LEFT JOIN vendor_payment_methods m ON m.business_id = p.business_id AND m.id = p.payment_method_id";

async fn fetch_record(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
    record_id: Uuid,
) -> Result<RecordView, ApiError> {
    sqlx::query_as::<_, RecordView>(sqlx::AssertSqlSafe(format!(
        "{RECORD_SELECT} WHERE p.business_id = $1 AND p.vendor_id = $2 AND p.id = $3"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .bind(record_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    invoice: Option<String>,
    /// Include corrected and voided records (default: current only).
    #[serde(default)]
    include_history: bool,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn list_records(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let page = Page {
        limit: q.limit,
        offset: q.offset,
    };
    let invoice = q.invoice.as_deref().and_then(norm::normalise_invoice_ref);
    let rows = sqlx::query_as::<_, RecordView>(sqlx::AssertSqlSafe(format!(
        "{RECORD_SELECT} WHERE p.business_id = $1 AND p.vendor_id = $2
            AND ($3::text IS NULL OR p.invoice_reference_normalized = $3)
            AND ($4 OR p.record_status = 'current')
          ORDER BY p.paid_on DESC, p.created_at DESC LIMIT $5 OFFSET $6"
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(&invoice)
    .bind(q.include_history)
    .bind(page.limit())
    .bind(page.offset())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({ "payment_records": rows, "limit": page.limit(), "offset": page.offset(),
                "provenance": "Recorded by members of your business. Not confirmed by any bank." }),
    ))
}

async fn get_record(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, record_id)): PathIds<(Uuid, Uuid, Uuid)>,
) -> Result<Json<RecordView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let r = fetch_record(&mut tx, scope.business_id, vendor_id, record_id).await?;
    tx.commit().await?;
    Ok(Json(r))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordInput {
    /// Integer paise (minor units). Never floating point.
    amount_minor: i64,
    currency: Option<String>,
    paid_on: NaiveDate,
    invoice_reference: Option<String>,
    payment_method_id: Option<Uuid>,
    /// Stored masked (last four characters only).
    transaction_reference: Option<String>,
    payment_status: String,
    evidence_sha256: Option<String>,
    notes: Option<String>,
    /// Required when another current record of this vendor has the same invoice reference.
    #[serde(default)]
    confirm_duplicate_invoice: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CorrectInput {
    /// The corrected values (a complete record).
    record: RecordInput,
    correction_reason: String,
}

struct ValidRecord {
    amount_minor: i64,
    currency: String,
    paid_on: NaiveDate,
    invoice_reference: Option<String>,
    invoice_normalized: Option<String>,
    payment_method_id: Option<Uuid>,
    transaction_reference_masked: Option<String>,
    payment_status: String,
    evidence_sha256: Option<String>,
    notes: Option<String>,
    confirm_duplicate_invoice: bool,
}

fn validate(input: RecordInput, errors: &mut Vec<FieldError>) -> Option<ValidRecord> {
    if !(1..100_000_000_000_000).contains(&input.amount_minor) {
        errors.push(FieldError::new(
            "amount_minor",
            "invalid",
            "Amount must be a positive whole number of paise.",
        ));
    }
    let currency = input
        .currency
        .map(|c| c.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "INR".to_owned());
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        errors.push(FieldError::new(
            "currency",
            "invalid",
            "Use a 3-letter ISO 4217 code.",
        ));
    }
    let today = Utc::now().date_naive();
    if input.paid_on > today || input.paid_on < NaiveDate::from_ymd_opt(2000, 1, 1).unwrap_or(today)
    {
        errors.push(FieldError::new(
            "paid_on",
            "invalid",
            "The payment date must be between 2000-01-01 and today.",
        ));
    }
    let invoice_reference = opt_text(input.invoice_reference, "invoice_reference", 64, errors);
    let invoice_normalized = invoice_reference
        .as_deref()
        .and_then(norm::normalise_invoice_ref);
    if invoice_reference.is_some() && invoice_normalized.is_none() {
        errors.push(FieldError::new(
            "invoice_reference",
            "invalid",
            "The invoice reference needs at least one letter or digit.",
        ));
    }
    if !["completed", "failed", "reversed", "unknown"].contains(&input.payment_status.as_str()) {
        errors.push(FieldError::new(
            "payment_status",
            "invalid_choice",
            "Use completed, failed, reversed or unknown.",
        ));
    }
    let txref = opt_text(
        input.transaction_reference,
        "transaction_reference",
        64,
        errors,
    );
    let evidence_sha256 = sha256_field(input.evidence_sha256, errors);
    let notes = opt_text(input.notes, "notes", 1000, errors);
    errors.is_empty().then(|| ValidRecord {
        amount_minor: input.amount_minor,
        currency,
        paid_on: input.paid_on,
        invoice_reference,
        invoice_normalized,
        payment_method_id: input.payment_method_id,
        transaction_reference_masked: txref.as_deref().and_then(norm::mask_reference),
        payment_status: input.payment_status,
        evidence_sha256,
        notes,
        confirm_duplicate_invoice: input.confirm_duplicate_invoice,
    })
}

/// Checks shared by create and correct. Returns IDs of duplicates (same normalised invoice).
async fn check_links(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    vendor_id: Uuid,
    v: &ValidRecord,
    excluding: Option<Uuid>,
) -> Result<Vec<Uuid>, ApiError> {
    if let Some(mid) = v.payment_method_id {
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM vendor_payment_methods WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
        )
        .bind(scope.business_id)
        .bind(vendor_id)
        .bind(mid)
        .fetch_optional(&mut *conn)
        .await?;
        match status.as_deref() {
            None => {
                return Err(ApiError::validation(
                    "payment_method_id",
                    "not_found",
                    "That payment method does not belong to this vendor.",
                ));
            }
            // A pending, rejected or cancelled method was never approved for use.
            Some("pending_verification" | "rejected" | "cancelled") => {
                return Err(ApiError::validation(
                    "payment_method_id",
                    "not_approved",
                    "Payments can only reference a payment method that was approved.",
                ));
            }
            _ => {}
        }
    }
    let Some(inv) = &v.invoice_normalized else {
        return Ok(Vec::new());
    };
    let dups: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM vendor_payment_records
          WHERE business_id = $1 AND vendor_id = $2 AND invoice_reference_normalized = $3
            AND record_status = 'current' AND ($4::uuid IS NULL OR id <> $4)",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(inv)
    .bind(excluding)
    .fetch_all(&mut *conn)
    .await?;
    if !dups.is_empty() && !v.confirm_duplicate_invoice {
        return Err(ApiError::Conflict(
            "A payment with the same invoice reference is already recorded for this vendor. Check for a duplicate payment, then confirm if this is intended.",
        ));
    }
    Ok(dups)
}

async fn insert_record(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    vendor_id: Uuid,
    v: &ValidRecord,
    corrects: Option<(Uuid, &str)>,
) -> Result<Uuid, ApiError> {
    sqlx::query_scalar(
        "INSERT INTO vendor_payment_records
           (business_id, vendor_id, amount_minor, currency, paid_on, invoice_reference, invoice_reference_normalized,
            payment_method_id, transaction_reference_masked, payment_status, evidence_sha256, notes, created_by,
            corrects_id, correction_reason)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) RETURNING id",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(v.amount_minor)
    .bind(&v.currency)
    .bind(v.paid_on)
    .bind(&v.invoice_reference)
    .bind(&v.invoice_normalized)
    .bind(v.payment_method_id)
    .bind(&v.transaction_reference_masked)
    .bind(&v.payment_status)
    .bind(&v.evidence_sha256)
    .bind(&v.notes)
    .bind(scope.user_id)
    .bind(corrects.map(|c| c.0))
    .bind(corrects.map(|c| c.1))
    .fetch_one(&mut *conn)
    .await
    .map_err(|e| map_db(e, "This record has already been corrected."))
}

async fn create_record(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<RecordInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::RecordPayments).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let Some(v) = validate(input, &mut errors) else {
        return Err(ApiError::Validation(errors));
    };
    let duplicates = check_links(&mut tx, &scope, vendor_id, &v, None).await?;
    let id = insert_record(&mut tx, &scope, vendor_id, &v, None).await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_recorded",
        "vendor_payment_record",
        id,
        vendor_id,
        json!({"amount_minor": v.amount_minor, "currency": v.currency, "duplicate_invoice_reference": !duplicates.is_empty()}),
    )
    .await?;
    let view = fetch_record(&mut tx, scope.business_id, vendor_id, id).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"payment_record": view, "duplicate_invoice_record_ids": duplicates})),
    ))
}

#[derive(sqlx::FromRow)]
struct LockedRecord {
    created_by: Uuid,
    verification_status: String,
    record_status: String,
}

async fn lock_record(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    vendor_id: Uuid,
    record_id: Uuid,
) -> Result<LockedRecord, ApiError> {
    sqlx::query_as::<_, LockedRecord>(
        "SELECT created_by, verification_status, record_status FROM vendor_payment_records
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3 FOR UPDATE",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(record_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyInput {
    notes: Option<String>,
}

async fn verify_record(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, record_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(input): ApiJson<VerifyInput>,
) -> Result<Json<RecordView>, ApiError> {
    let (mut tx, scope) = begin(
        &state,
        &session,
        business_id,
        Permission::VerifyVendorChanges,
    )
    .await?;
    let mut errors = Vec::new();
    let notes = opt_text(input.notes, "notes", 1000, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let r = lock_record(&mut tx, &scope, vendor_id, record_id).await?;
    if r.record_status != "current" || r.verification_status == "verified" {
        return Err(ApiError::Conflict(
            "Only a current, unverified record can be verified.",
        ));
    }
    if r.created_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "The person who recorded a payment cannot also verify it.",
        ));
    }
    sqlx::query(
        "UPDATE vendor_payment_records SET verification_status = 'verified', verified_by = $4, verified_at = now()
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(record_id)
    .bind(scope.user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        "payment_record",
        record_id,
        "verified",
        Some("internal_records_check"),
        None,
        None,
        notes.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_record_verified",
        "vendor_payment_record",
        record_id,
        vendor_id,
        json!({}),
    )
    .await?;
    let view = fetch_record(&mut tx, scope.business_id, vendor_id, record_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn correct_record(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, record_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(input): ApiJson<CorrectInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::RecordPayments).await?;
    let mut errors = Vec::new();
    let reason = input.correction_reason.trim().to_owned();
    if !(5..=500).contains(&reason.chars().count()) {
        errors.push(FieldError::new(
            "correction_reason",
            "invalid",
            "Explain the correction (5 to 500 characters).",
        ));
    }
    let v = validate(input.record, &mut errors);
    let Some(v) = v.filter(|_| errors.is_empty()) else {
        return Err(ApiError::Validation(errors));
    };
    let old = lock_record(&mut tx, &scope, vendor_id, record_id).await?;
    if old.record_status != "current" {
        return Err(ApiError::Conflict(
            "Only a current record can be corrected.",
        ));
    }
    // A verified record is a checked business fact: correcting it needs the verifier duty too.
    if old.verification_status == "verified" {
        require_any(scope.role, &[Permission::VerifyVendorChanges])?;
    }
    let duplicates = check_links(&mut tx, &scope, vendor_id, &v, Some(record_id)).await?;
    sqlx::query(
        "UPDATE vendor_payment_records SET record_status = 'corrected', status_reason = $4
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(record_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    let id = insert_record(&mut tx, &scope, vendor_id, &v, Some((record_id, &reason))).await?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_record_corrected",
        "vendor_payment_record",
        id,
        vendor_id,
        json!({"corrects_id": record_id, "was_verified": old.verification_status == "verified"}),
    )
    .await?;
    let view = fetch_record(&mut tx, scope.business_id, vendor_id, id).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"payment_record": view, "duplicate_invoice_record_ids": duplicates})),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoidInput {
    reason: String,
}

async fn void_record(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, record_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(input): ApiJson<VoidInput>,
) -> Result<Json<RecordView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::RecordPayments).await?;
    let mut errors = Vec::new();
    let Some(reason) = opt_text(Some(input.reason), "reason", 500, &mut errors) else {
        return Err(ApiError::validation("reason", "required", "Give a reason."));
    };
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let old = lock_record(&mut tx, &scope, vendor_id, record_id).await?;
    if old.record_status != "current" {
        return Err(ApiError::Conflict("Only a current record can be voided."));
    }
    if old.verification_status == "verified" {
        require_any(scope.role, &[Permission::VerifyVendorChanges])?;
    }
    sqlx::query(
        "UPDATE vendor_payment_records SET record_status = 'voided', status_reason = $4
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(record_id)
    .bind(&reason)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    record(
        &mut tx,
        &scope,
        "vendor.payment_record_voided",
        "vendor_payment_record",
        record_id,
        vendor_id,
        json!({"was_verified": old.verification_status == "verified"}),
    )
    .await?;
    let view = fetch_record(&mut tx, scope.business_id, vendor_id, record_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}
