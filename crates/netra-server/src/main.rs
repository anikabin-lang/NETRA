//! `netra-server` binary entry point.
//!
//! Usage: `netra-server [serve|migrate]` (default `serve`).

use std::process::ExitCode;

use netra_server::config::AppConfig;

#[tokio::main]
async fn main() -> ExitCode {
    // Load `.env` for local development if present. Real environment variables win.
    if let Err(err) = dotenvy::dotenv()
        && !err.not_found()
    {
        eprintln!("error: failed to read .env file: {err}");
        return ExitCode::FAILURE;
    }

    let config = match AppConfig::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    netra_server::telemetry::init(config.log_format);

    // `netra-server migrate`: apply migrations as the migration role, then exit.
    let result = match std::env::args().nth(1).as_deref() {
        None | Some("serve") => netra_server::run(config).await,
        Some("migrate") => netra_server::migrate(&config).await,
        Some(other) => {
            eprintln!("error: unknown command `{other}` (expected `serve` or `migrate`)");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "netra-server stopped with an error");
            ExitCode::FAILURE
        }
    }
}
