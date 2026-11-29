//! **vendors** (Module 1, Vendor Intelligence Engine): the verified business facts NETRA compares
//! incoming communications against.
//!
//! - [`routes`]: vendor profiles, contacts and domains (with verification attestations).
//! - [`payments`]: versioned, encrypted payment methods and the maker-checker change workflow.
//! - [`history`]: user-recorded payment observations (not bank-confirmed).
//! - [`facts`]: the read-only interface the risk engine uses (no other module reads these tables).
//! - [`normalise`]: identifier normalisation and format checks (never "verification").
//!
//! Invariants (AGENTS.md §6 rules 8–11): payment details are never overwritten (new versions start
//! pending; the previous verified version stays active until an approval commits); no model or
//! automated component verifies or approves anything; requester, verifier and approver of a payment
//! change are three different people; every consequential change writes an audit event.

pub mod facts;
pub mod history;
pub mod normalise;
pub mod payments;
pub mod routes;

use axum::Router;
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::crypto::FieldVault;
use crate::error::ApiError;
use crate::modules::auth::rbac::{self, Permission, Role};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(routes::routes())
        .merge(payments::routes())
        .merge(history::routes())
}

/// How long a payment change request stays open before it expires.
pub const CHANGE_REQUEST_TTL_DAYS: i32 = 14;

/// Verification methods for contacts and domains (attested by an authorised member).
pub const IDENTITY_VERIFICATION_METHODS: [&str; 6] = [
    "callback_known_number",
    "in_person",
    "existing_contract",
    "signed_letter",
    "video_call",
    "other",
];

pub(crate) fn vault(state: &AppState) -> Result<&FieldVault, ApiError> {
    state.vault.as_deref().ok_or_else(|| {
        tracing::warn!("payment-detail encryption keys are not configured");
        ApiError::DependencyUnavailable
    })
}

/// The caller's role allows at least one of the permissions.
pub(crate) fn require_any(role: Role, permissions: &[Permission]) -> Result<(), ApiError> {
    if permissions.iter().any(|p| rbac::allows(role, *p)) {
        Ok(())
    } else {
        Err(ApiError::Forbidden(
            "Your role does not permit this action.",
        ))
    }
}

/// Map database errors: unique violations to the given conflict message, trigger/CHECK safety
/// rules to a generic conflict, everything else to an internal error.
pub(crate) fn map_db(err: sqlx::Error, unique_message: &'static str) -> ApiError {
    if let sqlx::Error::Database(db) = &err {
        if db.is_unique_violation() {
            return ApiError::Conflict(unique_message);
        }
        match db.code().as_deref() {
            Some("P0001") => {
                return ApiError::Conflict(
                    "This change is not allowed in the record's current state.",
                );
            }
            Some("23514") => {
                return ApiError::Conflict("The change violates a safety rule.");
            }
            Some("23503") => return ApiError::NotFound,
            _ => {}
        }
    }
    ApiError::from(err)
}

/// Pagination (`limit` 1–100, default 50).
#[derive(Debug, Default, Deserialize, Clone, Copy)]
pub struct Page {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

impl Page {
    pub fn limit(&self) -> i64 {
        self.limit.unwrap_or(50).clamp(1, 100)
    }
    pub fn offset(&self) -> i64 {
        self.offset.unwrap_or(0).clamp(0, 1_000_000)
    }
}

/// Escape `%`, `_` and `\` for a LIKE pattern.
pub(crate) fn like_pattern(raw: &str) -> String {
    let mut out = String::from("%");
    for c in raw.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// The vendor exists in the active business (RLS confines the lookup). `404` otherwise, which is
/// also what another business's vendor ID yields.
pub(crate) async fn vendor_status(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
) -> Result<String, ApiError> {
    sqlx::query_scalar("SELECT status FROM vendors WHERE business_id = $1 AND id = $2")
        .bind(business_id)
        .bind(vendor_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(ApiError::NotFound)
}

pub(crate) fn opt_text(
    v: Option<String>,
    field: &'static str,
    max: usize,
    errors: &mut Vec<crate::error::FieldError>,
) -> Option<String> {
    let v = v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if v.as_ref().is_some_and(|s| s.chars().count() > max) {
        errors.push(crate::error::FieldError::new(
            field,
            "too_long",
            format!("At most {max} characters."),
        ));
    }
    if v.as_ref()
        .is_some_and(|s| s.chars().any(|c| c.is_control() && c != '\n'))
    {
        errors.push(crate::error::FieldError::new(
            field,
            "invalid",
            "Control characters are not allowed.",
        ));
    }
    v
}

pub(crate) fn sha256_field(
    v: Option<String>,
    errors: &mut Vec<crate::error::FieldError>,
) -> Option<String> {
    let v = v.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    if v.as_ref()
        .is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        errors.push(crate::error::FieldError::new(
            "evidence_sha256",
            "invalid",
            "Must be the 64-character SHA-256 shown for uploaded evidence.",
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(like_pattern("a%b_c\\"), "%a\\%b\\_c\\\\%");
    }

    #[test]
    fn page_bounds() {
        let p = Page {
            limit: Some(1000),
            offset: Some(-5),
        };
        assert_eq!((p.limit(), p.offset()), (100, 0));
        assert_eq!(Page::default().limit(), 50);
    }
}
