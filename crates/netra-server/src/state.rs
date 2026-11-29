//! Shared application state handed to every request handler.

use std::sync::Arc;

use sqlx::PgPool;

use crate::crypto::FieldVault;
use crate::modules::auth::AuthSettings;
use crate::modules::extraction::DocWorkerClient;
use crate::modules::risk_engine::advisory::BecWorkerClient;

#[derive(Clone)]
pub struct AppState {
    /// Runtime pool, connected as the restricted `netra_app` role.
    pub db: PgPool,
    pub auth: Arc<AuthSettings>,
    /// NETRA-BEC inference worker client; `None` when disabled (advisory endpoint returns 503).
    pub bec: Option<Arc<BecWorkerClient>>,
    /// Document-intelligence worker client; `None` when disabled (evidence endpoint returns 503).
    pub doc: Option<Arc<DocWorkerClient>>,
    /// Payment-identifier encryption and fingerprint keys; `None` when not configured
    /// (payment-method endpoints return 503).
    pub vault: Option<Arc<FieldVault>>,
}

impl AppState {
    pub fn new(db: PgPool, auth: AuthSettings) -> Self {
        Self {
            db,
            auth: Arc::new(auth),
            bec: None,
            doc: None,
            vault: None,
        }
    }

    pub fn with_vault(mut self, vault: Option<FieldVault>) -> Self {
        self.vault = vault.map(Arc::new);
        self
    }

    pub fn with_doc_worker(mut self, client: Option<DocWorkerClient>) -> Self {
        self.doc = client.map(Arc::new);
        self
    }

    pub fn with_bec_worker(mut self, client: Option<BecWorkerClient>) -> Self {
        self.bec = client.map(Arc::new);
        self
    }
}
