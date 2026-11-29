//! Reusable HTTP client for the NETRA backend API.
//!
//! Every command goes through [`ApiClient`], so base URL handling, timeouts,
//! authentication and error decoding live in one place. The CLI uses the same
//! HTTP API as the web app and browser extension.

use std::fmt;
use std::time::Duration;

use reqwest::{StatusCode, Url};
use serde::de::DeserializeOwned;

const USER_AGENT: &str = concat!("netra-cli/", env!("CARGO_PKG_VERSION"));

/// API token. Never printed.
#[derive(Clone)]
pub struct ApiToken(String);

impl ApiToken {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

impl fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiToken([REDACTED])")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("invalid API URL `{0}`: must be an absolute http:// or https:// URL")]
    InvalidBaseUrl(String),
    #[error("could not build HTTP client: {0}")]
    Build(reqwest::Error),
    #[error("request to {url} failed: {source}")]
    Request { url: Url, source: reqwest::Error },
    #[error("unexpected response from {url} (HTTP {status}): {message}")]
    UnexpectedResponse {
        url: Url,
        status: StatusCode,
        message: String,
    },
}

/// A decoded JSON response with its HTTP status.
#[derive(Debug)]
pub struct ApiResponse<T> {
    pub status: StatusCode,
    pub body: T,
}

#[derive(Debug, Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base_url: Url,
    token: Option<ApiToken>,
}

impl ApiClient {
    pub fn new(
        base_url: &str,
        token: Option<ApiToken>,
        timeout: Duration,
    ) -> Result<Self, ClientError> {
        let base_url = parse_base_url(base_url)?;
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(timeout)
            .build()
            .map_err(ClientError::Build)?;
        Ok(Self {
            http,
            base_url,
            token,
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// Resolve an API path such as `health/live` against the base URL.
    pub fn url(&self, path: &str) -> Url {
        // The base URL always ends in `/`, so `join` appends instead of replacing.
        self.base_url
            .join(path.trim_start_matches('/'))
            .unwrap_or_else(|_| self.base_url.clone())
    }

    /// `GET` a JSON resource. Statuses listed in `accept` are decoded as `T`.
    /// Any other status becomes [`ClientError::UnexpectedResponse`], using the
    /// RFC 9457 `title` when the server sent one.
    pub async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        accept: &[StatusCode],
    ) -> Result<ApiResponse<T>, ClientError> {
        let url = self.url(path);
        let mut request = self.http.get(url.clone());
        if let Some(token) = &self.token {
            request = request.bearer_auth(&token.0);
        }
        let response = request
            .send()
            .await
            .map_err(|source| ClientError::Request {
                url: url.clone(),
                source,
            })?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|source| ClientError::Request {
                url: url.clone(),
                source,
            })?;

        if !accept.contains(&status) {
            return Err(ClientError::UnexpectedResponse {
                url,
                status,
                message: problem_title(&bytes).unwrap_or_else(|| "no details".to_owned()),
            });
        }
        let body =
            serde_json::from_slice(&bytes).map_err(|err| ClientError::UnexpectedResponse {
                url: url.clone(),
                status,
                message: format!("invalid JSON body: {err}"),
            })?;
        Ok(ApiResponse { status, body })
    }
}

fn parse_base_url(raw: &str) -> Result<Url, ClientError> {
    let mut url = Url::parse(raw).map_err(|_| ClientError::InvalidBaseUrl(raw.to_owned()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(ClientError::InvalidBaseUrl(raw.to_owned()));
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

fn problem_title(bytes: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    value.get("title")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(base: &str) -> ApiClient {
        ApiClient::new(base, None, Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn joins_paths_onto_base_url() {
        assert_eq!(
            client("http://127.0.0.1:8080").url("/health/live").as_str(),
            "http://127.0.0.1:8080/health/live"
        );
    }

    #[test]
    fn keeps_base_path_prefix() {
        assert_eq!(
            client("https://netra.example/backend")
                .url("health/ready")
                .as_str(),
            "https://netra.example/backend/health/ready"
        );
    }

    #[test]
    fn rejects_non_http_urls() {
        for bad in [
            "ftp://x",
            "not a url",
            "file:///etc/passwd",
            "127.0.0.1:8080",
        ] {
            assert!(
                matches!(
                    ApiClient::new(bad, None, Duration::from_secs(1)),
                    Err(ClientError::InvalidBaseUrl(_))
                ),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn token_is_redacted_in_debug_output() {
        let c = ApiClient::new(
            "http://localhost:8080",
            Some(ApiToken::new("netra_pat_secret")),
            Duration::from_secs(1),
        )
        .unwrap();
        assert!(!format!("{c:?}").contains("netra_pat_secret"));
    }

    #[test]
    fn extracts_problem_title() {
        let body = br#"{"type":"x","title":"Resource not found","status":404}"#;
        assert_eq!(problem_title(body).as_deref(), Some("Resource not found"));
        assert_eq!(problem_title(b"<html>"), None);
    }
}
