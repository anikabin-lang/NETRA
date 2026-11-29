//! **extraction** (Module 3, AI Evidence Extraction): parsers, OCR, LLM
//! extraction behind provider traits, strict schema validation, entity provenance.
//! Extracted data is never treated as verified.
//!
//! Status: [`DocWorkerClient`] calls the local document-intelligence worker (`ml/doc`,
//! schema `netra.doc.v1`; D-043): native PDF text, PaddleOCR for scanned pages and images,
//! QR decoding, URLs (never fetched), table rows and financial field CANDIDATES with
//! provenance. The response is re-validated here; nothing in it is a verified fact.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::config::{DocWorkerConfig, Secret};

pub const DOC_SCHEMA_VERSION: &str = "netra.doc.v1";
pub const MAX_EVIDENCE_BYTES: usize = 15 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);

/// Fields the worker may propose. Anything else is rejected.
pub const CANDIDATE_FIELDS: [&str; 15] = [
    "invoice_number",
    "po_number",
    "date",
    "due_date",
    "gstin",
    "ifsc",
    "upi_id",
    "account_number",
    "beneficiary_name",
    "bank_name",
    "total",
    "subtotal",
    "tax",
    "vendor_name",
    "currency",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessingStatus {
    Processed,
    PartiallyProcessed,
    Unsupported,
    Failed,
    RequiresReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Unverified,
    RequiresHumanConfirmation,
}

/// A value read from evidence. Never trusted; see `verification_status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldCandidate {
    pub field: String,
    pub raw: String,
    pub normalized: serde_json::Value,
    pub page: u32,
    pub bbox: Option<Vec<i64>>,
    pub source: String,
    pub engine: Option<String>,
    pub confidence: Option<f32>,
    pub verification_status: VerificationStatus,
    #[serde(default)]
    pub checks: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrCode {
    pub payload: String,
    pub kind: String,
    pub bbox: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageLine {
    pub text: String,
    #[serde(default)]
    pub bbox: Option<Vec<i64>>,
    #[serde(default)]
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageResult {
    pub page: u32,
    pub source: String,
    pub lines: Vec<PageLine>,
    #[serde(default)]
    pub qr_codes: Vec<QrCode>,
    pub mean_confidence: Option<f32>,
    #[serde(default)]
    pub preprocessing: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedUrl {
    pub url: String,
    /// Always false: NETRA never opens URLs found in evidence.
    pub fetched: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailHeaders {
    pub from: String,
    pub reply_to: Option<String>,
    pub subject: String,
    pub date: Option<String>,
    pub body: String,
}

/// Validated extraction result for one evidence file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentExtraction {
    pub sha256: String,
    pub bytes: u64,
    pub detected_type: String,
    pub status: ProcessingStatus,
    pub pages: Vec<PageResult>,
    pub text: String,
    pub field_candidates: Vec<FieldCandidate>,
    #[serde(default)]
    pub tables: serde_json::Value,
    pub urls: Vec<ExtractedUrl>,
    #[serde(default)]
    pub email: Option<EmailHeaders>,
    #[serde(default)]
    pub attachments: Option<serde_json::Value>,
    #[serde(default)]
    pub errors: serde_json::Value,
    pub ocr_engine: Option<serde_json::Value>,
    pub processing_ms: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DocError {
    #[error("worker busy")]
    Busy,
    #[error("worker unavailable")]
    Unavailable,
    #[error("worker timed out")]
    Timeout,
    #[error("document rejected: {0}")]
    Rejected(String),
    #[error("invalid worker response: {0}")]
    InvalidResponse(&'static str),
}

#[derive(Deserialize)]
struct Envelope {
    schema_version: String,
    request_id: String,
    #[serde(flatten)]
    doc: DocumentExtraction,
}

/// Parse and validate a worker response. Rejects unknown fields, unmasked account numbers,
/// any "verified" claim, fetched URLs and hash mismatches.
pub fn parse_response(
    bytes: &[u8],
    request_id: &str,
    sha256: &str,
) -> Result<DocumentExtraction, DocError> {
    use DocError::InvalidResponse as Bad;
    let e: Envelope =
        serde_json::from_slice(bytes).map_err(|_| Bad("not a netra.doc.v1 response"))?;
    if e.schema_version != DOC_SCHEMA_VERSION {
        return Err(Bad("schema_version"));
    }
    if e.request_id != request_id {
        return Err(Bad("request_id mismatch"));
    }
    if e.doc.sha256 != sha256 {
        return Err(Bad("document hash mismatch"));
    }
    for c in &e.doc.field_candidates {
        if !CANDIDATE_FIELDS.contains(&c.field.as_str()) {
            return Err(Bad("unknown field candidate"));
        }
        if c.confidence.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(Bad("confidence out of range"));
        }
        if c.field == "account_number" {
            let shown = c.normalized.as_str().unwrap_or_default();
            let visible_digits = shown.chars().filter(char::is_ascii_digit).count();
            if c.verification_status != VerificationStatus::RequiresHumanConfirmation
                || visible_digits > 4
                || c.raw.chars().filter(char::is_ascii_digit).count() > 4
            {
                return Err(Bad(
                    "account number must be masked and require human confirmation",
                ));
            }
        }
    }
    if e.doc.urls.iter().any(|u| u.fetched) {
        return Err(Bad("worker claims it fetched a URL"));
    }
    Ok(e.doc)
}

pub struct DocWorkerClient {
    http: reqwest::Client,
    url: String,
    token: Secret,
    permits: Arc<Semaphore>,
}

impl DocWorkerClient {
    pub fn from_config(cfg: &DocWorkerConfig) -> Option<Self> {
        if !cfg.enabled {
            return None;
        }
        Some(Self {
            http: reqwest::Client::builder().timeout(TIMEOUT).build().ok()?,
            url: format!(
                "{}/v1/extract",
                cfg.worker_url.as_deref()?.trim_end_matches('/')
            ),
            token: cfg.worker_token.clone()?,
            permits: Arc::new(Semaphore::new(1)),
        })
    }

    pub async fn extract(
        &self,
        request_id: &str,
        filename: Option<&str>,
        data: Vec<u8>,
        sha256: &str,
        languages: &str,
    ) -> Result<DocumentExtraction, DocError> {
        let _permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| DocError::Busy)?;
        let mut req = self
            .http
            .post(&self.url)
            .header("content-type", "application/octet-stream")
            .header("authorization", format!("Bearer {}", self.token.expose()))
            .header("x-request-id", request_id)
            .header("x-languages", languages);
        if let Some(f) = filename {
            req = req.header("x-filename", f);
        }
        let res = req.body(data).send().await.map_err(|e| {
            if e.is_timeout() {
                DocError::Timeout
            } else {
                DocError::Unavailable
            }
        })?;
        let status = res.status().as_u16();
        let bytes = res.bytes().await.map_err(|_| DocError::Unavailable)?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(DocError::InvalidResponse("response too large"));
        }
        match status {
            200 => parse_response(&bytes, request_id, sha256),
            422 => {
                let code = serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()
                    .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
                    .filter(|c| {
                        c.len() <= 40 && c.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_')
                    })
                    .unwrap_or_else(|| "rejected".to_owned());
                Err(DocError::Rejected(code))
            }
            503 => Err(DocError::Busy),
            504 => Err(DocError::Timeout),
            _ => Err(DocError::Unavailable),
        }
    }
}

/// File type by signature (the client-declared type is not trusted).
pub fn sniff(data: &[u8], filename: Option<&str>) -> Option<&'static str> {
    if data.starts_with(b"%PDF-") {
        Some("pdf")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpeg")
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("webp")
    } else if filename.is_some_and(|f| f.to_ascii_lowercase().ends_with(".eml"))
        && std::str::from_utf8(&data[..data.len().min(4096)]).is_ok()
    {
        Some("eml")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn resp(cand: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "schema_version": "netra.doc.v1", "request_id": "r1", "sha256": "abc", "bytes": 10, "detected_type": "pdf",
            "status": "requires_review", "pages": [], "text": "", "field_candidates": [cand], "tables": [], "urls": [],
            "errors": [], "ocr_engine": null, "processing_ms": 5
        }))
        .unwrap()
    }

    #[test]
    fn masked_account_numbers_pass_and_unmasked_are_rejected() {
        let ok = json!({"field": "account_number", "raw": "XXXXXXXX9876", "normalized": "XXXXXXXX9876", "page": 1, "bbox": null,
                        "source": "ocr", "engine": "paddleocr", "confidence": 0.9, "verification_status": "requires_human_confirmation"});
        assert!(parse_response(&resp(ok.clone()), "r1", "abc").is_ok());
        let mut leak = ok.clone();
        leak["normalized"] = json!("501002349876");
        assert!(parse_response(&resp(leak), "r1", "abc").is_err());
        let mut unconfirmed = ok;
        unconfirmed["verification_status"] = json!("unverified");
        assert!(parse_response(&resp(unconfirmed), "r1", "abc").is_err());
    }

    #[test]
    fn unknown_fields_hash_mismatch_and_verified_claims_are_rejected() {
        let c = json!({"field": "ifsc", "raw": "TEST0001234", "normalized": "TEST0001234", "page": 1, "bbox": null, "source": "ocr",
                       "engine": null, "confidence": null, "verification_status": "unverified"});
        assert!(parse_response(&resp(c.clone()), "r1", "abc").is_ok());
        assert!(parse_response(&resp(c.clone()), "r1", "other-hash").is_err());
        assert!(parse_response(&resp(c.clone()), "other", "abc").is_err());
        let mut v = c.clone();
        v["verification_status"] = json!("verified");
        assert!(parse_response(&resp(v), "r1", "abc").is_err());
        let mut f = c;
        f["field"] = json!("approve_payment");
        assert!(parse_response(&resp(f), "r1", "abc").is_err());
    }

    #[test]
    fn sniffing_uses_signatures() {
        assert_eq!(sniff(b"%PDF-1.7", None), Some("pdf"));
        assert_eq!(sniff(b"MZ\x90\x00", Some("invoice.pdf")), None);
        assert_eq!(
            sniff(b"From: a\r\nSubject: b\r\n\r\nhi", Some("m.eml")),
            Some("eml")
        );
    }
}
