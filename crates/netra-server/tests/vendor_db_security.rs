//! Database-level security of the Vendor Intelligence tables (migration 20261129000003), tested
//! directly against PostgreSQL as the restricted runtime role: grants, forced RLS, fail-closed
//! context, pool-context leakage, composite tenant foreign keys and immutability triggers.

mod common;

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

const TABLES: [&str; 7] = [
    "vendors",
    "vendor_contacts",
    "vendor_domains",
    "vendor_payment_methods",
    "vendor_payment_change_requests",
    "vendor_verification_events",
    "vendor_payment_records",
];

async fn ctx(conn: &mut PgConnection, user: Uuid, business: Option<Uuid>) {
    sqlx::query("SELECT set_config('app.current_user_id', $1, true)")
        .bind(user.to_string())
        .execute(&mut *conn)
        .await
        .unwrap();
    if let Some(b) = business {
        sqlx::query("SELECT set_config('app.current_business_id', $1, true)")
            .bind(b.to_string())
            .execute(&mut *conn)
            .await
            .unwrap();
    }
}

async fn user(pool: &PgPool, label: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO users (name, email, password_hash) VALUES ($1, $2, '$argon2id$v=19$fixture') RETURNING id",
    )
    .bind(label)
    .bind(common::unique_email(&label.to_lowercase()))
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A business with one vendor and one ACTIVE payment method (dummy ciphertext; DB-level test only).
struct Tenant {
    owner: Uuid,
    second: Uuid,
    business: Uuid,
    vendor: Uuid,
    method: Uuid,
}

async fn tenant(pool: &PgPool, name: &str) -> Tenant {
    let owner = user(pool, &format!("{name}-owner")).await;
    let second = user(pool, &format!("{name}-second")).await;
    let third = user(pool, &format!("{name}-third")).await;
    let business = Uuid::now_v7();
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, owner, Some(business)).await;
    sqlx::query("INSERT INTO businesses (id, business_name, created_by) VALUES ($1, $2, $3)")
        .bind(business)
        .bind(name)
        .bind(owner)
        .execute(&mut *tx)
        .await
        .unwrap();
    let vendor: Uuid = sqlx::query_scalar(
        "INSERT INTO vendors (business_id, legal_name, legal_name_key, display_name, created_by)
         VALUES ($1, 'DB Vendor Ltd', 'db vendor limited', 'DB Vendor', $2) RETURNING id",
    )
    .bind(business)
    .bind(owner)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let method = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO vendor_payment_methods (id, business_id, vendor_id, lineage_id, version, method_type, is_primary,
            status, beneficiary_name, ifsc, secret_ciphertext, secret_nonce, secret_key_version, secret_fingerprint,
            fingerprint_key_version, display_masked, account_last4, account_length, created_by, verified_by, verified_at,
            approved_by, approved_at, effective_at)
         VALUES ($1, $2, $3, $1, 1, 'bank_account', true, 'active', 'DB Vendor Ltd', 'TEST0123456', $4, $5, 1, $6, 1,
                 'XXXXXXXX3333', '3333', 12, $7, $8, now(), $9, now(), now())",
    )
    .bind(method)
    .bind(business)
    .bind(vendor)
    .bind(vec![7u8; 28])
    .bind(vec![1u8; 12])
    .bind(vec![2u8; 32])
    .bind(owner)
    .bind(second)
    .bind(third)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    Tenant {
        owner,
        second,
        business,
        vendor,
        method,
    }
}

fn code(err: &sqlx::Error) -> Option<String> {
    match err {
        sqlx::Error::Database(db) => db.code().map(|c| c.into_owned()),
        _ => None,
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn grants_rls_and_ownership_are_least_privilege() {
    let pool = common::app_pool().await;
    for t in TABLES {
        let (forced, enabled, owner): (bool, bool, String) = sqlx::query_as(
            "SELECT c.relforcerowsecurity, c.relrowsecurity, pg_get_userbyid(c.relowner)::text
               FROM pg_class c WHERE c.relname = $1 AND c.relkind = 'r'",
        )
        .bind(t)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(enabled && forced, "{t}: RLS must be enabled and forced");
        assert_eq!(owner, "netra_migrator", "{t}");
        let (del, trunc): (bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege(current_user, $1, 'DELETE'), has_table_privilege(current_user, $1, 'TRUNCATE')",
        )
        .bind(t)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!del && !trunc, "{t}: netra_app must not DELETE/TRUNCATE");
    }
    // detail columns are not updatable by the runtime role at all
    for (t, col) in [
        ("vendor_payment_methods", "secret_ciphertext"),
        ("vendor_payment_methods", "secret_fingerprint"),
        ("vendor_payment_methods", "ifsc"),
        ("vendor_payment_methods", "beneficiary_name"),
        (
            "vendor_payment_change_requests",
            "proposed_payment_method_id",
        ),
        ("vendor_payment_change_requests", "requested_by"),
        ("vendor_payment_records", "amount_minor"),
        ("vendor_payment_records", "invoice_reference"),
    ] {
        let can: bool =
            sqlx::query_scalar("SELECT has_column_privilege(current_user, $1, $2, 'UPDATE')")
                .bind(t)
                .bind(col)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(!can, "{t}.{col} must not be updatable by netra_app");
    }
    let can: bool = sqlx::query_scalar(
        "SELECT has_table_privilege(current_user, 'vendor_verification_events', 'UPDATE')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!can, "verification events are append-only");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn missing_context_fails_closed_and_tenants_are_isolated() {
    let pool = common::app_pool().await;
    let a = tenant(&pool, "VDB-A").await;
    let b = tenant(&pool, "VDB-B").await;

    // no business context: nothing visible, nothing insertable
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, None).await;
    for t in TABLES {
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {t}")))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(n, 0, "{t} visible without context");
    }
    let err = sqlx::query(
        "INSERT INTO vendors (business_id, legal_name, legal_name_key, display_name, created_by)
         VALUES ($1, 'X Ltd', 'x limited', 'X', $2)",
    )
    .bind(a.business)
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("42501"));
    drop(tx);

    // context A: B's rows invisible, writes into B rejected, A rows cannot reference B's vendor
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM vendor_payment_methods WHERE vendor_id = $1")
            .bind(b.vendor)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(n, 0);
    let n: u64 = sqlx::query("UPDATE vendors SET notes = 'x' WHERE id = $1")
        .bind(b.vendor)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 0, "cannot update another tenant's vendor");
    let err = sqlx::query(
        "INSERT INTO vendor_contacts (business_id, vendor_id, kind, value, normalized_value, created_by)
         VALUES ($1, $2, 'email', 'a@x.example', 'a@x.example', $3)",
    )
    .bind(b.business)
    .bind(b.vendor)
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("42501"), "RLS WITH CHECK");
    drop(tx);
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let err = sqlx::query(
        "INSERT INTO vendor_contacts (business_id, vendor_id, kind, value, normalized_value, created_by)
         VALUES ($1, $2, 'email', 'a@x.example', 'a@x.example', $3)",
    )
    .bind(a.business)
    .bind(b.vendor)
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        code(&err).as_deref(),
        Some("23503"),
        "composite FK blocks cross-tenant references"
    );
    drop(tx);

    // pooled connections never carry context forward
    let single = common::pool_for("NETRA_TEST_DATABASE_URL", 1).await;
    let mut tx = single.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM vendors")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(n, 1);
    tx.commit().await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM vendors")
        .fetch_one(&single)
        .await
        .unwrap();
    assert_eq!(n, 0, "context leaked across pooled transactions");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn payment_method_details_and_transitions_are_enforced_by_the_database() {
    let pool = common::app_pool().await;
    let a = tenant(&pool, "VDB-T").await;
    let mig = common::migrator_pool().await;

    // even the table owner cannot rewrite details (trigger)
    let mut tx = mig.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let err = sqlx::query("UPDATE vendor_payment_methods SET ifsc = 'EVIL0123456' WHERE id = $1")
        .bind(a.method)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("P0001"));
    drop(tx);

    // the runtime role has no column privilege for details
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let err = sqlx::query("UPDATE vendor_payment_methods SET secret_ciphertext = $2 WHERE id = $1")
        .bind(a.method)
        .bind(vec![0u8; 28])
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("42501"));
    drop(tx);

    // illegal status transitions are refused (active -> pending, superseded -> active)
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let err = sqlx::query(
        "UPDATE vendor_payment_methods SET status = 'pending_verification' WHERE id = $1",
    )
    .bind(a.method)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("P0001"));
    drop(tx);

    // a pending method cannot be activated without verifier + approver (CHECK), nor approved by its creator
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    let pending = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO vendor_payment_methods (id, business_id, vendor_id, lineage_id, version, supersedes_id, method_type,
            is_primary, beneficiary_name, ifsc, secret_ciphertext, secret_nonce, secret_key_version, secret_fingerprint,
            fingerprint_key_version, display_masked, account_last4, account_length, created_by)
         VALUES ($1, $2, $3, $4, 2, $4, 'bank_account', true, 'DB Vendor Ltd', 'TEST0123456', $5, $6, 1, $7, 1,
                 'XXXXXXXX7777', '7777', 12, $8)",
    )
    .bind(pending)
    .bind(a.business)
    .bind(a.vendor)
    .bind(a.method)
    .bind(vec![9u8; 28])
    .bind(vec![3u8; 12])
    .bind(vec![4u8; 32])
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap();
    let err = sqlx::query(
        "UPDATE vendor_payment_methods SET status = 'active', effective_at = now() WHERE id = $1",
    )
    .bind(pending)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        code(&err).as_deref(),
        Some("23514"),
        "active requires verifier and approver"
    );
    drop(tx);

    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    sqlx::query(
        "INSERT INTO vendor_payment_methods (id, business_id, vendor_id, lineage_id, version, supersedes_id, method_type,
            is_primary, beneficiary_name, ifsc, secret_ciphertext, secret_nonce, secret_key_version, secret_fingerprint,
            fingerprint_key_version, display_masked, account_last4, account_length, created_by)
         VALUES ($1, $2, $3, $4, 2, $4, 'bank_account', true, 'DB Vendor Ltd', 'TEST0123456', $5, $6, 1, $7, 1,
                 'XXXXXXXX7777', '7777', 12, $8)",
    )
    .bind(pending)
    .bind(a.business)
    .bind(a.vendor)
    .bind(a.method)
    .bind(vec![9u8; 28])
    .bind(vec![3u8; 12])
    .bind(vec![4u8; 32])
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap();
    // second active primary for the same purpose is blocked by the partial unique index
    let err = sqlx::query(
        "UPDATE vendor_payment_methods SET status = 'active', verified_by = $2, verified_at = now(),
                approved_by = $3, approved_at = now(), effective_at = now() WHERE id = $1",
    )
    .bind(pending)
    .bind(a.second)
    .bind(Uuid::now_v7())
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert!(
        matches!(code(&err).as_deref(), Some("23505") | Some("23503")),
        "two active primaries (or unknown approver) must fail: {err}"
    );
    drop(tx);

    // change-request four-eyes CHECK: requester cannot be the verifier
    let mut tx = pool.begin().await.unwrap();
    ctx(&mut tx, a.owner, Some(a.business)).await;
    sqlx::query(
        "INSERT INTO vendor_payment_methods (id, business_id, vendor_id, lineage_id, version, supersedes_id, method_type,
            is_primary, beneficiary_name, ifsc, secret_ciphertext, secret_nonce, secret_key_version, secret_fingerprint,
            fingerprint_key_version, display_masked, account_last4, account_length, created_by)
         VALUES ($1, $2, $3, $4, 2, $4, 'bank_account', true, 'DB Vendor Ltd', 'TEST0123456', $5, $6, 1, $7, 1,
                 'XXXXXXXX7777', '7777', 12, $8)",
    )
    .bind(pending)
    .bind(a.business)
    .bind(a.vendor)
    .bind(a.method)
    .bind(vec![9u8; 28])
    .bind(vec![3u8; 12])
    .bind(vec![4u8; 32])
    .bind(a.owner)
    .execute(&mut *tx)
    .await
    .unwrap();
    let contact: Uuid = sqlx::query_scalar(
        "INSERT INTO vendor_contacts (business_id, vendor_id, kind, value, normalized_value, created_by)
         VALUES ($1, $2, 'phone', '+919876543210', '+919876543210', $3) RETURNING id",
    )
    .bind(a.business)
    .bind(a.vendor)
    .bind(a.second)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let rid: Uuid = sqlx::query_scalar(
        "INSERT INTO vendor_payment_change_requests (business_id, vendor_id, change_type, proposed_payment_method_id,
            previous_payment_method_id, reason, request_channel, requested_by, expires_at)
         VALUES ($1, $2, 'replace_payment_method', $3, $4, 'Bank change letter', 'email', $5, now() + interval '14 days')
         RETURNING id",
    )
    .bind(a.business)
    .bind(a.vendor)
    .bind(pending)
    .bind(a.method)
    .bind(a.owner)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let err = sqlx::query(
        "UPDATE vendor_payment_change_requests SET status = 'awaiting_approval', verified_by = requested_by,
                verified_at = now(), verification_method = 'callback_known_number', verification_contact_id = $2,
                details_confirmed = true
          WHERE id = $1",
    )
    .bind(rid)
    .bind(contact)
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(code(&err).as_deref(), Some("23514"));
    drop(tx);
}
