//! Vendor profiles, contacts, domains, verification attestations and activity.
//!
//! Permissions (`modules/auth/rbac.rs`, PRODUCT_REQUIREMENTS §8):
//! - view: `ViewBusiness` (any active member; payment data is always masked);
//! - create/edit vendors, add contacts/domains: `ManageVendors`;
//! - verify contacts/domains, complete onboarding, lift a suspension: `VerifyVendorChanges`, and the
//!   verifier must not be the person who created the record (four-eyes, also a DB CHECK);
//! - suspend, revoke a contact/domain (protective actions): `ManageVendors` or `VerifyVendorChanges`.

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
use super::{
    IDENTITY_VERIFICATION_METHODS, Page, like_pattern, map_db, opt_text, require_any, vendor_status,
};
use crate::error::{ApiError, FieldError};
use crate::extract::{ApiJson, ApiQuery, IdPath, PathIds};
use crate::modules::audit::{self, AuditEvent};
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::Permission;
use crate::modules::businesses::{BusinessScope, authorize};
use crate::state::AppState;
use crate::tenancy;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/businesses/{business_id}/vendors",
            get(list_vendors).post(create_vendor),
        )
        .route("/businesses/{business_id}/vendor-summary", get(summary))
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}",
            get(get_vendor).patch(update_vendor),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/status",
            post(change_status),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/onboarding/complete",
            post(complete_onboarding),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/activity",
            get(activity),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/verification-events",
            get(verification_events),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/contacts",
            get(list_contacts).post(add_contact),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/contacts/{contact_id}/verify",
            post(verify_contact),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/contacts/{contact_id}/status",
            post(contact_status),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/domains",
            get(list_domains).post(add_domain),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/domains/{domain_id}/verify",
            post(verify_domain),
        )
        .route(
            "/businesses/{business_id}/vendors/{vendor_id}/domains/{domain_id}/status",
            post(domain_status),
        )
}

pub(crate) async fn begin(
    state: &AppState,
    session: &AuthSession,
    business_id: Uuid,
    permission: Permission,
) -> Result<(sqlx::Transaction<'static, sqlx::Postgres>, BusinessScope), ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, session, business_id, permission).await?;
    Ok((tx, scope))
}

pub(crate) async fn record(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    action: &'static str,
    resource_type: &'static str,
    resource_id: Uuid,
    vendor_id: Uuid,
    mut metadata: Value,
) -> Result<(), ApiError> {
    metadata["vendor_id"] = json!(vendor_id);
    audit::record(
        conn,
        AuditEvent::new(action, resource_type)
            .business(scope.business_id)
            .actor(scope.user_id)
            .resource(resource_id)
            .metadata(metadata),
    )
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn verification_event(
    conn: &mut PgConnection,
    scope: &BusinessScope,
    vendor_id: Uuid,
    subject_type: &str,
    subject_id: Uuid,
    action: &str,
    method: Option<&str>,
    trusted_contact_id: Option<Uuid>,
    evidence_sha256: Option<&str>,
    notes: Option<&str>,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO vendor_verification_events
           (business_id, vendor_id, subject_type, subject_id, action, method, trusted_contact_id,
            evidence_sha256, notes, actor_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(subject_type)
    .bind(subject_id)
    .bind(action)
    .bind(method)
    .bind(trusted_contact_id)
    .bind(evidence_sha256)
    .bind(notes)
    .bind(scope.user_id)
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------- vendors

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct VendorView {
    pub id: Uuid,
    pub legal_name: String,
    pub display_name: String,
    pub vendor_code: Option<String>,
    pub gstin: Option<String>,
    /// `format_validated` (checksum only) or `internally_verified` (attested by a member).
    /// NETRA has no external GSTIN verification integration.
    pub gstin_status: Option<String>,
    pub contact_email: Option<String>,
    pub contact_phone: Option<String>,
    pub address: Option<String>,
    pub notes: Option<String>,
    pub status: String,
    pub status_reason: Option<String>,
    pub onboarding_status: String,
    pub onboarded_by: Option<Uuid>,
    pub onboarded_by_name: Option<String>,
    pub onboarded_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub row_version: i32,
}

const VENDOR_SELECT: &str = "SELECT v.id, v.legal_name, v.display_name, v.vendor_code, v.gstin, v.gstin_status,
        v.contact_email::text AS contact_email, v.contact_phone, v.address, v.notes, v.status, v.status_reason,
        v.onboarding_status, v.onboarded_by, ob.name AS onboarded_by_name, v.onboarded_at, v.created_by,
        cb.name AS created_by_name, v.created_at, v.updated_at, v.row_version
   FROM vendors v
   JOIN users cb ON cb.id = v.created_by
   LEFT JOIN users ob ON ob.id = v.onboarded_by";

async fn fetch_vendor(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
) -> Result<VendorView, ApiError> {
    sqlx::query_as::<_, VendorView>(sqlx::AssertSqlSafe(format!(
        "{VENDOR_SELECT} WHERE v.business_id = $1 AND v.id = $2"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(ApiError::NotFound)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateVendorRequest {
    legal_name: String,
    display_name: Option<String>,
    vendor_code: Option<String>,
    gstin: Option<String>,
    contact_email: Option<String>,
    contact_phone: Option<String>,
    address: Option<String>,
    notes: Option<String>,
    /// Set after the user has checked a "similar name" warning and confirmed it is a different vendor.
    #[serde(default)]
    confirm_not_duplicate: bool,
}

struct VendorFields {
    legal_name: String,
    display_name: String,
    vendor_code: Option<String>,
    gstin: Option<String>,
    contact_email: Option<String>,
    contact_phone: Option<String>,
    address: Option<String>,
    notes: Option<String>,
}

fn validate_legal_name(raw: &str, errors: &mut Vec<FieldError>) -> String {
    let v = raw.trim().to_owned();
    if !(2..=200).contains(&v.chars().count()) || v.chars().any(char::is_control) {
        errors.push(FieldError::new(
            "legal_name",
            "invalid",
            "Legal name must be 2 to 200 characters.",
        ));
    }
    v
}

fn validate_optional_identifiers(
    vendor_code: Option<String>,
    gstin: Option<String>,
    contact_email: Option<String>,
    contact_phone: Option<String>,
    errors: &mut Vec<FieldError>,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let blank = |v: Option<String>| v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let code = blank(vendor_code).and_then(|c| {
        norm::normalise_vendor_code(&c)
            .map_err(|m| errors.push(FieldError::new("vendor_code", "invalid", m)))
            .ok()
    });
    let gstin = blank(gstin).and_then(|g| {
        norm::validate_gstin(&g)
            .map_err(|m| errors.push(FieldError::new("gstin", "invalid", m)))
            .ok()
    });
    let email = blank(contact_email).and_then(|e| {
        norm::normalise_email(&e)
            .map_err(|m| errors.push(FieldError::new("contact_email", "invalid", m)))
            .ok()
    });
    let phone = blank(contact_phone).and_then(|p| {
        norm::normalise_phone(&p)
            .map_err(|m| errors.push(FieldError::new("contact_phone", "invalid", m)))
            .ok()
    });
    (code, gstin, email, phone)
}

impl CreateVendorRequest {
    fn validate(self) -> Result<(VendorFields, bool), ApiError> {
        let mut errors = Vec::new();
        let legal_name = validate_legal_name(&self.legal_name, &mut errors);
        let display_name = opt_text(self.display_name, "display_name", 120, &mut errors)
            .unwrap_or_else(|| legal_name.chars().take(120).collect());
        let (vendor_code, gstin, contact_email, contact_phone) = validate_optional_identifiers(
            self.vendor_code,
            self.gstin,
            self.contact_email,
            self.contact_phone,
            &mut errors,
        );
        let address = opt_text(self.address, "address", 500, &mut errors);
        let notes = opt_text(self.notes, "notes", 2000, &mut errors);
        if !errors.is_empty() {
            return Err(ApiError::Validation(errors));
        }
        Ok((
            VendorFields {
                legal_name,
                display_name,
                vendor_code,
                gstin,
                contact_email,
                contact_phone,
                address,
                notes,
            },
            self.confirm_not_duplicate,
        ))
    }
}

async fn create_vendor(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
    ApiJson(req): ApiJson<CreateVendorRequest>,
) -> Result<(StatusCode, Json<VendorView>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ManageVendors).await?;
    let (f, confirmed) = req.validate()?;
    let key = norm::name_key(&f.legal_name);
    if !confirmed {
        let similar: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM vendors WHERE business_id = $1 AND legal_name_key = $2)",
        )
        .bind(scope.business_id)
        .bind(&key)
        .fetch_one(&mut *tx)
        .await?;
        if similar {
            return Err(ApiError::Conflict(
                "A vendor with the same legal name already exists. Check it is a different supplier, then confirm.",
            ));
        }
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO vendors (business_id, legal_name, legal_name_key, display_name, vendor_code, gstin,
                              gstin_status, contact_email, contact_phone, address, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $6::text IS NULL THEN NULL ELSE 'format_validated' END,
                 $7, $8, $9, $10, $11)
         RETURNING id",
    )
    .bind(scope.business_id)
    .bind(&f.legal_name)
    .bind(&key)
    .bind(&f.display_name)
    .bind(&f.vendor_code)
    .bind(&f.gstin)
    .bind(&f.contact_email)
    .bind(&f.contact_phone)
    .bind(&f.address)
    .bind(&f.notes)
    .bind(scope.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        map_db(
            e,
            "A vendor with this GSTIN or vendor code already exists in this business.",
        )
    })?;
    record(
        &mut tx,
        &scope,
        "vendor.created",
        "vendor",
        id,
        id,
        json!({"gstin_provided": f.gstin.is_some(), "vendor_code": f.vendor_code}),
    )
    .await?;
    let view = fetch_vendor(&mut tx, scope.business_id, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(view)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    q: Option<String>,
    status: Option<String>,
    /// `needs_verification` or `verified`.
    verification: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct VendorListItem {
    id: Uuid,
    display_name: String,
    legal_name: String,
    vendor_code: Option<String>,
    gstin_status: Option<String>,
    status: String,
    onboarding_status: String,
    verified_domains: Vec<String>,
    verified_contacts: i64,
    active_payment_methods: i64,
    pending_payment_change: bool,
    /// Onboarding incomplete, no verified sender identity, or no active verified payment method.
    needs_verification: bool,
    #[serde(skip)]
    total: i64,
}

#[derive(Debug, Serialize)]
struct VendorList {
    vendors: Vec<VendorListItem>,
    total: i64,
    limit: i64,
    offset: i64,
}

async fn list_vendors(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
    ApiQuery(q): ApiQuery<ListQuery>,
) -> Result<Json<VendorList>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let page = Page {
        limit: q.limit,
        offset: q.offset,
    };
    let status = q.status.filter(|s| !s.is_empty());
    if status
        .as_deref()
        .is_some_and(|s| !["active", "inactive", "suspended"].contains(&s))
    {
        return Err(ApiError::validation(
            "status",
            "invalid_choice",
            "Use active, inactive or suspended.",
        ));
    }
    let verification = q.verification.filter(|s| !s.is_empty());
    if verification
        .as_deref()
        .is_some_and(|s| !["needs_verification", "verified"].contains(&s))
    {
        return Err(ApiError::validation(
            "verification",
            "invalid_choice",
            "Use needs_verification or verified.",
        ));
    }
    let search =
        q.q.map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(100).collect::<String>());
    let rows = sqlx::query_as::<_, VendorListItem>(
        "WITH base AS (
           SELECT v.id, v.display_name, v.legal_name, v.vendor_code, v.gstin_status, v.status, v.onboarding_status,
                  COALESCE((SELECT array_agg(d.domain_unicode ORDER BY d.domain) FROM vendor_domains d
                             WHERE d.business_id = v.business_id AND d.vendor_id = v.id
                               AND d.verification_status = 'verified'
                               AND (d.review_due_at IS NULL OR d.review_due_at > now())), '{}') AS verified_domains,
                  (SELECT count(*) FROM vendor_contacts c
                    WHERE c.business_id = v.business_id AND c.vendor_id = v.id AND c.verification_status = 'verified'
                      AND (c.review_due_at IS NULL OR c.review_due_at > now())) AS verified_contacts,
                  (SELECT count(*) FROM vendor_payment_methods m
                    WHERE m.business_id = v.business_id AND m.vendor_id = v.id AND m.status = 'active') AS active_payment_methods,
                  EXISTS (SELECT 1 FROM vendor_payment_change_requests r
                           WHERE r.business_id = v.business_id AND r.vendor_id = v.id
                             AND r.status IN ('verification_pending', 'awaiting_approval')
                             AND r.expires_at > now()) AS pending_payment_change
             FROM vendors v
            WHERE v.business_id = $1
              AND ($2::text IS NULL OR v.legal_name_key LIKE $3 OR lower(v.display_name) LIKE $3
                   OR lower(coalesce(v.vendor_code, '')) LIKE $3 OR v.gstin = upper($2))
              AND ($4::text IS NULL OR v.status = $4)
         ), flagged AS (
           SELECT *, (onboarding_status <> 'completed'
                      OR (cardinality(verified_domains) = 0 AND verified_contacts = 0)
                      OR active_payment_methods = 0) AS needs_verification
             FROM base
         )
         SELECT *, count(*) OVER () AS total FROM flagged
          WHERE $5::text IS NULL OR ($5 = 'needs_verification') = needs_verification
          ORDER BY lower(display_name), id
          LIMIT $6 OFFSET $7",
    )
    .bind(scope.business_id)
    .bind(search.as_deref())
    .bind(search.as_deref().map(|s| like_pattern(&s.to_lowercase())))
    .bind(status.as_deref())
    .bind(verification.as_deref())
    .bind(page.limit())
    .bind(page.offset())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(VendorList {
        total: rows.first().map_or(0, |r| r.total),
        vendors: rows,
        limit: page.limit(),
        offset: page.offset(),
    }))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct VendorSummary {
    total_vendors: i64,
    active_vendors: i64,
    inactive_vendors: i64,
    suspended_vendors: i64,
    pending_onboarding: i64,
    pending_payment_changes: i64,
    awaiting_approval: i64,
    vendors_needing_verification: i64,
}

async fn summary(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
) -> Result<Json<VendorSummary>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let s = sqlx::query_as::<_, VendorSummary>(
        "SELECT count(*) AS total_vendors,
                count(*) FILTER (WHERE v.status = 'active') AS active_vendors,
                count(*) FILTER (WHERE v.status = 'inactive') AS inactive_vendors,
                count(*) FILTER (WHERE v.status = 'suspended') AS suspended_vendors,
                count(*) FILTER (WHERE v.onboarding_status = 'pending') AS pending_onboarding,
                (SELECT count(*) FROM vendor_payment_change_requests r WHERE r.business_id = $1
                    AND r.status IN ('verification_pending', 'awaiting_approval') AND r.expires_at > now())
                    AS pending_payment_changes,
                (SELECT count(*) FROM vendor_payment_change_requests r WHERE r.business_id = $1
                    AND r.status = 'awaiting_approval' AND r.expires_at > now()) AS awaiting_approval,
                count(*) FILTER (WHERE v.onboarding_status <> 'completed'
                    OR NOT EXISTS (SELECT 1 FROM vendor_payment_methods m WHERE m.business_id = v.business_id
                                     AND m.vendor_id = v.id AND m.status = 'active')
                    OR NOT (EXISTS (SELECT 1 FROM vendor_domains d WHERE d.business_id = v.business_id
                                      AND d.vendor_id = v.id AND d.verification_status = 'verified'
                                      AND (d.review_due_at IS NULL OR d.review_due_at > now()))
                            OR EXISTS (SELECT 1 FROM vendor_contacts c WHERE c.business_id = v.business_id
                                      AND c.vendor_id = v.id AND c.verification_status = 'verified'
                                      AND (c.review_due_at IS NULL OR c.review_due_at > now()))))
                    AS vendors_needing_verification
           FROM vendors v WHERE v.business_id = $1",
    )
    .bind(scope.business_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(s))
}

async fn get_vendor(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<VendorView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let v = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateVendorRequest {
    row_version: i32,
    legal_name: Option<String>,
    display_name: Option<String>,
    /// Empty string clears the value.
    vendor_code: Option<String>,
    gstin: Option<String>,
    contact_email: Option<String>,
    contact_phone: Option<String>,
    address: Option<String>,
    notes: Option<String>,
}

async fn update_vendor(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<UpdateVendorRequest>,
) -> Result<Json<VendorView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ManageVendors).await?;
    let current = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    if current.row_version != req.row_version {
        return Err(ApiError::Conflict(
            "This vendor was changed by someone else. Reload and try again.",
        ));
    }
    let mut errors = Vec::new();
    let legal_name = req
        .legal_name
        .as_deref()
        .map(|n| validate_legal_name(n, &mut errors))
        .unwrap_or_else(|| current.legal_name.clone());
    let display_name = match req.display_name {
        Some(d) => opt_text(Some(d), "display_name", 120, &mut errors)
            .unwrap_or_else(|| legal_name.chars().take(120).collect()),
        None => current.display_name.clone(),
    };
    let keep = |new: &Option<String>, old: &Option<String>| match new {
        None => old.clone(),
        Some(s) => Some(s.clone()),
    };
    let (vendor_code, gstin, contact_email, contact_phone) = validate_optional_identifiers(
        keep(&req.vendor_code, &current.vendor_code),
        keep(&req.gstin, &current.gstin),
        keep(&req.contact_email, &current.contact_email),
        keep(&req.contact_phone, &current.contact_phone),
        &mut errors,
    );
    let address = opt_text(
        keep(&req.address, &current.address),
        "address",
        500,
        &mut errors,
    );
    let notes = opt_text(keep(&req.notes, &current.notes), "notes", 2000, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    // A changed GSTIN loses any internal verification.
    let gstin_status = match (&gstin, &current.gstin) {
        (None, _) => None,
        (Some(new), Some(old)) if new == old => current.gstin_status.clone(),
        (Some(_), _) => Some("format_validated".to_owned()),
    };
    let updated = sqlx::query(
        "UPDATE vendors SET legal_name = $3, legal_name_key = $4, display_name = $5, vendor_code = $6,
                gstin = $7, gstin_status = $8, contact_email = $9, contact_phone = $10, address = $11,
                notes = $12, row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $13",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(&legal_name)
    .bind(norm::name_key(&legal_name))
    .bind(&display_name)
    .bind(&vendor_code)
    .bind(&gstin)
    .bind(&gstin_status)
    .bind(&contact_email)
    .bind(&contact_phone)
    .bind(&address)
    .bind(&notes)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        map_db(
            e,
            "A vendor with this GSTIN or vendor code already exists in this business.",
        )
    })?;
    if updated.rows_affected() != 1 {
        return Err(ApiError::Conflict(
            "This vendor was changed by someone else. Reload and try again.",
        ));
    }
    let changed: Vec<&str> = [
        ("legal_name", legal_name != current.legal_name),
        ("display_name", display_name != current.display_name),
        ("vendor_code", vendor_code != current.vendor_code),
        ("gstin", gstin != current.gstin),
        ("contact_email", contact_email != current.contact_email),
        ("contact_phone", contact_phone != current.contact_phone),
        ("address", address != current.address),
        ("notes", notes != current.notes),
    ]
    .into_iter()
    .filter_map(|(k, c)| c.then_some(k))
    .collect();
    record(
        &mut tx,
        &scope,
        "vendor.updated",
        "vendor",
        vendor_id,
        vendor_id,
        json!({"changed_fields": changed}),
    )
    .await?;
    let view = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusRequest {
    status: String,
    reason: Option<String>,
    row_version: i32,
}

async fn change_status(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<StatusRequest>,
) -> Result<Json<VendorView>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    let current = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let reason = opt_text(req.reason, "reason", 500, &mut errors);
    let target = req.status.as_str();
    if !["active", "inactive", "suspended"].contains(&target) {
        errors.push(FieldError::new(
            "status",
            "invalid_choice",
            "Use active, inactive or suspended.",
        ));
    }
    if target == "suspended" && reason.is_none() {
        errors.push(FieldError::new(
            "reason",
            "required",
            "Give a reason for suspending the vendor.",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    if target == current.status {
        return Err(ApiError::Conflict("The vendor already has this status."));
    }
    // Suspending is protective (either duty); lifting a suspension needs the verifier duty.
    match (current.status.as_str(), target) {
        (_, "suspended") => require_any(
            scope.role,
            &[Permission::ManageVendors, Permission::VerifyVendorChanges],
        )?,
        ("suspended", _) => require_any(scope.role, &[Permission::VerifyVendorChanges])?,
        _ => require_any(scope.role, &[Permission::ManageVendors])?,
    }
    let n = sqlx::query(
        "UPDATE vendors SET status = $3, status_reason = $4, row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $5",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(target)
    .bind(&reason)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n != 1 {
        return Err(ApiError::Conflict(
            "This vendor was changed by someone else. Reload and try again.",
        ));
    }
    record(
        &mut tx,
        &scope,
        "vendor.status_changed",
        "vendor",
        vendor_id,
        vendor_id,
        json!({"from": current.status, "to": target}),
    )
    .await?;
    let view = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnboardingRequest {
    method: String,
    notes: Option<String>,
    /// The verifier checked the GSTIN against an official record themselves.
    #[serde(default)]
    gstin_internally_verified: bool,
    row_version: i32,
}

async fn complete_onboarding(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<OnboardingRequest>,
) -> Result<Json<VendorView>, ApiError> {
    let (mut tx, scope) = begin(
        &state,
        &session,
        business_id,
        Permission::VerifyVendorChanges,
    )
    .await?;
    let current = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let notes = opt_text(req.notes, "notes", 1000, &mut errors);
    if !IDENTITY_VERIFICATION_METHODS.contains(&req.method.as_str()) {
        errors.push(FieldError::new(
            "method",
            "invalid_choice",
            "Choose how the vendor was verified.",
        ));
    }
    if req.gstin_internally_verified && current.gstin.is_none() {
        errors.push(FieldError::new(
            "gstin_internally_verified",
            "invalid",
            "The vendor has no GSTIN.",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    if current.onboarding_status == "completed" {
        return Err(ApiError::Conflict("Onboarding is already complete."));
    }
    if current.created_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "The person who registered a vendor cannot also complete its onboarding.",
        ));
    }
    let n = sqlx::query(
        "UPDATE vendors SET onboarding_status = 'completed', onboarded_by = $3, onboarded_at = now(),
                gstin_status = CASE WHEN $4 THEN 'internally_verified' ELSE gstin_status END,
                row_version = row_version + 1
          WHERE business_id = $1 AND id = $2 AND row_version = $5 AND onboarding_status = 'pending'",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(scope.user_id)
    .bind(req.gstin_internally_verified)
    .bind(req.row_version)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?
    .rows_affected();
    if n != 1 {
        return Err(ApiError::Conflict(
            "This vendor was changed by someone else. Reload and try again.",
        ));
    }
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        "vendor",
        vendor_id,
        "onboarding_completed",
        Some(&req.method),
        None,
        None,
        notes.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        "vendor.onboarding_completed",
        "vendor",
        vendor_id,
        vendor_id,
        json!({"method": req.method, "gstin_internally_verified": req.gstin_internally_verified}),
    )
    .await?;
    let view = fetch_vendor(&mut tx, scope.business_id, vendor_id).await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct ActivityItem {
    id: Uuid,
    action: String,
    resource_type: String,
    resource_id: Option<Uuid>,
    actor_user_id: Option<Uuid>,
    actor_name: Option<String>,
    metadata: Value,
    created_at: DateTime<Utc>,
}

/// Vendor-related audit events (metadata is sanitised; never payment details). Visible to every
/// member who can see the vendor, so the timeline explains who changed what.
async fn activity(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let items = sqlx::query_as::<_, ActivityItem>(
        "SELECT a.id, a.action, a.resource_type, a.resource_id, a.actor_user_id, u.name AS actor_name,
                a.metadata, a.created_at
           FROM audit_logs a LEFT JOIN users u ON u.id = a.actor_user_id
          WHERE a.business_id = $1 AND a.action LIKE 'vendor.%' AND a.metadata ->> 'vendor_id' = $2
          ORDER BY a.created_at DESC, a.id DESC LIMIT 200",
    )
    .bind(scope.business_id)
    .bind(vendor_id.to_string())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "events": items })))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct VerificationEventView {
    id: Uuid,
    subject_type: String,
    subject_id: Uuid,
    action: String,
    method: Option<String>,
    trusted_contact_id: Option<Uuid>,
    evidence_sha256: Option<String>,
    notes: Option<String>,
    actor_id: Uuid,
    actor_name: String,
    created_at: DateTime<Utc>,
}

async fn verification_events(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let items = sqlx::query_as::<_, VerificationEventView>(
        "SELECT e.id, e.subject_type, e.subject_id, e.action, e.method, e.trusted_contact_id, e.evidence_sha256,
                e.notes, e.actor_id, u.name AS actor_name, e.created_at
           FROM vendor_verification_events e JOIN users u ON u.id = e.actor_id
          WHERE e.business_id = $1 AND e.vendor_id = $2
          ORDER BY e.created_at DESC, e.id DESC LIMIT 500",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "events": items })))
}

// ------------------------------------------------------------------------------ contacts & domains

const EFFECTIVE: &str = "CASE WHEN x.verification_status = 'verified' AND x.review_due_at IS NOT NULL
                               AND x.review_due_at <= now() THEN 'expired' ELSE x.verification_status END";

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ContactView {
    pub id: Uuid,
    pub kind: String,
    pub contact_name: Option<String>,
    pub role_title: Option<String>,
    pub value: String,
    pub normalized_value: String,
    /// Effective status (`verified` past its review date reads as `expired`).
    pub verification_status: String,
    pub verification_method: Option<String>,
    pub verified_by: Option<Uuid>,
    pub verified_by_name: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub review_due_at: Option<DateTime<Utc>>,
    pub notes: Option<String>,
    pub created_by: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
}

async fn fetch_contacts(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
    contact_id: Option<Uuid>,
) -> Result<Vec<ContactView>, ApiError> {
    Ok(sqlx::query_as::<_, ContactView>(sqlx::AssertSqlSafe(format!(
        "SELECT x.id, x.kind, x.contact_name, x.role_title, x.value, x.normalized_value,
                {EFFECTIVE} AS verification_status, x.verification_method, x.verified_by,
                vb.name AS verified_by_name, x.verified_at, x.review_due_at, x.notes, x.created_by,
                cb.name AS created_by_name, x.created_at
           FROM vendor_contacts x JOIN users cb ON cb.id = x.created_by LEFT JOIN users vb ON vb.id = x.verified_by
          WHERE x.business_id = $1 AND x.vendor_id = $2 AND ($3::uuid IS NULL OR x.id = $3)
          ORDER BY x.created_at"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .bind(contact_id)
    .fetch_all(&mut *conn)
    .await?)
}

async fn list_contacts(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let contacts = fetch_contacts(&mut tx, scope.business_id, vendor_id, None).await?;
    tx.commit().await?;
    Ok(Json(json!({ "contacts": contacts })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddContactRequest {
    kind: String,
    value: String,
    contact_name: Option<String>,
    role_title: Option<String>,
    notes: Option<String>,
    /// Mark as waiting for an independent verification (otherwise `unverified`).
    #[serde(default)]
    request_verification: bool,
}

async fn add_contact(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<AddContactRequest>,
) -> Result<(StatusCode, Json<ContactView>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ManageVendors).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let normalized = match req.kind.as_str() {
        "email" => norm::normalise_email(&req.value)
            .map_err(|m| errors.push(FieldError::new("value", "invalid", m)))
            .ok(),
        "phone" => norm::normalise_phone(&req.value)
            .map_err(|m| errors.push(FieldError::new("value", "invalid", m)))
            .ok(),
        _ => {
            errors.push(FieldError::new(
                "kind",
                "invalid_choice",
                "Use email or phone.",
            ));
            None
        }
    };
    let contact_name = opt_text(req.contact_name, "contact_name", 120, &mut errors);
    let role_title = opt_text(req.role_title, "role_title", 120, &mut errors);
    let notes = opt_text(req.notes, "notes", 1000, &mut errors);
    let value = req.value.trim().chars().take(320).collect::<String>();
    let Some(normalized) = normalized.filter(|_| errors.is_empty()) else {
        return Err(ApiError::Validation(errors));
    };
    let status = if req.request_verification {
        "pending_verification"
    } else {
        "unverified"
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO vendor_contacts (business_id, vendor_id, kind, contact_name, role_title, value,
                                      normalized_value, verification_status, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(&req.kind)
    .bind(&contact_name)
    .bind(&role_title)
    .bind(&value)
    .bind(&normalized)
    .bind(status)
    .bind(&notes)
    .bind(scope.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| map_db(e, "This contact is already registered for the vendor."))?;
    record(
        &mut tx,
        &scope,
        "vendor.contact_added",
        "vendor_contact",
        id,
        vendor_id,
        json!({"kind": req.kind, "status": status}),
    )
    .await?;
    let view = fetch_contacts(&mut tx, scope.business_id, vendor_id, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(view)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyIdentityRequest {
    method: String,
    notes: Option<String>,
    /// When the attestation should be reviewed again (after this it reads as `expired`).
    review_due_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentityStatusRequest {
    /// `revoked`, `rejected` or `pending_verification`.
    status: String,
    reason: String,
}

/// Shared verify/status logic for `vendor_contacts` and `vendor_domains`.
#[derive(Clone, Copy)]
enum Identity {
    Contact,
    Domain,
}

impl Identity {
    fn table(self) -> &'static str {
        match self {
            Self::Contact => "vendor_contacts",
            Self::Domain => "vendor_domains",
        }
    }
    fn subject(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::Domain => "domain",
        }
    }
    fn audit(self, verified: bool) -> &'static str {
        match (self, verified) {
            (Self::Contact, true) => "vendor.contact_verified",
            (Self::Contact, false) => "vendor.contact_status_changed",
            (Self::Domain, true) => "vendor.domain_verified",
            (Self::Domain, false) => "vendor.domain_status_changed",
        }
    }
    fn resource(self) -> &'static str {
        match self {
            Self::Contact => "vendor_contact",
            Self::Domain => "vendor_domain",
        }
    }
}

async fn verify_identity(
    state: &AppState,
    session: &AuthSession,
    (business_id, vendor_id, id): (Uuid, Uuid, Uuid),
    kind: Identity,
    req: VerifyIdentityRequest,
) -> Result<(), ApiError> {
    let (mut tx, scope) =
        begin(state, session, business_id, Permission::VerifyVendorChanges).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let notes = opt_text(req.notes, "notes", 1000, &mut errors);
    if !IDENTITY_VERIFICATION_METHODS.contains(&req.method.as_str()) {
        errors.push(FieldError::new(
            "method",
            "invalid_choice",
            "Choose how this was independently verified.",
        ));
    }
    if req.review_due_at.is_some_and(|d| d <= Utc::now()) {
        errors.push(FieldError::new(
            "review_due_at",
            "invalid",
            "The review date must be in the future.",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let row: Option<(Uuid, String, Option<DateTime<Utc>>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT created_by, verification_status, review_due_at FROM {} WHERE business_id = $1 AND vendor_id = $2 AND id = $3 FOR UPDATE",
        kind.table()
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (created_by, status, due) = row.ok_or(ApiError::NotFound)?;
    let expired = status == "verified" && due.is_some_and(|d| d <= Utc::now());
    if !(["unverified", "pending_verification", "expired"].contains(&status.as_str()) || expired) {
        return Err(ApiError::Conflict(
            "Only unverified, pending or expired records can be verified.",
        ));
    }
    if created_by == scope.user_id {
        return Err(ApiError::Forbidden(
            "The person who added this record cannot also verify it.",
        ));
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {} SET verification_status = 'verified', verification_method = $4, verified_by = $5,
                verified_at = now(), review_due_at = $6
          WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
        kind.table()
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(id)
    .bind(&req.method)
    .bind(scope.user_id)
    .bind(req.review_due_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        kind.subject(),
        id,
        "verified",
        Some(&req.method),
        None,
        None,
        notes.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        kind.audit(true),
        kind.resource(),
        id,
        vendor_id,
        json!({"method": req.method}),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn identity_status(
    state: &AppState,
    session: &AuthSession,
    (business_id, vendor_id, id): (Uuid, Uuid, Uuid),
    kind: Identity,
    req: IdentityStatusRequest,
) -> Result<(), ApiError> {
    let (mut tx, scope) = begin(state, session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let reason = opt_text(Some(req.reason), "reason", 500, &mut errors);
    if reason.is_none() {
        errors.push(FieldError::new("reason", "required", "Give a reason."));
    }
    let target = req.status.as_str();
    if !["revoked", "rejected", "pending_verification"].contains(&target) {
        errors.push(FieldError::new(
            "status",
            "invalid_choice",
            "Use revoked, rejected or pending_verification.",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    match target {
        // Withdrawing trust is protective: either duty may do it.
        "revoked" | "rejected" => require_any(
            scope.role,
            &[Permission::ManageVendors, Permission::VerifyVendorChanges],
        )?,
        _ => require_any(scope.role, &[Permission::ManageVendors])?,
    }
    let current: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT verification_status FROM {} WHERE business_id = $1 AND vendor_id = $2 AND id = $3 FOR UPDATE",
        kind.table()
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let current = current.ok_or(ApiError::NotFound)?;
    let allowed = match target {
        "revoked" => current == "verified" || current == "expired",
        "rejected" => current == "unverified" || current == "pending_verification",
        _ => current == "unverified",
    };
    if !allowed {
        return Err(ApiError::Conflict(
            "That status change is not allowed from the current status.",
        ));
    }
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE {} SET verification_status = $4 WHERE business_id = $1 AND vendor_id = $2 AND id = $3",
        kind.table()
    )))
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(id)
    .bind(target)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_db(e, "conflict"))?;
    verification_event(
        &mut tx,
        &scope,
        vendor_id,
        kind.subject(),
        id,
        target,
        None,
        None,
        None,
        reason.as_deref(),
    )
    .await?;
    record(
        &mut tx,
        &scope,
        kind.audit(false),
        kind.resource(),
        id,
        vendor_id,
        json!({"from": current, "to": target}),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn verify_contact(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, contact_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(req): ApiJson<VerifyIdentityRequest>,
) -> Result<Json<ContactView>, ApiError> {
    verify_identity(
        &state,
        &session,
        (business_id, vendor_id, contact_id),
        Identity::Contact,
        req,
    )
    .await?;
    contact_view(&state, &session, business_id, vendor_id, contact_id).await
}

async fn contact_status(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, contact_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(req): ApiJson<IdentityStatusRequest>,
) -> Result<Json<ContactView>, ApiError> {
    identity_status(
        &state,
        &session,
        (business_id, vendor_id, contact_id),
        Identity::Contact,
        req,
    )
    .await?;
    contact_view(&state, &session, business_id, vendor_id, contact_id).await
}

async fn contact_view(
    state: &AppState,
    session: &AuthSession,
    business_id: Uuid,
    vendor_id: Uuid,
    contact_id: Uuid,
) -> Result<Json<ContactView>, ApiError> {
    let (mut tx, scope) = begin(state, session, business_id, Permission::ViewBusiness).await?;
    let v = fetch_contacts(&mut tx, scope.business_id, vendor_id, Some(contact_id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct DomainView {
    pub id: Uuid,
    pub domain: String,
    pub domain_unicode: String,
    pub allow_subdomains: bool,
    pub verification_status: String,
    pub verification_method: Option<String>,
    pub verified_by: Option<Uuid>,
    pub verified_by_name: Option<String>,
    pub verified_at: Option<DateTime<Utc>>,
    pub review_due_at: Option<DateTime<Utc>>,
    pub notes: Option<String>,
    pub created_by: Uuid,
    pub created_by_name: String,
    pub created_at: DateTime<Utc>,
}

async fn fetch_domains(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
    domain_id: Option<Uuid>,
) -> Result<Vec<DomainView>, ApiError> {
    Ok(sqlx::query_as::<_, DomainView>(sqlx::AssertSqlSafe(format!(
        "SELECT x.id, x.domain, x.domain_unicode, x.allow_subdomains, {EFFECTIVE} AS verification_status,
                x.verification_method, x.verified_by, vb.name AS verified_by_name, x.verified_at, x.review_due_at,
                x.notes, x.created_by, cb.name AS created_by_name, x.created_at
           FROM vendor_domains x JOIN users cb ON cb.id = x.created_by LEFT JOIN users vb ON vb.id = x.verified_by
          WHERE x.business_id = $1 AND x.vendor_id = $2 AND ($3::uuid IS NULL OR x.id = $3)
          ORDER BY x.created_at"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .bind(domain_id)
    .fetch_all(&mut *conn)
    .await?)
}

async fn list_domains(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ViewBusiness).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let domains = fetch_domains(&mut tx, scope.business_id, vendor_id, None).await?;
    tx.commit().await?;
    Ok(Json(json!({ "domains": domains })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddDomainRequest {
    domain: String,
    #[serde(default)]
    allow_subdomains: bool,
    notes: Option<String>,
    #[serde(default)]
    request_verification: bool,
}

async fn add_domain(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id)): PathIds<(Uuid, Uuid)>,
    ApiJson(req): ApiJson<AddDomainRequest>,
) -> Result<(StatusCode, Json<DomainView>), ApiError> {
    let (mut tx, scope) = begin(&state, &session, business_id, Permission::ManageVendors).await?;
    vendor_status(&mut tx, scope.business_id, vendor_id).await?;
    let mut errors = Vec::new();
    let notes = opt_text(req.notes, "notes", 1000, &mut errors);
    let parsed = norm::normalise_domain(&req.domain)
        .map_err(|m| errors.push(FieldError::new("domain", "invalid", m)))
        .ok();
    if let Some((ascii, _)) = &parsed {
        if norm::is_public_mail_domain(ascii) {
            errors.push(FieldError::new(
                "domain",
                "public_mail_domain",
                "Anyone can create an address on this public email service. Register the vendor's exact email address as a contact instead.",
            ));
        } else if norm::is_public_suffix(ascii) {
            errors.push(FieldError::new(
                "domain",
                "public_suffix",
                "This is a registry suffix, not an organisation's domain.",
            ));
        }
    }
    let Some((ascii, unicode)) = parsed.filter(|_| errors.is_empty()) else {
        return Err(ApiError::Validation(errors));
    };
    let status = if req.request_verification {
        "pending_verification"
    } else {
        "unverified"
    };
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO vendor_domains (business_id, vendor_id, domain, domain_unicode, allow_subdomains,
                                     verification_status, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(scope.business_id)
    .bind(vendor_id)
    .bind(&ascii)
    .bind(&unicode)
    .bind(req.allow_subdomains)
    .bind(status)
    .bind(&notes)
    .bind(scope.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| map_db(e, "This domain is already registered for the vendor."))?;
    record(
        &mut tx,
        &scope,
        "vendor.domain_added",
        "vendor_domain",
        id,
        vendor_id,
        json!({"domain": ascii, "allow_subdomains": req.allow_subdomains}),
    )
    .await?;
    let view = fetch_domains(&mut tx, scope.business_id, vendor_id, Some(id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn domain_view(
    state: &AppState,
    session: &AuthSession,
    business_id: Uuid,
    vendor_id: Uuid,
    domain_id: Uuid,
) -> Result<Json<DomainView>, ApiError> {
    let (mut tx, scope) = begin(state, session, business_id, Permission::ViewBusiness).await?;
    let v = fetch_domains(&mut tx, scope.business_id, vendor_id, Some(domain_id))
        .await?
        .pop()
        .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(v))
}

async fn verify_domain(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, domain_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(req): ApiJson<VerifyIdentityRequest>,
) -> Result<Json<DomainView>, ApiError> {
    verify_identity(
        &state,
        &session,
        (business_id, vendor_id, domain_id),
        Identity::Domain,
        req,
    )
    .await?;
    domain_view(&state, &session, business_id, vendor_id, domain_id).await
}

async fn domain_status(
    State(state): State<AppState>,
    session: AuthSession,
    PathIds((business_id, vendor_id, domain_id)): PathIds<(Uuid, Uuid, Uuid)>,
    ApiJson(req): ApiJson<IdentityStatusRequest>,
) -> Result<Json<DomainView>, ApiError> {
    identity_status(
        &state,
        &session,
        (business_id, vendor_id, domain_id),
        Identity::Domain,
        req,
    )
    .await?;
    domain_view(&state, &session, business_id, vendor_id, domain_id).await
}
