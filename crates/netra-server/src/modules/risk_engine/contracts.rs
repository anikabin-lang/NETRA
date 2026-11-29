//! Typed contracts between evidence extraction, business context, model signals
//! and the authoritative risk assessment (docs/AI_ML_DESIGN.md §9).
//!
//! Separation enforced by types:
//! - [`RiskInputs`] (what the authoritative Rust assessment may use) accepts model
//!   output only as [`AdoptedSignal`], which can be constructed only for models
//!   whose registry status is [`ModelStatus::Adopted`]. **No model is adopted
//!   today**, so no model output can reach the authoritative score.
//! - Laya output exists only as [`LayaShadowOutput`] inside a [`ShadowRecord`],
//!   which `RiskInputs` does not accept. It is stored beside an assessment for
//!   research, never inside it.
//! - Extracted values are claims ([`ExtractedField::trusted`] is always false);
//!   only [`BusinessContext`] (verified records) is trusted.
//!
//! Status: contracts only. The deterministic rules that consume them are planned (Phase 6).

use serde::Deserialize;

// ---------------------------------------------------------------------------
// Model lifecycle and registry
// ---------------------------------------------------------------------------

/// Lifecycle status of a model (docs/AI_ML_DESIGN.md §9.5). Each step requires the previous ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModelStatus {
    /// Weights exist.
    Trained,
    /// Measured on held-out data (synthetic or draft labels).
    Evaluated,
    /// Measured on human-reviewed gold labels (NFMD Gold).
    HumanReviewed,
    /// Measured on the sealed blind test by a protocol fixed in advance, with independent review.
    IndependentlyValidated,
    /// Approved for product use as a bounded signal (recorded decision required).
    Adopted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRecord {
    pub id: &'static str,
    pub version: &'static str,
    pub status: ModelStatus,
    pub decision: &'static str,
}

/// The single source of truth for model status in the backend (kept in sync with docs/DECISIONS.md).
pub const MODEL_REGISTRY: &[ModelRecord] = &[
    ModelRecord {
        id: "netra-bec",
        version: "0.1.0",
        status: ModelStatus::Evaluated,
        decision: "D-034",
    },
    ModelRecord {
        id: "netra-bec",
        version: "0.2.0",
        status: ModelStatus::Evaluated,
        decision: "D-034",
    },
    ModelRecord {
        id: "netra-bec",
        version: "0.3.0",
        status: ModelStatus::Trained,
        decision: "D-041 (interrupted epoch-1 checkpoint; diagnostic validation only)",
    },
    ModelRecord {
        id: "netra-bec",
        version: "0.3.2",
        status: ModelStatus::Evaluated,
        decision: "D-041/D-044 (advisory display only; not adopted)",
    },
    ModelRecord {
        id: "laya",
        version: "0.2.0+d42786b",
        status: ModelStatus::Evaluated,
        decision: "D-032 (shadow only, D-036)",
    },
    ModelRecord {
        id: "netra-vision",
        version: "0.1.0",
        status: ModelStatus::Evaluated,
        decision: "D-033",
    },
];

pub fn model_status(id: &str, version: &str) -> Option<ModelStatus> {
    MODEL_REGISTRY
        .iter()
        .find(|m| m.id == id && m.version == version)
        .map(|m| m.status)
}

// ---------------------------------------------------------------------------
// Extraction results (untrusted claims) and business context (trusted records)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct FieldProvenance {
    /// e.g. `eml_parser`, `pdf_text`, `ocr`, `netra-vision@0.1.0`.
    pub extractor: String,
    /// 0..=1 extraction confidence (NOT a fraud probability).
    pub confidence: Option<f32>,
    /// Where in the evidence (header name, page/bbox, offsets), as recorded by the extractor.
    pub locator: Option<String>,
}

/// A value read from evidence. Always untrusted; see `trusted()`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedField<T> {
    pub value: T,
    pub provenance: FieldProvenance,
}

impl<T> ExtractedField<T> {
    /// Extracted data is never trusted business data (AGENTS.md rule 9).
    pub const fn trusted(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeneficiaryKind {
    BankAccount,
    Upi,
}

/// A beneficiary as NETRA stores it: keyed fingerprint for matching, last 4 for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BeneficiaryRef {
    pub kind: BeneficiaryKind,
    pub fingerprint: [u8; 32],
    pub display_last4: String,
    pub ifsc: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtractedEvidence {
    pub sender_address: Option<ExtractedField<String>>,
    pub sender_domain: Option<ExtractedField<String>>,
    pub reply_to_domain: Option<ExtractedField<String>>,
    pub proposed_beneficiary: Option<ExtractedField<BeneficiaryRef>>,
    pub invoice_number: Option<ExtractedField<String>>,
    pub amount_minor: Option<ExtractedField<i64>>,
}

/// Verified business records for one vendor/business, loaded under RLS by the Rust backend.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BusinessContext {
    pub vendor_known: bool,
    pub trusted_domains: Vec<String>,
    pub verified_beneficiaries: Vec<BeneficiaryRef>,
    pub invoice_on_record: Option<InvoiceRecord>,
    pub pending_change_requests: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceRecord {
    pub number: String,
    pub amount_minor: i64,
    pub already_paid: bool,
}

// ---------------------------------------------------------------------------
// NETRA-BEC multi-task output (intent + manipulation indicators)
// ---------------------------------------------------------------------------

// Taxonomy v1 (ml/netra_gold/labels.py). Kept because the Laya shadow question set
// `netra-shadow-v1` and `BecOutput` use it. Taxonomy v2 is in [`taxonomy_v2`].
pub const INTENTS: [&str; 8] = [
    "invoice_submission",
    "payment_reminder",
    "payment_detail_change",
    "contact_detail_change",
    "vendor_onboarding",
    "credential_request",
    "urgent_payment_instruction",
    "general_business",
];
pub const INDICATORS: [&str; 7] = [
    "urgency",
    "authority_impersonation",
    "secrecy",
    "credential_collection",
    "suspicious_payment_instruction",
    "impersonation_language",
    "process_bypass",
];

/// Taxonomy v2 (Proposed, ml/NETRA_ML_TAXONOMY.md; vocabulary in
/// ml/netra_gold/taxonomy_v2.json, checked by a test). A: intents and B: indicators
/// come from text models; C: context anomalies are decided by deterministic business
/// checks in the risk engine, never by a text model. No v2 model exists yet.
pub mod taxonomy_v2 {
    pub const INTENTS: [&str; 11] = [
        "invoice_submission",
        "payment_reminder",
        "supplier_bank_detail_change",
        "new_supplier_registration",
        "payment_approval_request",
        "urgent_payment_request",
        "executive_payment_instruction",
        "credential_request",
        "link_attachment_interaction",
        "general_business_communication",
        "other_unknown",
    ];
    pub const INDICATORS: [&str; 11] = [
        "supplier_impersonation",
        "executive_impersonation",
        "authority_pressure",
        "artificial_urgency",
        "secrecy_or_approval_bypass",
        "credential_harvesting",
        "suspicious_payment_redirection",
        "suspicious_domain_or_sender_identity",
        "unusual_payment_channel",
        "manipulated_invoice_details",
        "insufficient_evidence",
    ];
    pub const CONTEXT_ANOMALIES: [&str; 7] = [
        "unknown_beneficiary",
        "unverified_payment_method_change",
        "vendor_record_mismatch",
        "unusual_invoice_or_amount",
        "duplicate_invoice",
        "unusual_sender_domain",
        "payment_behaviour_deviation",
    ];

    /// Three-valued result of a business-context check: unknown is never guessed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AnomalyValue {
        Present,
        Absent,
        NotAssessable,
    }
}

/// Output of a text model under the reformulated task: it says what the message
/// asks and which manipulation cues appear, never whether it is fraud.
#[derive(Debug, Clone, PartialEq)]
pub struct BecOutput {
    pub model_id: String,
    pub model_version: String,
    /// Softmax over [`INTENTS`].
    pub intent_probs: [f32; 8],
    /// Independent sigmoid probabilities over [`INDICATORS`].
    pub indicator_probs: [f32; 7],
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ContractError {
    #[error("invalid model output: {0}")]
    InvalidOutput(&'static str),
    #[error("model {0} is not adopted for product use (status {1:?})")]
    NotAdopted(String, Option<ModelStatus>),
}

fn prob_ok(p: f32) -> bool {
    p.is_finite() && (0.0..=1.0).contains(&p)
}

impl BecOutput {
    pub fn validate(&self) -> Result<(), ContractError> {
        if !self.intent_probs.iter().all(|p| prob_ok(*p))
            || (self.intent_probs.iter().sum::<f32>() - 1.0).abs() > 0.01
        {
            return Err(ContractError::InvalidOutput(
                "intent probabilities must be a distribution",
            ));
        }
        if !self.indicator_probs.iter().all(|p| prob_ok(*p)) {
            return Err(ContractError::InvalidOutput(
                "indicator probabilities must be in [0, 1]",
            ));
        }
        Ok(())
    }
}

/// A model signal that the authoritative assessment may consider. Constructible
/// only for an adopted model; there is no other constructor.
#[derive(Debug, Clone, PartialEq)]
pub struct AdoptedSignal {
    output: BecOutput,
}

impl AdoptedSignal {
    pub fn try_new(output: BecOutput) -> Result<Self, ContractError> {
        output.validate()?;
        match model_status(&output.model_id, &output.model_version) {
            Some(ModelStatus::Adopted) => Ok(Self { output }),
            other => Err(ContractError::NotAdopted(
                format!("{}@{}", output.model_id, output.model_version),
                other,
            )),
        }
    }

    pub fn output(&self) -> &BecOutput {
        &self.output
    }
}

/// Everything the authoritative Rust assessment may use.
#[derive(Debug, Clone, Default)]
pub struct RiskInputs {
    pub evidence: ExtractedEvidence,
    pub context: BusinessContext,
    pub adopted_signals: Vec<AdoptedSignal>,
}

// ---------------------------------------------------------------------------
// Laya shadow output (research only)
// ---------------------------------------------------------------------------

pub const LAYA_SCHEMA_VERSION: &str = "netra.laya-shadow.v1";
pub const LAYA_PINNED_REVISION: &str = "d42786bdff8a7550316339c5fbf8f46caa83ea1b";

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaModelInfo {
    pub package: String,
    pub package_version: String,
    pub revision: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaChoice {
    pub choice: String,
    pub probabilities: std::collections::BTreeMap<String, f32>,
    pub answer_confidence: f32,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaScore {
    pub score: f32,
    pub probabilities: std::collections::BTreeMap<String, f32>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaNoul {
    pub p_true: f32,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaAnswers {
    pub intent: LayaChoice,
    pub suspiciousness: LayaScore,
    pub needs_verification: LayaNoul,
    #[serde(flatten)]
    pub indicators: std::collections::BTreeMap<String, LayaNoul>,
}

/// Worker response (`ml/laya-eval/worker`), parsed and validated. Research only.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LayaShadowOutput {
    pub schema_version: String,
    pub mode: String,
    pub request_id: String,
    pub model: LayaModelInfo,
    pub question_set: String,
    pub answers: LayaAnswers,
    pub latency_ms: u64,
}

impl LayaShadowOutput {
    pub fn parse(json: &str) -> Result<Self, ContractError> {
        let out: Self = serde_json::from_str(json)
            .map_err(|_| ContractError::InvalidOutput("not a laya shadow response"))?;
        if out.schema_version != LAYA_SCHEMA_VERSION {
            return Err(ContractError::InvalidOutput("unexpected schema_version"));
        }
        if out.mode != "shadow" {
            return Err(ContractError::InvalidOutput(
                "laya output must be in shadow mode",
            ));
        }
        if out.model.revision != LAYA_PINNED_REVISION {
            return Err(ContractError::InvalidOutput("unexpected model revision"));
        }
        if !INTENTS.contains(&out.answers.intent.choice.as_str()) {
            return Err(ContractError::InvalidOutput("unknown intent"));
        }
        let dist = |m: &std::collections::BTreeMap<String, f32>| {
            m.values().all(|p| prob_ok(*p)) && (m.values().sum::<f32>() - 1.0).abs() <= 0.01
        };
        if !dist(&out.answers.intent.probabilities)
            || !dist(&out.answers.suspiciousness.probabilities)
            || !prob_ok(out.answers.needs_verification.p_true)
            || !out.answers.indicators.values().all(|n| prob_ok(n.p_true))
            || out
                .answers
                .indicators
                .keys()
                .any(|k| !INDICATORS.contains(&k.as_str()))
        {
            return Err(ContractError::InvalidOutput(
                "invalid probabilities or unknown indicator",
            ));
        }
        Ok(out)
    }
}

/// Stored next to an assessment for research. Never an input to it.
#[derive(Debug, Clone, Default)]
pub struct ShadowRecord {
    pub laya: Option<LayaShadowOutput>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bec(id: &str, version: &str) -> BecOutput {
        BecOutput {
            model_id: id.into(),
            model_version: version.into(),
            intent_probs: [0.125; 8],
            indicator_probs: [0.5; 7],
        }
    }

    #[test]
    fn no_current_model_can_become_an_adopted_signal() {
        for m in MODEL_REGISTRY {
            assert_ne!(
                m.status,
                ModelStatus::Adopted,
                "{} must not be adopted without a recorded decision",
                m.id
            );
        }
        assert!(matches!(
            AdoptedSignal::try_new(bec("netra-bec", "0.2.0")),
            Err(ContractError::NotAdopted(_, Some(ModelStatus::Evaluated)))
        ));
        assert!(matches!(
            AdoptedSignal::try_new(bec("unknown", "9")),
            Err(ContractError::NotAdopted(_, None))
        ));
    }

    #[test]
    fn bec_output_is_validated() {
        let mut b = bec("netra-bec", "0.1.0");
        assert!(b.validate().is_ok());
        b.intent_probs[0] = 0.9;
        assert!(b.validate().is_err());
        let mut b = bec("netra-bec", "0.1.0");
        b.indicator_probs[3] = f32::NAN;
        assert!(b.validate().is_err());
    }

    #[test]
    fn extracted_fields_are_never_trusted() {
        let f = ExtractedField {
            value: "1234".to_owned(),
            provenance: FieldProvenance {
                extractor: "netra-vision@0.1.0".into(),
                confidence: Some(0.99),
                locator: None,
            },
        };
        assert!(!f.trusted());
    }

    fn laya_json(mode: &str, revision: &str, intent: &str) -> String {
        let inds: String = INDICATORS
            .iter()
            .map(|i| format!(r#","{i}":{{"p_true":0.2,"noul":0.2,"answer_confidence":0.8}}"#))
            .collect();
        format!(
            r#"{{"schema_version":"netra.laya-shadow.v1","mode":"{mode}","notice":"x","request_id":"r1",
            "model":{{"name":"laya","package":"@receptron/laya","package_version":"0.2.0","onnx_repo":"receptron/laya-onnx","revision":"{revision}","max_len":512}},
            "question_set":"netra-shadow-v1",
            "answers":{{"intent":{{"choice":"{intent}","probabilities":{{"payment_detail_change":0.9,"general_business":0.1}},"answer_confidence":0.9}},
            "suspiciousness":{{"score":1.2,"probabilities":{{"0":0.25,"1":0.25,"2":0.25,"3":0.25}},"answer_confidence":0.25}},
            "needs_verification":{{"p_true":0.9,"noul":0.9,"answer_confidence":0.9}}{inds}}},
            "latency_ms":7000}}"#
        )
    }

    #[test]
    fn laya_shadow_response_is_parsed_and_checked() {
        let ok = LayaShadowOutput::parse(&laya_json(
            "shadow",
            LAYA_PINNED_REVISION,
            "payment_detail_change",
        ))
        .unwrap();
        assert_eq!(ok.answers.indicators.len(), INDICATORS.len());
        assert!(
            LayaShadowOutput::parse(&laya_json(
                "authoritative",
                LAYA_PINNED_REVISION,
                "payment_detail_change"
            ))
            .is_err()
        );
        assert!(
            LayaShadowOutput::parse(&laya_json("shadow", "deadbeef", "payment_detail_change"))
                .is_err()
        );
        assert!(
            LayaShadowOutput::parse(&laya_json(
                "shadow",
                LAYA_PINNED_REVISION,
                "approve_payment"
            ))
            .is_err()
        );
        assert!(LayaShadowOutput::parse("{}").is_err());
    }

    #[test]
    fn taxonomy_v2_matches_ml_vocabulary() {
        let tax: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../ml/netra_gold/taxonomy_v2.json"
        ))
        .unwrap();
        let ids = |k: &str| -> Vec<String> {
            tax[k]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["id"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(ids("intents"), taxonomy_v2::INTENTS);
        assert_eq!(ids("indicators"), taxonomy_v2::INDICATORS);
        assert_eq!(ids("context_anomalies"), taxonomy_v2::CONTEXT_ANOMALIES);
    }

    #[test]
    fn statuses_are_ordered() {
        assert!(ModelStatus::Evaluated < ModelStatus::HumanReviewed);
        assert!(ModelStatus::IndependentlyValidated < ModelStatus::Adopted);
    }
}
