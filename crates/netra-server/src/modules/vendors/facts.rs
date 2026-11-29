//! Read-only vendor facts for the Context-Aware Risk Engine (the public interface of this module;
//! the risk engine never queries vendor tables directly). All functions require a transaction whose
//! business context was set by `businesses::authorize`, so RLS confines every lookup.
//!
//! Facts carry their own trust level: identities have an effective verification status, payment
//! methods a lifecycle status (only `active` = verified and approved), payment history is
//! user-recorded.

use chrono::NaiveDate;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VendorRef {
    pub id: Uuid,
    pub display_name: String,
    pub legal_name: String,
    pub gstin: Option<String>,
    pub gstin_status: Option<String>,
    pub status: String,
    pub onboarding_status: String,
}

/// A registered email address, phone number or domain with its EFFECTIVE status.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct IdentityFact {
    pub id: Uuid,
    /// `email`, `phone` or `domain`.
    pub kind: String,
    pub value: String,
    pub allow_subdomains: bool,
    pub status: String,
}

#[derive(Clone, sqlx::FromRow)]
pub struct MethodFact {
    pub id: Uuid,
    pub method_type: String,
    pub purpose: String,
    pub status: String,
    pub version: i32,
    pub is_primary: bool,
    pub beneficiary_name: String,
    pub ifsc: Option<String>,
    pub display_masked: String,
    pub account_last4: Option<String>,
    pub account_length: Option<i16>,
    pub upi_handle: Option<String>,
    pub fingerprint: Vec<u8>,
    pub fingerprint_key_version: i16,
}

impl std::fmt::Debug for MethodFact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "MethodFact({}, {}, {}, v{})",
            self.id, self.method_type, self.status, self.version
        )
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OpenChange {
    pub id: Uuid,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct VendorFacts {
    pub vendor: VendorRef,
    pub identities: Vec<IdentityFact>,
    pub methods: Vec<MethodFact>,
    /// Current, completed payment amounts in INR paise (user-recorded, newest first).
    pub completed_inr_amounts: Vec<i64>,
    pub open_change: Option<OpenChange>,
}

/// Why a vendor was considered the subject of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub vendor_id: Uuid,
    pub basis: Vec<&'static str>,
}

#[derive(Debug, Default)]
pub struct Lookup {
    pub emails: Vec<String>,
    pub domains: Vec<String>,
    pub gstins: Vec<String>,
    pub name_keys: Vec<String>,
    /// `(method_type, fingerprint, fingerprint_key_version)`.
    pub fingerprints: Vec<(&'static str, [u8; 32], i16)>,
}

pub async fn vendor_exists(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vendors WHERE business_id = $1 AND id = $2)")
        .bind(business_id)
        .bind(vendor_id)
        .fetch_one(conn)
        .await
}

/// Vendors a message plausibly refers to. Identification is not trust: an unverified or revoked
/// record still identifies the vendor being claimed; the rules then judge the trust level.
pub async fn find_candidates(
    conn: &mut PgConnection,
    business_id: Uuid,
    q: &Lookup,
) -> Result<Vec<Candidate>, sqlx::Error> {
    let mut found: Vec<Candidate> = Vec::new();
    let mut add = |id: Uuid, why: &'static str| match found.iter_mut().find(|c| c.vendor_id == id) {
        Some(c) => {
            if !c.basis.contains(&why) {
                c.basis.push(why);
            }
        }
        None => found.push(Candidate {
            vendor_id: id,
            basis: vec![why],
        }),
    };
    if !q.emails.is_empty() {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT vendor_id FROM vendor_contacts
              WHERE business_id = $1 AND kind = 'email' AND normalized_value = ANY($2)",
        )
        .bind(business_id)
        .bind(&q.emails)
        .fetch_all(&mut *conn)
        .await?;
        ids.into_iter().for_each(|id| add(id, "sender_email"));
    }
    for d in &q.domains {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT vendor_id FROM vendor_domains
              WHERE business_id = $1
                AND (domain = $2 OR (allow_subdomains AND right($2, length(domain) + 1) = '.' || domain))",
        )
        .bind(business_id)
        .bind(d)
        .fetch_all(&mut *conn)
        .await?;
        ids.into_iter().for_each(|id| add(id, "sender_domain"));
    }
    if !q.gstins.is_empty() {
        let ids: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM vendors WHERE business_id = $1 AND gstin = ANY($2)")
                .bind(business_id)
                .bind(&q.gstins)
                .fetch_all(&mut *conn)
                .await?;
        ids.into_iter().for_each(|id| add(id, "gstin"));
    }
    if !q.name_keys.is_empty() {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM vendors WHERE business_id = $1
               AND (legal_name_key = ANY($2) OR lower(display_name) = ANY($2))",
        )
        .bind(business_id)
        .bind(&q.name_keys)
        .fetch_all(&mut *conn)
        .await?;
        ids.into_iter().for_each(|id| add(id, "name"));
    }
    for (kind, fp, version) in &q.fingerprints {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT vendor_id FROM vendor_payment_methods
              WHERE business_id = $1 AND method_type = $2 AND secret_fingerprint = $3
                AND fingerprint_key_version = $4 AND status = 'active'",
        )
        .bind(business_id)
        .bind(*kind)
        .bind(fp.as_slice())
        .bind(*version)
        .fetch_all(&mut *conn)
        .await?;
        ids.into_iter()
            .for_each(|id| add(id, "approved_payment_details"));
    }
    Ok(found)
}

pub async fn load(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
) -> Result<Option<VendorFacts>, sqlx::Error> {
    let Some(vendor) = sqlx::query_as::<_, VendorRef>(
        "SELECT id, display_name, legal_name, gstin, gstin_status, status, onboarding_status
           FROM vendors WHERE business_id = $1 AND id = $2",
    )
    .bind(business_id)
    .bind(vendor_id)
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let effective = "CASE WHEN verification_status = 'verified' AND review_due_at IS NOT NULL
                          AND review_due_at <= now() THEN 'expired' ELSE verification_status END";
    let identities = sqlx::query_as::<_, IdentityFact>(sqlx::AssertSqlSafe(format!(
        "SELECT id, kind, normalized_value AS value, false AS allow_subdomains, {effective} AS status
           FROM vendor_contacts WHERE business_id = $1 AND vendor_id = $2
         UNION ALL
         SELECT id, 'domain', domain, allow_subdomains, {effective}
           FROM vendor_domains WHERE business_id = $1 AND vendor_id = $2"
    )))
    .bind(business_id)
    .bind(vendor_id)
    .fetch_all(&mut *conn)
    .await?;
    let methods = sqlx::query_as::<_, MethodFact>(
        "SELECT id, method_type, purpose, status, version, is_primary, beneficiary_name, ifsc, display_masked,
                account_last4, account_length, upi_handle, secret_fingerprint AS fingerprint, fingerprint_key_version
           FROM vendor_payment_methods WHERE business_id = $1 AND vendor_id = $2
          ORDER BY created_at DESC",
    )
    .bind(business_id)
    .bind(vendor_id)
    .fetch_all(&mut *conn)
    .await?;
    let completed_inr_amounts = sqlx::query_scalar(
        "SELECT amount_minor FROM vendor_payment_records
          WHERE business_id = $1 AND vendor_id = $2 AND record_status = 'current'
            AND payment_status = 'completed' AND currency = 'INR'
          ORDER BY paid_on DESC LIMIT 500",
    )
    .bind(business_id)
    .bind(vendor_id)
    .fetch_all(&mut *conn)
    .await?;
    let open_change = sqlx::query_as::<_, OpenChange>(
        "SELECT id, status FROM vendor_payment_change_requests
          WHERE business_id = $1 AND vendor_id = $2 AND status IN ('verification_pending', 'awaiting_approval')
            AND expires_at > now()",
    )
    .bind(business_id)
    .bind(vendor_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(Some(VendorFacts {
        vendor,
        identities,
        methods,
        completed_inr_amounts,
        open_change,
    }))
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct InvoiceMatch {
    pub id: Uuid,
    pub invoice_reference: String,
    pub paid_on: NaiveDate,
    pub amount_minor: i64,
    pub payment_status: String,
    pub verification_status: String,
}

/// Current payment records of the vendor with one of these normalised invoice references.
pub async fn invoice_matches(
    conn: &mut PgConnection,
    business_id: Uuid,
    vendor_id: Uuid,
    normalized_refs: &[String],
) -> Result<Vec<InvoiceMatch>, sqlx::Error> {
    if normalized_refs.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as::<_, InvoiceMatch>(
        "SELECT id, invoice_reference, paid_on, amount_minor, payment_status, verification_status
           FROM vendor_payment_records
          WHERE business_id = $1 AND vendor_id = $2 AND record_status = 'current'
            AND invoice_reference_normalized = ANY($3)
          ORDER BY paid_on DESC",
    )
    .bind(business_id)
    .bind(vendor_id)
    .bind(normalized_refs)
    .fetch_all(conn)
    .await
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FingerprintOwner {
    pub vendor_id: Uuid,
    pub vendor_display_name: String,
    pub method_id: Uuid,
    pub status: String,
    pub fingerprint: Vec<u8>,
}

/// Payment methods of ANY vendor in this business matching these fingerprints.
pub async fn fingerprint_owners(
    conn: &mut PgConnection,
    business_id: Uuid,
    fingerprints: &[[u8; 32]],
    fingerprint_key_version: i16,
) -> Result<Vec<FingerprintOwner>, sqlx::Error> {
    if fingerprints.is_empty() {
        return Ok(Vec::new());
    }
    let fps: Vec<Vec<u8>> = fingerprints.iter().map(|f| f.to_vec()).collect();
    sqlx::query_as::<_, FingerprintOwner>(
        "SELECT m.vendor_id, v.display_name AS vendor_display_name, m.id AS method_id, m.status,
                m.secret_fingerprint AS fingerprint
           FROM vendor_payment_methods m JOIN vendors v ON v.business_id = m.business_id AND v.id = m.vendor_id
          WHERE m.business_id = $1 AND m.secret_fingerprint = ANY($2) AND m.fingerprint_key_version = $3",
    )
    .bind(business_id)
    .bind(&fps)
    .bind(fingerprint_key_version)
    .fetch_all(conn)
    .await
}

/// Verified (non-expired) domains of all vendors in the business, for lookalike detection.
pub async fn verified_domains(
    conn: &mut PgConnection,
    business_id: Uuid,
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT vendor_id, domain FROM vendor_domains
          WHERE business_id = $1 AND verification_status = 'verified'
            AND (review_due_at IS NULL OR review_due_at > now())
          LIMIT 5000",
    )
    .bind(business_id)
    .fetch_all(conn)
    .await
}

pub async fn vendor_names(
    conn: &mut PgConnection,
    business_id: Uuid,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, display_name FROM vendors WHERE business_id = $1 AND id = ANY($2) ORDER BY display_name")
        .bind(business_id)
        .bind(ids)
        .fetch_all(conn)
        .await
}
