//! Business workspace data access. All functions expect a transaction whose
//! RLS context has been set as documented on each function.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{ApiError, FieldError};
use crate::modules::audit::{self, AuditEvent};
use crate::modules::auth::rbac::Role;
use crate::tenancy;

pub const BUSINESS_TYPES: [&str; 6] = [
    "sole_proprietorship",
    "partnership",
    "llp",
    "private_limited",
    "public_limited",
    "other",
];

pub fn validate_business_type(raw: Option<&str>) -> Result<&'static str, FieldError> {
    let raw = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("other");
    BUSINESS_TYPES
        .iter()
        .copied()
        .find(|t| *t == raw)
        .ok_or_else(|| {
            FieldError::new(
                "business_type",
                "invalid_choice",
                format!(
                    "Business type must be one of: {}.",
                    BUSINESS_TYPES.join(", ")
                ),
            )
        })
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct BusinessView {
    pub id: Uuid,
    pub business_name: String,
    pub business_type: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MembershipView {
    pub business_id: Uuid,
    pub business_name: String,
    pub business_type: String,
    pub role: String,
    pub status: String,
    pub joined_at: DateTime<Utc>,
}

/// Create a business with the caller as `owner`.
///
/// Requires user context and no business context. The new business's own ID
/// becomes the business context: the creator is authorized for a business
/// they are creating.
pub async fn create_business(
    conn: &mut PgConnection,
    user_id: Uuid,
    business_name: &str,
    business_type: &str,
) -> Result<BusinessView, ApiError> {
    let id = Uuid::now_v7();
    tenancy::set_business_context(conn, id).await?;

    let business = sqlx::query_as::<_, BusinessView>(
        "INSERT INTO businesses (id, business_name, business_type, created_by)
         VALUES ($1, $2, $3, $4)
         RETURNING id, business_name, business_type, created_at",
    )
    .bind(id)
    .bind(business_name)
    .bind(business_type)
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?;

    let membership_id: Uuid = sqlx::query_scalar(
        "INSERT INTO business_memberships (business_id, user_id, role)
         VALUES ($1, $2, 'owner') RETURNING id",
    )
    .bind(id)
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?;

    audit::record(
        conn,
        AuditEvent::new("business.created", "business")
            .business(id)
            .actor(user_id)
            .resource(id)
            .metadata(json!({ "business_type": business_type })),
    )
    .await?;
    audit::record(
        conn,
        AuditEvent::new("membership.created", "business_membership")
            .business(id)
            .actor(user_id)
            .resource(membership_id)
            .metadata(json!({ "user_id": user_id, "role": Role::Owner.as_str(), "via": "business_creation" })),
    )
    .await?;
    Ok(business)
}

/// Active memberships of the current user. Requires user context and no
/// business context (RLS then exposes only the user's own memberships).
pub async fn list_memberships(
    conn: &mut PgConnection,
    user_id: Uuid,
) -> Result<Vec<MembershipView>, sqlx::Error> {
    sqlx::query_as::<_, MembershipView>(
        "SELECT b.id AS business_id, b.business_name, b.business_type,
                m.role, m.status, m.created_at AS joined_at
           FROM business_memberships m
           JOIN businesses b ON b.id = m.business_id
          WHERE m.user_id = $1 AND m.status = 'active'
          ORDER BY lower(b.business_name), b.id",
    )
    .bind(user_id)
    .fetch_all(conn)
    .await
}
