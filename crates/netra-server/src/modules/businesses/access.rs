//! The single authorization gate for business-scoped requests.
//!
//! Order, on every protected business request:
//! 1. authenticate: the caller holds an [`AuthSession`] (validated per request);
//! 2. verify membership: an active `business_memberships` row for (business, user);
//! 3. verify role: `rbac::allows(role, permission)`;
//! 4. only then set `app.current_business_id`, so RLS confines every further
//!    query in this transaction to that business.
//!
//! A missing membership yields `404`, never `403`, so callers cannot probe
//! which business IDs exist (IDOR protection).

use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::ApiError;
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::{self, Permission, Role};
use crate::tenancy;

/// Proof that the caller was authorized for one business in this transaction.
#[derive(Debug, Clone, Copy)]
pub struct BusinessScope {
    pub business_id: Uuid,
    pub user_id: Uuid,
    pub role: Role,
}

/// `conn` must be a transaction started with `tenancy::begin_for_user` for
/// `session.user_id`, with no business context set yet.
pub async fn authorize(
    conn: &mut PgConnection,
    session: &AuthSession,
    business_id: Uuid,
    permission: Permission,
) -> Result<BusinessScope, ApiError> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM business_memberships
          WHERE business_id = $1 AND user_id = $2 AND status = 'active'",
    )
    .bind(business_id)
    .bind(session.user_id)
    .fetch_optional(&mut *conn)
    .await?;

    let role = role
        .as_deref()
        .and_then(Role::parse)
        .ok_or(ApiError::NotFound)?;
    if !rbac::allows(role, permission) {
        return Err(ApiError::Forbidden(
            "Your role does not permit this action.",
        ));
    }

    tenancy::set_business_context(conn, business_id).await?;
    Ok(BusinessScope {
        business_id,
        user_id: session.user_id,
        role,
    })
}
