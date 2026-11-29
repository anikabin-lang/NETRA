//! Deterministic extraction of business-relevant observations from a message and/or a document
//! extraction: sender identity, proposed payment details, invoice references, amounts and
//! "change of payment details" language.
//!
//! Full account numbers and UPI IDs found in text are turned into keyed fingerprints immediately and
//! are not kept, returned or logged; only masked forms leave this module. Everything observed here is
//! a CLAIM made by the evidence, never a verified fact.

use uuid::Uuid;

use super::advisory::MessageInput;
use crate::crypto::FieldVault;
use crate::modules::extraction::DocumentExtraction;
use crate::modules::vendors::normalise as norm;

/// Where an observation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObsSource {
    /// Sender headers of an email file or fields typed by the user.
    Header,
    /// Text pasted by the user / body of an email file (exact characters, but an unverified claim).
    MessageText,
    /// Text read from a document (PDF text layer or OCR): may contain reading errors.
    DocumentText,
    /// A field candidate from the document worker (masked for account numbers).
    FieldCandidate,
    /// A decoded QR payload (never opened).
    QrCode,
}

impl ObsSource {
    /// Read from an image/PDF and therefore subject to OCR or layout errors.
    pub fn needs_manual_confirmation(self) -> bool {
        matches!(
            self,
            Self::DocumentText | Self::FieldCandidate | Self::QrCode
        )
    }
}

#[derive(Debug, Clone)]
pub struct Address {
    pub address: String,
    pub domain: String,
}

#[derive(Clone)]
pub struct AccountObs {
    /// Keyed fingerprint when the full number was visible (never the number itself).
    pub fingerprint: Option<[u8; 32]>,
    pub last4: String,
    pub length: usize,
    pub masked: String,
    pub source: ObsSource,
    pub evidence_ref: String,
}

#[derive(Clone)]
pub struct UpiObs {
    pub fingerprint: Option<[u8; 32]>,
    pub handle: String,
    pub masked: String,
    pub source: ObsSource,
    pub evidence_ref: String,
}

#[derive(Debug, Clone)]
pub struct Located<T> {
    pub value: T,
    pub source: ObsSource,
    pub evidence_ref: String,
}

#[derive(Default, Clone)]
pub struct Observations {
    pub sender: Option<Address>,
    pub reply_to: Option<Address>,
    pub from_name: Option<String>,
    pub accounts: Vec<AccountObs>,
    pub ifscs: Vec<Located<String>>,
    pub upis: Vec<UpiObs>,
    pub beneficiary_names: Vec<Located<String>>,
    pub gstins: Vec<Located<String>>,
    /// `(raw, normalised)`.
    pub invoice_refs: Vec<Located<(String, String)>>,
    pub amounts: Vec<Located<i64>>,
    /// Phrases (normalised) that announce a payment-detail change.
    pub change_phrases: Vec<&'static str>,
    pub fingerprint_version: Option<u16>,
}

impl Observations {
    pub fn has_payment_details(&self) -> bool {
        !self.accounts.is_empty() || !self.upis.is_empty() || !self.ifscs.is_empty()
    }
}

const CHANGE_PHRASES: &[&str] = &[
    "new account",
    "new bank",
    "changed our bank",
    "change in bank",
    "change of bank",
    "change our bank",
    "updated bank",
    "update our bank",
    "update the bank",
    "bank details have changed",
    "bank details have been changed",
    "bank details have been updated",
    "revised bank",
    "new beneficiary",
    "different account",
    "alternate account",
    "alternative account",
    "new upi",
    "updated upi",
    "change our upi",
    "account has been changed",
    "account details have changed",
    "account details have been updated",
    "नया खाता",
    "नए खाते",
    "खाता बदल",
    "बैंक खाता बदल",
    "नया बैंक",
    "naya account",
    "naye account",
    "account change",
    "bank change",
    "account badal",
    "khata badal",
];

fn push_unique<T: PartialEq + Clone>(v: &mut Vec<Located<T>>, item: Located<T>) {
    if !v.iter().any(|x| x.value == item.value) {
        v.push(item);
    }
}

/// Account numbers after an account keyword: 9–18 digits, single spaces/hyphens allowed between.
pub fn scan_accounts(text: &str) -> Vec<String> {
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    let keywords: [&[char]; 6] = [
        &['a', '/', 'c'],
        &['a', 'c', 'c', 'o', 'u', 'n', 't'],
        &['a', 'c', 'c', 't'],
        &['a', 'c', ' ', 'n', 'o'],
        &['a', 'c', '.', ' ', 'n', 'o'],
        &['ख', 'ा', 'त', 'ा'],
    ];
    let mut out = Vec::new();
    let mut i = 0;
    while i < lower.len() {
        let Some(k) = keywords
            .iter()
            .find(|k| lower[i..].starts_with(k))
            .map(|k| k.len())
        else {
            i += 1;
            continue;
        };
        let mut j = i + k;
        let mut skipped = 0;
        while j < lower.len() && !lower[j].is_ascii_digit() && lower[j] != '\n' && skipped < 25 {
            j += 1;
            skipped += 1;
        }
        let mut digits = String::new();
        let mut last_sep = false;
        while j < lower.len() {
            let c = lower[j];
            if c.is_ascii_digit() {
                digits.push(c);
                last_sep = false;
            } else if (c == ' ' || c == '-') && !last_sep && !digits.is_empty() {
                last_sep = true;
            } else {
                break;
            }
            j += 1;
        }
        if (9..=18).contains(&digits.len()) && !out.contains(&digits) {
            out.push(digits);
        }
        i = j.max(i + 1);
    }
    out
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "@._-".contains(c)))
        .map(|t| t.trim_matches(|c: char| ".-_".contains(c)))
        .filter(|t| !t.is_empty())
}

pub fn scan_ifscs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if norm::is_ifsc(t) && !out.iter().any(|o: &String| o == t) {
            out.push(t.to_owned());
        }
    }
    out
}

pub fn scan_gstins(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if t.len() == 15
            && let Ok(g) = norm::validate_gstin(t)
            && t == g
            && !out.contains(&g)
        {
            out.push(g);
        }
    }
    out
}

/// UPI IDs (handles have no dot, which separates them from email addresses).
pub fn scan_upis(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in tokens(text).filter(|t| t.contains('@')) {
        if let Ok(u) = norm::normalise_upi(t)
            && !out.contains(&u)
        {
            out.push(u);
        }
    }
    out
}

fn after_keyword<'a>(line: &'a str, keywords: &[&str]) -> Option<&'a str> {
    let lower = line.to_lowercase();
    keywords.iter().find_map(|k| {
        let idx = lower.find(k)?;
        // byte offsets match because `to_lowercase` keeps ASCII keyword bytes in place for these lines
        line.get(idx + k.len()..)
    })
}

/// "Invoice No: INV/2026/0042" style references in message text.
pub fn scan_invoice_refs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if !line.is_ascii() {
            continue;
        }
        let Some(rest) = after_keyword(line, &["invoice", "inv no", "inv."]) else {
            continue;
        };
        let rest = rest.trim_start_matches(|c: char| " #:-.".contains(c));
        let lower = rest.to_ascii_lowercase();
        let skip = ["number", "num", "no.", "no", "#"]
            .iter()
            .find(|p| lower.starts_with(*p))
            .map_or(0, |p| p.len());
        let rest = rest[skip..].trim_start_matches(|c: char| " #:-.".contains(c));
        let token: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || "/-_".contains(*c))
            .take(40)
            .collect();
        let token = token
            .trim_end_matches(|c: char| "/-_".contains(c))
            .to_owned();
        if token.len() >= 2 && token.chars().any(|c| c.is_ascii_digit()) && !out.contains(&token) {
            out.push(token);
        }
    }
    out
}

/// Amounts written with a currency marker (`Rs`, `Rs.`, `INR`, `₹`).
pub fn scan_amounts(text: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let markers = ["rs.", "rs", "inr", "₹"];
    let lower = text.to_lowercase();
    for m in markers {
        let mut start = 0;
        while let Some(pos) = lower[start..].find(m) {
            let at = start + pos;
            start = at + m.len();
            // the marker must not be the tail of a longer word ("hours", "firs")
            if lower[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let rest = lower[start..].trim_start_matches([' ', '.', ':']);
            let num: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
                .collect();
            let num = num.trim_end_matches(['.', ',']);
            if let Some(v) = norm::parse_amount_minor(num)
                && !out.contains(&v)
            {
                out.push(v);
            }
        }
    }
    out
}

pub fn scan_beneficiary(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(rest) = after_keyword(
            line,
            &[
                "beneficiary name",
                "account name",
                "a/c name",
                "beneficiary",
                "payee",
            ],
        ) {
            let rest = rest.trim_start_matches([' ', ':', '-']);
            let name: String = rest.chars().take_while(|c| *c != '|').take(80).collect();
            let name = name.trim().to_owned();
            if name.chars().count() >= 3
                && name.chars().any(char::is_alphabetic)
                && !out.contains(&name)
            {
                out.push(name);
            }
        }
    }
    out
}

pub fn scan_change_phrases(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    CHANGE_PHRASES
        .iter()
        .copied()
        .filter(|p| lower.contains(p))
        .collect()
}

fn address(raw: &str) -> Option<Address> {
    let address = norm::normalise_email(raw).ok()?;
    let domain = norm::email_domain(&address)?.to_owned();
    Some(Address { address, domain })
}

fn add_text(
    obs: &mut Observations,
    text: &str,
    source: ObsSource,
    evidence_ref: &str,
    vault: Option<&FieldVault>,
    business_id: Uuid,
) {
    let fp = |kind: &str, v: &str| vault.map(|vt| vt.fingerprint(business_id, kind, v));
    for digits in scan_accounts(text) {
        let last4 = digits[digits.len() - 4..].to_owned();
        let f = fp("bank_account", &digits);
        if obs
            .accounts
            .iter()
            .any(|a| a.fingerprint.is_some() && a.fingerprint == f)
        {
            continue;
        }
        obs.accounts.push(AccountObs {
            fingerprint: f,
            masked: norm::mask_account(&digits),
            length: digits.len(),
            last4,
            source,
            evidence_ref: evidence_ref.to_owned(),
        });
    }
    for u in scan_upis(text) {
        let f = fp("upi", &u);
        if obs
            .upis
            .iter()
            .any(|x| x.fingerprint.is_some() && x.fingerprint == f)
        {
            continue;
        }
        obs.upis.push(UpiObs {
            fingerprint: f,
            handle: norm::upi_handle(&u).to_owned(),
            masked: norm::mask_upi(&u),
            source,
            evidence_ref: evidence_ref.to_owned(),
        });
    }
    let loc = |value| Located {
        value,
        source,
        evidence_ref: evidence_ref.to_owned(),
    };
    for i in scan_ifscs(text) {
        push_unique(&mut obs.ifscs, loc(i));
    }
    for g in scan_gstins(text) {
        push_unique(&mut obs.gstins, loc(g));
    }
    for b in scan_beneficiary(text) {
        push_unique(&mut obs.beneficiary_names, loc(b));
    }
    for r in scan_invoice_refs(text) {
        if let Some(n) = norm::normalise_invoice_ref(&r) {
            push_unique(
                &mut obs.invoice_refs,
                Located {
                    value: (r, n),
                    source,
                    evidence_ref: evidence_ref.to_owned(),
                },
            );
        }
    }
    for a in scan_amounts(text) {
        push_unique(
            &mut obs.amounts,
            Located {
                value: a,
                source,
                evidence_ref: evidence_ref.to_owned(),
            },
        );
    }
    for p in scan_change_phrases(text) {
        if !obs.change_phrases.contains(&p) {
            obs.change_phrases.push(p);
        }
    }
}

/// Build observations. `evidence` is `None` for a pasted message (refs then name the message
/// fields); otherwise refs name the evidence hash prefix and page.
pub fn observe(
    message: Option<&MessageInput>,
    doc: Option<&DocumentExtraction>,
    vault: Option<&FieldVault>,
    business_id: Uuid,
) -> Observations {
    let mut obs = Observations {
        fingerprint_version: vault.map(FieldVault::fingerprint_version),
        ..Observations::default()
    };
    let ev = doc.map(|d| format!("evidence:{}", d.sha256.get(..12).unwrap_or_default()));
    if let Some(m) = message {
        obs.sender = m.from_address.as_deref().and_then(address);
        obs.reply_to = m.reply_to.as_deref().and_then(address);
        obs.from_name = m.from_name.clone();
        let mut text = m.body.clone();
        if let Some(s) = &m.subject {
            text = format!("{s}\n{text}");
        }
        let r = ev
            .as_ref()
            .map_or_else(|| "message body".to_owned(), |e| format!("{e} email body"));
        add_text(
            &mut obs,
            &text,
            ObsSource::MessageText,
            &r,
            vault,
            business_id,
        );
    }
    if let Some(d) = doc {
        let ev = ev.unwrap_or_default();
        if d.email.is_none() {
            for p in &d.pages {
                let text = p
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                add_text(
                    &mut obs,
                    &text,
                    ObsSource::DocumentText,
                    &format!("{ev} page {}", p.page),
                    vault,
                    business_id,
                );
            }
            if d.pages.is_empty() {
                add_text(
                    &mut obs,
                    &d.text,
                    ObsSource::DocumentText,
                    &ev,
                    vault,
                    business_id,
                );
            }
        } else if d.pages.iter().any(|p| p.source.starts_with("attachment:")) {
            for p in d
                .pages
                .iter()
                .filter(|p| p.source.starts_with("attachment:"))
            {
                let text = p
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                add_text(
                    &mut obs,
                    &text,
                    ObsSource::DocumentText,
                    &format!("{ev} attachment page {}", p.page),
                    vault,
                    business_id,
                );
            }
        }
        for c in &d.field_candidates {
            let r = format!("{ev} page {} field {}", c.page, c.field);
            let src = ObsSource::FieldCandidate;
            match c.field.as_str() {
                "account_number" => {
                    // Masked by the worker: only the last four digits and the length are known.
                    let shown = c.normalized.as_str().unwrap_or(&c.raw);
                    let digits: String = shown.chars().filter(char::is_ascii_digit).collect();
                    let length = c
                        .checks
                        .get("digits")
                        .and_then(serde_json::Value::as_u64)
                        .map_or(shown.chars().count(), |n| n as usize);
                    if digits.len() == 4
                        && !obs
                            .accounts
                            .iter()
                            .any(|a| a.last4 == digits && a.length == length)
                    {
                        obs.accounts.push(AccountObs {
                            fingerprint: None,
                            masked: format!("{}{digits}", "X".repeat(length.saturating_sub(4))),
                            last4: digits,
                            length,
                            source: src,
                            evidence_ref: r,
                        });
                    }
                }
                "ifsc" => {
                    if let Some(v) = c
                        .normalized
                        .as_str()
                        .and_then(|s| norm::normalise_ifsc(s).ok())
                    {
                        push_unique(
                            &mut obs.ifscs,
                            Located {
                                value: v,
                                source: src,
                                evidence_ref: r,
                            },
                        );
                    }
                }
                "gstin" => {
                    if let Some(v) = c
                        .normalized
                        .as_str()
                        .and_then(|s| norm::validate_gstin(s).ok())
                    {
                        push_unique(
                            &mut obs.gstins,
                            Located {
                                value: v,
                                source: src,
                                evidence_ref: r,
                            },
                        );
                    }
                }
                "beneficiary_name" => {
                    if let Some(v) = c.normalized.as_str() {
                        push_unique(
                            &mut obs.beneficiary_names,
                            Located {
                                value: v.trim().to_owned(),
                                source: src,
                                evidence_ref: r,
                            },
                        );
                    }
                }
                "invoice_number" => {
                    if let Some(n) = norm::normalise_invoice_ref(&c.raw) {
                        push_unique(
                            &mut obs.invoice_refs,
                            Located {
                                value: (c.raw.clone(), n),
                                source: src,
                                evidence_ref: r,
                            },
                        );
                    }
                }
                "total" => {
                    if let Some(v) = c.normalized.as_i64().filter(|v| *v > 0) {
                        push_unique(
                            &mut obs.amounts,
                            Located {
                                value: v,
                                source: src,
                                evidence_ref: r,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        for p in &d.pages {
            for q in &p.qr_codes {
                if q.kind != "upi_payment_uri" {
                    continue;
                }
                let pa = q
                    .payload
                    .split(['?', '&'])
                    .find_map(|kv| kv.strip_prefix("pa="))
                    .map(|v| v.replace("%40", "@"));
                if let Some(u) = pa.and_then(|v| norm::normalise_upi(&v).ok()) {
                    let f = vault.map(|vt| vt.fingerprint(business_id, "upi", &u));
                    if !obs
                        .upis
                        .iter()
                        .any(|x| x.fingerprint.is_some() && x.fingerprint == f)
                    {
                        obs.upis.push(UpiObs {
                            fingerprint: f,
                            handle: norm::upi_handle(&u).to_owned(),
                            masked: norm::mask_upi(&u),
                            source: ObsSource::QrCode,
                            evidence_ref: format!("{ev} page {} QR code", p.page),
                        });
                    }
                }
            }
        }
        if message.is_none()
            && let Some(e) = &d.email
        {
            obs.sender = address(&e.from);
            obs.reply_to = e.reply_to.as_deref().and_then(address);
        }
    }
    obs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_accounts_ifsc_upi_and_gstin() {
        let t = "Please use our new account.\nA/c No: 1234 5678 9012\nIFSC: TEST0123456\nUPI: acme.pay@okexample\nGSTIN 29AAACN1234F1ZT\nmail accounts@acme.example";
        assert_eq!(scan_accounts(t), vec!["123456789012"]);
        assert_eq!(scan_ifscs(t), vec!["TEST0123456"]);
        assert_eq!(
            scan_upis(t),
            vec!["acme.pay@okexample"],
            "email addresses are not UPI IDs"
        );
        assert_eq!(scan_gstins(t), vec!["29AAACN1234F1ZT"]);
        assert_eq!(scan_change_phrases(t), vec!["new account"]);
        assert_eq!(
            scan_accounts("खाता संख्या 987654321098"),
            vec!["987654321098"]
        );
        assert!(scan_accounts("account 12345").is_empty(), "too short");
        assert!(
            scan_accounts("Call 9876543210 now").is_empty(),
            "no keyword"
        );
    }

    #[test]
    fn scans_invoices_amounts_and_beneficiaries() {
        let t = "Invoice No: INV/2026/0042 for Rs. 2,45,000.00 is due.\nBeneficiary name: Acme Steel Traders\nThanks for 24 hours";
        assert_eq!(scan_invoice_refs(t), vec!["INV/2026/0042"]);
        assert_eq!(scan_amounts(t), vec![24_500_000]);
        assert_eq!(scan_beneficiary(t), vec!["Acme Steel Traders"]);
        assert_eq!(
            scan_amounts("₹ 1,000 and INR 500.50"),
            vec![50_050, 100_000]
        );
    }

    #[test]
    fn full_numbers_become_fingerprints_and_masks_only() {
        let vault = FieldVault::ephemeral().unwrap();
        let b = Uuid::now_v7();
        let msg = MessageInput {
            from_name: Some("Ravi".into()),
            from_address: Some("Ravi <ravi@Acme-Steel.example>".into()),
            reply_to: None,
            subject: Some("Change of bank".into()),
            body: "Our bank details have changed. A/c 123456789012 IFSC TEST0123456".into(),
        };
        let o = observe(Some(&msg), None, Some(&vault), b);
        assert_eq!(o.sender.as_ref().unwrap().domain, "acme-steel.example");
        assert_eq!(o.accounts.len(), 1);
        let a = &o.accounts[0];
        assert_eq!(a.masked, "XXXXXXXX9012");
        assert_eq!(
            a.fingerprint,
            Some(vault.fingerprint(b, "bank_account", "123456789012"))
        );
        assert!(!o.change_phrases.is_empty());
        assert!(
            !a.source.needs_manual_confirmation(),
            "typed text is exact (but still unverified)"
        );
    }
}
