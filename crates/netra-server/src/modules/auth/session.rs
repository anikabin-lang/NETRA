//! Server-side sessions: cookie handling, the `AuthSession` extractor, CSRF and
//! Origin enforcement.
//!
//! Cookie: `netra_session` (local HTTP development) or `__Host-netra_session`
//! (`Secure`, required in production); always `HttpOnly; Path=/; SameSite=Lax`.
//! The cookie holds a random opaque token; PostgreSQL stores only its SHA-256.
//!
//! Every request that uses [`AuthSession`] re-validates the session against the
//! database: not revoked, not past absolute expiry, not idle too long, and the
//! account is active. For state-changing methods it also requires an allowed
//! `Origin` (when the header is present) and a matching `X-CSRF-Token`.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

use super::AuthSettings;
use super::token::{self, SecretToken};
use crate::error::ApiError;
use crate::state::AppState;

pub const COOKIE_NAME_DEV: &str = "netra_session";
pub const COOKIE_NAME_SECURE: &str = "__Host-netra_session";
pub const CSRF_HEADER: &str = "x-csrf-token";

/// Only refresh `last_used_at` when it is older than this (limits write load).
const TOUCH_INTERVAL_SECS: i64 = 60;

/// An authenticated, validated session. Obtainable only through the extractor
/// or by creating a session, never from client-supplied identifiers.
#[derive(Clone)]
pub struct AuthSession {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub expires_at: DateTime<Utc>,
    token: String,
}

impl std::fmt::Debug for AuthSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthSession")
            .field("session_id", &self.session_id)
            .field("user_id", &self.user_id)
            .finish_non_exhaustive()
    }
}

impl AuthSession {
    /// CSRF token the client must echo in `X-CSRF-Token` on unsafe requests.
    pub fn csrf_token(&self) -> String {
        token::csrf_token_for(&self.token)
    }
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    session_id: Uuid,
    user_id: Uuid,
    expires_at: DateTime<Utc>,
    stale: bool,
}

impl FromRequestParts<AppState> for AuthSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let settings = &state.auth;
        let token = read_session_cookie(&parts.headers, settings.cookie_name())
            .filter(|t| token::is_well_formed(t))
            .ok_or(ApiError::Unauthenticated("Sign in to continue."))?
            .to_owned();

        let row = sqlx::query_as::<_, SessionRow>(
            "SELECT s.id AS session_id, s.user_id, s.expires_at,
                    s.last_used_at < now() - make_interval(secs => $3) AS stale
               FROM auth_sessions s
               JOIN users u ON u.id = s.user_id
              WHERE s.session_token_hash = $1
                AND s.revoked_at IS NULL
                AND s.expires_at > now()
                AND s.last_used_at > now() - make_interval(secs => $2)
                AND u.account_status = 'active'",
        )
        .bind(token::hash_token(&token).as_slice())
        .bind(settings.session_idle_timeout.as_secs_f64())
        .bind(TOUCH_INTERVAL_SECS as f64)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::Unauthenticated(
            "Your session has expired. Sign in again.",
        ))?;

        if is_state_changing(&parts.method) {
            if !origin_allowed(&parts.headers, settings) {
                return Err(ApiError::Forbidden("Request origin is not allowed."));
            }
            let presented = parts
                .headers
                .get(CSRF_HEADER)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !token::csrf_matches(&token, presented) {
                return Err(ApiError::Forbidden("Missing or invalid CSRF token."));
            }
        }

        if row.stale {
            sqlx::query("UPDATE auth_sessions SET last_used_at = now() WHERE id = $1")
                .bind(row.session_id)
                .execute(&state.db)
                .await?;
        }

        Ok(Self {
            session_id: row.session_id,
            user_id: row.user_id,
            expires_at: row.expires_at,
            token,
        })
    }
}

pub fn is_state_changing(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// `Origin`, when present, must exactly match an allowed origin. Browsers always
/// send it on cross-origin and on POST requests, which covers CSRF. Non-browser
/// clients may omit it; they still need the CSRF token for cookie-authenticated
/// unsafe requests.
pub fn origin_allowed(headers: &HeaderMap, settings: &AuthSettings) -> bool {
    match headers.get(header::ORIGIN) {
        None => true,
        Some(value) => value
            .to_str()
            .map(|origin| {
                settings
                    .allowed_origins
                    .iter()
                    .any(|allowed| allowed == origin)
            })
            .unwrap_or(false),
    }
}

/// Value of the named cookie from the `Cookie` header(s), if present.
pub fn read_session_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

pub fn session_cookie(settings: &AuthSettings, token: &SecretToken) -> HeaderValue {
    build_cookie(settings, token.as_str(), settings.session_ttl.as_secs())
}

pub fn clear_session_cookie(settings: &AuthSettings) -> HeaderValue {
    build_cookie(settings, "", 0)
}

fn build_cookie(settings: &AuthSettings, value: &str, max_age: u64) -> HeaderValue {
    let secure = if settings.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}",
        settings.cookie_name()
    );
    HeaderValue::from_str(&cookie).expect("cookie contains only token-safe characters")
}

/// Client metadata recorded with a new session.
#[derive(Debug, Clone, Default)]
pub struct ClientInfo {
    pub ip: Option<std::net::IpAddr>,
    pub user_agent: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for ClientInfo {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip());
        let user_agent = parts
            .headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(|ua| ua.chars().take(512).collect());
        Ok(Self { ip, user_agent })
    }
}

impl ClientInfo {
    /// Key for per-client rate limiting.
    pub fn rate_key(&self) -> String {
        self.ip
            .map_or_else(|| "unknown".to_owned(), |ip| ip.to_string())
    }
}

/// Insert a new session and return its token (the only time it exists in clear).
pub async fn create_session(
    conn: &mut PgConnection,
    settings: &AuthSettings,
    user_id: Uuid,
    client: &ClientInfo,
) -> Result<(SecretToken, AuthSession), ApiError> {
    let token = SecretToken::generate().map_err(|e| ApiError::Internal(e.to_string()))?;
    let (session_id, expires_at): (Uuid, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO auth_sessions (user_id, session_token_hash, expires_at, ip_address, user_agent)
         VALUES ($1, $2, now() + make_interval(secs => $3), $4, $5)
         RETURNING id, expires_at",
    )
    .bind(user_id)
    .bind(token.hash().as_slice())
    .bind(settings.session_ttl.as_secs_f64())
    .bind(client.ip.map(sqlx::types::ipnetwork::IpNetwork::from))
    .bind(client.user_agent.as_deref())
    .fetch_one(&mut *conn)
    .await?;
    let session = AuthSession {
        session_id,
        user_id,
        expires_at,
        token: token.as_str().to_owned(),
    };
    Ok((token, session))
}

/// Revoke one session. Idempotent.
pub async fn revoke_session(conn: &mut PgConnection, session_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE auth_sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Revoke whatever session a raw cookie token refers to (used for rotation on
/// login, so an old or planted session cookie cannot stay valid).
pub async fn revoke_by_token(conn: &mut PgConnection, raw_token: &str) -> Result<(), sqlx::Error> {
    if !token::is_well_formed(raw_token) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE auth_sessions SET revoked_at = now()
          WHERE session_token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(token::hash_token(raw_token).as_slice())
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn reads_named_cookie_only() {
        let h = headers(&[("cookie", "a=1; netra_session=abc; b=2")]);
        assert_eq!(read_session_cookie(&h, "netra_session"), Some("abc"));
        assert_eq!(read_session_cookie(&h, "__Host-netra_session"), None);
        let h = headers(&[("cookie", "xnetra_session=evil")]);
        assert_eq!(read_session_cookie(&h, "netra_session"), None);
    }

    #[test]
    fn origin_check_is_exact() {
        let s = AuthSettings::for_tests();
        assert!(origin_allowed(&headers(&[]), &s));
        assert!(origin_allowed(
            &headers(&[("origin", "http://localhost:3000")]),
            &s
        ));
        assert!(!origin_allowed(
            &headers(&[("origin", "http://localhost:3000.evil.example")]),
            &s
        ));
        assert!(!origin_allowed(
            &headers(&[("origin", "https://evil.example")]),
            &s
        ));
        assert!(!origin_allowed(&headers(&[("origin", "null")]), &s));
    }

    #[test]
    fn cookie_attributes_depend_on_secure_mode() {
        let mut s = AuthSettings::for_tests();
        let token = SecretToken::generate().unwrap();
        let dev = session_cookie(&s, &token).to_str().unwrap().to_owned();
        assert!(dev.starts_with("netra_session="));
        assert!(dev.contains("HttpOnly") && dev.contains("SameSite=Lax") && dev.contains("Path=/"));
        assert!(!dev.contains("Secure"));

        s.cookie_secure = true;
        let prod = session_cookie(&s, &token).to_str().unwrap().to_owned();
        assert!(prod.starts_with("__Host-netra_session="));
        assert!(prod.contains("; Secure"));
        assert!(
            !prod.contains("Domain="),
            "__Host- cookies must not set Domain"
        );

        let cleared = clear_session_cookie(&s).to_str().unwrap().to_owned();
        assert!(cleared.contains("Max-Age=0"));
    }

    #[test]
    fn safe_methods_are_not_state_changing() {
        assert!(!is_state_changing(&Method::GET));
        assert!(!is_state_changing(&Method::HEAD));
        assert!(is_state_changing(&Method::POST));
        assert!(is_state_changing(&Method::DELETE));
    }
}
