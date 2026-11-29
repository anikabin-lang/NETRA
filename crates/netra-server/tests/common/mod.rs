//! Shared helpers for database-backed integration tests.
//!
//! Tests run against the separate `netra_test` database (never development
//! data) using the same two roles as production:
//! - `NETRA_TEST_MIGRATOR_DATABASE_URL` (netra_migrator): applies migrations and
//!   performs privileged fixture changes (e.g. ageing a session);
//! - `NETRA_TEST_DATABASE_URL` (netra_app): everything the application does.
//!
//! Run: `docker compose up -d --wait && scripts/db/provision.sh &&
//!       cargo test -p netra-server -- --include-ignored`
#![allow(dead_code)]

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use netra_server::config::Secret;
use netra_server::modules::auth::AuthSettings;
use netra_server::state::AppState;
use netra_server::{app, db};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

pub const ORIGIN: &str = "http://localhost:3000";
pub const PASSWORD: &str = "correct horse battery staple";

pub fn env(key: &str) -> String {
    let _ = dotenvy::dotenv();
    std::env::var(key).unwrap_or_else(|_| panic!("{key} must be set (see .env.example)"))
}

/// Migrate the test database (as netra_migrator) and return a runtime pool (netra_app).
pub async fn app_pool() -> PgPool {
    db::run_migrations(&Secret::new(env("NETRA_TEST_MIGRATOR_DATABASE_URL")))
        .await
        .expect("migrations apply to the test database");
    pool_for("NETRA_TEST_DATABASE_URL", 5).await
}

pub async fn pool_for(key: &str, max: u32) -> PgPool {
    PgPoolOptions::new()
        .max_connections(max)
        .acquire_timeout(Duration::from_secs(10))
        .connect(&env(key))
        .await
        .unwrap_or_else(|e| panic!("connect with {key}: {e}"))
}

/// Pool connected as the table owner, for fixture manipulation only.
pub async fn migrator_pool() -> PgPool {
    pool_for("NETRA_TEST_MIGRATOR_DATABASE_URL", 2).await
}

pub fn unique_email(prefix: &str) -> String {
    let local: String = prefix
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    format!("{local}-{}@test.netra.example", Uuid::now_v7().simple())
}

pub struct TestApp {
    pub router: Router,
    pub pool: PgPool,
}

/// A signed-in browser: session cookie plus CSRF token.
#[derive(Clone, Debug)]
pub struct Client {
    pub cookie: String,
    pub csrf: String,
    pub user_id: Uuid,
    pub email: String,
}

#[derive(Debug)]
pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub json: Value,
}

impl TestResponse {
    pub fn set_cookie(&self) -> Option<String> {
        self.headers
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().to_owned())
    }
}

/// Raw request options for negative tests.
#[derive(Default)]
pub struct Req<'a> {
    pub cookie: Option<&'a str>,
    pub csrf: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub body: Option<Value>,
    pub content_type: Option<&'a str>,
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with_settings(AuthSettings::for_tests()).await
    }

    pub async fn with_settings(settings: AuthSettings) -> Self {
        let pool = app_pool().await;
        let router = app::router(
            AppState::new(pool.clone(), settings),
            Duration::from_secs(30),
        );
        Self { router, pool }
    }

    pub async fn send(&self, method: Method, uri: &str, req: Req<'_>) -> TestResponse {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(cookie) = req.cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        if let Some(csrf) = req.csrf {
            builder = builder.header("x-csrf-token", csrf);
        }
        if let Some(origin) = req.origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        let body = match req.body {
            Some(json) => {
                builder = builder.header(
                    header::CONTENT_TYPE,
                    req.content_type.unwrap_or("application/json"),
                );
                Body::from(json.to_string())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        TestResponse {
            status,
            headers,
            json,
        }
    }

    /// Browser-like request as `client` (cookie, Origin and CSRF header).
    pub async fn as_client(
        &self,
        client: &Client,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> TestResponse {
        self.send(
            method,
            uri,
            Req {
                cookie: Some(&client.cookie),
                csrf: Some(&client.csrf),
                origin: Some(ORIGIN),
                body,
                ..Req::default()
            },
        )
        .await
    }

    /// Anonymous browser-like POST (Origin set).
    pub async fn post_anon(&self, uri: &str, body: Value) -> TestResponse {
        self.send(
            Method::POST,
            uri,
            Req {
                origin: Some(ORIGIN),
                body: Some(body),
                ..Req::default()
            },
        )
        .await
    }

    pub async fn register(&self, name: &str, business: Option<&str>) -> Client {
        self.register_with_email(name, &unique_email(name), business)
            .await
    }

    pub async fn register_with_email(
        &self,
        name: &str,
        email: &str,
        business: Option<&str>,
    ) -> Client {
        let mut body = json!({ "name": name, "email": email, "password": PASSWORD });
        if let Some(b) = business {
            body["business"] = json!({ "business_name": b, "business_type": "private_limited" });
        }
        let res = self.post_anon("/api/v1/auth/register", body).await;
        assert_eq!(
            res.status,
            StatusCode::CREATED,
            "register failed: {}",
            res.json
        );
        client_from(&res, email)
    }

    pub async fn login(&self, email: &str, password: &str) -> TestResponse {
        self.post_anon(
            "/api/v1/auth/login",
            json!({ "email": email, "password": password }),
        )
        .await
    }

    /// Owner invites `email` with `role`; returns the development token.
    pub async fn invite(
        &self,
        inviter: &Client,
        business_id: &str,
        email: &str,
        role: &str,
    ) -> TestResponse {
        self.as_client(
            inviter,
            Method::POST,
            &format!("/api/v1/businesses/{business_id}/invitations"),
            Some(json!({ "email": email, "role": role })),
        )
        .await
    }

    /// Register a new user and make them a member with `role` via invitation.
    pub async fn add_member(
        &self,
        owner: &Client,
        business_id: &str,
        name: &str,
        role: &str,
    ) -> Client {
        let email = unique_email(name);
        let invite = self.invite(owner, business_id, &email, role).await;
        assert_eq!(
            invite.status,
            StatusCode::CREATED,
            "invite failed: {}",
            invite.json
        );
        let token = invite.json["development_token"]
            .as_str()
            .unwrap()
            .to_owned();
        let member = self.register_with_email(name, &email, None).await;
        let accepted = self
            .as_client(
                &member,
                Method::POST,
                "/api/v1/invitations/accept",
                Some(json!({ "token": token })),
            )
            .await;
        assert_eq!(
            accepted.status,
            StatusCode::OK,
            "accept failed: {}",
            accepted.json
        );
        member
    }
}

/// Build a `Client` from a register/login response.
pub fn client_from(res: &TestResponse, email: &str) -> Client {
    let set_cookie = res.set_cookie().expect("Set-Cookie header");
    let cookie = set_cookie.split(';').next().unwrap().to_owned();
    Client {
        cookie,
        csrf: res.json["csrf_token"]
            .as_str()
            .expect("csrf_token")
            .to_owned(),
        user_id: res.json["user"]["id"].as_str().unwrap().parse().unwrap(),
        email: email.to_owned(),
    }
}

pub fn first_business_id(res: &TestResponse) -> String {
    res.json["memberships"][0]["business_id"]
        .as_str()
        .unwrap()
        .to_owned()
}
