//! `POST /api/v1/businesses/{business_id}/advisory/message`: run a real message through the
//! NETRA-BEC inference worker and return its ADVISORY predictions, clearly separated from
//! verified business context and from the (not yet implemented) authoritative assessment.
//!
//! Security: session + CSRF (AuthSession), membership and `Permission::UploadEvidence` via
//! `businesses::authorize`, audit event without message content. Nothing is persisted except
//! the audit event; message text is never logged.

use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::advisory::{
    AdvisoryError, BusinessContextVerification, MessageInput, ModelAdvisory, RiskAssessment,
};
use super::business_context;
use crate::error::{ApiError, FieldError};
use crate::extract::{ApiJson, IdPath};
use crate::modules::audit::{self, AuditEvent};
use crate::modules::auth::AuthSession;
use crate::modules::auth::rbac::Permission;
use crate::modules::businesses::authorize;
use crate::modules::extraction::{self, DocError, DocumentExtraction, MAX_EVIDENCE_BYTES};
use crate::state::AppState;
use crate::tenancy;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/businesses/{business_id}/advisory/message",
            post(message_advisory),
        )
        .route(
            "/businesses/{business_id}/advisory/evidence",
            // Route-specific limit (multipart overhead included); the global JSON limit stays 64 KiB.
            post(evidence_advisory).layer(DefaultBodyLimit::max(MAX_EVIDENCE_BYTES + 64 * 1024)),
        )
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageAdvisoryRequest {
    pub from_name: Option<String>,
    pub from_address: Option<String>,
    pub reply_to: Option<String>,
    pub subject: Option<String>,
    pub body: String,
    /// Optional: the registered vendor this message claims to come from.
    pub vendor_id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct MessageAdvisoryResponse {
    /// Model predictions. Advisory only; never a decision.
    pub model_advisory: ModelAdvisory,
    /// Findings from verified vendor/payment records (deterministic; not a model).
    pub business_context: BusinessContextVerification,
    /// The authoritative assessment.
    pub risk_assessment: RiskAssessment,
}

fn opt(
    v: Option<String>,
    field: &'static str,
    max: usize,
    errors: &mut Vec<FieldError>,
) -> Option<String> {
    let v = v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if v.as_ref().is_some_and(|s| s.chars().count() > max) {
        errors.push(FieldError::new(
            field,
            "too_long",
            format!("at most {max} characters"),
        ));
    }
    v
}

pub fn validate(req: MessageAdvisoryRequest) -> Result<MessageInput, ApiError> {
    validate_with_vendor(req).map(|(m, _)| m)
}

pub fn validate_with_vendor(
    req: MessageAdvisoryRequest,
) -> Result<(MessageInput, Option<Uuid>), ApiError> {
    let vendor_id = req.vendor_id;
    let mut errors = Vec::new();
    let from_name = opt(req.from_name, "from_name", 200, &mut errors);
    let from_address = opt(req.from_address, "from_address", 320, &mut errors);
    let reply_to = opt(req.reply_to, "reply_to", 320, &mut errors);
    let subject = opt(req.subject, "subject", 500, &mut errors);
    for (field, v) in [("from_address", &from_address), ("reply_to", &reply_to)] {
        if v.as_ref()
            .is_some_and(|s| !s.contains('@') || s.contains(char::is_whitespace))
        {
            errors.push(FieldError::new(
                field,
                "invalid",
                "must be an email address",
            ));
        }
    }
    let body = req.body.trim().to_owned();
    if body.is_empty() {
        errors.push(FieldError::new(
            "body",
            "required",
            "message body is required",
        ));
    } else if body.chars().count() > 20_000 {
        errors.push(FieldError::new(
            "body",
            "too_long",
            "at most 20000 characters",
        ));
    }
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    Ok((
        MessageInput {
            from_name,
            from_address,
            reply_to,
            subject,
            body,
        },
        vendor_id,
    ))
}

async fn message_advisory(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
    ApiJson(req): ApiJson<MessageAdvisoryRequest>,
) -> Result<Json<MessageAdvisoryResponse>, ApiError> {
    let (input, vendor_id) = validate_with_vendor(req)?;
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::UploadEvidence).await?;
    let Some(client) = state.bec.as_ref() else {
        return Err(ApiError::DependencyUnavailable);
    };
    let request_id = Uuid::now_v7();
    let result = client.infer(&request_id.to_string(), &input).await;
    let outcome = match &result {
        Ok(_) => "ok",
        Err(AdvisoryError::Busy) => "busy",
        Err(AdvisoryError::Timeout) => "timeout",
        Err(AdvisoryError::Unavailable) => "unavailable",
        Err(AdvisoryError::InvalidResponse(_)) => "invalid_response",
    };
    let (model_version, phishing_label, intent_label) = match &result {
        Ok(a) => (
            Some(a.model.version.clone()),
            Some(a.phishing.label),
            Some(a.intent.label.clone()),
        ),
        Err(_) => (None, None, None),
    };
    // Business context: deterministic comparison with verified vendor records (independent of the model).
    let context = match &result {
        Ok(advisory) => Some(
            business_context::assess(
                &mut tx,
                state.vault.as_deref(),
                scope.business_id,
                Some(&input),
                None,
                vendor_id,
                Some(advisory),
            )
            .await?,
        ),
        Err(_) => None,
    };
    audit::record(
        &mut tx,
        AuditEvent::new("model_advisory.requested", "model_advisory")
            .business(scope.business_id)
            .actor(session.user_id)
            .resource(request_id)
            .metadata(json!({
                "model_id": "netra-bec", "model_version": model_version, "outcome": outcome,
                "phishing_label": phishing_label, "intent_label": intent_label,
                "input_chars": input.body.chars().count(),
                "vendor_id": context.as_ref().and_then(|c| c.vendor.as_ref().map(|v| v.id)),
                "business_context_outcome": context.as_ref().map(|c| c.outcome),
            })),
    )
    .await?;
    tx.commit().await?;
    match result {
        Ok(model_advisory) => {
            let (business_context, risk_assessment) = context_sections(context);
            Ok(Json(MessageAdvisoryResponse {
                model_advisory,
                business_context,
                risk_assessment,
            }))
        }
        Err(AdvisoryError::InvalidResponse(why)) => Err(ApiError::Internal(format!(
            "model worker returned an invalid response: {why}"
        ))),
        Err(_) => Err(ApiError::DependencyUnavailable),
    }
}

fn context_sections(
    context: Option<business_context::BusinessContextReport>,
) -> (BusinessContextVerification, RiskAssessment) {
    match context {
        Some(report) => {
            let risk = RiskAssessment::from_context(&report);
            (
                BusinessContextVerification::Evaluated(Box::new(report)),
                risk,
            )
        }
        None => (
            BusinessContextVerification::NotAvailable {
                reason: "business-context checks were not run",
            },
            RiskAssessment::NotComputed {
                reason: "no business-context checks were run",
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(body: &str) -> MessageAdvisoryRequest {
        MessageAdvisoryRequest {
            vendor_id: None,
            from_name: None,
            from_address: Some("a@b.example".into()),
            reply_to: None,
            subject: None,
            body: body.into(),
        }
    }

    #[test]
    fn input_validation() {
        assert!(validate(req("Please pay today")).is_ok());
        assert!(validate(req("   ")).is_err());
        assert!(validate(req(&"x".repeat(20_001))).is_err());
        let mut r = req("hi");
        r.from_address = Some("not an email".into());
        assert!(validate(r).is_err());
        let mut r = req("hi");
        r.subject = Some("  ".into());
        assert_eq!(validate(r).unwrap().subject, None);
    }
}

// ------------------------------------------------------------------------------------------ evidence

#[derive(Debug, Serialize)]
pub struct EvidenceMeta {
    pub sha256: String,
    pub bytes: usize,
    pub detected_type: &'static str,
    pub filename: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AdvisoryOutcome {
    Ok { advisory: Box<ModelAdvisory> },
    NoText { reason: &'static str },
    Unavailable { reason: &'static str },
}

#[derive(Debug, Serialize)]
pub struct EvidenceAdvisoryResponse {
    pub evidence: EvidenceMeta,
    /// Extracted text, OCR provenance and financial field CANDIDATES. Not verified facts.
    pub document: DocumentExtraction,
    /// NETRA-BEC on the extracted text. Advisory only.
    pub model_advisory: AdvisoryOutcome,
    pub business_context: BusinessContextVerification,
    pub risk_assessment: RiskAssessment,
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn safe_filename(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._- ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect()
}

/// Message text handed to NETRA-BEC: e-mail headers + body for EML, otherwise the extracted text.
pub fn message_from(doc: &DocumentExtraction) -> Option<MessageInput> {
    let clip = |s: &str| s.chars().take(20_000).collect::<String>();
    if let Some(e) = &doc.email {
        let addr = |v: &str| {
            v.rsplit_once('<')
                .map_or(v, |(_, r)| r.trim_end_matches('>'))
                .trim()
                .to_owned()
        };
        let body = clip(e.body.trim());
        return (!body.is_empty()).then(|| MessageInput {
            from_name: e
                .from
                .split_once('<')
                .map(|(n, _)| n.trim().trim_matches('"').to_owned())
                .filter(|n| !n.is_empty()),
            from_address: Some(addr(&e.from)).filter(|a| a.contains('@')),
            reply_to: e.reply_to.as_deref().map(addr).filter(|a| a.contains('@')),
            subject: Some(e.subject.clone()).filter(|s| !s.is_empty()),
            body,
        });
    }
    let body = clip(doc.text.trim());
    (body.chars().filter(|c| c.is_alphanumeric()).count() >= 3).then_some(MessageInput {
        from_name: None,
        from_address: None,
        reply_to: None,
        subject: None,
        body,
    })
}

async fn evidence_advisory(
    State(state): State<AppState>,
    session: AuthSession,
    IdPath(business_id): IdPath,
    mut form: Multipart,
) -> Result<Json<EvidenceAdvisoryResponse>, ApiError> {
    // 1. Authorise first (short transaction; not held open during OCR).
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, &session, business_id, Permission::UploadEvidence).await?;
    tx.commit().await?;
    let Some(doc_client) = state.doc.as_ref() else {
        return Err(ApiError::DependencyUnavailable);
    };

    // 2. Read and validate the upload (type by signature, size, allowed form fields only).
    let (mut data, mut filename, mut languages) =
        (None::<Vec<u8>>, None::<String>, "en".to_owned());
    let mut vendor_id: Option<Uuid> = None;
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|_| ApiError::BadRequest("malformed multipart body"))?
    {
        match field.name() {
            Some("file") => {
                filename = field.file_name().map(safe_filename);
                let bytes = field.bytes().await.map_err(|_| {
                    ApiError::validation("file", "too_large", "file exceeds 15 MiB")
                })?;
                data = Some(bytes.to_vec());
            }
            Some("languages") => {
                let v = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("malformed multipart body"))?;
                languages = match v.as_str() {
                    "en" | "en,hi" | "hi" => v,
                    _ => {
                        return Err(ApiError::validation(
                            "languages",
                            "invalid",
                            "use en, hi or en,hi",
                        ));
                    }
                };
            }
            Some("vendor_id") => {
                let v = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("malformed multipart body"))?;
                let v = v.trim();
                if !v.is_empty() {
                    vendor_id = Some(v.parse().map_err(|_| {
                        ApiError::validation("vendor_id", "invalid", "must be a vendor identifier")
                    })?);
                }
            }
            _ => {
                return Err(ApiError::validation(
                    "form",
                    "unknown_field",
                    "only `file`, `languages` and `vendor_id` are accepted",
                ));
            }
        }
    }
    let data =
        data.ok_or_else(|| ApiError::validation("file", "required", "a file is required"))?;
    if data.is_empty() {
        return Err(ApiError::validation("file", "empty", "the file is empty"));
    }
    if data.len() > MAX_EVIDENCE_BYTES {
        return Err(ApiError::validation(
            "file",
            "too_large",
            "file exceeds 15 MiB",
        ));
    }
    let Some(kind) = extraction::sniff(&data, filename.as_deref()) else {
        return Err(ApiError::validation(
            "file",
            "unsupported_type",
            "supported: PDF, PNG, JPEG, WEBP, EML",
        ));
    };
    let sha256 = sha256_hex(&data);
    let bytes_len = data.len();
    let request_id = Uuid::now_v7();
    let audit = |outcome: &'static str, version: Option<String>| {
        audit_evidence(
            &state,
            &session,
            scope.business_id,
            request_id,
            &sha256,
            kind,
            outcome,
            version,
        )
    };

    // 3. Extract with the document worker, then run NETRA-BEC on the extracted text.
    let document = match doc_client
        .extract(
            &request_id.to_string(),
            filename.as_deref(),
            data,
            &sha256,
            &languages,
        )
        .await
    {
        Ok(d) => d,
        Err(DocError::Rejected(code)) => {
            audit("rejected", None).await?;
            tracing::info!(code = %code, "document rejected by worker");
            return Err(ApiError::validation(
                "file",
                "rejected",
                "the document could not be processed (unsupported, corrupt, encrypted, empty or too many pages)",
            ));
        }
        Err(DocError::InvalidResponse(why)) => {
            audit("invalid_worker_response", None).await?;
            return Err(ApiError::Internal(format!(
                "document worker returned an invalid response: {why}"
            )));
        }
        Err(_) => {
            audit("worker_unavailable", None).await?;
            return Err(ApiError::DependencyUnavailable);
        }
    };
    let model_advisory = match (message_from(&document), state.bec.as_ref()) {
        (None, _) => AdvisoryOutcome::NoText {
            reason: "no readable text was extracted, so no model prediction was made",
        },
        (Some(_), None) => AdvisoryOutcome::Unavailable {
            reason: "the NETRA-BEC worker is disabled",
        },
        (Some(msg), Some(bec)) => match bec.infer(&request_id.to_string(), &msg).await {
            Ok(a) => AdvisoryOutcome::Ok {
                advisory: Box::new(a),
            },
            Err(AdvisoryError::InvalidResponse(why)) => {
                return Err(ApiError::Internal(format!(
                    "model worker returned an invalid response: {why}"
                )));
            }
            Err(_) => AdvisoryOutcome::Unavailable {
                reason: "the NETRA-BEC worker is unavailable, busy or timed out",
            },
        },
    };
    let model_version = match &model_advisory {
        AdvisoryOutcome::Ok { advisory } => Some(advisory.model.version.clone()),
        _ => None,
    };
    // 4. Business context from verified vendor records (deterministic; runs with or without the model).
    let context = {
        let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
        let scope = authorize(&mut tx, &session, business_id, Permission::UploadEvidence).await?;
        let advisory = match &model_advisory {
            AdvisoryOutcome::Ok { advisory } => Some(advisory.as_ref()),
            _ => None,
        };
        let report = business_context::assess(
            &mut tx,
            state.vault.as_deref(),
            scope.business_id,
            message_from(&document)
                .as_ref()
                .filter(|_| document.email.is_some()),
            Some(&document),
            vendor_id,
            advisory,
        )
        .await?;
        tx.commit().await?;
        report
    };
    audit(status_name(&document), model_version).await?;
    let (business_context, risk_assessment) = context_sections(Some(context));
    Ok(Json(EvidenceAdvisoryResponse {
        evidence: EvidenceMeta {
            sha256: sha256.clone(),
            bytes: bytes_len,
            detected_type: kind,
            filename,
        },
        document,
        model_advisory,
        business_context,
        risk_assessment,
    }))
}

fn status_name(d: &DocumentExtraction) -> &'static str {
    use crate::modules::extraction::ProcessingStatus::*;
    match d.status {
        Processed => "processed",
        PartiallyProcessed => "partially_processed",
        Unsupported => "unsupported",
        Failed => "failed",
        RequiresReview => "requires_review",
    }
}

/// Audit metadata only: hash, type, outcome, model version. Never content or field values.
#[allow(clippy::too_many_arguments)]
async fn audit_evidence(
    state: &AppState,
    session: &AuthSession,
    business_id: Uuid,
    request_id: Uuid,
    sha256: &str,
    kind: &str,
    outcome: &str,
    model_version: Option<String>,
) -> Result<(), ApiError> {
    let mut tx = tenancy::begin_for_user(&state.db, session.user_id).await?;
    let scope = authorize(&mut tx, session, business_id, Permission::UploadEvidence).await?;
    audit::record(
        &mut tx,
        AuditEvent::new("evidence_advisory.requested", "evidence")
            .business(scope.business_id)
            .actor(session.user_id)
            .resource(request_id)
            .metadata(
                json!({"evidence_sha256": sha256, "detected_type": kind, "outcome": outcome,
                             "model_id": "netra-bec", "model_version": model_version}),
            ),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
