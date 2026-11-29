//! HTTP tests for registration, login, sessions, logout, CSRF and rate limiting.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::{Client, ORIGIN, PASSWORD, Req, TestApp, client_from, unique_email};
use netra_server::modules::auth::AuthSettings;
use netra_server::modules::auth::rate_limit::{AuthRateLimits, RateLimiter};
use serde_json::json;

const ME: &str = "/api/v1/auth/me";

async fn me(app: &TestApp, client: &Client) -> StatusCode {
    app.as_client(client, Method::GET, ME, None).await.status
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn registration_creates_user_business_owner_membership_and_session() {
    let app = TestApp::new().await;
    let email = unique_email("Priya.Nair");
    let res = app
        .post_anon(
            "/api/v1/auth/register",
            json!({
                "name": "  Priya Nair ",
                "email": email.to_uppercase(),
                "password": PASSWORD,
                "business": { "business_name": "Kaveri Precision Works", "business_type": "private_limited" }
            }),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
    assert_eq!(res.json["user"]["name"], "Priya Nair");
    assert_eq!(
        res.json["user"]["email"],
        email.to_lowercase(),
        "email is normalised"
    );
    assert_eq!(res.json["user"]["account_status"], "active");
    assert_eq!(
        res.json["memberships"][0]["business_name"],
        "Kaveri Precision Works"
    );
    assert_eq!(res.json["memberships"][0]["role"], "owner");
    assert!(res.json["csrf_token"].as_str().unwrap().len() == 64);

    let body = res.json.to_string();
    assert!(
        !body.contains("password"),
        "no password material in response: {body}"
    );
    assert!(!body.contains("argon2"));

    let cookie = res.set_cookie().unwrap();
    assert!(cookie.starts_with("netra_session="));
    for attr in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age="] {
        assert!(cookie.contains(attr), "cookie missing {attr}: {cookie}");
    }
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("netra_session=");
    assert!(
        !body.contains(token),
        "session token must not appear in the body"
    );

    let client = client_from(&res, &email);
    assert_eq!(me(&app, &client).await, StatusCode::OK);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn password_is_stored_as_argon2id_hash_only() {
    let app = TestApp::new().await;
    let client = app.register("Hash Check", None).await;
    let owner = common::migrator_pool().await;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(client.user_id)
        .fetch_one(&owner)
        .await
        .unwrap();
    assert!(
        hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{hash}"
    );
    assert!(!hash.contains(PASSWORD));
    let token_hash_len: i32 = sqlx::query_scalar(
        "SELECT octet_length(session_token_hash) FROM auth_sessions WHERE user_id = $1",
    )
    .bind(client.user_id)
    .fetch_one(&owner)
    .await
    .unwrap();
    assert_eq!(
        token_hash_len, 32,
        "only the SHA-256 of the session token is stored"
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn duplicate_registration_is_rejected_case_insensitively() {
    let app = TestApp::new().await;
    let email = unique_email("dup");
    app.register_with_email("First", &email, None).await;
    let res = app
        .post_anon(
            "/api/v1/auth/register",
            json!({ "name": "Second", "email": email.to_uppercase(), "password": PASSWORD }),
        )
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.json);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn registration_validates_input_and_rejects_role_fields() {
    let app = TestApp::new().await;
    let cases = [
        json!({ "name": "", "email": unique_email("v"), "password": PASSWORD }),
        json!({ "name": "V", "email": "not-an-email", "password": PASSWORD }),
        json!({ "name": "V", "email": unique_email("v"), "password": "short" }),
        json!({ "name": "V", "email": unique_email("v"), "password": PASSWORD, "business": { "business_name": "X" } }),
        json!({ "name": "V", "email": unique_email("v"), "password": PASSWORD, "business": { "business_name": "Valid Name", "business_type": "megacorp" } }),
        // Privilege-escalation attempts: unknown fields are rejected outright.
        json!({ "name": "V", "email": unique_email("v"), "password": PASSWORD, "role": "owner" }),
        json!({ "name": "V", "email": unique_email("v"), "password": PASSWORD, "account_status": "active", "is_admin": true }),
        json!({ "name": "V", "email": unique_email("v"), "password": PASSWORD, "business": { "business_name": "Valid Name", "role": "admin" } }),
    ];
    for body in cases {
        let res = app.post_anon("/api/v1/auth/register", body.clone()).await;
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} → {}",
            res.json
        );
        assert_eq!(res.headers["content-type"], "application/problem+json");
        assert!(res.set_cookie().is_none());
        assert!(
            !res.json.to_string().contains(PASSWORD),
            "password echoed back"
        );
    }

    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/register",
            Req {
                origin: Some(ORIGIN),
                body: Some(json!({"name": "V"})),
                content_type: Some("text/plain"),
                ..Req::default()
            },
        )
        .await;
    assert_eq!(res.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn login_succeeds_and_rotates_session() {
    let app = TestApp::new().await;
    let registered = app.register("Login Ok", Some("Login Co")).await;

    let res = app.login(&registered.email.to_uppercase(), PASSWORD).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    assert_eq!(res.json["memberships"][0]["role"], "owner");
    assert!(res.json["user"]["last_login_at"].is_string());
    let fresh = client_from(&res, &registered.email);
    assert_ne!(
        fresh.cookie, registered.cookie,
        "login issues a new session token"
    );

    // Logging in while presenting the old cookie revokes the old session.
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/login",
            Req {
                cookie: Some(&fresh.cookie),
                origin: Some(ORIGIN),
                body: Some(json!({ "email": registered.email, "password": PASSWORD })),
                ..Req::default()
            },
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let rotated = client_from(&res, &registered.email);
    assert_eq!(
        me(&app, &fresh).await,
        StatusCode::UNAUTHORIZED,
        "previous session revoked"
    );
    assert_eq!(me(&app, &rotated).await, StatusCode::OK);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn invalid_login_gives_identical_errors_for_unknown_email_and_wrong_password() {
    let app = TestApp::new().await;
    let client = app.register("Wrong Pw", None).await;
    let wrong_password = app
        .login(&client.email, "definitely the wrong password")
        .await;
    let unknown_email = app.login(&unique_email("nobody"), PASSWORD).await;
    let malformed = app.login("not an email", PASSWORD).await;
    for res in [&wrong_password, &unknown_email, &malformed] {
        assert_eq!(res.status, StatusCode::UNAUTHORIZED);
        assert!(res.set_cookie().is_none());
    }
    assert_eq!(
        wrong_password.json, unknown_email.json,
        "responses must not reveal whether the email exists"
    );
    assert_eq!(wrong_password.json, malformed.json);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn disabled_accounts_cannot_log_in_or_use_sessions() {
    let app = TestApp::new().await;
    let client = app.register("Disabled", None).await;
    sqlx::query("UPDATE users SET account_status = 'disabled' WHERE id = $1")
        .bind(client.user_id)
        .execute(&common::migrator_pool().await)
        .await
        .unwrap();
    assert_eq!(me(&app, &client).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        app.login(&client.email, PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn missing_malformed_and_forged_sessions_are_rejected() {
    let app = TestApp::new().await;
    assert_eq!(
        app.send(Method::GET, ME, Req::default()).await.status,
        StatusCode::UNAUTHORIZED
    );
    for cookie in [
        "netra_session=",
        "netra_session=not-hex",
        &format!("netra_session={}", "a".repeat(64)),
    ] {
        let res = app
            .send(
                Method::GET,
                ME,
                Req {
                    cookie: Some(cookie),
                    ..Req::default()
                },
            )
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{cookie}");
        assert_eq!(res.headers["content-type"], "application/problem+json");
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn expired_and_idle_sessions_are_rejected() {
    let app = TestApp::new().await;
    let owner = common::migrator_pool().await;

    let expired = app.register("Expired", None).await;
    sqlx::query(
        "UPDATE auth_sessions SET created_at = now() - interval '3 hours', expires_at = now() - interval '1 second'
          WHERE user_id = $1",
    )
    .bind(expired.user_id)
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(
        me(&app, &expired).await,
        StatusCode::UNAUTHORIZED,
        "absolute expiry"
    );

    let idle = app.register("Idle", None).await;
    // Test settings use a 1-hour idle timeout.
    sqlx::query(
        "UPDATE auth_sessions SET last_used_at = now() - interval '61 minutes' WHERE user_id = $1",
    )
    .bind(idle.user_id)
    .execute(&owner)
    .await
    .unwrap();
    assert_eq!(
        me(&app, &idle).await,
        StatusCode::UNAUTHORIZED,
        "idle timeout"
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn logout_revokes_session_and_clears_cookie() {
    let app = TestApp::new().await;
    let client = app.register("Logout", None).await;
    let res = app
        .as_client(&client, Method::POST, "/api/v1/auth/logout", None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let cleared = res.set_cookie().unwrap();
    assert!(cleared.starts_with("netra_session=;"), "{cleared}");
    assert!(cleared.contains("Max-Age=0"));
    assert_eq!(
        me(&app, &client).await,
        StatusCode::UNAUTHORIZED,
        "session revoked server-side"
    );

    let revoked: bool = sqlx::query_scalar(
        "SELECT revoked_at IS NOT NULL FROM auth_sessions WHERE user_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(client.user_id)
    .fetch_one(&common::migrator_pool().await)
    .await
    .unwrap();
    assert!(revoked);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn state_changing_requests_require_csrf_token_and_allowed_origin() {
    let app = TestApp::new().await;
    let client = app.register("Csrf", None).await;
    let other = app.register("Other Csrf", None).await;
    let body = || Some(json!({ "business_name": "Csrf Test Co" }));

    let cases: [(Option<&str>, Option<&str>, StatusCode); 5] = [
        (None, Some(ORIGIN), StatusCode::FORBIDDEN), // no CSRF token
        (Some("bad-token"), Some(ORIGIN), StatusCode::FORBIDDEN), // wrong token
        (
            Some(other.csrf.as_str()),
            Some(ORIGIN),
            StatusCode::FORBIDDEN,
        ), // another session's token
        (
            Some(client.csrf.as_str()),
            Some("https://evil.example"),
            StatusCode::FORBIDDEN,
        ), // foreign origin
        (
            Some(client.csrf.as_str()),
            Some(ORIGIN),
            StatusCode::CREATED,
        ), // correct
    ];
    for (csrf, origin, expected) in cases {
        let res = app
            .send(
                Method::POST,
                "/api/v1/businesses",
                Req {
                    cookie: Some(&client.cookie),
                    csrf,
                    origin,
                    body: body(),
                    ..Req::default()
                },
            )
            .await;
        assert_eq!(
            res.status, expected,
            "csrf={csrf:?} origin={origin:?} → {}",
            res.json
        );
    }

    // GET requests do not need the CSRF token.
    let res = app
        .send(
            Method::GET,
            ME,
            Req {
                cookie: Some(&client.cookie),
                ..Req::default()
            },
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);

    // Login and registration from a foreign origin are refused (login CSRF).
    let res = app
        .send(
            Method::POST,
            "/api/v1/auth/login",
            Req {
                origin: Some("https://evil.example"),
                body: Some(json!({ "email": client.email, "password": PASSWORD })),
                ..Req::default()
            },
        )
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn login_is_rate_limited_per_email_and_per_client() {
    let mut settings = AuthSettings::for_tests();
    settings.limits = AuthRateLimits {
        login_per_client: RateLimiter::new(100, Duration::from_secs(60)),
        login_failures_per_email: RateLimiter::new(3, Duration::from_secs(60)),
        register_per_client: RateLimiter::new(100, Duration::from_secs(60)),
    };
    let app = TestApp::with_settings(settings).await;
    let client = app.register("Rate", None).await;

    for _ in 0..3 {
        assert_eq!(
            app.login(&client.email, "wrong password 123").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let blocked = app.login(&client.email, PASSWORD).await;
    assert_eq!(
        blocked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "even the right password is blocked"
    );
    assert!(blocked.headers.contains_key("retry-after"));

    let mut settings = AuthSettings::for_tests();
    settings.limits.login_per_client = RateLimiter::new(2, Duration::from_secs(60));
    let app = TestApp::with_settings(settings).await;
    let client = app.register("Rate Client", None).await;
    assert_eq!(
        app.login(&client.email, PASSWORD).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.login(&client.email, PASSWORD).await.status,
        StatusCode::OK
    );
    assert_eq!(
        app.login(&client.email, PASSWORD).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn auth_events_are_audited_without_secrets() {
    let app = TestApp::new().await;
    let client = app.register("Audit Auth", None).await;
    app.login(&client.email, "wrong password 456").await;
    app.login(&client.email, PASSWORD).await;
    app.as_client(&client, Method::POST, "/api/v1/auth/logout", None)
        .await;

    // Platform-level events are readable by their own actor (user context only).
    let mut tx = app.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.current_user_id', $1, true)")
        .bind(client.user_id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "SELECT action, metadata FROM audit_logs WHERE business_id IS NULL ORDER BY created_at, id",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let actions: Vec<&str> = rows.iter().map(|(a, _)| a.as_str()).collect();
    assert_eq!(
        actions,
        [
            "auth.user_registered",
            "auth.login_succeeded",
            "auth.login_failed",
            "auth.login_succeeded",
            "auth.logout"
        ]
    );
    let all = serde_json::to_string(&rows).unwrap();
    assert!(
        !all.contains(PASSWORD) && !all.contains("wrong password"),
        "{all}"
    );
    assert!(
        !all.contains(&client.cookie["netra_session=".len()..]),
        "session token in audit log"
    );

    // Another user cannot read them.
    let other = app.register("Audit Other", None).await;
    sqlx::query("SELECT set_config('app.current_user_id', $1, true)")
        .bind(other.user_id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let visible: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_logs WHERE actor_user_id = $1")
            .bind(client.user_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(visible, 0);
}
