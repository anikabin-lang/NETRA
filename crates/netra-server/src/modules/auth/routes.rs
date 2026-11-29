//! Authentication endpoints (`/api/v1/auth/*`).

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::password;
use super::session::{self, AuthSession, ClientInfo};
use super::validation::{normalise_email, validate_name, validate_new_password};
use crate::error::ApiError;
use crate::extract::ApiJson;
use crate::modules::audit::{self, AuditEvent};
use crate::modules::businesses::routes::CreateBusinessRequest;
use crate::modules::businesses::service::{self as businesses, MembershipView};
use crate::state::AppState;
use crate::tenancy;

/// Longest password (in bytes) accepted at login before any hashing work.
const MAX_LOGIN_PASSWORD_BYTES: usize = 1024;
const INVALID_CREDENTIALS: &str = "Invalid email or password.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct UserView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub account_status: String,
    pub email_verified_at: Option<DateTime<Utc>>,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Body of register, login and `GET /auth/me`. Never contains the session token
/// or password hash.
#[derive(Debug, Serialize)]
pub struct SessionResponse {
    pub user: UserView,
    pub memberships: Vec<MembershipView>,
    /// Echo in `X-CSRF-Token` on state-changing requests.
    pub csrf_token: String,
    pub session_expires_at: DateTime<Utc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterRequest {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    business: Option<CreateBusinessRequest>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    email: String,
    password: String,
}

async fn session_response(
    state: &AppState,
    session: &AuthSession,
) -> Result<SessionResponse, ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let user = sqlx::query_as::<_, UserView>(
        "SELECT id, name, email::text AS email, account_status, email_verified_at, last_login_at, created_at
           FROM users WHERE id = $1",
    )
    .bind(session.user_id)
    .fetch_one(&mut *tx)
    .await?;
    let memberships = businesses::list_memberships(&mut tx, session.user_id).await?;
    tx.commit().await?;
    Ok(SessionResponse {
        user,
        memberships,
        csrf_token: session.csrf_token(),
        session_expires_at: session.expires_at,
    })
}

fn with_cookie(
    status: StatusCode,
    cookie: axum::http::HeaderValue,
    body: impl IntoResponse,
) -> Response {
    let mut response = (status, body).into_response();
    response.headers_mut().append(header::SET_COOKIE, cookie);
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    client: ClientInfo,
    ApiJson(req): ApiJson<RegisterRequest>,
) -> Result<Response, ApiError> {
    let settings = &state.auth;
    if !session::origin_allowed(&headers, settings) {
        return Err(ApiError::Forbidden("Request origin is not allowed."));
    }
    settings
        .limits
        .register_per_client
        .hit(&client.rate_key())
        .map_err(|retry_after_secs| ApiError::RateLimited { retry_after_secs })?;

    let mut errors = Vec::new();
    let name = validate_name(&req.name).map_err(|e| errors.push(e)).ok();
    let email = normalise_email(&req.email).map_err(|e| errors.push(e)).ok();
    if let Some(email) = &email
        && let Err(e) = validate_new_password(&req.password, email)
    {
        errors.push(e);
    }
    let business = req.business.as_ref().and_then(|b| b.validate(&mut errors));
    let (Some(name), Some(email), true) = (name, email, errors.is_empty()) else {
        return Err(ApiError::Validation(errors));
    };

    let password_hash = password::hash_password_async(req.password)
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let mut tx = state.db.begin().await?;
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (name, email, password_hash) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(&name)
    .bind(&email)
    .bind(&password_hash)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| match &err {
        // Registration necessarily reveals that an email is taken; this is
        // rate-limited (see docs/THREAT_MODEL_AND_SECURITY.md).
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("An account with this email already exists.")
        }
        _ => ApiError::from(err),
    })?;
    tenancy::set_user_context(&mut tx, user_id).await?;

    audit::record(
        &mut tx,
        AuditEvent::new("auth.user_registered", "user")
            .actor(user_id)
            .resource(user_id)
            .metadata(json!({ "with_business": business.is_some() })),
    )
    .await?;
    if let Some((business_name, business_type)) = &business {
        businesses::create_business(&mut tx, user_id, business_name, business_type).await?;
    }

    // Rotation: a session cookie already in the browser must not survive.
    if let Some(old) = session::read_session_cookie(&headers, settings.cookie_name()) {
        session::revoke_by_token(&mut tx, old).await?;
    }
    let (token, auth_session) =
        session::create_session(&mut tx, settings, user_id, &client).await?;
    audit::record(
        &mut tx,
        AuditEvent::new("auth.login_succeeded", "auth_session")
            .actor(user_id)
            .resource(auth_session.session_id)
            .metadata(json!({ "via": "registration" })),
    )
    .await?;
    tx.commit().await?;

    let body = session_response(&state, &auth_session).await?;
    Ok(with_cookie(
        StatusCode::CREATED,
        session::session_cookie(settings, &token),
        Json(body),
    ))
}

#[derive(sqlx::FromRow)]
struct Credentials {
    id: Uuid,
    password_hash: String,
    account_status: String,
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    client: ClientInfo,
    ApiJson(req): ApiJson<LoginRequest>,
) -> Result<Response, ApiError> {
    let settings = &state.auth;
    if !session::origin_allowed(&headers, settings) {
        return Err(ApiError::Forbidden("Request origin is not allowed."));
    }
    let limits = &settings.limits;
    limits
        .login_per_client
        .hit(&client.rate_key())
        .map_err(|retry_after_secs| ApiError::RateLimited { retry_after_secs })?;

    // Malformed input gets the same answer as wrong credentials.
    let Ok(email) = normalise_email(&req.email) else {
        return Err(ApiError::Unauthenticated(INVALID_CREDENTIALS));
    };
    limits
        .login_failures_per_email
        .check(&email)
        .map_err(|retry_after_secs| ApiError::RateLimited { retry_after_secs })?;

    let account = sqlx::query_as::<_, Credentials>(
        "SELECT id, password_hash, account_status FROM users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;

    let too_long = req.password.len() > MAX_LOGIN_PASSWORD_BYTES;
    let failure_reason = match &account {
        None => {
            if !too_long {
                password::verify_against_dummy(req.password).await;
            }
            Some("invalid_credentials")
        }
        Some(_) if too_long => Some("invalid_credentials"),
        Some(acct) => {
            let ok =
                password::verify_password_async(req.password, acct.password_hash.clone()).await;
            if !ok {
                Some("invalid_credentials")
            } else if acct.account_status != "active" {
                Some("account_not_active")
            } else {
                None
            }
        }
    };

    if let Some(reason) = failure_reason {
        limits.login_failures_per_email.record(&email);
        let mut tx = state.db.begin().await?;
        let mut event =
            AuditEvent::new("auth.login_failed", "user").metadata(json!({ "reason": reason }));
        if let Some(acct) = &account {
            event = event.actor(acct.id).resource(acct.id);
        }
        audit::record(&mut tx, event).await?;
        tx.commit().await?;
        return Err(ApiError::Unauthenticated(INVALID_CREDENTIALS));
    }
    let Some(account) = account else {
        return Err(ApiError::Unauthenticated(INVALID_CREDENTIALS));
    };
    limits.login_failures_per_email.reset(&email);

    let mut tx = state.db.begin().await?;
    if let Some(old) = session::read_session_cookie(&headers, settings.cookie_name()) {
        session::revoke_by_token(&mut tx, old).await?;
    }
    let (token, auth_session) =
        session::create_session(&mut tx, settings, account.id, &client).await?;
    sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(account.id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        AuditEvent::new("auth.login_succeeded", "auth_session")
            .actor(account.id)
            .resource(auth_session.session_id),
    )
    .await?;
    tx.commit().await?;

    let body = session_response(&state, &auth_session).await?;
    Ok(with_cookie(
        StatusCode::OK,
        session::session_cookie(settings, &token),
        Json(body),
    ))
}

async fn logout(State(state): State<AppState>, session: AuthSession) -> Result<Response, ApiError> {
    let mut tx = state.db.begin().await?;
    session::revoke_session(&mut tx, session.session_id).await?;
    audit::record(
        &mut tx,
        AuditEvent::new("auth.logout", "auth_session")
            .actor(session.user_id)
            .resource(session.session_id),
    )
    .await?;
    tx.commit().await?;
    Ok(with_cookie(
        StatusCode::NO_CONTENT,
        session::clear_session_cookie(&state.auth),
        (),
    ))
}

async fn me(State(state): State<AppState>, session: AuthSession) -> Result<Response, ApiError> {
    let body = session_response(&state, &session).await?;
    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
}
