//! HTTP tests for business workspaces, RBAC, cross-business isolation and invitations.

mod common;

use axum::http::{Method, StatusCode};
use common::{Client, TestApp, first_business_id, unique_email};
use serde_json::json;

struct Workspace {
    business_id: String,
    owner: Client,
    admin: Client,
    finance: Client,
    approver: Client,
    outsider: Client,
}

async fn workspace(app: &TestApp) -> Workspace {
    let owner = app.register("Owner", Some("Kaveri Precision Works")).await;
    let me = app
        .as_client(&owner, Method::GET, "/api/v1/auth/me", None)
        .await;
    let business_id = first_business_id(&me);
    Workspace {
        admin: app.add_member(&owner, &business_id, "Admin", "admin").await,
        finance: app
            .add_member(&owner, &business_id, "Finance", "finance_operator")
            .await,
        approver: app
            .add_member(&owner, &business_id, "Approver", "approver_auditor")
            .await,
        outsider: app.register("Outsider", Some("Tapti Textiles")).await,
        business_id,
        owner,
    }
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn create_list_and_get_businesses() {
    let app = TestApp::new().await;
    let user = app.register("Multi", None).await;

    let list = app
        .as_client(&user, Method::GET, "/api/v1/businesses", None)
        .await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json["businesses"], json!([]));

    for name in ["Zeta Traders", "Alpha Industries"] {
        let res = app
            .as_client(
                &user,
                Method::POST,
                "/api/v1/businesses",
                Some(json!({ "business_name": name })),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.json);
        assert_eq!(res.json["role"], "owner");
        assert_eq!(res.json["business_type"], "other");
    }
    let list = app
        .as_client(&user, Method::GET, "/api/v1/businesses", None)
        .await;
    let names: Vec<&str> = list.json["businesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["business_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha Industries", "Zeta Traders"]);

    let id = list.json["businesses"][0]["business_id"].as_str().unwrap();
    let res = app
        .as_client(
            &user,
            Method::GET,
            &format!("/api/v1/businesses/{id}"),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json["business_name"], "Alpha Industries");
    assert_eq!(res.json["role"], "owner");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn rbac_matrix_is_enforced_for_every_role() {
    let app = TestApp::new().await;
    let ws = workspace(&app).await;
    let id = &ws.business_id;

    use StatusCode as S;
    // (path, method, body, [owner, admin, finance_operator, approver_auditor, outsider])
    let get_business = format!("/api/v1/businesses/{id}");
    let members = format!("/api/v1/businesses/{id}/members");
    let audit = format!("/api/v1/businesses/{id}/audit-logs");
    let invitations = format!("/api/v1/businesses/{id}/invitations");
    let cases: Vec<(&str, Method, bool, [StatusCode; 5])> = vec![
        (
            &get_business,
            Method::GET,
            false,
            [S::OK, S::OK, S::OK, S::OK, S::NOT_FOUND],
        ),
        (
            &members,
            Method::GET,
            false,
            [S::OK, S::OK, S::FORBIDDEN, S::FORBIDDEN, S::NOT_FOUND],
        ),
        (
            &audit,
            Method::GET,
            false,
            [S::OK, S::OK, S::FORBIDDEN, S::OK, S::NOT_FOUND],
        ),
        (
            &invitations,
            Method::POST,
            true,
            [
                S::CREATED,
                S::CREATED,
                S::FORBIDDEN,
                S::FORBIDDEN,
                S::NOT_FOUND,
            ],
        ),
    ];
    let actors = [
        &ws.owner,
        &ws.admin,
        &ws.finance,
        &ws.approver,
        &ws.outsider,
    ];
    let labels = [
        "owner",
        "admin",
        "finance_operator",
        "approver_auditor",
        "outsider",
    ];
    for (path, method, needs_body, expected) in cases {
        for ((actor, label), want) in actors.iter().zip(labels).zip(expected) {
            let body = needs_body
                .then(|| json!({ "email": unique_email("invitee"), "role": "finance_operator" }));
            let res = app.as_client(actor, method.clone(), path, body).await;
            assert_eq!(res.status, want, "{label} {method} {path} → {}", res.json);
        }
    }

    // Each member sees their own role.
    for (actor, role) in [
        (&ws.admin, "admin"),
        (&ws.finance, "finance_operator"),
        (&ws.approver, "approver_auditor"),
    ] {
        let res = app.as_client(actor, Method::GET, &get_business, None).await;
        assert_eq!(res.json["role"], role);
    }

    let res = app.as_client(&ws.owner, Method::GET, &members, None).await;
    let roles: Vec<&str> = res.json["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(
        roles,
        ["owner", "admin", "finance_operator", "approver_auditor"]
    );
    assert!(!res.json.to_string().contains("password"));
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn role_escalation_attempts_are_rejected() {
    let app = TestApp::new().await;
    let ws = workspace(&app).await;
    let invitations = format!("/api/v1/businesses/{}/invitations", ws.business_id);
    let invite = |role: &str| Some(json!({ "email": unique_email("esc"), "role": role }));

    // Nobody can grant `owner`, including the owner.
    for actor in [&ws.owner, &ws.admin] {
        let res = app
            .as_client(actor, Method::POST, &invitations, invite("owner"))
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.json);
    }
    // Members without ManageMembers cannot grant anything.
    let res = app
        .as_client(&ws.finance, Method::POST, &invitations, invite("admin"))
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    // Unknown roles and smuggled fields are validation errors.
    let res = app
        .as_client(&ws.owner, Method::POST, &invitations, invite("superadmin"))
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .as_client(
            &ws.owner,
            Method::POST,
            &invitations,
            Some(json!({ "email": unique_email("x"), "role": "admin", "business_id": "other" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app
        .as_client(
            &ws.finance,
            Method::POST,
            "/api/v1/businesses",
            Some(json!({ "business_name": "Mine", "role": "admin" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The approver still has their original role.
    let res = app
        .as_client(
            &ws.approver,
            Method::GET,
            &format!("/api/v1/businesses/{}", ws.business_id),
            None,
        )
        .await;
    assert_eq!(res.json["role"], "approver_auditor");
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn cross_business_access_returns_not_found() {
    let app = TestApp::new().await;
    let a = app.register("Tenant A", Some("Business A")).await;
    let b = app.register("Tenant B", Some("Business B")).await;
    let b_id = first_business_id(
        &app.as_client(&b, Method::GET, "/api/v1/auth/me", None)
            .await,
    );

    for path in [
        format!("/api/v1/businesses/{b_id}"),
        format!("/api/v1/businesses/{b_id}/members"),
        format!("/api/v1/businesses/{b_id}/audit-logs"),
    ] {
        let res = app.as_client(&a, Method::GET, &path, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!res.json.to_string().contains("Business B"));
    }
    let res = app
        .as_client(
            &a,
            Method::POST,
            &format!("/api/v1/businesses/{b_id}/invitations"),
            Some(json!({ "email": a.email, "role": "admin" })),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::NOT_FOUND,
        "cannot invite yourself into another business"
    );

    let list = app
        .as_client(&a, Method::GET, "/api/v1/businesses", None)
        .await;
    assert_eq!(list.json["businesses"].as_array().unwrap().len(), 1);
    assert_eq!(list.json["businesses"][0]["business_name"], "Business A");

    // A nonexistent business looks exactly like someone else's.
    let missing = app
        .as_client(
            &a,
            Method::GET,
            &format!("/api/v1/businesses/{}", uuid::Uuid::now_v7()),
            None,
        )
        .await;
    let foreign = app
        .as_client(&a, Method::GET, &format!("/api/v1/businesses/{b_id}"), None)
        .await;
    assert_eq!(missing.status, foreign.status);
    assert_eq!(missing.json, foreign.json);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn malformed_ids_and_unauthenticated_requests_are_rejected() {
    let app = TestApp::new().await;
    let user = app.register("Ids", None).await;
    for bad in ["not-a-uuid", "1", "00000000-0000-0000-0000-00000000000g"] {
        let res = app
            .as_client(
                &user,
                Method::GET,
                &format!("/api/v1/businesses/{bad}"),
                None,
            )
            .await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    let res = app
        .send(Method::GET, "/api/v1/businesses", common::Req::default())
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    let res = app
        .send(
            Method::POST,
            "/api/v1/businesses",
            common::Req {
                origin: Some(common::ORIGIN),
                body: Some(json!({ "business_name": "Anon Co" })),
                ..common::Req::default()
            },
        )
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn invitation_flow_binds_token_to_email_and_single_use() {
    let app = TestApp::new().await;
    let owner = app.register("Inv Owner", Some("Inviting Co")).await;
    let id = first_business_id(
        &app.as_client(&owner, Method::GET, "/api/v1/auth/me", None)
            .await,
    );

    let invitee_email = unique_email("invitee");
    let res = app
        .invite(&owner, &id, &invitee_email, "approver_auditor")
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json["invitation"]["status"], "pending");
    let token = res.json["development_token"].as_str().unwrap().to_owned();
    assert!(
        !res.json["invitation"].to_string().contains(&token),
        "token only in development_token"
    );

    // Duplicate pending invitation for the same email.
    assert_eq!(
        app.invite(&owner, &id, &invitee_email, "admin")
            .await
            .status,
        StatusCode::CONFLICT
    );
    // Inviting an existing member.
    assert_eq!(
        app.invite(&owner, &id, &owner.email, "admin").await.status,
        StatusCode::CONFLICT
    );

    let accept = |client: Client, token: String| {
        let app = &app;
        async move {
            app.as_client(
                &client,
                Method::POST,
                "/api/v1/invitations/accept",
                Some(json!({ "token": token })),
            )
            .await
        }
    };
    // A different account cannot use the token.
    let stranger = app.register("Stranger", None).await;
    assert_eq!(
        accept(stranger.clone(), token.clone()).await.status,
        StatusCode::NOT_FOUND
    );
    // Garbage tokens.
    assert_eq!(
        accept(stranger.clone(), "nope".into()).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        accept(stranger, "f".repeat(64)).await.status,
        StatusCode::NOT_FOUND
    );

    let invitee = app
        .register_with_email("Invitee", &invitee_email, None)
        .await;
    let res = accept(invitee.clone(), token.clone()).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.json);
    assert_eq!(res.json["role"], "approver_auditor");
    assert_eq!(res.json["business_name"], "Inviting Co");
    // Single use.
    assert_eq!(
        accept(invitee.clone(), token).await.status,
        StatusCode::NOT_FOUND
    );

    // Expired invitations cannot be accepted.
    let late_email = unique_email("late");
    let res = app.invite(&owner, &id, &late_email, "admin").await;
    let late_token = res.json["development_token"].as_str().unwrap().to_owned();
    // FORCE RLS binds the table owner too, so the fixture must set tenant context.
    let owner_pool = common::migrator_pool().await;
    let mut tx = owner_pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.current_business_id', $1, true)")
        .bind(&id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let aged = sqlx::query("UPDATE invitations SET created_at = now() - interval '9 days', expires_at = now() - interval '1 day' WHERE email = $1")
        .bind(&late_email)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(aged, 1);
    tx.commit().await.unwrap();
    let late = app.register_with_email("Late", &late_email, None).await;
    assert_eq!(accept(late, late_token).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires local PostgreSQL test database"]
async fn business_audit_log_records_workspace_events_without_secrets() {
    let app = TestApp::new().await;
    let ws = workspace(&app).await;
    let res = app
        .as_client(
            &ws.owner,
            Method::GET,
            &format!("/api/v1/businesses/{}/audit-logs", ws.business_id),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let actions: Vec<&str> = res.json["audit_logs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    for expected in [
        "business.created",
        "membership.created",
        "invitation.created",
        "invitation.accepted",
    ] {
        assert!(
            actions.contains(&expected),
            "missing {expected} in {actions:?}"
        );
    }
    assert_eq!(
        actions
            .iter()
            .filter(|a| **a == "invitation.accepted")
            .count(),
        3
    );
    let text = res.json.to_string();
    for forbidden in ["token", "password", "argon2"] {
        assert!(
            !text.contains(forbidden),
            "audit log contains `{forbidden}`: {text}"
        );
    }
    // Another business's audit log is not reachable.
    let res = app
        .as_client(
            &ws.outsider,
            Method::GET,
            &format!("/api/v1/businesses/{}/audit-logs", ws.business_id),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}
