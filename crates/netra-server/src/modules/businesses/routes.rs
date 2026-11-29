//! Business workspace endpoints (`/api/v1/businesses`, `/api/v1/invitations`).

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::access::authorize;
use super::service::{self, BusinessView, MembershipView};
use crate::error::{ApiError, FieldError};
use crate::extract::{ApiJson, IdPath};
use crate::modules::audit::{self, AuditEvent};
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::{self, Permission, Role};
use crate::modules::auth::token::{self, SecretToken};
use crate::modules::auth::validation::{normalise_email, validate_business_name};
use crate::state::AppState;
use crate::tenancy;

/// Invitation lifetime.
const INVITATION_TTL_DAYS: i32 = 7;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/businesses", post(create_business).get(list_businesses))
        .route("/businesses/{business_id}", get(get_business))
        .route("/businesses/{business_id}/members", get(list_members))
        .route(
            "/businesses/{business_id}/invitations",
            post(create_invitation),
        )
        .route("/businesses/{business_id}/audit-logs", get(list_audit_logs))
        .route("/invitations/accept", post(accept_invitation))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateBusinessRequest {
    pub business_name: String,
    #[serde(default)]
    pub business_type: Option<String>,
}

impl CreateBusinessRequest {
    /// Validated `(business_name, business_type)`.
    pub fn validate(&self, errors: &mut Vec<FieldError>) -> Option<(String, &'static str)> {
        let name = validate_business_name(&self.business_name)
            .map_err(|e| errors.push(e))
            .ok();
        let kind = service::validate_business_type(self.business_type.as_deref())
            .map_err(|e| errors.push(e))
            .ok();
        name.zip(kind)
    }
}

#[derive(Debug, Serialize)]
pub struct BusinessWithRole {
    #[serde(flatten)]
    pub business: BusinessView,
    pub role: String,
}

async fn create_business(
    State(state): State<AppState>,
    session: AuthSession,
    ApiJson(req): ApiJson<CreateBusinessRequest>,
) -> Result<(StatusCode, Json<BusinessWithRole>), ApiError> {
    let mut errors = Vec::new();
    let Some((name, kind)) = req.validate(&mut errors) else {
        return Err(ApiError::Validation(errors));
    };
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let business = service::create_business(&mut tx, session.user_id, &name, kind).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(BusinessWithRole {
            business,
            role: Role::Owner.as_str().to_owned(),
        }),
    ))
}

#[derive(Debug, Serialize)]
struct BusinessList {
    businesses: Vec<MembershipView>,
}

async fn list_businesses(
    State(state): State<AppState>,
    session: AuthSession,
) -> Result<Json<BusinessList>, ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let businesses = service::list_memberships(&mut tx, session.user_id).await?;
    tx.commit().await?;
    Ok(Json(BusinessList { businesses }))
}

async fn get_business(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
) -> Result<Json<BusinessWithRole>, ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::ViewBusiness).await?;
    let business = sqlx::query_as::<_, BusinessView>(
        "SELECT id, business_name, business_type, created_at FROM businesses WHERE id = $1",
    )
    .bind(scope.business_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    tx.commit().await?;
    Ok(Json(BusinessWithRole {
        business,
        role: scope.role.as_str().to_owned(),
    }))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct MemberView {
    membership_id: Uuid,
    user_id: Uuid,
    name: String,
    email: String,
    role: String,
    status: String,
    joined_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct MemberList {
    members: Vec<MemberView>,
}

async fn list_members(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
) -> Result<Json<MemberList>, ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::ViewMembers).await?;
    let members = sqlx::query_as::<_, MemberView>(
        "SELECT m.id AS membership_id, u.id AS user_id, u.name, u.email::text AS email,
                m.role, m.status, m.created_at AS joined_at
           FROM business_memberships m
           JOIN users u ON u.id = m.user_id
          WHERE m.business_id = $1
          ORDER BY m.created_at",
    )
    .bind(scope.business_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(MemberList { members }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInvitationRequest {
    email: String,
    role: String,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct InvitationView {
    id: Uuid,
    email: String,
    role: String,
    status: String,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct InvitationCreated {
    invitation: InvitationView,
    /// Development only (no email delivery yet). Never returned in production.
    #[serde(skip_serializing_if = "Option::is_none")]
    development_token: Option<String>,
}

async fn create_invitation(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
    ApiJson(req): ApiJson<CreateInvitationRequest>,
) -> Result<(StatusCode, Json<InvitationCreated>), ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::ManageMembers).await?;

    let mut errors = Vec::new();
    let email = normalise_email(&req.email).map_err(|e| errors.push(e)).ok();
    let role = Role::parse(req.role.trim());
    if role.is_none() {
        errors.push(FieldError::new(
            "role",
            "invalid_choice",
            "Role must be one of: admin, finance_operator, approver_auditor.",
        ));
    }
    let (Some(email), Some(role)) = (email, role) else {
        return Err(ApiError::Validation(errors));
    };
    if !rbac::can_assign_role(scope.role, role) {
        return Err(ApiError::Forbidden("Your role cannot grant this role."));
    }

    let already_member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM business_memberships m JOIN users u ON u.id = m.user_id
                         WHERE m.business_id = $1 AND u.email = $2 AND m.status = 'active')",
    )
    .bind(scope.business_id)
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    if already_member {
        return Err(ApiError::Conflict(
            "This person is already a member of the business.",
        ));
    }

    let token = SecretToken::generate().map_err(|e| ApiError::Internal(e.to_string()))?;
    let invitation = sqlx::query_as::<_, InvitationView>(
        "INSERT INTO invitations (business_id, email, role, token_hash, invited_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6::int))
         RETURNING id, email::text AS email, role, status, expires_at, created_at",
    )
    .bind(scope.business_id)
    .bind(&email)
    .bind(role.as_str())
    .bind(token.hash().as_slice())
    .bind(session.user_id)
    .bind(INVITATION_TTL_DAYS)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("A pending invitation already exists for this email.")
        }
        _ => ApiError::from(err),
    })?;

    audit::record(
        &mut tx,
        AuditEvent::new("invitation.created", "invitation")
            .business(scope.business_id)
            .actor(session.user_id)
            .resource(invitation.id)
            .metadata(json!({ "invited_email": email, "role": role.as_str() })),
    )
    .await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InvitationCreated {
            invitation,
            development_token: state
                .auth
                .expose_invitation_tokens
                .then(|| token.as_str().to_owned()),
        }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptInvitationRequest {
    token: String,
}

#[derive(sqlx::FromRow)]
struct PendingInvitation {
    id: Uuid,
    business_id: Uuid,
    email: String,
    role: String,
}

async fn accept_invitation(
    State(state): State<AppState>,
    session: AuthSession,
    ApiJson(req): ApiJson<AcceptInvitationRequest>,
) -> Result<Json<MembershipView>, ApiError> {
    let raw = req.token.trim();
    if !token::is_well_formed(raw) {
        return Err(ApiError::NotFound);
    }
    let hash = token::hash_token(raw);

    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    // Possession of the token is the authorization to read this one invitation.
    tenancy::set_invitation_token_context(&mut tx, &token::hex(&hash)).await?;
    let invitation = sqlx::query_as::<_, PendingInvitation>(
        "SELECT id, business_id, email::text AS email, role FROM invitations
          WHERE token_hash = $1 AND status = 'pending' AND expires_at > now()",
    )
    .bind(hash.as_slice())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;

    // The invitation is bound to an email address; a different account cannot use it.
    let user_email: String = sqlx::query_scalar("SELECT email::text FROM users WHERE id = $1")
        .bind(session.user_id)
        .fetch_one(&mut *tx)
        .await?;
    if user_email != invitation.email {
        return Err(ApiError::NotFound);
    }
    let role = Role::parse(&invitation.role).ok_or(ApiError::NotFound)?;

    // Token + email match verified: enter the inviting business's context.
    tenancy::set_business_context(&mut tx, invitation.business_id).await?;
    let membership_id: Uuid = sqlx::query_scalar(
        "INSERT INTO business_memberships (business_id, user_id, role) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(invitation.business_id)
    .bind(session.user_id)
    .bind(role.as_str())
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("You already have a membership in this business.")
        }
        _ => ApiError::from(err),
    })?;
    sqlx::query(
        "UPDATE invitations SET status = 'accepted', accepted_by = $2, accepted_at = now() WHERE id = $1",
    )
    .bind(invitation.id)
    .bind(session.user_id)
    .execute(&mut *tx)
    .await?;

    for event in [
        AuditEvent::new("invitation.accepted", "invitation").resource(invitation.id),
        AuditEvent::new("membership.created", "business_membership")
            .resource(membership_id)
            .metadata(
                json!({ "user_id": session.user_id, "role": role.as_str(), "via": "invitation" }),
            ),
    ] {
        audit::record(
            &mut tx,
            event
                .business(invitation.business_id)
                .actor(session.user_id),
        )
        .await?;
    }

    let membership = sqlx::query_as::<_, MembershipView>(
        "SELECT b.id AS business_id, b.business_name, b.business_type, m.role, m.status,
                m.created_at AS joined_at
           FROM business_memberships m JOIN businesses b ON b.id = m.business_id
          WHERE m.id = $1",
    )
    .bind(membership_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(membership))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
struct AuditLogView {
    id: Uuid,
    actor_user_id: Option<Uuid>,
    action: String,
    resource_type: String,
    resource_id: Option<Uuid>,
    metadata: serde_json::Value,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
struct AuditLogList {
    audit_logs: Vec<AuditLogView>,
}

async fn list_audit_logs(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
) -> Result<Json<AuditLogList>, ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::ViewAuditLogs).await?;
    let audit_logs = sqlx::query_as::<_, AuditLogView>(
        "SELECT id, actor_user_id, action, resource_type, resource_id, metadata, created_at
           FROM audit_logs WHERE business_id = $1
          ORDER BY created_at DESC, id DESC LIMIT 100",
    )
    .bind(scope.business_id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(AuditLogList { audit_logs }))
}
