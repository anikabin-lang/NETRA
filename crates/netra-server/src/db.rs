//! PostgreSQL connection pool, migrations, role safety checks and connectivity checks.
//!
//! Two roles are used (docs/DATABASE_SCHEMA.md §2):
//! - the runtime pool connects as `netra_app` (`DATABASE_URL`);
//! - migrations run over a separate, short-lived connection as `netra_migrator`
//!   (`MIGRATOR_DATABASE_URL`).

use std::time::Duration;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection, PgPool};

use crate::config::{DatabaseConfig, Secret};

/// Migrations embedded at compile time from `<repo>/migrations`.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Upper bound for the readiness database check.
pub const PING_TIMEOUT: Duration = Duration::from_secs(2);

/// A database URL could not be parsed. The URL is deliberately not included,
/// because it contains credentials.
#[derive(Debug, thiserror::Error)]
#[error("database URL could not be parsed as PostgreSQL connection options")]
pub struct InvalidDatabaseUrl;

fn parse_options(url: &Secret) -> Result<PgConnectOptions, InvalidDatabaseUrl> {
    url.expose().parse().map_err(|_| InvalidDatabaseUrl)
}

/// Build the runtime pool. It connects on first use.
///
/// A lazy pool lets the process start (and `/health/live` answer) while the
/// database is still coming up; `/health/ready` reports when it is reachable.
pub fn connect_lazy(cfg: &DatabaseConfig) -> Result<PgPool, InvalidDatabaseUrl> {
    Ok(PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .acquire_timeout(cfg.acquire_timeout)
        .connect_lazy_with(parse_options(&cfg.url)?))
}

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error(transparent)]
    Url(#[from] InvalidDatabaseUrl),
    #[error("could not connect with MIGRATOR_DATABASE_URL: {0}")]
    Connect(sqlx::Error),
    #[error("migration failed: {0}")]
    Migrate(#[from] MigrateError),
}

/// Apply all pending migrations using the migration role, then disconnect.
pub async fn run_migrations(migrator_url: &Secret) -> Result<(), MigrationError> {
    let mut conn = PgConnection::connect_with(&parse_options(migrator_url)?)
        .await
        .map_err(MigrationError::Connect)?;
    MIGRATOR.run(&mut conn).await?;
    let _ = conn.close().await;
    Ok(())
}

/// Effective attributes of the role the runtime pool is connected as.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RoleSafety {
    pub role_name: String,
    pub is_superuser: bool,
    pub bypasses_rls: bool,
    pub can_create_roles: bool,
    pub owned_tables: i64,
}

impl RoleSafety {
    /// Reasons this role must not be used at runtime (empty when safe).
    pub fn problems(&self) -> Vec<&'static str> {
        let mut p = Vec::new();
        if self.is_superuser {
            p.push("is a superuser");
        }
        if self.bypasses_rls {
            p.push("has BYPASSRLS");
        }
        if self.can_create_roles {
            p.push("has CREATEROLE");
        }
        if self.owned_tables > 0 {
            p.push("owns tables (RLS would not bind it reliably)");
        }
        p
    }
}

/// Inspect the runtime role. Used at startup to refuse privileged connections.
pub async fn runtime_role_safety(pool: &PgPool) -> Result<RoleSafety, sqlx::Error> {
    sqlx::query_as::<_, RoleSafety>(
        "SELECT r.rolname::text AS role_name,
                r.rolsuper AS is_superuser,
                r.rolbypassrls AS bypasses_rls,
                r.rolcreaterole AS can_create_roles,
                (SELECT count(*) FROM pg_tables t
                  WHERE t.schemaname = 'public' AND t.tableowner = r.rolname) AS owned_tables
           FROM pg_roles r
          WHERE r.rolname = current_user",
    )
    .fetch_one(pool)
    .await
}

/// Round-trip `SELECT 1`, bounded by [`PING_TIMEOUT`].
pub async fn ping(pool: &PgPool) -> Result<(), PingError> {
    let query = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool);
    match tokio::time::timeout(PING_TIMEOUT, query).await {
        Ok(Ok(1)) => Ok(()),
        Ok(Ok(other)) => Err(PingError::UnexpectedResult(other)),
        Ok(Err(err)) => Err(PingError::Database(err)),
        Err(_) => Err(PingError::Timeout),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PingError {
    #[error("database query failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("database ping timed out")]
    Timeout,
    #[error("database ping returned unexpected value {0}")]
    UnexpectedResult(i32),
}
