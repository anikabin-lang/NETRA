//! Interface for text-classification models such as NETRA-BEC (docs/AI_ML_DESIGN.md §7).
//!
//! A model backend (in-process ONNX Runtime later, or an optional local model
//! server) implements [`TextClassifier`] and returns a [`RawClassification`].
//! The backend is **untrusted**: [`validate`] checks every field before anything
//! reaches the risk engine, and [`to_signal`] turns a valid result into a
//! *bounded* model signal.
//!
//! What a model result can never do:
//! - approve, verify or change vendor or payment data;
//! - produce a `High`/`Critical` finding alone (the signal is capped at
//!   [`MAX_MODEL_SEVERITY`]; only deterministic rules comparing evidence with
//!   verified vendor records can go higher);
//! - suppress a rule finding (a `legitimate_business` result produces no signal
//!   at all, rather than a "safe" verdict).
//!
//! Status: interface and validation only. No model backend is wired in yet.

use std::fmt;

/// The six NETRA-BEC labels, in the model's output order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScamClass {
    LegitimateBusiness,
    SupplierImpersonation,
    PaymentRedirection,
    InvoiceFraud,
    ExecutiveImpersonation,
    CredentialPhishing,
}

impl ScamClass {
    pub const ALL: [ScamClass; 6] = [
        ScamClass::LegitimateBusiness,
        ScamClass::SupplierImpersonation,
        ScamClass::PaymentRedirection,
        ScamClass::InvoiceFraud,
        ScamClass::ExecutiveImpersonation,
        ScamClass::CredentialPhishing,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ScamClass::LegitimateBusiness => "legitimate_business",
            ScamClass::SupplierImpersonation => "supplier_impersonation",
            ScamClass::PaymentRedirection => "payment_redirection",
            ScamClass::InvoiceFraud => "invoice_fraud",
            ScamClass::ExecutiveImpersonation => "executive_impersonation",
            ScamClass::CredentialPhishing => "credential_phishing",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == raw)
    }

    /// Risk-factor code used in explanations, e.g. `M-BEC-PAYMENT_REDIRECTION`.
    pub fn factor_code(self) -> &'static str {
        match self {
            ScamClass::LegitimateBusiness => "M-BEC-LEGITIMATE_BUSINESS",
            ScamClass::SupplierImpersonation => "M-BEC-SUPPLIER_IMPERSONATION",
            ScamClass::PaymentRedirection => "M-BEC-PAYMENT_REDIRECTION",
            ScamClass::InvoiceFraud => "M-BEC-INVOICE_FRAUD",
            ScamClass::ExecutiveImpersonation => "M-BEC-EXECUTIVE_IMPERSONATION",
            ScamClass::CredentialPhishing => "M-BEC-CREDENTIAL_PHISHING",
        }
    }
}

impl fmt::Display for ScamClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Severity scale shared with the risk engine (docs/AI_ML_DESIGN.md §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

/// Highest severity a model signal may carry on its own.
pub const MAX_MODEL_SEVERITY: Severity = Severity::Medium;

/// Longest input passed to a classifier, in characters (the model truncates to
/// 256 tokens anyway; this bounds work and memory before tokenisation).
pub const MAX_INPUT_CHARS: usize = 8_000;

/// Text extracted from evidence. Untrusted: it may contain prompt-injection or
/// adversarial content, which is irrelevant to a classifier but must never be
/// executed or interpreted as instructions.
#[derive(Debug, Clone)]
pub struct ClassifierInput<'a> {
    pub text: &'a str,
}

/// What a model backend returns, before validation.
#[derive(Debug, Clone, PartialEq)]
pub struct RawClassification {
    pub model_id: String,
    pub model_version: String,
    pub dataset_version: String,
    /// `(label, probability)` pairs, one per class.
    pub scores: Vec<(String, f32)>,
}

/// A classification that passed [`validate`].
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedClassification {
    pub model_id: String,
    pub model_version: String,
    pub dataset_version: String,
    /// Probabilities in [`ScamClass::ALL`] order.
    pub scores: [f32; 6],
    pub top: ScamClass,
    pub top_score: f32,
}

impl ValidatedClassification {
    /// `netra-bec@<model>+<dataset>`, recorded as the risk factor's `source_ref`.
    pub fn source_ref(&self) -> String {
        format!(
            "{}@{}+{}",
            self.model_id, self.model_version, self.dataset_version
        )
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClassifierError {
    #[error("classifier unavailable")]
    Unavailable,
    #[error("input rejected: {0}")]
    InvalidInput(&'static str),
    #[error("classifier returned invalid output: {0}")]
    InvalidOutput(&'static str),
}

/// A text classifier backend. Implementations are blocking (CPU-bound
/// inference); async callers run them on `tokio::task::spawn_blocking`.
pub trait TextClassifier: Send + Sync {
    fn classify(&self, input: ClassifierInput<'_>) -> Result<RawClassification, ClassifierError>;
}

/// Check an input before sending it to any backend.
pub fn check_input(input: &ClassifierInput<'_>) -> Result<(), ClassifierError> {
    if input.text.trim().is_empty() {
        return Err(ClassifierError::InvalidInput("empty text"));
    }
    if input.text.chars().count() > MAX_INPUT_CHARS {
        return Err(ClassifierError::InvalidInput("text too long"));
    }
    Ok(())
}

fn valid_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

/// Validate untrusted classifier output: exactly the six known labels, each
/// once, finite probabilities in [0, 1] summing to 1 (±0.01), and well-formed
/// model/dataset identifiers.
pub fn validate(raw: RawClassification) -> Result<ValidatedClassification, ClassifierError> {
    use ClassifierError::InvalidOutput as Bad;
    if !valid_identifier(&raw.model_id)
        || !valid_identifier(&raw.model_version)
        || !valid_identifier(&raw.dataset_version)
    {
        return Err(Bad("malformed model or dataset identifier"));
    }
    if raw.scores.len() != ScamClass::ALL.len() {
        return Err(Bad("wrong number of scores"));
    }
    let mut scores = [f32::NAN; 6];
    for (label, p) in &raw.scores {
        let class = ScamClass::parse(label).ok_or(Bad("unknown label"))?;
        let slot = &mut scores[class as usize];
        if !slot.is_nan() {
            return Err(Bad("duplicate label"));
        }
        if !p.is_finite() || !(0.0..=1.0).contains(p) {
            return Err(Bad("probability out of range"));
        }
        *slot = *p;
    }
    let sum: f32 = scores.iter().sum();
    if (sum - 1.0).abs() > 0.01 {
        return Err(Bad("probabilities do not sum to 1"));
    }
    let (top_idx, top_score) =
        scores
            .iter()
            .copied()
            .enumerate()
            .fold(
                (0, f32::MIN),
                |best, (i, p)| if p > best.1 { (i, p) } else { best },
            );
    Ok(ValidatedClassification {
        model_id: raw.model_id,
        model_version: raw.model_version,
        dataset_version: raw.dataset_version,
        scores,
        top: ScamClass::ALL[top_idx],
        top_score,
    })
}

/// A bounded signal for the risk engine. Its `model_score` is the model's own
/// confidence, **not** a probability that the communication is fraudulent.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSignal {
    pub code: &'static str,
    pub class: ScamClass,
    pub model_score: f32,
    pub severity: Severity,
    pub source_ref: String,
}

/// Turn a validated result into at most one bounded signal. `legitimate_business`
/// and low-confidence results produce no signal; nothing exceeds [`MAX_MODEL_SEVERITY`].
pub fn to_signal(c: &ValidatedClassification, min_score: f32) -> Option<ModelSignal> {
    if c.top == ScamClass::LegitimateBusiness || c.top_score < min_score {
        return None;
    }
    let severity = if c.top_score >= 0.9 {
        Severity::Medium
    } else {
        Severity::Low
    };
    Some(ModelSignal {
        code: c.top.factor_code(),
        class: c.top,
        model_score: c.top_score,
        severity: severity.min(MAX_MODEL_SEVERITY),
        source_ref: c.source_ref(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(scores: &[(&str, f32)]) -> RawClassification {
        RawClassification {
            model_id: "netra-bec".into(),
            model_version: "0.1.0".into(),
            dataset_version: "0.1.0".into(),
            scores: scores.iter().map(|(l, p)| ((*l).to_owned(), *p)).collect(),
        }
    }

    fn six(top: ScamClass, p: f32) -> RawClassification {
        let rest = (1.0 - p) / 5.0;
        raw(&ScamClass::ALL.map(|c| (c.as_str(), if c == top { p } else { rest })))
    }

    #[test]
    fn valid_output_is_accepted_and_ordered() {
        let v = validate(six(ScamClass::PaymentRedirection, 0.95)).unwrap();
        assert_eq!(v.top, ScamClass::PaymentRedirection);
        assert!((v.scores[ScamClass::PaymentRedirection as usize] - 0.95).abs() < 1e-6);
        assert_eq!(v.source_ref(), "netra-bec@0.1.0+0.1.0");
    }

    #[test]
    fn malformed_outputs_are_rejected() {
        let mut missing = six(ScamClass::InvoiceFraud, 0.9);
        missing.scores.pop();
        let mut duplicate = six(ScamClass::InvoiceFraud, 0.9);
        duplicate.scores[1].0 = "legitimate_business".into();
        let mut unknown = six(ScamClass::InvoiceFraud, 0.9);
        unknown.scores[0].0 = "approve_payment".into();
        let mut nan = six(ScamClass::InvoiceFraud, 0.9);
        nan.scores[2].1 = f32::NAN;
        let mut negative = six(ScamClass::InvoiceFraud, 0.9);
        negative.scores[2].1 = -0.1;
        let mut not_normalised = six(ScamClass::InvoiceFraud, 0.9);
        not_normalised.scores[0].1 = 0.9;
        let mut bad_id = six(ScamClass::InvoiceFraud, 0.9);
        bad_id.model_version = "1.0; DROP TABLE".into();
        for case in [
            missing,
            duplicate,
            unknown,
            nan,
            negative,
            not_normalised,
            bad_id,
        ] {
            assert!(
                matches!(
                    validate(case.clone()),
                    Err(ClassifierError::InvalidOutput(_))
                ),
                "{case:?}"
            );
        }
    }

    #[test]
    fn signals_are_bounded_and_legitimate_gives_no_signal() {
        let strong = validate(six(ScamClass::PaymentRedirection, 0.99)).unwrap();
        let signal = to_signal(&strong, 0.5).unwrap();
        assert_eq!(signal.code, "M-BEC-PAYMENT_REDIRECTION");
        assert!(signal.severity <= MAX_MODEL_SEVERITY);
        assert!(
            signal.severity < Severity::High,
            "a model must never escalate to High alone"
        );

        let weak = validate(six(ScamClass::InvoiceFraud, 0.4)).unwrap();
        assert_eq!(to_signal(&weak, 0.5), None);

        let legit = validate(six(ScamClass::LegitimateBusiness, 0.99)).unwrap();
        assert_eq!(
            to_signal(&legit, 0.0),
            None,
            "no 'safe' verdict that could suppress rules"
        );
    }

    #[test]
    fn inputs_are_checked() {
        assert!(check_input(&ClassifierInput { text: "  " }).is_err());
        assert!(
            check_input(&ClassifierInput {
                text: &"x".repeat(MAX_INPUT_CHARS + 1)
            })
            .is_err()
        );
        assert!(
            check_input(&ClassifierInput {
                text: "Please pay to our new account"
            })
            .is_ok()
        );
    }
}
