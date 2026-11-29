//! Business-context verification: deterministic rules comparing what a message/document CLAIMS
//! ([`observe::Observations`]) with what the business has VERIFIED (`vendors::facts`).
//!
//! Separation (AGENTS.md rules 8, 9, 18):
//! - Every [`Finding`] states its `source`: `verified_record`, `deterministic_rule`, `extraction` or
//!   `model`. Model findings are informational only: they never create, clear or soften a
//!   record-based finding, and they are not used to compute the outcome.
//! - The outcome is one of `requires_verification`, `no_discrepancy_found` or
//!   `insufficient_context`. There is no fraud probability and no "safe" verdict; missing records
//!   produce `insufficient_context`, never a low-risk result.
//! - Nothing here approves, rejects or changes any record.

use serde::Serialize;
use uuid::Uuid;

use super::advisory::{MessageInput, ModelAdvisory};
use super::contracts::taxonomy_v2::{AnomalyValue, CONTEXT_ANOMALIES};
use super::observe::{self, Observations};
use crate::crypto::{FieldVault, fingerprints_equal};
use crate::error::ApiError;
use crate::modules::extraction::DocumentExtraction;
use crate::modules::vendors::facts::{self, FingerprintOwner, InvoiceMatch, Lookup, VendorFacts};
use crate::modules::vendors::normalise as norm;

/// Minimum number of recorded payments before an amount is compared with history.
pub const MIN_HISTORY_FOR_AMOUNT_CHECK: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Attention,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    /// Matches the verified record.
    Consistent,
    /// Differs from, or is not covered by, verified records: a person must check it.
    RequiresVerification,
    /// The records needed to check this are missing.
    InsufficientInformation,
    /// Context only (e.g. model output); changes nothing.
    Informational,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSource {
    VerifiedRecord,
    DeterministicRule,
    Extraction,
    Model,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub category: &'static str,
    pub severity: Severity,
    pub status: FindingStatus,
    pub explanation: String,
    pub evidence_ref: Option<String>,
    pub vendor_id: Option<Uuid>,
    pub payment_method_id: Option<Uuid>,
    pub source: FindingSource,
    pub requires_human_verification: bool,
    /// Taxonomy-v2 context anomaly this finding evidences, if any.
    pub context_anomaly: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextOutcome {
    RequiresVerification,
    NoDiscrepancyFound,
    InsufficientContext,
}

#[derive(Debug, Clone, Serialize)]
pub struct MatchedVendor {
    pub id: Uuid,
    pub display_name: String,
    pub legal_name: String,
    pub status: String,
    pub onboarding_status: String,
    /// Why this vendor was considered (claimed identity, not trust).
    pub match_basis: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VendorOption {
    pub id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaskedMethod {
    pub id: Uuid,
    pub method_type: String,
    pub display_masked: String,
    pub ifsc: Option<String>,
    pub beneficiary_name: String,
    pub version: i32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposedDetail {
    /// `bank_account`, `ifsc`, `upi`, `beneficiary_name`.
    pub kind: &'static str,
    /// Masked for account numbers and UPI IDs.
    pub display: String,
    pub source: observe::ObsSource,
    pub evidence_ref: String,
    pub needs_manual_confirmation: bool,
    /// `matches_active`, `differs`, `matches_pending`, `matches_rejected`, `matches_retired`,
    /// `last4_matches_active`, `not_comparable`.
    pub comparison: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnomalyState {
    pub anomaly: &'static str,
    pub value: &'static str,
}

/// The business-context section of an advisory response.
#[derive(Debug, Clone, Serialize)]
pub struct BusinessContextReport {
    pub outcome: ContextOutcome,
    pub summary: String,
    pub vendor: Option<MatchedVendor>,
    pub candidate_vendors: Vec<VendorOption>,
    pub sender: Option<String>,
    pub sender_domain: Option<String>,
    pub sender_result: &'static str,
    pub active_payment_methods: Vec<MaskedMethod>,
    pub proposed_payment_details: Vec<ProposedDetail>,
    pub invoice_references: Vec<String>,
    pub amounts_minor: Vec<i64>,
    pub recorded_payment_count: usize,
    pub findings: Vec<Finding>,
    pub context_anomalies: Vec<AnomalyState>,
    pub missing_information: Vec<String>,
    pub recommended_next_steps: Vec<String>,
    /// Always false: model predictions are shown as context but never decide the outcome.
    pub model_signals_used_in_outcome: bool,
    pub basis: &'static str,
}

pub const BASIS: &str = "Deterministic comparison of the evidence with records your business verified in NETRA. Not a fraud probability. A match does not prove a message is genuine; a mismatch does not prove fraud.";

/// How the subject vendor was resolved.
pub enum VendorResolution {
    Identified {
        facts: Box<VendorFacts>,
        basis: Vec<&'static str>,
    },
    Ambiguous(Vec<VendorOption>),
    NotIdentified,
}

/// Inputs for the pure rule evaluation.
pub struct RuleInputs<'a> {
    pub obs: &'a Observations,
    pub vendor: VendorResolution,
    /// Payment methods of any vendor in the business matching observed fingerprints.
    pub owners: Vec<FingerprintOwner>,
    pub invoice_matches: Vec<InvoiceMatch>,
    /// NETRA-BEC intent `(label, probability)`, advisory.
    pub model_intent: Option<(String, f32)>,
}

struct Builder {
    findings: Vec<Finding>,
    vendor_id: Option<Uuid>,
}

impl Builder {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        code: &'static str,
        category: &'static str,
        severity: Severity,
        status: FindingStatus,
        source: FindingSource,
        explanation: String,
        evidence_ref: Option<String>,
        payment_method_id: Option<Uuid>,
        anomaly: Option<&'static str>,
    ) {
        if self.findings.iter().any(|f| {
            f.code == code && f.evidence_ref == evidence_ref && f.explanation == explanation
        }) {
            return;
        }
        self.findings.push(Finding {
            code,
            category,
            severity,
            status,
            explanation,
            evidence_ref,
            vendor_id: self.vendor_id,
            payment_method_id,
            source,
            requires_human_verification: matches!(status, FindingStatus::RequiresVerification),
            context_anomaly: anomaly,
        });
    }
    fn has(&self, code: &str) -> bool {
        self.findings.iter().any(|f| f.code == code)
    }
}

fn lookalike(sender_domain: &str, verified: &str) -> bool {
    norm::domain_resembles(sender_domain, verified)
}

fn eq_fp(a: &Option<[u8; 32]>, b: &[u8]) -> bool {
    a.as_ref().is_some_and(|a| fingerprints_equal(a, b))
}

fn fmt_inr(paise: i64) -> String {
    let rupees = paise / 100;
    let p = paise % 100;
    // Indian digit grouping: last 3, then pairs.
    let s = rupees.to_string();
    let grouped = if s.len() <= 3 {
        s
    } else {
        let (head, tail) = s.split_at(s.len() - 3);
        let mut parts = Vec::new();
        let mut h = head.to_owned();
        while h.len() > 2 {
            parts.push(h.split_off(h.len() - 2));
        }
        parts.push(h);
        parts.reverse();
        format!("{},{tail}", parts.join(","))
    };
    format!("₹{grouped}.{p:02}")
}

/// Evaluate the deterministic rules. Pure: no I/O.
pub fn evaluate(input: RuleInputs<'_>) -> BusinessContextReport {
    let obs = input.obs;
    let (facts, basis) = match input.vendor {
        VendorResolution::Identified { facts, basis } => (Some(facts), basis),
        VendorResolution::Ambiguous(options) => {
            return not_resolved(obs, Some(options), input.model_intent.as_ref());
        }
        VendorResolution::NotIdentified => {
            return not_resolved(obs, None, input.model_intent.as_ref());
        }
    };
    let facts = facts.unwrap_or_else(|| unreachable!());
    let vendor = &facts.vendor;
    let mut b = Builder {
        findings: Vec::new(),
        vendor_id: Some(vendor.id),
    };
    let mut missing = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    use FindingSource as Src;
    use FindingStatus as St;
    use Severity as Sv;

    // ---- vendor record state
    match vendor.status.as_str() {
        "suspended" => b.add("vendor_suspended", "vendor", Sv::High, St::RequiresVerification, Src::VerifiedRecord,
            format!("{} is suspended in your vendor records. Do not pay until the suspension is reviewed.", vendor.display_name),
            None, None, Some("vendor_record_mismatch")),
        "inactive" => b.add("vendor_inactive", "vendor", Sv::Attention, St::RequiresVerification, Src::VerifiedRecord,
            format!("{} is marked inactive in your vendor records.", vendor.display_name), None, None, Some("vendor_record_mismatch")),
        _ => {}
    }
    if vendor.onboarding_status != "completed" {
        b.add(
            "vendor_onboarding_incomplete",
            "vendor",
            Sv::Attention,
            St::InsufficientInformation,
            Src::VerifiedRecord,
            "This vendor's onboarding has not been completed by a second authorised person.".into(),
            None,
            None,
            None,
        );
    }

    // ---- sender identity
    let verified_ids: Vec<_> = facts
        .identities
        .iter()
        .filter(|i| i.status == "verified")
        .collect();
    let has_verified_sender_record = verified_ids
        .iter()
        .any(|i| i.kind == "email" || i.kind == "domain");
    let sender_result: &'static str;
    match &obs.sender {
        None => {
            sender_result = "insufficient_sender_information";
            missing.push(
                "The sender's email address (paste the From address or upload the .eml file)."
                    .to_owned(),
            );
            b.add("insufficient_sender_information", "identity", Sv::Info, St::InsufficientInformation, Src::DeterministicRule,
                "No sender email address was provided, so the sender could not be compared with the vendor's verified contacts.".into(),
                None, None, None);
        }
        Some(s) => {
            let matches = |i: &&facts::IdentityFact| match i.kind.as_str() {
                "email" => i.value == s.address,
                "domain" => norm::domain_matches(&s.domain, &i.value, i.allow_subdomains),
                _ => false,
            };
            let all: Vec<_> = facts.identities.iter().filter(|i| matches(i)).collect();
            if let Some(m) = all.iter().find(|i| i.status == "verified") {
                sender_result = "verified_sender_match";
                b.add("verified_sender_match", "identity", Sv::Info, St::Consistent, Src::VerifiedRecord,
                    format!("The sender {} matches a verified {} of {}. This does not prove the message is genuine: addresses can be spoofed and mailboxes compromised.",
                        s.address, if m.kind == "email" { "email address" } else { "domain" }, vendor.display_name),
                    Some("header:From".into()), None, None);
            } else if let Some(m) = all
                .iter()
                .find(|i| i.status == "revoked" || i.status == "rejected")
            {
                sender_result = "sender_matches_withdrawn_record";
                b.add(
                    "sender_matches_withdrawn_record",
                    "identity",
                    Sv::High,
                    St::RequiresVerification,
                    Src::VerifiedRecord,
                    format!(
                        "The sender {} matches a record of {} that was {} in NETRA.",
                        s.address, vendor.display_name, m.status
                    ),
                    Some("header:From".into()),
                    None,
                    Some("unusual_sender_domain"),
                );
            } else if !all.is_empty() {
                sender_result = "sender_registered_unverified";
                b.add("sender_registered_unverified", "identity", Sv::Attention, St::RequiresVerification, Src::VerifiedRecord,
                    format!("The sender {} is registered for {} but has not been independently verified.", s.address, vendor.display_name),
                    Some("header:From".into()), None, Some("unusual_sender_domain"));
            } else if has_verified_sender_record {
                sender_result = "sender_domain_mismatch";
                let verified_domains: Vec<&str> = verified_ids
                    .iter()
                    .filter(|i| i.kind == "domain")
                    .map(|i| i.value.as_str())
                    .collect();
                let look = verified_domains.iter().any(|v| lookalike(&s.domain, v));
                b.add("sender_domain_mismatch", "identity", Sv::High, St::RequiresVerification, Src::DeterministicRule,
                    format!("The sender domain {} does not match the verified domain(s) of {}{}.{}",
                        s.domain, vendor.display_name,
                        if verified_domains.is_empty() { String::new() } else { format!(" ({})", verified_domains.join(", ")) },
                        if look { " It closely resembles a verified domain, a common impersonation technique." } else { "" }),
                    Some("header:From".into()), None, Some("unusual_sender_domain"));
                steps.push("Contact the vendor using a phone number or email already verified in NETRA, not the details in this message.".into());
            } else {
                sender_result = "sender_not_registered";
                missing.push(format!(
                    "A verified email domain or address for {}.",
                    vendor.display_name
                ));
                b.add("sender_not_registered", "identity", Sv::Attention, St::InsufficientInformation, Src::DeterministicRule,
                    format!("{} has no verified email domain or address on record, so the sender {} cannot be checked. An unregistered sender is not by itself evidence of fraud.", vendor.display_name, s.address),
                    Some("header:From".into()), None, None);
            }
            if let Some(r) = &obs.reply_to
                && r.domain != s.domain
                && !facts.identities.iter().any(|i| {
                    i.status == "verified"
                        && match i.kind.as_str() {
                            "email" => i.value == r.address,
                            "domain" => {
                                norm::domain_matches(&r.domain, &i.value, i.allow_subdomains)
                            }
                            _ => false,
                        }
                })
            {
                b.add(
                    "reply_to_mismatch",
                    "identity",
                    Sv::Attention,
                    St::RequiresVerification,
                    Src::DeterministicRule,
                    format!(
                        "Replies would go to {}, a different domain that is not verified for {}.",
                        r.address, vendor.display_name
                    ),
                    Some("header:Reply-To".into()),
                    None,
                    Some("unusual_sender_domain"),
                );
            }
        }
    }

    // ---- payment details
    let active: Vec<_> = facts
        .methods
        .iter()
        .filter(|m| m.status == "active")
        .collect();
    let active_bank: Vec<_> = active
        .iter()
        .filter(|m| m.method_type == "bank_account")
        .collect();
    let active_upi: Vec<_> = active.iter().filter(|m| m.method_type == "upi").collect();
    let version_ok = |m: &&facts::MethodFact| {
        obs.fingerprint_version
            .is_some_and(|v| i32::from(m.fingerprint_key_version) == i32::from(v))
    };
    let mut proposed = Vec::new();
    let mut change_detected = false;
    let mut doc_sourced = false;

    for a in &obs.accounts {
        doc_sourced |= a.source.needs_manual_confirmation();
        let comparison = if a.fingerprint.is_some() {
            let same: Vec<_> = facts
                .methods
                .iter()
                .filter(|m| {
                    m.method_type == "bank_account"
                        && version_ok(m)
                        && eq_fp(&a.fingerprint, &m.fingerprint)
                })
                .collect();
            if let Some(m) = same.iter().find(|m| m.status == "active") {
                b.add(
                    "payment_details_match_active_version",
                    "payment",
                    Sv::Info,
                    St::Consistent,
                    Src::VerifiedRecord,
                    format!(
                        "Account {} matches the approved payment method (version {}).",
                        a.masked, m.version
                    ),
                    Some(a.evidence_ref.clone()),
                    Some(m.id),
                    None,
                );
                "matches_active"
            } else if let Some(m) = same.iter().find(|m| m.status == "pending_verification") {
                change_detected = true;
                b.add("payment_method_pending_approval", "payment", Sv::Attention, St::RequiresVerification, Src::VerifiedRecord,
                    format!("Account {} belongs to a payment change that is still pending verification and approval. It is not approved for payment.", a.masked),
                    Some(a.evidence_ref.clone()), Some(m.id), Some("unverified_payment_method_change"));
                "matches_pending"
            } else if let Some(m) = same.iter().find(|m| m.status == "rejected") {
                change_detected = true;
                b.add(
                    "payment_method_rejected",
                    "payment",
                    Sv::High,
                    St::RequiresVerification,
                    Src::VerifiedRecord,
                    format!(
                        "Account {} was previously REJECTED as a payment method for {}.",
                        a.masked, vendor.display_name
                    ),
                    Some(a.evidence_ref.clone()),
                    Some(m.id),
                    Some("unverified_payment_method_change"),
                );
                "matches_rejected"
            } else if let Some(m) = same
                .iter()
                .find(|m| ["superseded", "revoked", "cancelled"].contains(&m.status.as_str()))
            {
                change_detected = true;
                b.add(
                    "payment_details_match_retired_version",
                    "payment",
                    Sv::Attention,
                    St::RequiresVerification,
                    Src::VerifiedRecord,
                    format!(
                        "Account {} is a {} payment method of {}; it is no longer approved.",
                        a.masked, m.status, vendor.display_name
                    ),
                    Some(a.evidence_ref.clone()),
                    Some(m.id),
                    Some("unverified_payment_method_change"),
                );
                "matches_retired"
            } else if active_bank.is_empty() {
                "not_comparable"
            } else {
                change_detected = true;
                b.add(
                    "payment_detail_change_detected",
                    "payment",
                    Sv::High,
                    St::RequiresVerification,
                    Src::DeterministicRule,
                    format!(
                        "Account {} differs from the approved account {} of {}.",
                        a.masked,
                        active_bank
                            .iter()
                            .map(|m| m.display_masked.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                        vendor.display_name
                    ),
                    Some(a.evidence_ref.clone()),
                    active_bank.first().map(|m| m.id),
                    Some("unverified_payment_method_change"),
                );
                b.add(
                    "proposed_beneficiary_unverified",
                    "payment",
                    Sv::High,
                    St::RequiresVerification,
                    Src::DeterministicRule,
                    format!(
                        "Account {} is not a verified payment method for {}.",
                        a.masked, vendor.display_name
                    ),
                    Some(a.evidence_ref.clone()),
                    None,
                    Some("unknown_beneficiary"),
                );
                "differs"
            }
        } else if active_bank.is_empty() {
            "not_comparable"
        } else if active_bank.iter().any(|m| {
            m.account_last4.as_deref() == Some(a.last4.as_str())
                && m.account_length
                    .is_some_and(|l| usize::try_from(l).ok() == Some(a.length))
        }) {
            b.add("critical_fields_need_manual_confirmation", "payment", Sv::Attention, St::RequiresVerification, Src::Extraction,
                format!("The document shows account {}: the last four digits match the approved account, but the full number was not readable. Confirm it manually against the original.", a.masked),
                Some(a.evidence_ref.clone()), None, None);
            "last4_matches_active"
        } else {
            change_detected = true;
            b.add(
                "payment_detail_change_detected",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "The last four digits of account {} differ from the approved account(s) {}.",
                    a.masked,
                    active_bank
                        .iter()
                        .map(|m| m.display_masked.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(a.evidence_ref.clone()),
                active_bank.first().map(|m| m.id),
                Some("unverified_payment_method_change"),
            );
            "differs"
        };
        // The same account may belong to ANOTHER vendor of this business.
        for o in input.owners.iter().filter(|o| {
            o.vendor_id != vendor.id
                && o.status == "active"
                && eq_fp(&a.fingerprint, &o.fingerprint)
        }) {
            b.add(
                "beneficiary_registered_to_other_vendor",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::VerifiedRecord,
                format!(
                    "Account {} is the approved account of a different vendor ({}).",
                    a.masked, o.vendor_display_name
                ),
                Some(a.evidence_ref.clone()),
                Some(o.method_id),
                Some("vendor_record_mismatch"),
            );
        }
        proposed.push(ProposedDetail {
            kind: "bank_account",
            display: a.masked.clone(),
            source: a.source,
            evidence_ref: a.evidence_ref.clone(),
            needs_manual_confirmation: a.source.needs_manual_confirmation(),
            comparison,
        });
    }

    for i in &obs.ifscs {
        doc_sourced |= i.source.needs_manual_confirmation();
        let comparison = if active_bank.is_empty() {
            "not_comparable"
        } else if active_bank
            .iter()
            .any(|m| m.ifsc.as_deref() == Some(i.value.as_str()))
        {
            "matches_active"
        } else {
            change_detected = true;
            b.add(
                "payment_detail_change_detected",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "IFSC {} differs from the approved IFSC {}.",
                    i.value,
                    active_bank
                        .iter()
                        .filter_map(|m| m.ifsc.as_deref())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(i.evidence_ref.clone()),
                active_bank.first().map(|m| m.id),
                Some("unverified_payment_method_change"),
            );
            "differs"
        };
        proposed.push(ProposedDetail {
            kind: "ifsc",
            display: i.value.clone(),
            source: i.source,
            evidence_ref: i.evidence_ref.clone(),
            needs_manual_confirmation: i.source.needs_manual_confirmation(),
            comparison,
        });
    }

    for u in &obs.upis {
        doc_sourced |= u.source.needs_manual_confirmation();
        let same: Vec<_> = facts
            .methods
            .iter()
            .filter(|m| {
                m.method_type == "upi" && version_ok(m) && eq_fp(&u.fingerprint, &m.fingerprint)
            })
            .collect();
        let comparison = if same.iter().any(|m| m.status == "active") {
            b.add(
                "payment_details_match_active_version",
                "payment",
                Sv::Info,
                St::Consistent,
                Src::VerifiedRecord,
                format!("UPI ID {} matches the approved payment method.", u.masked),
                Some(u.evidence_ref.clone()),
                same.iter().find(|m| m.status == "active").map(|m| m.id),
                None,
            );
            "matches_active"
        } else if let Some(m) = same.iter().find(|m| m.status == "pending_verification") {
            change_detected = true;
            b.add(
                "payment_method_pending_approval",
                "payment",
                Sv::Attention,
                St::RequiresVerification,
                Src::VerifiedRecord,
                format!(
                    "UPI ID {} belongs to a payment change that is still pending approval.",
                    u.masked
                ),
                Some(u.evidence_ref.clone()),
                Some(m.id),
                Some("unverified_payment_method_change"),
            );
            "matches_pending"
        } else if let Some(m) = same.iter().find(|m| m.status == "rejected") {
            change_detected = true;
            b.add(
                "payment_method_rejected",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::VerifiedRecord,
                format!(
                    "UPI ID {} was previously rejected as a payment method.",
                    u.masked
                ),
                Some(u.evidence_ref.clone()),
                Some(m.id),
                Some("unverified_payment_method_change"),
            );
            "matches_rejected"
        } else if active.is_empty() {
            "not_comparable"
        } else {
            change_detected = true;
            b.add(
                "payment_detail_change_detected",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "UPI ID {} is not an approved payment method of {}{}.",
                    u.masked,
                    vendor.display_name,
                    if active_upi.is_empty() {
                        " (no UPI method is approved for this vendor)"
                    } else {
                        ""
                    }
                ),
                Some(u.evidence_ref.clone()),
                None,
                Some("unverified_payment_method_change"),
            );
            b.add(
                "proposed_beneficiary_unverified",
                "payment",
                Sv::High,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "UPI ID {} is not a verified payment method for {}.",
                    u.masked, vendor.display_name
                ),
                Some(u.evidence_ref.clone()),
                None,
                Some("unknown_beneficiary"),
            );
            "differs"
        };
        proposed.push(ProposedDetail {
            kind: "upi",
            display: u.masked.clone(),
            source: u.source,
            evidence_ref: u.evidence_ref.clone(),
            needs_manual_confirmation: u.source.needs_manual_confirmation(),
            comparison,
        });
    }

    for n in &obs.beneficiary_names {
        let key = norm::name_key(&n.value);
        let comparison = if active.is_empty() {
            "not_comparable"
        } else if active
            .iter()
            .any(|m| norm::name_key(&m.beneficiary_name) == key)
        {
            "matches_active"
        } else {
            b.add(
                "beneficiary_name_differs",
                "payment",
                Sv::Attention,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "Beneficiary name \"{}\" differs from the approved beneficiary name(s).",
                    n.value
                ),
                Some(n.evidence_ref.clone()),
                None,
                Some("vendor_record_mismatch"),
            );
            "differs"
        };
        proposed.push(ProposedDetail {
            kind: "beneficiary_name",
            display: n.value.clone(),
            source: n.source,
            evidence_ref: n.evidence_ref.clone(),
            needs_manual_confirmation: n.source.needs_manual_confirmation(),
            comparison,
        });
    }

    if obs.has_payment_details() && active.is_empty() {
        missing.push(format!(
            "An approved payment method for {}.",
            vendor.display_name
        ));
        b.add("payment_method_history_unavailable", "payment", Sv::Attention, St::RequiresVerification, Src::VerifiedRecord,
            format!("{} has no approved payment method on record, so the payment details in this evidence cannot be compared. Treat them as unverified.", vendor.display_name),
            None, None, Some("unknown_beneficiary"));
    }
    if doc_sourced && obs.has_payment_details() {
        b.add("critical_fields_need_manual_confirmation", "payment", Sv::Attention, St::RequiresVerification, Src::Extraction,
            "Payment details were read from a document image or PDF. OCR can misread digits: confirm the account number, IFSC and UPI ID against the original before relying on any match.".into(),
            None, None, None);
    }
    let model_change = input
        .model_intent
        .as_ref()
        .is_some_and(|(l, _)| l == "supplier_bank_detail_change");
    if !obs.has_payment_details() && (!obs.change_phrases.is_empty() || model_change) {
        b.add("payment_change_mentioned_without_details", "payment", Sv::Attention, St::RequiresVerification, Src::DeterministicRule,
            "The evidence talks about changing payment details, but no account number, IFSC or UPI ID was found to compare.".into(),
            None, None, Some("unverified_payment_method_change"));
        change_detected = true;
    }
    if let Some(oc) = &facts.open_change {
        b.add(
            "payment_change_request_open",
            "payment",
            Sv::Info,
            St::Informational,
            Src::VerifiedRecord,
            format!(
                "A payment change request for {} is already open ({}).",
                vendor.display_name,
                oc.status.replace('_', " ")
            ),
            None,
            None,
            None,
        );
    }

    // ---- invoices and amounts
    let refs: Vec<String> = obs.invoice_refs.iter().map(|r| r.value.0.clone()).collect();
    for m in &input.invoice_matches {
        b.add(
            "duplicate_invoice_reference",
            "invoice",
            Sv::High,
            St::RequiresVerification,
            Src::VerifiedRecord,
            format!(
                "Invoice {} already has a recorded payment of {} on {} ({}, {}).",
                m.invoice_reference,
                fmt_inr(m.amount_minor),
                m.paid_on,
                m.payment_status,
                if m.verification_status == "verified" {
                    "verified record"
                } else {
                    "unverified record"
                }
            ),
            obs.invoice_refs.first().map(|r| r.evidence_ref.clone()),
            None,
            Some("duplicate_invoice"),
        );
    }
    let history = &facts.completed_inr_amounts;
    if let Some(amount) = obs.amounts.iter().max_by_key(|a| a.value) {
        if history.len() < MIN_HISTORY_FOR_AMOUNT_CHECK {
            missing.push(format!(
                "At least {MIN_HISTORY_FOR_AMOUNT_CHECK} recorded payments to {} (found {}).",
                vendor.display_name,
                history.len()
            ));
            b.add("insufficient_history", "invoice", Sv::Info, St::InsufficientInformation, Src::DeterministicRule,
                format!("Only {} completed payment(s) are recorded for {}; at least {MIN_HISTORY_FOR_AMOUNT_CHECK} are needed before NETRA compares amounts. No judgement was made about {}.",
                    history.len(), vendor.display_name, fmt_inr(amount.value)),
                Some(amount.evidence_ref.clone()), None, None);
        } else {
            let mut sorted = history.clone();
            sorted.sort_unstable();
            let max = *sorted.last().unwrap_or(&0);
            let median = sorted[sorted.len() / 2];
            if amount.value > max.saturating_mul(3) || amount.value > median.saturating_mul(5) {
                b.add("amount_unusual_for_vendor", "invoice", Sv::Attention, St::RequiresVerification, Src::DeterministicRule,
                    format!("{} is far above this vendor's recorded payments (largest {}, median {}, {} records).",
                        fmt_inr(amount.value), fmt_inr(max), fmt_inr(median), sorted.len()),
                    Some(amount.evidence_ref.clone()), None, Some("unusual_invoice_or_amount"));
            } else {
                b.add(
                    "amount_within_recorded_range",
                    "invoice",
                    Sv::Info,
                    St::Consistent,
                    Src::VerifiedRecord,
                    format!(
                        "{} is within the range of {} recorded payments (largest {}).",
                        fmt_inr(amount.value),
                        sorted.len(),
                        fmt_inr(max)
                    ),
                    Some(amount.evidence_ref.clone()),
                    None,
                    None,
                );
            }
        }
    }
    for g in &obs.gstins {
        match &vendor.gstin {
            Some(v) if *v == g.value => b.add(
                "gstin_matches_vendor_record",
                "invoice",
                Sv::Info,
                St::Consistent,
                Src::VerifiedRecord,
                format!(
                    "GSTIN {} matches the vendor record ({}).",
                    g.value,
                    if vendor.gstin_status.as_deref() == Some("internally_verified") {
                        "internally verified"
                    } else {
                        "format-validated only"
                    }
                ),
                Some(g.evidence_ref.clone()),
                None,
                None,
            ),
            Some(v) => b.add(
                "invoice_gstin_mismatch",
                "invoice",
                Sv::High,
                St::RequiresVerification,
                Src::DeterministicRule,
                format!(
                    "GSTIN {} on the evidence differs from the vendor's recorded GSTIN {}.",
                    g.value, v
                ),
                Some(g.evidence_ref.clone()),
                None,
                Some("vendor_record_mismatch"),
            ),
            None => {}
        }
    }

    // ---- model context (never used for the outcome)
    if let Some((label, p)) = &input.model_intent {
        if model_change {
            b.add("model_suggests_payment_change", "model", Sv::Info, St::Informational, Src::Model,
                format!("NETRA-BEC (advisory, not adopted) predicts the message asks to change supplier bank details (probability {:.2}). The record checks above do not depend on this prediction.", p),
                None, None, None);
        } else if change_detected {
            b.add("model_did_not_flag_change", "model", Sv::Info, St::Informational, Src::Model,
                format!("NETRA-BEC predicted \"{}\" rather than a bank-detail change, but the comparison with verified records found a difference. Verified records take precedence over the model.", label.replace('_', " ")),
                None, None, None);
        }
    }

    // ---- outcome
    let needs = b
        .findings
        .iter()
        .any(|f| f.requires_human_verification && f.severity >= Sv::Attention);
    let has_records = has_verified_sender_record || !active.is_empty();
    let outcome = if needs {
        ContextOutcome::RequiresVerification
    } else if !has_records {
        ContextOutcome::InsufficientContext
    } else {
        ContextOutcome::NoDiscrepancyFound
    };
    let mut parts: Vec<&str> = Vec::new();
    if b.has("payment_detail_change_detected") || b.has("proposed_beneficiary_unverified") {
        parts.push(
            "the payment instructions differ from the vendor's currently approved payment method",
        );
    }
    if b.has("payment_method_pending_approval") {
        parts.push("the payment details belong to a change that has not been approved");
    }
    if b.has("payment_method_rejected") {
        parts.push("the payment details were previously rejected");
    }
    if b.has("beneficiary_registered_to_other_vendor") {
        parts.push("the account belongs to a different vendor");
    }
    if b.has("sender_domain_mismatch") || b.has("sender_matches_withdrawn_record") {
        parts.push("the sender identity could not be matched to the verified supplier record");
    } else if b.has("sender_registered_unverified") {
        parts.push("the sender is registered but not verified");
    }
    if b.has("duplicate_invoice_reference") {
        parts.push("the invoice reference already has a recorded payment");
    }
    if b.has("amount_unusual_for_vendor") {
        parts.push("the amount is far above this vendor's recorded payments");
    }
    if b.has("payment_change_mentioned_without_details") {
        parts.push("the message announces a payment-detail change");
    }
    if b.has("vendor_suspended") || b.has("vendor_inactive") {
        parts.push("the vendor is not active in your records");
    }
    if b.has("payment_method_history_unavailable") {
        parts.push("there is no approved payment method on record to compare with");
    }
    if b.has("critical_fields_need_manual_confirmation") && parts.is_empty() {
        parts.push(
            "critical payment fields were read from a document and must be confirmed manually",
        );
    }
    let summary = match outcome {
        ContextOutcome::RequiresVerification => {
            format!("Requires verification. {}.", capitalise(&join_and(&parts)))
        }
        ContextOutcome::NoDiscrepancyFound => format!(
            "No discrepancy found against the verified records of {}. This does not prove the message is genuine: verified addresses can be spoofed or compromised.",
            vendor.display_name
        ),
        ContextOutcome::InsufficientContext => format!(
            "Insufficient business context. {} has no verified sender identity or approved payment method to compare with.",
            vendor.display_name
        ),
    };
    if change_detected {
        steps.insert(0, "Do not pay to new or changed details until the change is confirmed through a contact already verified in NETRA (not one supplied in this message), recorded as a payment change request and approved by two other authorised people.".into());
    }
    if b.has("duplicate_invoice_reference") {
        steps.push("Check whether this invoice was already paid before paying again.".into());
    }
    if b.has("critical_fields_need_manual_confirmation") {
        steps.push("Compare the account number, IFSC and UPI ID with the original document character by character.".into());
    }
    if b.has("sender_not_registered") || b.has("sender_registered_unverified") {
        steps.push("Register and independently verify the vendor's email domain so future messages can be checked.".into());
    }
    if outcome == ContextOutcome::NoDiscrepancyFound {
        steps.push("Continue with your normal approval process.".into());
    }
    if outcome == ContextOutcome::InsufficientContext {
        steps.push("Add and verify the vendor's domain, contacts and payment method in Vendor Intelligence.".into());
    }
    steps.dedup();

    let active_payment_methods = active
        .iter()
        .map(|m| MaskedMethod {
            id: m.id,
            method_type: m.method_type.clone(),
            display_masked: m.display_masked.clone(),
            ifsc: m.ifsc.clone(),
            beneficiary_name: m.beneficiary_name.clone(),
            version: m.version,
            status: m.status.clone(),
        })
        .collect();
    let context_anomalies = anomaly_states(&b.findings, obs, Some(&facts));
    BusinessContextReport {
        outcome,
        summary,
        vendor: Some(MatchedVendor {
            id: vendor.id,
            display_name: vendor.display_name.clone(),
            legal_name: vendor.legal_name.clone(),
            status: vendor.status.clone(),
            onboarding_status: vendor.onboarding_status.clone(),
            match_basis: basis,
        }),
        candidate_vendors: Vec::new(),
        sender: obs.sender.as_ref().map(|s| s.address.clone()),
        sender_domain: obs.sender.as_ref().map(|s| s.domain.clone()),
        sender_result,
        active_payment_methods,
        proposed_payment_details: proposed,
        invoice_references: refs,
        amounts_minor: obs.amounts.iter().map(|a| a.value).collect(),
        recorded_payment_count: history.len(),
        findings: b.findings,
        context_anomalies,
        missing_information: missing,
        recommended_next_steps: steps,
        model_signals_used_in_outcome: false,
        basis: BASIS,
    }
}

fn anomaly_states(
    findings: &[Finding],
    obs: &Observations,
    facts: Option<&VendorFacts>,
) -> Vec<AnomalyState> {
    CONTEXT_ANOMALIES
        .iter()
        .map(|a| {
            let present = findings.iter().any(|f| {
                f.context_anomaly == Some(*a) && f.status == FindingStatus::RequiresVerification
            });
            let assessable = facts.is_some()
                && match *a {
                    "unknown_beneficiary" | "unverified_payment_method_change" => {
                        obs.has_payment_details()
                    }
                    "duplicate_invoice" => !obs.invoice_refs.is_empty(),
                    "unusual_invoice_or_amount" => {
                        !obs.amounts.is_empty()
                            && facts.is_some_and(|f| {
                                f.completed_inr_amounts.len() >= MIN_HISTORY_FOR_AMOUNT_CHECK
                            })
                    }
                    "unusual_sender_domain" => obs.sender.is_some(),
                    "vendor_record_mismatch" => true,
                    _ => false, // payment_behaviour_deviation: not implemented
                };
            let value = if present {
                AnomalyValue::Present
            } else if assessable {
                AnomalyValue::Absent
            } else {
                AnomalyValue::NotAssessable
            };
            AnomalyState {
                anomaly: a,
                value: match value {
                    AnomalyValue::Present => "present",
                    AnomalyValue::Absent => "absent",
                    AnomalyValue::NotAssessable => "not_assessable",
                },
            }
        })
        .collect()
}

fn not_resolved(
    obs: &Observations,
    options: Option<Vec<VendorOption>>,
    model: Option<&(String, f32)>,
) -> BusinessContextReport {
    let ambiguous = options.is_some();
    let mut findings = Vec::new();
    let mut b = Builder {
        findings: Vec::new(),
        vendor_id: None,
    };
    if ambiguous {
        b.add("ambiguous_vendor_match", "vendor", Severity::Attention, FindingStatus::InsufficientInformation, FindingSource::DeterministicRule,
            "The evidence matches more than one registered vendor. Select the vendor it claims to come from to compare it with that vendor's records.".into(),
            None, None, None);
    } else {
        b.add("vendor_not_identified", "vendor", Severity::Attention, FindingStatus::InsufficientInformation, FindingSource::DeterministicRule,
            "No registered vendor matched the sender, GSTIN, name or payment details, so the evidence could not be compared with verified records.".into(),
            None, None, None);
    }
    if obs.sender.is_none() {
        b.add(
            "insufficient_sender_information",
            "identity",
            Severity::Info,
            FindingStatus::InsufficientInformation,
            FindingSource::DeterministicRule,
            "No sender email address was provided.".into(),
            None,
            None,
            None,
        );
    }
    if obs.has_payment_details() {
        b.add("proposed_beneficiary_unverified", "payment", Severity::Attention, FindingStatus::InsufficientInformation, FindingSource::DeterministicRule,
            "The evidence contains payment details that do not match any approved payment method in your vendor records.".into(),
            None, None, Some("unknown_beneficiary"));
    }
    if let Some((label, p)) = model.filter(|(l, _)| l == "supplier_bank_detail_change") {
        b.add("model_suggests_payment_change", "model", Severity::Info, FindingStatus::Informational, FindingSource::Model,
            format!("NETRA-BEC (advisory) predicts \"{}\" (probability {:.2}). Not used for the outcome.", label.replace('_', " "), p),
            None, None, None);
    }
    findings.append(&mut b.findings);
    let mut proposed = Vec::new();
    for a in &obs.accounts {
        proposed.push(ProposedDetail {
            kind: "bank_account",
            display: a.masked.clone(),
            source: a.source,
            evidence_ref: a.evidence_ref.clone(),
            needs_manual_confirmation: a.source.needs_manual_confirmation(),
            comparison: "not_comparable",
        });
    }
    for u in &obs.upis {
        proposed.push(ProposedDetail {
            kind: "upi",
            display: u.masked.clone(),
            source: u.source,
            evidence_ref: u.evidence_ref.clone(),
            needs_manual_confirmation: u.source.needs_manual_confirmation(),
            comparison: "not_comparable",
        });
    }
    for i in &obs.ifscs {
        proposed.push(ProposedDetail {
            kind: "ifsc",
            display: i.value.clone(),
            source: i.source,
            evidence_ref: i.evidence_ref.clone(),
            needs_manual_confirmation: i.source.needs_manual_confirmation(),
            comparison: "not_comparable",
        });
    }
    let context_anomalies = anomaly_states(&findings, obs, None);
    BusinessContextReport {
        outcome: ContextOutcome::InsufficientContext,
        summary: if ambiguous {
            "Insufficient business context. The evidence matches more than one vendor; select the vendor to compare against.".into()
        } else {
            "Insufficient business context. No registered vendor could be identified, so nothing was compared with verified records. This is not a low-risk result.".into()
        },
        vendor: None,
        candidate_vendors: options.unwrap_or_default(),
        sender: obs.sender.as_ref().map(|s| s.address.clone()),
        sender_domain: obs.sender.as_ref().map(|s| s.domain.clone()),
        sender_result: if ambiguous { "ambiguous_vendor_match" } else { "vendor_not_identified" },
        active_payment_methods: Vec::new(),
        proposed_payment_details: proposed,
        invoice_references: obs.invoice_refs.iter().map(|r| r.value.0.clone()).collect(),
        amounts_minor: obs.amounts.iter().map(|a| a.value).collect(),
        recorded_payment_count: 0,
        findings,
        context_anomalies,
        missing_information: vec!["Which registered vendor this evidence claims to come from.".into()],
        recommended_next_steps: vec![
            "Select the vendor this message claims to be from, or register the vendor after independent verification.".into(),
            "Do not act on payment instructions from an unidentified sender without independent verification.".into(),
        ],
        model_signals_used_in_outcome: false,
        basis: BASIS,
    }
}

fn join_and(parts: &[&str]) -> String {
    match parts {
        [] => "a finding needs a person to check it".into(),
        [one] => (*one).to_owned(),
        [init @ .., last] => format!("{} and {}", init.join(", "), last),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

/// Load vendor facts under RLS and evaluate. `conn` must carry the business context set by
/// `businesses::authorize`. `claimed_vendor` (optional) is the vendor the user says the evidence
/// claims to come from; otherwise the vendor is resolved from sender, GSTIN, name and payment details.
pub async fn assess(
    conn: &mut sqlx::PgConnection,
    vault: Option<&FieldVault>,
    business_id: Uuid,
    message: Option<&MessageInput>,
    doc: Option<&DocumentExtraction>,
    claimed_vendor: Option<Uuid>,
    model: Option<&ModelAdvisory>,
) -> Result<BusinessContextReport, ApiError> {
    let obs = observe::observe(message, doc, vault, business_id);
    let fp_version = obs.fingerprint_version.and_then(|v| i16::try_from(v).ok());
    let fps: Vec<[u8; 32]> = obs
        .accounts
        .iter()
        .filter_map(|a| a.fingerprint)
        .chain(obs.upis.iter().filter_map(|u| u.fingerprint))
        .collect();
    let owners = match fp_version {
        Some(v) => facts::fingerprint_owners(conn, business_id, &fps, v).await?,
        None => Vec::new(),
    };
    let resolution = if let Some(id) = claimed_vendor {
        match facts::load(conn, business_id, id).await? {
            Some(f) => VendorResolution::Identified {
                facts: Box::new(f),
                basis: vec!["selected_by_user"],
            },
            None => {
                return Err(ApiError::validation(
                    "vendor_id",
                    "not_found",
                    "That vendor does not exist in this business.",
                ));
            }
        }
    } else {
        let mut lookup = Lookup::default();
        if let Some(s) = &obs.sender {
            lookup.emails.push(s.address.clone());
            lookup.domains.push(s.domain.clone());
        }
        lookup.gstins = obs.gstins.iter().map(|g| g.value.clone()).collect();
        if let Some(n) = &obs.from_name {
            lookup.name_keys.push(norm::name_key(n));
        }
        if let Some(v) = fp_version {
            for a in &obs.accounts {
                if let Some(f) = a.fingerprint {
                    lookup.fingerprints.push(("bank_account", f, v));
                }
            }
            for u in &obs.upis {
                if let Some(f) = u.fingerprint {
                    lookup.fingerprints.push(("upi", f, v));
                }
            }
        }
        let mut candidates = facts::find_candidates(conn, business_id, &lookup).await?;
        // Impersonation: a sender domain that RESEMBLES a vendor's verified domain identifies the
        // vendor being claimed (the sender check then reports the mismatch).
        if let Some(s) = &obs.sender
            && !candidates
                .iter()
                .any(|c| c.basis.contains(&"sender_email") || c.basis.contains(&"sender_domain"))
        {
            for (vendor_id, domain) in facts::verified_domains(conn, business_id).await? {
                if norm::domain_resembles(&s.domain, &domain) {
                    match candidates.iter_mut().find(|c| c.vendor_id == vendor_id) {
                        Some(c) if !c.basis.contains(&"lookalike_sender_domain") => {
                            c.basis.push("lookalike_sender_domain")
                        }
                        Some(_) => {}
                        None => candidates.push(facts::Candidate {
                            vendor_id,
                            basis: vec!["lookalike_sender_domain"],
                        }),
                    }
                }
            }
        }
        match candidates.as_slice() {
            [] => VendorResolution::NotIdentified,
            [one] => match facts::load(conn, business_id, one.vendor_id).await? {
                Some(f) => VendorResolution::Identified {
                    facts: Box::new(f),
                    basis: one.basis.clone(),
                },
                None => VendorResolution::NotIdentified,
            },
            many => {
                // Prefer a single vendor identified by sender identity over weaker signals.
                let by_sender: Vec<_> = many
                    .iter()
                    .filter(|c| {
                        c.basis.contains(&"sender_email") || c.basis.contains(&"sender_domain")
                    })
                    .collect();
                if let [one] = by_sender.as_slice() {
                    match facts::load(conn, business_id, one.vendor_id).await? {
                        Some(f) => VendorResolution::Identified {
                            facts: Box::new(f),
                            basis: one.basis.clone(),
                        },
                        None => VendorResolution::NotIdentified,
                    }
                } else {
                    let ids: Vec<Uuid> = many.iter().map(|c| c.vendor_id).collect();
                    VendorResolution::Ambiguous(
                        facts::vendor_names(conn, business_id, &ids)
                            .await?
                            .into_iter()
                            .map(|(id, display_name)| VendorOption { id, display_name })
                            .collect(),
                    )
                }
            }
        }
    };
    let invoice_matches = match &resolution {
        VendorResolution::Identified { facts: f, .. } => {
            let refs: Vec<String> = obs.invoice_refs.iter().map(|r| r.value.1.clone()).collect();
            facts::invoice_matches(conn, business_id, f.vendor.id, &refs).await?
        }
        _ => Vec::new(),
    };
    Ok(evaluate(RuleInputs {
        obs: &obs,
        vendor: resolution,
        owners,
        invoice_matches,
        model_intent: model.map(|m| (m.intent.label.clone(), m.intent.probability)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::vendors::facts::{IdentityFact, MethodFact, VendorRef};

    fn vault() -> FieldVault {
        FieldVault::ephemeral().unwrap()
    }

    fn facts(v: &FieldVault, b: Uuid) -> VendorFacts {
        VendorFacts {
            vendor: VendorRef {
                id: Uuid::nil(),
                display_name: "Acme Steel".into(),
                legal_name: "Acme Steel Private Limited".into(),
                gstin: Some("29AAACN1234F1ZT".into()),
                gstin_status: Some("format_validated".into()),
                status: "active".into(),
                onboarding_status: "completed".into(),
            },
            identities: vec![IdentityFact {
                id: Uuid::nil(),
                kind: "domain".into(),
                value: "acmesteel.example".into(),
                allow_subdomains: false,
                status: "verified".into(),
            }],
            methods: vec![method(v, b, "active", "111122223333", 1)],
            completed_inr_amounts: vec![],
            open_change: None,
        }
    }

    fn method(v: &FieldVault, b: Uuid, status: &str, acct: &str, version: i32) -> MethodFact {
        MethodFact {
            id: Uuid::now_v7(),
            method_type: "bank_account".into(),
            purpose: "vendor_payments".into(),
            status: status.into(),
            version,
            is_primary: true,
            beneficiary_name: "Acme Steel Private Limited".into(),
            ifsc: Some("TEST0123456".into()),
            display_masked: norm::mask_account(acct),
            account_last4: Some(acct[acct.len() - 4..].into()),
            account_length: Some(acct.len() as i16),
            upi_handle: None,
            fingerprint: v.fingerprint(b, "bank_account", acct).to_vec(),
            fingerprint_key_version: 1,
        }
    }

    fn msg(from: &str, body: &str) -> MessageInput {
        MessageInput {
            from_name: None,
            from_address: Some(from.into()),
            reply_to: None,
            subject: None,
            body: body.into(),
        }
    }

    fn run(
        v: &FieldVault,
        b: Uuid,
        f: VendorFacts,
        m: &MessageInput,
        model: Option<(&str, f32)>,
    ) -> BusinessContextReport {
        let obs = observe::observe(Some(m), None, Some(v), b);
        evaluate(RuleInputs {
            obs: &obs,
            vendor: VendorResolution::Identified {
                facts: Box::new(f),
                basis: vec!["sender_domain"],
            },
            owners: vec![],
            invoice_matches: vec![],
            model_intent: model.map(|(l, p)| (l.to_owned(), p)),
        })
    }

    fn codes(r: &BusinessContextReport) -> Vec<&'static str> {
        r.findings.iter().map(|f| f.code).collect()
    }

    #[test]
    fn spoofed_domain_with_new_account_requires_verification() {
        let (v, b) = (vault(), Uuid::now_v7());
        let r = run(
            &v,
            b,
            facts(&v, b),
            &msg(
                "accounts@acmesteel-payments.example",
                "We have changed our bank. New account A/c 999988887777 IFSC TEST0999999",
            ),
            None,
        );
        assert_eq!(r.outcome, ContextOutcome::RequiresVerification);
        let c = codes(&r);
        for code in [
            "sender_domain_mismatch",
            "payment_detail_change_detected",
            "proposed_beneficiary_unverified",
        ] {
            assert!(c.contains(&code), "{code} missing: {c:?}");
        }
        assert!(r.summary.starts_with("Requires verification. The payment instructions differ from the vendor's currently approved payment method"), "{}", r.summary);
        assert!(
            r.summary.contains(
                "the sender identity could not be matched to the verified supplier record"
            )
        );
        let json = serde_json::to_string(&r).unwrap();
        assert!(
            !json.contains("999988887777"),
            "no full account numbers in the report"
        );
        assert!(json.contains("XXXXXXXX7777"));
        assert!(json.contains("resembles a verified domain"));
    }

    #[test]
    fn matching_sender_and_account_has_no_discrepancy_but_no_safety_claim() {
        let (v, b) = (vault(), Uuid::now_v7());
        let r = run(
            &v,
            b,
            facts(&v, b),
            &msg(
                "ravi@acmesteel.example",
                "Please pay invoice to A/c 111122223333 IFSC TEST0123456",
            ),
            None,
        );
        assert_eq!(
            r.outcome,
            ContextOutcome::NoDiscrepancyFound,
            "{:?}",
            codes(&r)
        );
        assert!(codes(&r).contains(&"verified_sender_match"));
        assert!(codes(&r).contains(&"payment_details_match_active_version"));
        assert!(r.summary.contains("does not prove the message is genuine"));
    }

    #[test]
    fn pending_rejected_and_retired_details_are_flagged() {
        let (v, b) = (vault(), Uuid::now_v7());
        for (status, code) in [
            ("pending_verification", "payment_method_pending_approval"),
            ("rejected", "payment_method_rejected"),
            ("superseded", "payment_details_match_retired_version"),
        ] {
            let mut f = facts(&v, b);
            f.methods.push(method(&v, b, status, "555566667777", 2));
            let r = run(
                &v,
                b,
                f,
                &msg("ravi@acmesteel.example", "A/c 555566667777"),
                None,
            );
            assert!(codes(&r).contains(&code), "{status}: {:?}", codes(&r));
            assert_eq!(r.outcome, ContextOutcome::RequiresVerification);
        }
    }

    #[test]
    fn weak_or_contrary_model_output_never_bypasses_record_checks() {
        let (v, b) = (vault(), Uuid::now_v7());
        let m = msg("ravi@acmesteel.example", "Kindly remit to A/c 999988887777");
        let r = run(
            &v,
            b,
            facts(&v, b),
            &m,
            Some(("general_business_communication", 0.99)),
        );
        assert_eq!(r.outcome, ContextOutcome::RequiresVerification);
        assert!(codes(&r).contains(&"payment_detail_change_detected"));
        assert!(codes(&r).contains(&"model_did_not_flag_change"));
        assert!(!r.model_signals_used_in_outcome);
        // and a model alarm alone, with matching records, does not create a discrepancy
        let ok = msg(
            "ravi@acmesteel.example",
            "Payment to A/c 111122223333 IFSC TEST0123456",
        );
        let r = run(
            &v,
            b,
            facts(&v, b),
            &ok,
            Some(("supplier_bank_detail_change", 0.97)),
        );
        assert_eq!(
            r.outcome,
            ContextOutcome::NoDiscrepancyFound,
            "{:?}",
            codes(&r)
        );
        let mf = r
            .findings
            .iter()
            .find(|f| f.code == "model_suggests_payment_change")
            .unwrap();
        assert_eq!(mf.source, FindingSource::Model);
        assert!(!mf.requires_human_verification);
    }

    #[test]
    fn missing_records_never_yield_a_clean_result() {
        let (v, b) = (vault(), Uuid::now_v7());
        let mut f = facts(&v, b);
        f.identities.clear();
        f.methods.clear();
        let r = run(
            &v,
            b,
            f,
            &msg("x@unknown.example", "Hello, see attached."),
            None,
        );
        assert_eq!(r.outcome, ContextOutcome::InsufficientContext);
        assert!(codes(&r).contains(&"sender_not_registered"));

        let mut f = facts(&v, b);
        f.methods.clear();
        let r = run(
            &v,
            b,
            f,
            &msg("ravi@acmesteel.example", "Pay to A/c 999988887777"),
            None,
        );
        assert!(codes(&r).contains(&"payment_method_history_unavailable"));
        assert_eq!(r.outcome, ContextOutcome::RequiresVerification);

        let obs = observe::observe(Some(&msg("a@b.example", "hi")), None, Some(&v), b);
        let r = evaluate(RuleInputs {
            obs: &obs,
            vendor: VendorResolution::NotIdentified,
            owners: vec![],
            invoice_matches: vec![],
            model_intent: None,
        });
        assert_eq!(r.outcome, ContextOutcome::InsufficientContext);
        assert!(codes(&r).contains(&"vendor_not_identified"));
    }

    #[test]
    fn invoice_duplicates_and_amount_history() {
        let (v, b) = (vault(), Uuid::now_v7());
        let m = msg(
            "ravi@acmesteel.example",
            "Invoice No: INV-77 for Rs. 9,00,000 due",
        );
        let r = run(&v, b, facts(&v, b), &m, None);
        assert!(
            codes(&r).contains(&"insufficient_history"),
            "{:?}",
            codes(&r)
        );
        let mut f = facts(&v, b);
        f.completed_inr_amounts = vec![10_000_000; 6];
        let r = run(&v, b, f, &m, None);
        assert!(codes(&r).contains(&"amount_unusual_for_vendor"));
        let obs = observe::observe(Some(&m), None, Some(&v), b);
        let r = evaluate(RuleInputs {
            obs: &obs,
            vendor: VendorResolution::Identified {
                facts: Box::new(facts(&v, b)),
                basis: vec![],
            },
            owners: vec![],
            invoice_matches: vec![InvoiceMatch {
                id: Uuid::nil(),
                invoice_reference: "INV-77".into(),
                paid_on: chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                amount_minor: 90_000_000,
                payment_status: "completed".into(),
                verification_status: "verified".into(),
            }],
            model_intent: None,
        });
        assert!(codes(&r).contains(&"duplicate_invoice_reference"));
        assert_eq!(r.outcome, ContextOutcome::RequiresVerification);
    }

    #[test]
    fn indian_currency_format() {
        assert_eq!(fmt_inr(24_500_050), "₹2,45,000.50");
        assert_eq!(fmt_inr(99), "₹0.99");
        assert_eq!(fmt_inr(1_000_000_000), "₹1,00,00,000.00");
    }
}
