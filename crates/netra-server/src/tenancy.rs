//! Transaction-scoped PostgreSQL context for Row-Level Security.
//!
//! All settings use `set_config(..., true)` (transaction-local). They vanish at
//! COMMIT or ROLLBACK, so a pooled connection never carries one request's
//! context into another. If a transaction is dropped without commit, SQLx rolls
//! it back before the connection is reused.
//!
//! These settings do not authenticate anything. Callers must authenticate the
//! user first and, for business context, verify membership (see
//! `modules::businesses::access::authorize`). The RLS policies only enforce
//! that queries stay inside the context the application established.

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

/// Begin a transaction carrying the authenticated user's identity.
pub async fn begin_for_user(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    set_user_context(&mut tx, user_id).await?;
    Ok(tx)
}

pub async fn set_user_context(conn: &mut PgConnection, user_id: Uuid) -> Result<(), sqlx::Error> {
    set_local(conn, "app.current_user_id", &user_id.to_string()).await
}

/// Only call after membership in `business_id` has been verified.
pub async fn set_business_context(
    conn: &mut PgConnection,
    business_id: Uuid,
) -> Result<(), sqlx::Error> {
    set_local(conn, "app.current_business_id", &business_id.to_string()).await
}

/// Lets the invitation SELECT policy match exactly one token hash.
pub async fn set_invitation_token_context(
    conn: &mut PgConnection,
    token_hash_hex: &str,
) -> Result<(), sqlx::Error> {
    set_local(conn, "app.invitation_token_hash", token_hash_hex).await
}

async fn set_local(conn: &mut PgConnection, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config($1, $2, true)")
        .bind(key)
        .bind(value)
        .execute(conn)
        .await?;
    Ok(())
}
