//! NETRA backend: a Rust modular monolith (see `docs/decisions/ADR-0001-modular-monolith.md`).
//!
//! Platform code (configuration, database, tenancy, errors, telemetry, HTTP)
//! lives at the crate root. Product modules live under [`modules`].

pub mod app;
pub mod config;
pub mod crypto;
pub mod db;
pub mod error;
pub mod extract;
pub mod health;
pub mod modules;
pub mod state;
pub mod telemetry;
pub mod tenancy;

use std::net::SocketAddr;

use crate::config::AppConfig;
use crate::modules::auth::AuthSettings;
use crate::state::AppState;

/// Fatal startup or serving errors.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    DatabaseUrl(#[from] db::InvalidDatabaseUrl),
    #[error(transparent)]
    Migration(#[from] db::MigrationError),
    #[error("MIGRATOR_DATABASE_URL is required to run migrations")]
    MissingMigratorUrl,
    #[error(
        "refusing to start: the DATABASE_URL role `{role}` {problems}. Use the restricted netra_app role (see docs/DEVELOPMENT_SETUP.md)"
    )]
    UnsafeDatabaseRole { role: String, problems: String },
    #[error("failed to bind {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        source: std::io::Error,
    },
    #[error("server error: {0}")]
    Serve(std::io::Error),
}

/// Apply migrations with the migration role and exit (`netra-server migrate`).
pub async fn migrate(config: &AppConfig) -> Result<(), RunError> {
    let url = config
        .database
        .migrator_url
        .as_ref()
        .ok_or(RunError::MissingMigratorUrl)?;
    tracing::info!("running database migrations as the migration role");
    db::run_migrations(url).await?;
    tracing::info!("database migrations up to date");
    Ok(())
}

/// Start the HTTP server and run until a shutdown signal is received.
pub async fn run(config: AppConfig) -> Result<(), RunError> {
    if config.database.run_migrations {
        migrate(&config).await?;
    }

    let pool = db::connect_lazy(&config.database)?;

    // Refuse privileged runtime connections: RLS does not bind superusers,
    // BYPASSRLS roles or (without FORCE) table owners.
    match db::runtime_role_safety(&pool).await {
        Ok(safety) => {
            let problems = safety.problems();
            if !problems.is_empty() {
                return Err(RunError::UnsafeDatabaseRole {
                    role: safety.role_name,
                    problems: problems.join(", "),
                });
            }
            tracing::info!(role = %safety.role_name, "runtime database role verified as restricted");
        }
        Err(err) => {
            // Keep Day 1 behaviour: start without the database; readiness reports it.
            tracing::warn!(error = %err, "database unreachable at startup; runtime role check skipped");
        }
    }

    let bec =
        crate::modules::risk_engine::advisory::BecWorkerClient::from_config(&config.bec_worker);
    if bec.is_some() {
        tracing::info!("NETRA-BEC inference worker enabled (advisory only)");
    }
    let vault = if config.field_encryption.is_configured() {
        match crypto::FieldVault::try_from(&config.field_encryption) {
            Ok(v) => Some(v),
            Err(err) => {
                tracing::error!(error = %err, "field encryption keys rejected");
                None
            }
        }
    } else {
        tracing::warn!(
            "NETRA_FIELD_ENCRYPTION_KEYS / NETRA_FINGERPRINT_KEY not set: vendor payment methods are unavailable"
        );
        None
    };
    let state = AppState::new(pool.clone(), AuthSettings::from_config(&config))
        .with_vault(vault)
        .with_bec_worker(bec)
        .with_doc_worker(crate::modules::extraction::DocWorkerClient::from_config(
            &config.doc_worker,
        ));
    let app = app::router(state, config.request_timeout);

    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .map_err(|source| RunError::Bind {
            addr: config.bind_addr,
            source,
        })?;
    tracing::info!(addr = %config.bind_addr, environment = ?config.environment, "netra-server listening");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .map_err(RunError::Serve)?;

    tracing::info!("shutting down: closing database pool");
    pool.close().await;
    tracing::info!("shutdown complete");
    Ok(())
}

/// Resolves on Ctrl+C, or on SIGTERM on Unix (sent by `docker stop`, for example).
/// In-flight requests are allowed to finish.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for Ctrl+C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
