//! HTTP router and middleware stack.

use std::time::Duration;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderName, HeaderValue, Request, StatusCode, header};
use axum::routing::get;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::error::ApiError;
use crate::health;
use crate::modules::{auth, businesses, risk_engine, vendors};
use crate::state::AppState;

/// Build the full application router.
///
/// Middleware, outermost first:
/// 1. assign an `x-request-id` (kept if the client already sent one),
/// 2. copy `x-request-id` onto the response,
/// 3. log the request and response with the request ID in the span,
/// 4. add defensive response headers (no sniffing, no framing, no caching of business data),
/// 5. enforce a request timeout (`408`).
///
/// Versioned APIs live under `/api/v1`; JSON bodies are capped at 64 KiB.
pub fn router(state: AppState, request_timeout: Duration) -> Router {
    let api_v1 = Router::new()
        .merge(auth::routes::routes())
        .merge(businesses::routes::routes())
        .merge(risk_engine::routes::routes())
        .merge(vendors::router())
        .layer(DefaultBodyLimit::max(API_BODY_LIMIT_BYTES));

    Router::new()
        .route("/health/live", get(health::live))
        .route("/health/ready", get(health::ready))
        .nest("/api/v1", api_v1)
        .fallback(fallback)
        .with_state(state)
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            request_timeout,
        ))
        .layer(security_header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(security_header(header::X_FRAME_OPTIONS, "DENY"))
        .layer(security_header(header::REFERRER_POLICY, "no-referrer"))
        .layer(security_header(header::CACHE_CONTROL, "no-store"))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<_>| {
                    let request_id = request
                        .headers()
                        .get("x-request-id")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("-");
                    tracing::info_span!(
                        "http_request",
                        method = %request.method(),
                        path = %request.uri().path(),
                        request_id = %request_id,
                    )
                })
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
}

/// API responses carry tenant data, so they are never cached, sniffed or framed. Handlers may override
/// a header (`if_not_present`).
fn security_header(name: HeaderName, value: &'static str) -> SetResponseHeaderLayer<HeaderValue> {
    SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value))
}

/// Maximum JSON request body for `/api/v1`.
pub const API_BODY_LIMIT_BYTES: usize = 64 * 1024;

async fn fallback() -> ApiError {
    ApiError::NotFound
}
