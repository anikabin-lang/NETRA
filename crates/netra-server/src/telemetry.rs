//! Structured logging with `tracing`.
//!
//! The filter comes from `RUST_LOG`. If it is unset, a sensible default applies.
//! Never log secrets, tokens, passwords, full bank account numbers or raw
//! evidence content.

use tracing_subscriber::EnvFilter;

use crate::config::LogFormat;

const DEFAULT_FILTER: &str = "netra_server=info,tower_http=info,sqlx=warn";

/// Install the global tracing subscriber. Call once at startup.
pub fn init(format: LogFormat) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    match format {
        LogFormat::Pretty => builder.init(),
        LogFormat::Json => builder.json().flatten_event(true).init(),
    }
}
