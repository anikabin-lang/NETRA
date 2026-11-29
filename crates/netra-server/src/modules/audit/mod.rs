//! **audit**: append-only audit log of sensitive actions.
//!
//! The runtime role can only INSERT and SELECT `audit_logs` (no UPDATE or
//! DELETE), and RLS limits reads to the active business. Events are written in
//! the same transaction as the action they describe, so either both are
//! recorded or neither is.
//!
//! Metadata must never contain passwords, tokens, secrets or full financial
//! account numbers. [`record`] drops any key that looks sensitive, as a
//! last line of defence.

use serde_json::{Map, Value};
use sqlx::PgConnection;
use uuid::Uuid;

/// One audit event.
#[derive(Debug, Clone)]
pub struct AuditEvent {
    /// `None` for platform-level events (registration, login).
    pub business_id: Option<Uuid>,
    /// `None` when the actor is unknown (e.g. a failed login for an unknown email).
    pub actor_user_id: Option<Uuid>,
    /// Dotted verb, e.g. `auth.login_succeeded`, `business.created`.
    pub action: &'static str,
    pub resource_type: &'static str,
    pub resource_id: Option<Uuid>,
    pub metadata: Value,
}

impl AuditEvent {
    pub fn new(action: &'static str, resource_type: &'static str) -> Self {
        Self {
            business_id: None,
            actor_user_id: None,
            action,
            resource_type,
            resource_id: None,
            metadata: Value::Object(Map::new()),
        }
    }

    pub fn business(mut self, id: Uuid) -> Self {
        self.business_id = Some(id);
        self
    }

    pub fn actor(mut self, id: Uuid) -> Self {
        self.actor_user_id = Some(id);
        self
    }

    pub fn resource(mut self, id: Uuid) -> Self {
        self.resource_id = Some(id);
        self
    }

    pub fn metadata(mut self, metadata: Value) -> Self {
        self.metadata = metadata;
        self
    }
}

const SENSITIVE_KEY_PARTS: [&str; 6] = [
    "password",
    "token",
    "secret",
    "cookie",
    "account_number",
    "hash",
];

/// Remove keys whose names suggest secrets (recursively).
pub fn sanitise(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .filter(|(k, _)| {
                    let k = k.to_lowercase();
                    !SENSITIVE_KEY_PARTS.iter().any(|s| k.contains(s))
                })
                .map(|(k, v)| (k, sanitise(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(sanitise).collect()),
        other => other,
    }
}

/// Insert an audit event. Call inside the transaction performing the action.
pub async fn record(conn: &mut PgConnection, event: AuditEvent) -> Result<(), sqlx::Error> {
    let metadata = match sanitise(event.metadata) {
        v @ Value::Object(_) => v,
        _ => Value::Object(Map::new()),
    };
    sqlx::query(
        "INSERT INTO audit_logs (business_id, actor_user_id, action, resource_type, resource_id, metadata)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(event.business_id)
    .bind(event.actor_user_id)
    .bind(event.action)
    .bind(event.resource_type)
    .bind(event.resource_id)
    .bind(metadata)
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sanitise_drops_sensitive_keys_recursively() {
        let cleaned = sanitise(json!({
            "role": "admin",
            "password": "x",
            "session_token": "y",
            "nested": {"api_secret": "z", "ok": 1, "Account_Number": "123"},
            "list": [{"token_hash": "h", "keep": true}]
        }));
        assert_eq!(
            cleaned,
            json!({"role": "admin", "nested": {"ok": 1}, "list": [{"keep": true}]})
        );
    }
}
