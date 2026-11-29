//! **auth**: registration, Argon2id passwords, server-side sessions, CSRF,
//! login rate limiting and the role-based access control matrix.
//!
//! Owns `users` and `auth_sessions` (global identity tables; see
//! docs/DATABASE_SCHEMA.md §2 for why they are not tenant-scoped).

pub mod password;
pub mod rate_limit;
pub mod rbac;
pub mod routes;
pub mod session;
pub mod token;
pub mod validation;

use std::time::Duration;

pub use session::AuthSession;

use crate::config::{AppConfig, DEV_ALLOWED_ORIGINS, Environment};
use rate_limit::AuthRateLimits;

/// Runtime authentication settings derived from [`AppConfig`].
#[derive(Debug)]
pub struct AuthSettings {
    pub cookie_secure: bool,
    pub allowed_origins: Vec<String>,
    pub session_ttl: Duration,
    pub session_idle_timeout: Duration,
    /// Return invitation tokens in API responses. Development only, because
    /// email delivery is not implemented yet.
    pub expose_invitation_tokens: bool,
    pub limits: AuthRateLimits,
}

impl AuthSettings {
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            cookie_secure: config.security.cookie_secure,
            allowed_origins: config.security.allowed_origins.clone(),
            session_ttl: config.security.session_ttl,
            session_idle_timeout: config.security.session_idle_timeout,
            expose_invitation_tokens: config.environment == Environment::Development,
            limits: AuthRateLimits::standard(),
        }
    }

    /// Settings for tests: development cookies, relaxed rate limits.
    pub fn for_tests() -> Self {
        Self {
            cookie_secure: false,
            allowed_origins: DEV_ALLOWED_ORIGINS
                .iter()
                .map(|o| (*o).to_owned())
                .collect(),
            session_ttl: Duration::from_secs(3600),
            session_idle_timeout: Duration::from_secs(3600),
            expose_invitation_tokens: true,
            limits: AuthRateLimits::relaxed(),
        }
    }

    pub fn cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            session::COOKIE_NAME_SECURE
        } else {
            session::COOKIE_NAME_DEV
        }
    }
}
