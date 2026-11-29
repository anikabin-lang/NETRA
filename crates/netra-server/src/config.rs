//! Central application configuration, loaded from environment variables.
//!
//! All settings are read once at startup into [`AppConfig`] and validated. Every
//! problem is collected and reported together so misconfiguration is fixed in one
//! pass. Secret values are wrapped in [`Secret`] so they never appear in logs.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

/// Deployment environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Production,
}

/// Log output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Human-readable, coloured output for local development.
    Pretty,
    /// One JSON object per line, for log aggregation.
    Json,
}

/// A string that must never be printed. `Debug` and `Display` are redacted.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the raw secret. Call sites must not log the returned value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Database settings.
#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    /// Full connection URL (contains credentials, hence secret).
    pub url: Secret,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    /// Run embedded SQLx migrations at startup (requires `migrator_url`).
    pub run_migrations: bool,
    /// Migration-role connection URL (`MIGRATOR_DATABASE_URL`). The runtime
    /// pool never uses it.
    pub migrator_url: Option<Secret>,
}

/// Session and browser-security settings.
#[derive(Debug, Clone)]
pub struct SecurityConfig {
    /// Send the session cookie with `Secure` and the `__Host-` name prefix.
    pub cookie_secure: bool,
    /// Origins allowed to make cookie-authenticated state-changing requests.
    pub allowed_origins: Vec<String>,
    /// Absolute session lifetime.
    pub session_ttl: Duration,
    /// A session unused for this long is rejected.
    pub session_idle_timeout: Duration,
}

/// Experimental Laya shadow worker (docs/AI_ML_DESIGN.md §9). Shadow only: its
/// output is never an input to authoritative risk decisions.
#[derive(Debug, Clone)]
pub struct LayaShadowConfig {
    pub enabled: bool,
    /// Private worker base URL (loopback or private network only).
    pub worker_url: Option<String>,
    pub worker_token: Option<Secret>,
}

/// NETRA-BEC inference worker (docs/AI_ML_DESIGN.md §12). Advisory only: its output is
/// shown to users as a model signal and never enters authoritative risk decisions
/// unless the model registry marks the exact version `Adopted` (none is).
#[derive(Debug, Clone)]
pub struct BecWorkerConfig {
    pub enabled: bool,
    /// Private worker base URL (loopback or private network only).
    pub worker_url: Option<String>,
    pub worker_token: Option<Secret>,
}

/// Document-intelligence worker (`ml/doc`, PDF/OCR/QR/field candidates; D-043). Its output is
/// extracted, UNVERIFIED evidence; account numbers always require human confirmation.
#[derive(Debug, Clone)]
pub struct DocWorkerConfig {
    pub enabled: bool,
    pub worker_url: Option<String>,
    pub worker_token: Option<Secret>,
}

/// Keys protecting stored payment identifiers (D-045). Optional in development (vendor payment
/// endpoints then return 503); required in production. Never logged.
#[derive(Debug, Clone)]
pub struct FieldEncryptionConfig {
    /// `(version, key)` pairs from `NETRA_FIELD_ENCRYPTION_KEYS=1:<64 hex>,2:<64 hex>`.
    pub encryption_keys: Vec<(u16, crate::crypto::KeyMaterial)>,
    /// `NETRA_FIELD_ENCRYPTION_ACTIVE_VERSION` (default: highest configured version).
    pub active_version: u16,
    /// `NETRA_FINGERPRINT_KEY` (64 hex), separate from every encryption key.
    pub fingerprint_key: Option<crate::crypto::KeyMaterial>,
    /// `NETRA_FINGERPRINT_KEY_VERSION` (default 1).
    pub fingerprint_version: u16,
}

impl FieldEncryptionConfig {
    pub fn is_configured(&self) -> bool {
        !self.encryption_keys.is_empty() && self.fingerprint_key.is_some()
    }
}

/// Validated application configuration.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub environment: Environment,
    pub bind_addr: SocketAddr,
    pub log_format: LogFormat,
    pub request_timeout: Duration,
    pub database: DatabaseConfig,
    pub security: SecurityConfig,
    pub laya_shadow: LayaShadowConfig,
    pub bec_worker: BecWorkerConfig,
    pub doc_worker: DocWorkerConfig,
    pub field_encryption: FieldEncryptionConfig,
}

/// Configuration could not be loaded. Lists every invalid or missing variable.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration:\n  - {}", .problems.join("\n  - "))]
pub struct ConfigError {
    pub problems: Vec<String>,
}

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";

impl AppConfig {
    /// Load configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        let vars: HashMap<String, String> = std::env::vars().collect();
        Self::from_map(&vars)
    }

    /// Load configuration from an explicit key/value map (used by tests).
    pub fn from_map(vars: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let mut problems = Vec::new();
        let get = |key: &str| {
            vars.get(key)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };

        let environment = match get("NETRA_ENV").as_deref() {
            None | Some("development") => Environment::Development,
            Some("production") => Environment::Production,
            Some(other) => {
                problems.push(format!(
                    "NETRA_ENV must be `development` or `production`, got `{other}`"
                ));
                Environment::Development
            }
        };

        let bind_raw = get("NETRA_BIND_ADDR").unwrap_or_else(|| DEFAULT_BIND_ADDR.to_owned());
        let bind_addr = bind_raw.parse::<SocketAddr>().unwrap_or_else(|_| {
            problems.push(format!(
                "NETRA_BIND_ADDR must be a socket address like {DEFAULT_BIND_ADDR}, got `{bind_raw}`"
            ));
            SocketAddr::from(([127, 0, 0, 1], 8080))
        });

        let log_format = match get("NETRA_LOG_FORMAT").as_deref() {
            None => match environment {
                Environment::Development => LogFormat::Pretty,
                Environment::Production => LogFormat::Json,
            },
            Some("pretty") => LogFormat::Pretty,
            Some("json") => LogFormat::Json,
            Some(other) => {
                problems.push(format!(
                    "NETRA_LOG_FORMAT must be `pretty` or `json`, got `{other}`"
                ));
                LogFormat::Pretty
            }
        };

        let request_timeout_secs = parse_ranged(
            &get,
            "NETRA_REQUEST_TIMEOUT_SECS",
            30,
            1..=300,
            &mut problems,
        );
        let max_connections =
            parse_ranged(&get, "NETRA_DB_MAX_CONNECTIONS", 10, 1..=100, &mut problems);
        let acquire_timeout_secs = parse_ranged(
            &get,
            "NETRA_DB_ACQUIRE_TIMEOUT_SECS",
            5,
            1..=60,
            &mut problems,
        );

        let run_migrations = match get("NETRA_RUN_MIGRATIONS").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => {
                problems.push(format!(
                    "NETRA_RUN_MIGRATIONS must be `true` or `false`, got `{other}`"
                ));
                false
            }
        };

        let database_url = match get("DATABASE_URL") {
            None => {
                problems.push("DATABASE_URL is required".to_owned());
                String::new()
            }
            Some(url) => {
                check_postgres_url("DATABASE_URL", &url, &mut problems);
                url
            }
        };

        let migrator_url = get("MIGRATOR_DATABASE_URL");
        if let Some(url) = &migrator_url {
            check_postgres_url("MIGRATOR_DATABASE_URL", url, &mut problems);
            if *url == database_url {
                problems.push(
                    "MIGRATOR_DATABASE_URL must use a different role than DATABASE_URL".to_owned(),
                );
            }
        } else if run_migrations {
            problems.push(
                "MIGRATOR_DATABASE_URL is required when NETRA_RUN_MIGRATIONS=true".to_owned(),
            );
        }

        let cookie_secure = match get("NETRA_COOKIE_SECURE").as_deref() {
            None => environment == Environment::Production,
            Some("true") => true,
            Some("false") => false,
            Some(other) => {
                problems.push(format!(
                    "NETRA_COOKIE_SECURE must be `true` or `false`, got `{other}`"
                ));
                true
            }
        };
        if environment == Environment::Production && !cookie_secure {
            problems.push("NETRA_COOKIE_SECURE must be true in production".to_owned());
        }

        let allowed_origins: Vec<String> = match get("NETRA_ALLOWED_ORIGINS") {
            Some(raw) => raw
                .split(',')
                .map(|o| o.trim().trim_end_matches('/').to_owned())
                .filter(|o| !o.is_empty())
                .collect(),
            None if environment == Environment::Development => DEV_ALLOWED_ORIGINS
                .iter()
                .map(|o| (*o).to_owned())
                .collect(),
            None => {
                problems.push("NETRA_ALLOWED_ORIGINS is required in production".to_owned());
                Vec::new()
            }
        };
        for origin in &allowed_origins {
            let ok = (origin.starts_with("https://")
                || (origin.starts_with("http://") && environment == Environment::Development))
                && !origin.contains('*');
            if !ok {
                problems.push(format!(
                    "NETRA_ALLOWED_ORIGINS entry `{origin}` must be an exact https:// origin (http:// only in development); wildcards are not allowed"
                ));
            }
        }

        let session_ttl_secs = parse_ranged(
            &get,
            "NETRA_SESSION_TTL_SECS",
            12 * 3600,
            300..=30 * 24 * 3600,
            &mut problems,
        );
        let session_idle_secs = parse_ranged(
            &get,
            "NETRA_SESSION_IDLE_TIMEOUT_SECS",
            2 * 3600,
            300..=30 * 24 * 3600,
            &mut problems,
        );
        if session_idle_secs > session_ttl_secs {
            problems.push(
                "NETRA_SESSION_IDLE_TIMEOUT_SECS must not exceed NETRA_SESSION_TTL_SECS".to_owned(),
            );
        }

        let laya_enabled = match get("NETRA_LAYA_SHADOW_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => {
                problems.push(format!(
                    "NETRA_LAYA_SHADOW_ENABLED must be `true` or `false`, got `{other}`"
                ));
                false
            }
        };
        let laya_url = get("NETRA_LAYA_WORKER_URL");
        let laya_token = get("NETRA_LAYA_WORKER_TOKEN");
        if laya_enabled {
            match &laya_url {
                Some(url) if is_private_worker_url(url, environment) => {}
                Some(_) => problems.push(
                    "NETRA_LAYA_WORKER_URL must be http(s) on loopback or a private address (https in production)"
                        .to_owned(),
                ),
                None => problems.push(
                    "NETRA_LAYA_WORKER_URL is required when NETRA_LAYA_SHADOW_ENABLED=true".to_owned(),
                ),
            }
            if laya_token.as_ref().is_none_or(|t| t.len() < 32) {
                problems.push(
                    "NETRA_LAYA_WORKER_TOKEN (32+ characters) is required when NETRA_LAYA_SHADOW_ENABLED=true"
                        .to_owned(),
                );
            }
        }

        let bec_enabled = match get("NETRA_BEC_WORKER_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => {
                problems.push(format!(
                    "NETRA_BEC_WORKER_ENABLED must be `true` or `false`, got `{other}`"
                ));
                false
            }
        };
        let bec_url = get("NETRA_BEC_WORKER_URL");
        let bec_token = get("NETRA_BEC_WORKER_TOKEN");
        if bec_enabled {
            match &bec_url {
                Some(url) if is_private_worker_url(url, environment) => {}
                Some(_) => problems.push(
                    "NETRA_BEC_WORKER_URL must be http(s) on loopback or a private address (https in production)"
                        .to_owned(),
                ),
                None => problems.push(
                    "NETRA_BEC_WORKER_URL is required when NETRA_BEC_WORKER_ENABLED=true".to_owned(),
                ),
            }
            if bec_token.as_ref().is_none_or(|t| t.len() < 32) {
                problems.push(
                    "NETRA_BEC_WORKER_TOKEN (32+ characters) is required when NETRA_BEC_WORKER_ENABLED=true"
                        .to_owned(),
                );
            }
        }

        let doc_enabled = match get("NETRA_DOC_WORKER_ENABLED").as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => {
                problems.push(format!(
                    "NETRA_DOC_WORKER_ENABLED must be `true` or `false`, got `{other}`"
                ));
                false
            }
        };
        let doc_url = get("NETRA_DOC_WORKER_URL");
        let doc_token = get("NETRA_DOC_WORKER_TOKEN");
        if doc_enabled {
            if !doc_url
                .as_deref()
                .is_some_and(|u| is_private_worker_url(u, environment))
            {
                problems.push(
                    "NETRA_DOC_WORKER_URL must be http(s) on loopback or a private address (https in production)".to_owned(),
                );
            }
            if doc_token.as_ref().is_none_or(|t| t.len() < 32) {
                problems.push(
                    "NETRA_DOC_WORKER_TOKEN (32+ characters) is required when NETRA_DOC_WORKER_ENABLED=true".to_owned(),
                );
            }
        }

        let field_encryption = parse_field_encryption(&get, environment, &mut problems);

        if !problems.is_empty() {
            return Err(ConfigError { problems });
        }

        Ok(Self {
            field_encryption,
            environment,
            bind_addr,
            log_format,
            request_timeout: Duration::from_secs(request_timeout_secs.into()),
            database: DatabaseConfig {
                url: Secret::new(database_url),
                max_connections,
                acquire_timeout: Duration::from_secs(acquire_timeout_secs.into()),
                run_migrations,
                migrator_url: migrator_url.map(Secret::new),
            },
            laya_shadow: LayaShadowConfig {
                enabled: laya_enabled,
                worker_url: laya_url,
                worker_token: laya_token.map(Secret::new),
            },
            bec_worker: BecWorkerConfig {
                enabled: bec_enabled,
                worker_url: bec_url,
                worker_token: bec_token.map(Secret::new),
            },
            doc_worker: DocWorkerConfig {
                enabled: doc_enabled,
                worker_url: doc_url,
                worker_token: doc_token.map(Secret::new),
            },
            security: SecurityConfig {
                cookie_secure,
                allowed_origins,
                session_ttl: Duration::from_secs(session_ttl_secs.into()),
                session_idle_timeout: Duration::from_secs(session_idle_secs.into()),
            },
        })
    }
}

fn parse_field_encryption(
    get: &dyn Fn(&str) -> Option<String>,
    environment: Environment,
    problems: &mut Vec<String>,
) -> FieldEncryptionConfig {
    use crate::crypto::KeyMaterial;
    let mut encryption_keys = Vec::new();
    if let Some(spec) = get("NETRA_FIELD_ENCRYPTION_KEYS") {
        for item in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let parsed = item.split_once(':').and_then(|(v, k)| {
                Some((
                    v.trim().parse::<u16>().ok().filter(|v| *v > 0)?,
                    KeyMaterial::from_hex(k)?,
                ))
            });
            match parsed {
                Some(pair) => encryption_keys.push(pair),
                None => {
                    // Never echo the value: it is key material.
                    problems.push(
                        "NETRA_FIELD_ENCRYPTION_KEYS must be a comma-separated list of <version>:<64 hex characters>"
                            .to_owned(),
                    );
                    break;
                }
            }
        }
    }
    let active_version = match get("NETRA_FIELD_ENCRYPTION_ACTIVE_VERSION") {
        Some(v) => v.parse::<u16>().unwrap_or_else(|_| {
            problems.push(
                "NETRA_FIELD_ENCRYPTION_ACTIVE_VERSION must be a positive integer".to_owned(),
            );
            0
        }),
        None => encryption_keys.iter().map(|(v, _)| *v).max().unwrap_or(0),
    };
    let fingerprint_key = get("NETRA_FINGERPRINT_KEY").and_then(|k| {
        let parsed = KeyMaterial::from_hex(&k);
        if parsed.is_none() {
            problems.push("NETRA_FINGERPRINT_KEY must be 64 hexadecimal characters".to_owned());
        }
        parsed
    });
    let fingerprint_version = match get("NETRA_FINGERPRINT_KEY_VERSION") {
        Some(v) => v.parse::<u16>().ok().filter(|v| *v > 0).unwrap_or_else(|| {
            problems.push("NETRA_FINGERPRINT_KEY_VERSION must be a positive integer".to_owned());
            1
        }),
        None => 1,
    };
    let cfg = FieldEncryptionConfig {
        encryption_keys,
        active_version,
        fingerprint_key,
        fingerprint_version,
    };
    let any = !cfg.encryption_keys.is_empty() || cfg.fingerprint_key.is_some();
    if any && !cfg.is_configured() {
        problems.push(
            "NETRA_FIELD_ENCRYPTION_KEYS and NETRA_FINGERPRINT_KEY must be set together".to_owned(),
        );
    } else if cfg.is_configured() {
        if let Err(err) = crate::crypto::FieldVault::try_from(&cfg) {
            problems.push(format!("field encryption keys: {err}"));
        }
    } else if environment == Environment::Production {
        problems.push(
            "NETRA_FIELD_ENCRYPTION_KEYS and NETRA_FINGERPRINT_KEY are required in production (use a KMS-backed secret)"
                .to_owned(),
        );
    }
    cfg
}

/// Default allowed origins for local development (the Next.js dev server).
pub const DEV_ALLOWED_ORIGINS: [&str; 2] = ["http://localhost:3000", "http://127.0.0.1:3000"];

/// Workers must never be reachable through a public address.
///
/// Plain `http://` is accepted in production **only for loopback** (D-048): on Cloud Run the workers run as
/// sidecar containers of the same instance, so loopback traffic never leaves the instance. Private-network
/// addresses still require `https://` in production.
fn is_private_worker_url(url: &str, environment: Environment) -> bool {
    let (rest, plain_http) = if let Some(r) = url.strip_prefix("https://") {
        (r, false)
    } else if let Some(r) = url.strip_prefix("http://") {
        (r, true)
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let loopback = host == "localhost"
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    if loopback {
        return true;
    }
    if plain_http && environment == Environment::Production {
        return false;
    }
    host.parse::<std::net::Ipv4Addr>()
        .is_ok_and(|ip| ip.is_private())
}

fn check_postgres_url(key: &str, url: &str, problems: &mut Vec<String>) {
    // Never echo the value: it contains a password.
    if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
        problems.push(format!(
            "{key} must start with postgres:// or postgresql://"
        ));
    }
}

fn parse_ranged(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: u32,
    range: std::ops::RangeInclusive<u32>,
    problems: &mut Vec<String>,
) -> u32 {
    let Some(raw) = get(key) else {
        return default;
    };
    match raw.parse::<u32>() {
        Ok(v) if range.contains(&v) => v,
        _ => {
            problems.push(format!(
                "{key} must be an integer between {} and {}, got `{raw}`",
                range.start(),
                range.end()
            ));
            default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    const DB: (&str, &str) = ("DATABASE_URL", "postgres://user:pw@localhost:5433/netra");

    #[test]
    fn defaults_apply_when_only_database_url_is_set() {
        let cfg = AppConfig::from_map(&vars(&[DB])).expect("valid config");
        assert_eq!(cfg.environment, Environment::Development);
        assert_eq!(cfg.bind_addr.to_string(), DEFAULT_BIND_ADDR);
        assert_eq!(cfg.log_format, LogFormat::Pretty);
        assert_eq!(cfg.request_timeout, Duration::from_secs(30));
        assert_eq!(cfg.database.max_connections, 10);
        assert!(!cfg.database.run_migrations);
        assert!(!cfg.security.cookie_secure);
        assert_eq!(cfg.security.allowed_origins, DEV_ALLOWED_ORIGINS);
        assert_eq!(cfg.security.session_ttl, Duration::from_secs(12 * 3600));
    }

    #[test]
    fn run_migrations_requires_a_distinct_migrator_url() {
        let err = AppConfig::from_map(&vars(&[DB, ("NETRA_RUN_MIGRATIONS", "true")])).unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("MIGRATOR_DATABASE_URL is required"))
        );

        let err = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_RUN_MIGRATIONS", "true"),
            ("MIGRATOR_DATABASE_URL", DB.1),
        ]))
        .unwrap_err();
        assert!(err.problems.iter().any(|p| p.contains("different role")));

        let cfg = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_RUN_MIGRATIONS", "true"),
            (
                "MIGRATOR_DATABASE_URL",
                "postgres://mig:pw2@localhost:5433/netra",
            ),
        ]))
        .unwrap();
        assert!(cfg.database.migrator_url.is_some());
    }

    #[test]
    fn production_requires_secure_cookies_and_explicit_https_origins() {
        let err = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_ENV", "production"),
            ("NETRA_COOKIE_SECURE", "false"),
        ]))
        .unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("NETRA_COOKIE_SECURE must be true"))
        );
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("NETRA_ALLOWED_ORIGINS is required"))
        );

        let err = AppConfig::from_map(&vars(&[
            DB,
            ENC_KEYS,
            FP_KEY,
            ("NETRA_ENV", "production"),
            (
                "NETRA_ALLOWED_ORIGINS",
                "http://app.netra.example,https://*.netra.example",
            ),
        ]))
        .unwrap_err();
        assert_eq!(err.problems.len(), 2, "{:?}", err.problems);

        let cfg = AppConfig::from_map(&vars(&[
            DB,
            ENC_KEYS,
            FP_KEY,
            ("NETRA_ENV", "production"),
            ("NETRA_ALLOWED_ORIGINS", "https://app.netra.example/"),
        ]))
        .unwrap();
        assert!(cfg.security.cookie_secure);
        assert_eq!(cfg.security.allowed_origins, ["https://app.netra.example"]);
    }

    #[test]
    fn laya_shadow_is_off_by_default_and_requires_private_url_and_token() {
        let cfg = AppConfig::from_map(&vars(&[DB])).unwrap();
        assert!(!cfg.laya_shadow.enabled);

        let err =
            AppConfig::from_map(&vars(&[DB, ("NETRA_LAYA_SHADOW_ENABLED", "true")])).unwrap_err();
        assert_eq!(err.problems.len(), 2, "{:?}", err.problems);

        let token = "k".repeat(40);
        for bad in [
            "http://8.8.8.8:8787",
            "http://laya.example.com",
            "ftp://127.0.0.1",
        ] {
            let err = AppConfig::from_map(&vars(&[
                DB,
                ("NETRA_LAYA_SHADOW_ENABLED", "true"),
                ("NETRA_LAYA_WORKER_URL", bad),
                ("NETRA_LAYA_WORKER_TOKEN", &token),
            ]))
            .unwrap_err();
            assert!(err.problems[0].contains("private"), "{bad}");
        }
        let cfg = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_LAYA_SHADOW_ENABLED", "true"),
            ("NETRA_LAYA_WORKER_URL", "http://127.0.0.1:8787"),
            ("NETRA_LAYA_WORKER_TOKEN", &token),
        ]))
        .unwrap();
        assert!(cfg.laya_shadow.enabled);
        assert!(
            !format!("{cfg:?}").contains(&token),
            "token must be redacted"
        );
        assert!(is_private_worker_url(
            "http://10.0.3.7:8787/",
            Environment::Development
        ));
        assert!(!is_private_worker_url(
            "http://10.0.3.7:8787/",
            Environment::Production
        ));
        // Loopback (Cloud Run sidecars, D-048) may use plain http in production; public hosts never.
        assert!(is_private_worker_url(
            "http://127.0.0.1:8788",
            Environment::Production
        ));
        assert!(is_private_worker_url(
            "https://10.0.3.7:8787/",
            Environment::Production
        ));
        for public in [
            "http://203.0.113.9:8788",
            "https://worker.example",
            "https://203.0.113.9",
            "http://127.0.0.1.example:8788",
            "ftp://127.0.0.1",
        ] {
            assert!(
                !is_private_worker_url(public, Environment::Production),
                "{public}"
            );
            assert!(
                !is_private_worker_url(public, Environment::Development),
                "{public}"
            );
        }
    }

    #[test]
    fn idle_timeout_cannot_exceed_ttl() {
        let err = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_SESSION_TTL_SECS", "3600"),
            ("NETRA_SESSION_IDLE_TIMEOUT_SECS", "7200"),
        ]))
        .unwrap_err();
        assert!(err.problems.iter().any(|p| p.contains("must not exceed")));
    }

    // Test-only key material (not used anywhere else).
    const ENC_KEYS: (&str, &str) = (
        "NETRA_FIELD_ENCRYPTION_KEYS",
        "1:0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0",
    );
    const FP_KEY: (&str, &str) = (
        "NETRA_FINGERPRINT_KEY",
        "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90",
    );

    #[test]
    fn field_encryption_keys_are_validated_and_required_in_production() {
        let cfg = AppConfig::from_map(&vars(&[DB])).unwrap();
        assert!(
            !cfg.field_encryption.is_configured(),
            "optional in development"
        );

        let cfg = AppConfig::from_map(&vars(&[DB, ENC_KEYS, FP_KEY])).unwrap();
        assert!(cfg.field_encryption.is_configured());
        assert_eq!(cfg.field_encryption.active_version, 1);
        assert!(crate::crypto::FieldVault::try_from(&cfg.field_encryption).is_ok());

        let err = AppConfig::from_map(&vars(&[DB, ENC_KEYS])).unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("must be set together"))
        );

        let err = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_FIELD_ENCRYPTION_KEYS", "1:deadbeef"),
            FP_KEY,
        ]))
        .unwrap_err();
        assert!(
            err.problems.iter().all(|p| !p.contains("deadbeef")),
            "key material must never be echoed: {:?}",
            err.problems
        );

        // the fingerprint key must differ from the encryption key
        let same = ("NETRA_FINGERPRINT_KEY", &ENC_KEYS.1[2..]);
        let err = AppConfig::from_map(&vars(&[DB, ENC_KEYS, same])).unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("fingerprint key must differ"))
        );

        let err = AppConfig::from_map(&vars(&[
            DB,
            ENC_KEYS,
            FP_KEY,
            ("NETRA_FIELD_ENCRYPTION_ACTIVE_VERSION", "2"),
        ]))
        .unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("active encryption key version"))
        );

        let err = AppConfig::from_map(&vars(&[
            DB,
            ("NETRA_ENV", "production"),
            ("NETRA_ALLOWED_ORIGINS", "https://app.netra.example"),
        ]))
        .unwrap_err();
        assert!(
            err.problems
                .iter()
                .any(|p| p.contains("required in production"))
        );
    }

    #[test]
    fn production_defaults_to_json_logs() {
        let cfg = AppConfig::from_map(&vars(&[
            DB,
            ENC_KEYS,
            FP_KEY,
            ("NETRA_ENV", "production"),
            ("NETRA_ALLOWED_ORIGINS", "https://app.netra.example"),
        ]))
        .unwrap();
        assert_eq!(cfg.log_format, LogFormat::Json);
    }

    #[test]
    fn missing_database_url_is_reported() {
        let err = AppConfig::from_map(&vars(&[])).unwrap_err();
        assert!(err.problems.iter().any(|p| p.contains("DATABASE_URL")));
    }

    #[test]
    fn all_problems_are_reported_together() {
        let err = AppConfig::from_map(&vars(&[
            ("NETRA_ENV", "staging"),
            ("NETRA_BIND_ADDR", "not-an-addr"),
            ("NETRA_DB_MAX_CONNECTIONS", "0"),
            ("NETRA_RUN_MIGRATIONS", "yes"),
        ]))
        .unwrap_err();
        assert_eq!(err.problems.len(), 5, "{:?}", err.problems);
    }

    #[test]
    fn invalid_database_url_scheme_is_rejected_without_echoing_value() {
        let err =
            AppConfig::from_map(&vars(&[("DATABASE_URL", "mysql://u:hunter2@h/db")])).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("DATABASE_URL"));
        assert!(!msg.contains("hunter2"), "secret leaked: {msg}");
    }

    #[test]
    fn secrets_are_redacted_in_debug_output() {
        let cfg = AppConfig::from_map(&vars(&[DB])).unwrap();
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("pw@"), "secret leaked: {debug}");
        assert!(debug.contains("REDACTED"));
    }
}
