//! Liveness and readiness endpoints.
//!
//! - `GET /health/live`: the process is running and serving HTTP. It never
//!   touches dependencies.
//! - `GET /health/ready`: the service can do useful work. Today that means the
//!   database answers `SELECT 1`. Returns `503` otherwise.
//!
//! Responses expose no internal error details.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;

use crate::db;
use crate::state::AppState;

pub const SERVICE_NAME: &str = "netra-server";

#[derive(Debug, Serialize)]
pub struct LiveResponse {
    pub status: &'static str,
    pub service: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ReadyResponse {
    pub status: &'static str,
    pub service: &'static str,
    pub version: &'static str,
    pub checks: ReadyChecks,
}

#[derive(Debug, Serialize)]
pub struct ReadyChecks {
    pub database: CheckStatus,
}

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Up,
    Down,
}

pub async fn live() -> Json<LiveResponse> {
    Json(LiveResponse {
        status: "ok",
        service: SERVICE_NAME,
        version: env!("CARGO_PKG_VERSION"),
    })
}

pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<ReadyResponse>) {
    let database = match db::ping(&state.db).await {
        Ok(()) => CheckStatus::Up,
        Err(err) => {
            tracing::warn!(error = %err, "readiness check: database unavailable");
            CheckStatus::Down
        }
    };

    let ready = database == CheckStatus::Up;
    let status_code = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };

    (
        status_code,
        Json(ReadyResponse {
            status: if ready { "ready" } else { "not_ready" },
            service: SERVICE_NAME,
            version: env!("CARGO_PKG_VERSION"),
            checks: ReadyChecks { database },
        }),
    )
}
