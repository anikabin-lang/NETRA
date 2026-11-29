//! NETRA-BEC model advisory: typed client for the isolated inference worker
//! (`ml/netra-bec-worker`, schema `netra.bec.v1`; docs/AI_ML_DESIGN.md §12).
//!
//! Separation enforced by types:
//! - [`PhishingSignal`], [`IntentPrediction`] and [`IndicatorPrediction`] are model
//!   predictions. They are grouped in a [`ModelAdvisory`], which is **advisory**
//!   (`authoritative` is always false) and is not accepted by `RiskInputs`.
//! - [`BusinessContextVerification`] holds verified-record findings (deterministic, not
//!   a model); [`RiskAssessment`] is the authoritative outcome. Neither can be built
//!   from a model advisory.
//! - The worker response is re-validated here: schema version, request id, registered
//!   model version, label vocabularies (taxonomy v2), probability ranges and
//!   threshold consistency. A malformed response is rejected, never repaired.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use super::contracts::taxonomy_v2::{INDICATORS, INTENTS};
use super::contracts::{ModelStatus, model_status};
use crate::config::{BecWorkerConfig, Secret};

pub const BEC_SCHEMA_VERSION: &str = "netra.bec.v1";
pub const BEC_MODEL_ID: &str = "netra-bec";
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_CONCURRENT: usize = 2;

/// Message text submitted for analysis. Never logged.
#[derive(Debug, Clone, Serialize)]
pub struct MessageInput {
    pub from_name: Option<String>,
    pub from_address: Option<String>,
    pub reply_to: Option<String>,
    pub subject: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhishingLabel {
    Benign,
    Phishing,
}

/// Task A: generic phishing/spam signal (public MeAJOR training data). Not calibrated.
#[derive(Debug, Clone, Serialize)]
pub struct PhishingSignal {
    pub label: PhishingLabel,
    pub score: f32,
    pub threshold: f32,
    pub threshold_basis: String,
    /// Always false: the score is not a validated fraud probability.
    pub calibrated_probability: bool,
    pub near_threshold: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelProbability {
    pub label: String,
    pub probability: f32,
}

/// Task B: communication intent (taxonomy v2, single label).
#[derive(Debug, Clone, Serialize)]
pub struct IntentPrediction {
    pub label: String,
    pub probability: f32,
    pub alternatives: Vec<LabelProbability>,
    pub low_confidence: bool,
}

/// Task C: one manipulation indicator (taxonomy v2, multi-label).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndicatorPrediction {
    pub label: String,
    pub probability: f32,
    pub threshold: f32,
    pub present: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentenceContribution {
    pub sentence_index: u32,
    pub excerpt: String,
    pub phishing_delta: f32,
    pub intent_delta: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Explanation {
    pub method: String,
    #[serde(default)]
    pub note: Option<String>,
    pub sentences: Vec<SentenceContribution>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelProvenance {
    pub id: String,
    pub version: String,
    /// Backend registry status (never `adopted` today).
    pub registry_status: &'static str,
    pub onnx_sha256: String,
    pub backbone: String,
    pub preprocessing: String,
}

/// All model predictions for one message. Advisory only.
#[derive(Debug, Clone, Serialize)]
pub struct ModelAdvisory {
    pub request_id: String,
    /// Always false. Model output never decides anything in NETRA.
    pub authoritative: bool,
    pub model: ModelProvenance,
    pub phishing: PhishingSignal,
    pub intent: IntentPrediction,
    pub indicators: Vec<IndicatorPrediction>,
    pub explanation: Option<Explanation>,
    pub limitations: Vec<String>,
    pub worker_timing_ms: u64,
}

/// Verified business-record findings (Module 1 + deterministic checks). Not a model output.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BusinessContextVerification {
    NotAvailable {
        reason: &'static str,
    },
    /// Deterministic comparison with verified vendor records (`risk_engine::business_context`).
    Evaluated(Box<super::business_context::BusinessContextReport>),
}

/// The overall advisory result. Never computed from model advisories (no model is Adopted).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RiskAssessment {
    NotComputed {
        reason: &'static str,
    },
    /// Derived ONLY from deterministic business-context rules. Not a fraud probability, not a
    /// decision: NETRA never approves, blocks or reverses a payment.
    RulesOnly {
        outcome: super::business_context::ContextOutcome,
        explanation: String,
        model_signals_used: bool,
        note: &'static str,
    },
}

impl RiskAssessment {
    pub fn from_context(report: &super::business_context::BusinessContextReport) -> Self {
        Self::RulesOnly {
            outcome: report.outcome,
            explanation: report.summary.clone(),
            model_signals_used: false,
            note: "Advisory result from deterministic checks against your verified vendor records. NETRA-BEC predictions are shown separately and are excluded because the model is Evaluated, not Adopted. NETRA does not approve or block payments.",
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AdvisoryError {
    #[error("worker busy")]
    Busy,
    #[error("worker unavailable")]
    Unavailable,
    #[error("worker timed out")]
    Timeout,
    #[error("invalid worker response: {0}")]
    InvalidResponse(&'static str),
}

// ----------------------------------------------------------------------------- wire format
#[derive(Deserialize)]
struct WireModel {
    id: String,
    version: String,
    onnx_sha256: String,
    backbone: String,
    preprocessing: String,
}
#[derive(Deserialize)]
struct WirePhishing {
    label: PhishingLabel,
    score: f32,
    threshold: f32,
    threshold_basis: String,
    calibrated_probability: bool,
    near_threshold: bool,
}
#[derive(Deserialize)]
struct WireIntent {
    label: String,
    probability: f32,
    alternatives: Vec<LabelProbability>,
    low_confidence: bool,
}
#[derive(Deserialize)]
struct WireResponse {
    schema_version: String,
    request_id: String,
    advisory: bool,
    authoritative: bool,
    model: WireModel,
    phishing: WirePhishing,
    intent: WireIntent,
    indicators: Vec<IndicatorPrediction>,
    explanation: Option<Explanation>,
    limitations: Vec<String>,
    timing_ms: u64,
}

fn prob(p: f32) -> bool {
    p.is_finite() && (0.0..=1.0).contains(&p)
}

fn status_name(s: ModelStatus) -> &'static str {
    match s {
        ModelStatus::Trained => "trained",
        ModelStatus::Evaluated => "evaluated",
        ModelStatus::HumanReviewed => "human_reviewed",
        ModelStatus::IndependentlyValidated => "independently_validated",
        ModelStatus::Adopted => "adopted",
    }
}

/// Parse and validate a worker response. Rejects anything malformed or unregistered.
pub fn parse_response(
    bytes: &[u8],
    expected_request_id: &str,
) -> Result<ModelAdvisory, AdvisoryError> {
    use AdvisoryError::InvalidResponse as Bad;
    let w: WireResponse =
        serde_json::from_slice(bytes).map_err(|_| Bad("not a netra.bec.v1 response"))?;
    if w.schema_version != BEC_SCHEMA_VERSION {
        return Err(Bad("schema_version"));
    }
    if w.request_id != expected_request_id {
        return Err(Bad("request_id mismatch"));
    }
    if !w.advisory || w.authoritative {
        return Err(Bad("worker claimed authority"));
    }
    if w.model.id != BEC_MODEL_ID {
        return Err(Bad("unexpected model id"));
    }
    let status =
        model_status(&w.model.id, &w.model.version).ok_or(Bad("model version not in registry"))?;
    let p = &w.phishing;
    if !prob(p.score) || !prob(p.threshold) || p.calibrated_probability {
        return Err(Bad("phishing signal"));
    }
    if (p.score >= p.threshold) != (p.label == PhishingLabel::Phishing) {
        return Err(Bad("phishing label inconsistent with threshold"));
    }
    let i = &w.intent;
    if !INTENTS.contains(&i.label.as_str())
        || !prob(i.probability)
        || i.alternatives.len() > INTENTS.len()
        || i.alternatives
            .iter()
            .any(|a| !INTENTS.contains(&a.label.as_str()) || !prob(a.probability))
    {
        return Err(Bad("intent"));
    }
    if w.indicators.len() != INDICATORS.len()
        || w.indicators.iter().zip(INDICATORS).any(|(x, name)| {
            x.label != name
                || !prob(x.probability)
                || !prob(x.threshold)
                || (x.probability >= x.threshold) != x.present
        })
    {
        return Err(Bad("indicators"));
    }
    Ok(ModelAdvisory {
        request_id: w.request_id,
        authoritative: false,
        model: ModelProvenance {
            id: w.model.id,
            version: w.model.version,
            registry_status: status_name(status),
            onnx_sha256: w.model.onnx_sha256,
            backbone: w.model.backbone,
            preprocessing: w.model.preprocessing,
        },
        phishing: PhishingSignal {
            label: p.label,
            score: p.score,
            threshold: p.threshold,
            threshold_basis: p.threshold_basis.clone(),
            calibrated_probability: false,
            near_threshold: p.near_threshold,
        },
        intent: IntentPrediction {
            label: w.intent.label,
            probability: w.intent.probability,
            alternatives: w.intent.alternatives,
            low_confidence: w.intent.low_confidence,
        },
        indicators: w.indicators,
        explanation: w.explanation,
        limitations: w.limitations,
        worker_timing_ms: w.timing_ms,
    })
}

/// HTTP client for the private worker, with a timeout and a concurrency limit.
pub struct BecWorkerClient {
    http: reqwest::Client,
    url: String,
    token: Secret,
    permits: Arc<Semaphore>,
}

impl BecWorkerClient {
    pub fn from_config(cfg: &BecWorkerConfig) -> Option<Self> {
        if !cfg.enabled {
            return None;
        }
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .ok()?;
        Some(Self {
            http,
            url: format!(
                "{}/v1/infer",
                cfg.worker_url.as_deref()?.trim_end_matches('/')
            ),
            token: cfg.worker_token.clone()?,
            permits: Arc::new(Semaphore::new(MAX_CONCURRENT)),
        })
    }

    pub async fn infer(
        &self,
        request_id: &str,
        message: &MessageInput,
    ) -> Result<ModelAdvisory, AdvisoryError> {
        let _permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| AdvisoryError::Busy)?;
        let body = serde_json::to_vec(&serde_json::json!({
            "schema_version": BEC_SCHEMA_VERSION, "request_id": request_id, "message": message, "explain": true
        }))
        .map_err(|_| AdvisoryError::InvalidResponse("request encoding"))?;
        let res = self
            .http
            .post(&self.url)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {}", self.token.expose()))
            .body(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    AdvisoryError::Timeout
                } else {
                    AdvisoryError::Unavailable
                }
            })?;
        let status = res.status();
        if status.as_u16() == 503 {
            return Err(AdvisoryError::Busy);
        }
        if status.as_u16() == 504 {
            return Err(AdvisoryError::Timeout);
        }
        if !status.is_success() {
            return Err(AdvisoryError::Unavailable);
        }
        let bytes = res.bytes().await.map_err(|_| AdvisoryError::Unavailable)?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(AdvisoryError::InvalidResponse("response too large"));
        }
        parse_response(&bytes, request_id)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};

    pub fn sample(request_id: &str, version: &str) -> Value {
        json!({
            "schema_version": BEC_SCHEMA_VERSION, "request_id": request_id, "advisory": true, "authoritative": false,
            "model": {"id": "netra-bec", "version": version, "onnx_sha256": "ab", "registry_status": "evaluated",
                      "preprocessing": "netra-text-1", "backbone": "x"},
            "phishing": {"label": "phishing", "score": 0.9, "threshold": 0.5, "threshold_basis": "t",
                         "calibrated_probability": false, "near_threshold": false},
            "intent": {"label": "supplier_bank_detail_change", "probability": 0.8,
                       "alternatives": [{"label": "invoice_submission", "probability": 0.1}], "low_confidence": false},
            "indicators": INDICATORS.iter().map(|l| json!({"label": l, "probability": 0.1, "threshold": 0.5, "present": false})).collect::<Vec<_>>(),
            "explanation": {"method": "sentence_occlusion", "sentences": []},
            "limitations": ["advisory"], "timing_ms": 40, "input_tokens": {"phishing_view": 10, "message_view": 14}
        })
    }

    fn parse(v: &Value) -> Result<ModelAdvisory, AdvisoryError> {
        parse_response(&serde_json::to_vec(v).unwrap(), "r1")
    }

    #[test]
    fn valid_response_is_advisory_and_registered() {
        let a = parse(&sample("r1", "0.3.2")).unwrap();
        assert!(!a.authoritative);
        assert_eq!(a.model.registry_status, "evaluated");
        assert_eq!(a.indicators.len(), INDICATORS.len());
    }

    #[test]
    fn malformed_or_unregistered_responses_are_rejected() {
        type Mutation = Box<dyn Fn(&mut Value)>;
        let cases: Vec<(&str, Mutation)> = vec![
            (
                "unregistered version",
                Box::new(|v| v["model"]["version"] = json!("9.9.9")),
            ),
            (
                "wrong request",
                Box::new(|v| v["request_id"] = json!("other")),
            ),
            (
                "schema",
                Box::new(|v| v["schema_version"] = json!("netra.bec.v0")),
            ),
            ("authority", Box::new(|v| v["authoritative"] = json!(true))),
            (
                "unknown intent",
                Box::new(|v| v["intent"]["label"] = json!("approve_payment")),
            ),
            (
                "probability",
                Box::new(|v| v["phishing"]["score"] = json!(1.4)),
            ),
            (
                "label vs threshold",
                Box::new(|v| v["phishing"]["label"] = json!("benign")),
            ),
            (
                "calibration claim",
                Box::new(|v| v["phishing"]["calibrated_probability"] = json!(true)),
            ),
            (
                "indicator order",
                Box::new(|v| v["indicators"][0]["label"] = json!("artificial_urgency")),
            ),
            (
                "indicator present flag",
                Box::new(|v| v["indicators"][1]["present"] = json!(true)),
            ),
            (
                "missing indicators",
                Box::new(|v| {
                    v["indicators"].as_array_mut().unwrap().pop();
                }),
            ),
        ];
        for (name, mutate) in cases {
            let mut v = sample("r1", "0.3.2");
            mutate(&mut v);
            assert!(parse(&v).is_err(), "{name} should be rejected");
        }
        assert!(parse_response(b"not json", "r1").is_err());
    }

    #[test]
    fn disabled_config_builds_no_client() {
        let cfg = BecWorkerConfig {
            enabled: false,
            worker_url: None,
            worker_token: None,
        };
        assert!(BecWorkerClient::from_config(&cfg).is_none());
    }
}
