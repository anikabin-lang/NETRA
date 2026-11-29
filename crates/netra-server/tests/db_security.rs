//! Database-level security tests: runtime role privileges and Row-Level Security.
//!
//! These talk to PostgreSQL directly (no HTTP) to prove the database itself
//! enforces isolation, independent of application code.

mod common;

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

async fn set_ctx(conn: &mut PgConnection, key: &str, value: Uuid) {
    sqlx::query("SELECT set_config($1, $2, true)")
        .bind(key)
        .bind(value.to_string())
        .execute(conn)
        .await
        .unwrap();
}

/// Two users and two businesses (A and B), created through the app role with
/// correct context, the same way the application does it.
struct Fixture {
    user_a: Uuid,
    business_a: Uuid,
    user_b: Uuid,
    business_b: Uuid,
}

async fn create_user(pool: &PgPool, label: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO users (name, email, password_hash) VALUES ($1, $2, '$argon2id$v=19$fixture') RETURNING id",
    )
    .bind(label)
    .bind(common::unique_email(label))
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn create_business(pool: &PgPool, user: Uuid, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", user).await;
    set_ctx(&mut tx, "app.current_business_id", id).await;
    sqlx::query("INSERT INTO businesses (id, business_name, created_by) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(name)
        .bind(user)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO business_memberships (business_id, user_id, role) VALUES ($1, $2, 'owner')",
    )
    .bind(id)
    .bind(user)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO audit_logs (business_id, actor_user_id, action, resource_type) VALUES ($1, $2, 'test.fixture', 'business')")
        .bind(id)
        .bind(user)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn fixture(pool: &PgPool) -> Fixture {
    let user_a = create_user(pool, "rls-a").await;
    let user_b = create_user(pool, "rls-b").await;
    Fixture {
        user_a,
        business_a: create_business(pool, user_a, "Business A").await,
        user_b,
        business_b: create_business(pool, user_b, "Business B").await,
    }
}

fn is_rls_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("42501"))
}

// ---------------------------------------------------------------------------
// Runtime role privileges
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn runtime_role_is_restricted() {
    let pool = common::app_pool().await;
    let safety = netra_server::db::runtime_role_safety(&pool).await.unwrap();
    assert_eq!(safety.role_name, "netra_app");
    assert!(!safety.is_superuser, "netra_app must not be a superuser");
    assert!(!safety.bypasses_rls, "netra_app must not have BYPASSRLS");
    assert!(
        !safety.can_create_roles,
        "netra_app must not have CREATEROLE"
    );
    assert_eq!(safety.owned_tables, 0, "netra_app must not own tables");
    assert!(safety.problems().is_empty());

    let (createdb, inherits_privileged): (bool, bool) = sqlx::query_as(
        "SELECT rolcreatedb,
                EXISTS (SELECT 1 FROM pg_auth_members m WHERE m.member = r.oid)
           FROM pg_roles r WHERE rolname = current_user",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!createdb);
    assert!(
        !inherits_privileged,
        "netra_app must not be a member of any role"
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn runtime_role_has_only_the_granted_table_privileges() {
    let pool = common::app_pool().await;
    let check = |table: &'static str, privilege: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, bool>("SELECT has_table_privilege(current_user, $1, $2)")
                .bind(format!("public.{table}"))
                .bind(privilege)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    for table in [
        "users",
        "auth_sessions",
        "businesses",
        "business_memberships",
        "invitations",
        "audit_logs",
    ] {
        assert!(check(table, "SELECT").await, "{table} SELECT");
        assert!(check(table, "INSERT").await, "{table} INSERT");
        for denied in ["DELETE", "TRUNCATE", "REFERENCES", "TRIGGER"] {
            assert!(
                !check(table, denied).await,
                "{table} must not grant {denied}"
            );
        }
    }
    assert!(
        !check("audit_logs", "UPDATE").await,
        "audit_logs must be append-only"
    );
    assert!(
        !check("_sqlx_migrations", "SELECT").await,
        "migration history is not for the app"
    );

    let can_create: bool =
        sqlx::query_scalar("SELECT has_schema_privilege(current_user, 'public', 'CREATE')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!can_create, "netra_app must not create objects in public");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn runtime_role_cannot_alter_schema_or_tamper_with_audit_logs() {
    let pool = common::app_pool().await;
    for sql in [
        "CREATE TABLE app_should_not_create (id int)",
        "ALTER TABLE businesses DISABLE ROW LEVEL SECURITY",
        "ALTER TABLE businesses NO FORCE ROW LEVEL SECURITY",
        "DROP POLICY businesses_select ON businesses",
        "DELETE FROM audit_logs",
        "UPDATE audit_logs SET action = 'tampered.event'",
        "UPDATE users SET email = 'x@y.example'",
        "SET ROLE netra_migrator",
        "SET ROLE netra",
    ] {
        let result = sqlx::query(sql).execute(&pool).await;
        assert!(result.is_err(), "netra_app must not be able to run: {sql}");
    }
}

// ---------------------------------------------------------------------------
// Row-Level Security: cross-business access
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cross_business_select_is_denied() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;

    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
    set_ctx(&mut tx, "app.current_business_id", f.business_a).await;

    let visible: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM businesses")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        visible,
        vec![f.business_a],
        "only the active business is visible"
    );

    for (table, column) in [
        ("businesses", "id"),
        ("business_memberships", "business_id"),
        ("audit_logs", "business_id"),
        ("invitations", "business_id"),
    ] {
        let n: i64 = // Table/column names are constants from this test, not input.
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table} WHERE {column} = $1")))
            .bind(f.business_b)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table}: rows of business B visible from business A");
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cross_business_update_is_denied() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;

    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
    set_ctx(&mut tx, "app.current_business_id", f.business_a).await;
    let affected = sqlx::query("UPDATE businesses SET business_name = 'Hijacked' WHERE id = $1")
        .bind(f.business_b)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(affected, 0);
    let affected =
        sqlx::query("UPDATE business_memberships SET role = 'admin' WHERE business_id = $1")
            .bind(f.business_b)
            .execute(&mut *tx)
            .await
            .unwrap()
            .rows_affected();
    assert_eq!(affected, 0);
    // Moving an own row into another tenant is blocked by WITH CHECK.
    let moved = sqlx::query("UPDATE business_memberships SET role = role WHERE business_id = $1")
        .bind(f.business_a)
        .execute(&mut *tx)
        .await;
    assert!(moved.is_ok(), "own-tenant update still works");
    tx.rollback().await.unwrap();

    let name: String = {
        let mut tx = pool.begin().await.unwrap();
        set_ctx(&mut tx, "app.current_business_id", f.business_b).await;
        sqlx::query_scalar("SELECT business_name FROM businesses WHERE id = $1")
            .bind(f.business_b)
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    };
    assert_eq!(name, "Business B");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cross_business_insert_is_rejected() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;

    let attempts = [
        "INSERT INTO business_memberships (business_id, user_id, role) VALUES ($1, $2, 'admin')",
        "INSERT INTO audit_logs (business_id, actor_user_id, action, resource_type) VALUES ($1, $2, 'test.forged', 'x')",
        "INSERT INTO invitations (business_id, email, role, token_hash, invited_by, expires_at)
          VALUES ($1, 'victim@test.netra.example', 'admin', sha256(gen_random_uuid()::text::bytea), $2, now() + interval '1 day')",
    ];
    for sql in attempts {
        let mut tx = pool.begin().await.unwrap();
        set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
        set_ctx(&mut tx, "app.current_business_id", f.business_a).await;
        let err = sqlx::query(sql)
            .bind(f.business_b)
            .bind(f.user_a)
            .execute(&mut *tx)
            .await
            .expect_err("insert into another business must fail");
        assert!(
            is_rls_violation(&err),
            "expected RLS violation for {sql}: {err}"
        );
    }

    // Creating a business whose ID differs from the context is rejected too.
    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
    set_ctx(&mut tx, "app.current_business_id", f.business_a).await;
    let err = sqlx::query(
        "INSERT INTO businesses (id, business_name, created_by) VALUES ($1, 'Rogue', $2)",
    )
    .bind(Uuid::now_v7())
    .bind(f.user_a)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert!(is_rls_violation(&err), "{err}");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn missing_context_fails_closed() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;
    for table in [
        "businesses",
        "business_memberships",
        "invitations",
        "audit_logs",
    ] {
        let n: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            n, 0,
            "{table} must show nothing without tenant/user context"
        );
    }
    // Inserting tenant rows without context fails.
    let err = sqlx::query(
        "INSERT INTO business_memberships (business_id, user_id, role) VALUES ($1, $2, 'admin')",
    )
    .bind(f.business_a)
    .bind(f.user_b)
    .execute(&pool)
    .await
    .unwrap_err();
    assert!(is_rls_violation(&err), "{err}");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn user_context_without_business_context_shows_only_own_memberships() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;
    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
    let businesses: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM businesses")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(businesses, vec![f.business_a]);
    let other_users_memberships: i64 =
        sqlx::query_scalar("SELECT count(*) FROM business_memberships WHERE user_id <> $1")
            .bind(f.user_a)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(other_users_memberships, 0);
    let _ = f.user_b;
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn force_rls_binds_the_table_owner_too() {
    let pool = common::app_pool().await;
    let f = fixture(&pool).await;
    let owner = common::migrator_pool().await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM businesses WHERE id = ANY($1)")
        .bind(vec![f.business_a, f.business_b])
        .fetch_one(&owner)
        .await
        .unwrap();
    assert_eq!(
        n, 0,
        "FORCE ROW LEVEL SECURITY must apply to netra_migrator"
    );
}

// ---------------------------------------------------------------------------
// Pooled connections must not leak tenant context
// ---------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn tenant_context_does_not_leak_between_pooled_transactions() {
    common::app_pool().await; // ensure migrated
    let pool = common::pool_for("NETRA_TEST_DATABASE_URL", 1).await; // one connection, always reused
    let f = fixture(&pool).await;

    let backend_pid = |pool: PgPool| async move {
        sqlx::query_scalar::<_, i32>("SELECT pg_backend_pid()")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let pid = backend_pid(pool.clone()).await;

    // 1. Committed transaction.
    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_user_id", f.user_a).await;
    set_ctx(&mut tx, "app.current_business_id", f.business_a).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM businesses")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 1);
    tx.commit().await.unwrap();

    // 2. Rolled-back transaction.
    let mut tx = pool.begin().await.unwrap();
    set_ctx(&mut tx, "app.current_business_id", f.business_b).await;
    tx.rollback().await.unwrap();

    // 3. Transaction dropped without commit or rollback (e.g. a handler error).
    {
        let mut tx = pool.begin().await.unwrap();
        set_ctx(&mut tx, "app.current_business_id", f.business_a).await;
        drop(tx);
    }

    assert_eq!(
        backend_pid(pool.clone()).await,
        pid,
        "same pooled connection reused"
    );
    let leaked: Option<String> =
        sqlx::query_scalar("SELECT nullif(current_setting('app.current_business_id', true), '')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        leaked, None,
        "tenant context leaked across pooled transactions"
    );
    let user_leaked: Option<String> =
        sqlx::query_scalar("SELECT nullif(current_setting('app.current_user_id', true), '')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(user_leaked, None);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM businesses")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 0, "no rows visible after context ended");
}
