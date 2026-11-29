//! Normalisation and format validation of vendor identifiers.
//!
//! Format checks are NOT verification: a GSTIN with a valid checksum may still be unregistered or
//! belong to someone else; a domain match does not prove who sent an email. Callers label results
//! accordingly (`format_validated`, never `verified`).

/// Normalised domain: (ASCII/punycode form used for matching, Unicode form for display).
pub fn normalise_domain(raw: &str) -> Result<(String, String), &'static str> {
    let mut d = raw.trim().to_lowercase();
    if let Some(rest) = d.strip_suffix('.') {
        d = rest.to_owned();
    }
    if d.is_empty() || d.len() > 253 {
        return Err("Enter a domain such as supplier.example.");
    }
    if d.contains("://") || d.contains('/') || d.contains('@') || d.contains(':') {
        return Err("Enter only the domain (no scheme, path, port or email address).");
    }
    if d.chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '*')
    {
        return Err("The domain contains invalid characters.");
    }
    let ascii = idna::domain_to_ascii_strict(&d).map_err(|_| "The domain is not valid.")?;
    let labels: Vec<&str> = ascii.split('.').collect();
    if labels.len() < 2 || ascii.len() > 253 {
        return Err("The domain must have at least two labels (e.g. supplier.example).");
    }
    for label in &labels {
        let ok = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok {
            return Err("The domain is not valid.");
        }
    }
    if labels
        .last()
        .is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("IP addresses are not domains.");
    }
    let (unicode, _) = idna::domain_to_unicode(&ascii);
    Ok((ascii, unicode))
}

/// Domains that anyone can obtain an address at. Registering one as a vendor domain would make
/// every mailbox on it look like the vendor, so it is refused (register the address instead).
pub const PUBLIC_MAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "yahoo.com",
    "yahoo.co.in",
    "ymail.com",
    "outlook.com",
    "outlook.in",
    "hotmail.com",
    "live.com",
    "msn.com",
    "rediffmail.com",
    "icloud.com",
    "me.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "zohomail.in",
    "zohomail.com",
    "mail.com",
    "gmx.com",
    "yandex.com",
];

/// Registry suffixes under which many unrelated parties register names.
const PUBLIC_SUFFIXES: &[&str] = &[
    "co.in", "net.in", "org.in", "firm.in", "gen.in", "ind.in", "ac.in", "edu.in", "res.in",
    "gov.in", "nic.in", "co.uk", "org.uk", "com.au", "co.jp", "com.sg",
];

pub fn is_public_mail_domain(ascii: &str) -> bool {
    PUBLIC_MAIL_DOMAINS.contains(&ascii)
}

pub fn is_public_suffix(ascii: &str) -> bool {
    PUBLIC_SUFFIXES.contains(&ascii)
}

/// Exact match against a stored domain, or a label-boundary subdomain match when the stored
/// record explicitly allows subdomains. Never substring or plain-suffix matching:
/// `acmesteel.example.attacker.example` and `evilacmesteel.example` never match `acmesteel.example`.
pub fn domain_matches(sender_ascii: &str, verified_ascii: &str, allow_subdomains: bool) -> bool {
    sender_ascii == verified_ascii
        || (allow_subdomains
            && sender_ascii.len() > verified_ascii.len() + 1
            && sender_ascii.ends_with(verified_ascii)
            && sender_ascii.as_bytes()[sender_ascii.len() - verified_ascii.len() - 1] == b'.')
}

/// Small edit distance (Levenshtein), used only for "resembles" warnings.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(ca != cb))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

/// `sender` is NOT `verified` but looks like it: the verified domain's first label (4+ chars)
/// appears inside the sender's first label, or is within edit distance 2 (`acmesteel` vs
/// `acrnesteel`, `acmesteel-payments`). Used to flag likely impersonation, never to trust.
pub fn domain_resembles(sender: &str, verified: &str) -> bool {
    if domain_matches(sender, verified, true) {
        return false;
    }
    let s = sender.split('.').next().unwrap_or(sender);
    let v = verified.split('.').next().unwrap_or(verified);
    v.len() >= 4 && (s.contains(v) || edit_distance(s, v) <= 2)
}

/// Lower-cased address with an IDN domain converted to ASCII. Structural check only.
pub fn normalise_email(raw: &str) -> Result<String, &'static str> {
    let e = raw.trim();
    // Accept "Name <addr>" as pasted from a mail client.
    let e = e
        .rsplit_once('<')
        .map_or(e, |(_, r)| r.trim_end_matches('>'))
        .trim();
    let (local, domain) = e.rsplit_once('@').ok_or("Enter a valid email address.")?;
    let local = local.to_lowercase();
    if local.is_empty()
        || local.len() > 64
        || local.contains('@')
        || local
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '<' || c == '>')
    {
        return Err("Enter a valid email address.");
    }
    let (domain, _) = normalise_domain(domain).map_err(|_| "Enter a valid email address.")?;
    let out = format!("{local}@{domain}");
    if out.len() > 254 {
        return Err("Enter a valid email address.");
    }
    Ok(out)
}

/// Domain part of an already normalised address.
pub fn email_domain(normalised: &str) -> Option<&str> {
    normalised.rsplit_once('@').map(|(_, d)| d)
}

/// Phone: digits with an optional leading `+`; a bare 10-digit Indian mobile number gets `+91`.
pub fn normalise_phone(raw: &str) -> Result<String, &'static str> {
    let t = raw.trim();
    let plus = t.starts_with('+');
    if t.chars()
        .any(|c| !(c.is_ascii_digit() || " -()+.".contains(c)))
    {
        return Err("Enter a phone number using digits only.");
    }
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    let out = if !plus && digits.len() == 10 && digits.starts_with(['6', '7', '8', '9']) {
        format!("+91{digits}")
    } else if plus {
        format!("+{digits}")
    } else {
        digits
    };
    let n = out.trim_start_matches('+').len();
    if !(8..=15).contains(&n) {
        return Err("Enter a phone number with 8 to 15 digits.");
    }
    Ok(out)
}

const GST_CHARS: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// GSTIN check character (mod-36 Luhn variant used by GSTN).
pub fn gstin_checksum_ok(g: &str) -> bool {
    let b = g.as_bytes();
    if b.len() != 15 {
        return false;
    }
    let mut total = 0usize;
    for (i, ch) in b[..14].iter().enumerate() {
        let Some(idx) = GST_CHARS.iter().position(|c| c == ch) else {
            return false;
        };
        let v = idx * if i % 2 == 1 { 2 } else { 1 };
        total += v / 36 + v % 36;
    }
    GST_CHARS[(36 - total % 36) % 36] == b[14]
}

fn gstin_shape_ok(g: &str) -> bool {
    let b = g.as_bytes();
    b.len() == 15
        && b[0..2].iter().all(u8::is_ascii_digit)
        && b[2..7].iter().all(u8::is_ascii_uppercase)
        && b[7..11].iter().all(u8::is_ascii_digit)
        && b[11].is_ascii_uppercase()
        && (b[12].is_ascii_uppercase() || (b'1'..=b'9').contains(&b[12]))
        && b[13] == b'Z'
        && (b[14].is_ascii_uppercase() || b[14].is_ascii_digit())
}

/// Format + checksum. Passing this is NOT proof of registration.
pub fn validate_gstin(raw: &str) -> Result<String, &'static str> {
    let g: String = raw
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_uppercase();
    if !gstin_shape_ok(&g) {
        return Err("GSTIN must be 15 characters in the GSTIN format.");
    }
    if !gstin_checksum_ok(&g) {
        return Err("The GSTIN check character is wrong; please re-check the number.");
    }
    Ok(g)
}

pub fn is_ifsc(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 11
        && b[..4].iter().all(u8::is_ascii_uppercase)
        && b[4] == b'0'
        && b[5..]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

pub fn normalise_ifsc(raw: &str) -> Result<String, &'static str> {
    let s = raw.trim().to_uppercase();
    if is_ifsc(&s) {
        Ok(s)
    } else {
        Err("IFSC must be 11 characters: 4 letters, 0, then 6 letters or digits.")
    }
}

/// Bank account number: digits only (spaces and hyphens removed), 9 to 18 digits.
pub fn normalise_account_number(raw: &str) -> Result<String, &'static str> {
    let t = raw.trim();
    if t.chars()
        .any(|c| !(c.is_ascii_digit() || c == ' ' || c == '-'))
    {
        return Err("The account number may contain only digits.");
    }
    let d: String = t.chars().filter(char::is_ascii_digit).collect();
    if !(9..=18).contains(&d.len()) {
        return Err("The account number must have 9 to 18 digits.");
    }
    Ok(d)
}

pub fn mask_account(digits: &str) -> String {
    let n = digits.chars().count();
    let tail: String = digits.chars().skip(n.saturating_sub(4)).collect();
    format!("{}{tail}", "X".repeat(n.saturating_sub(4)))
}

/// UPI ID `local@handle`; handles have no dot (unlike email domains).
pub fn normalise_upi(raw: &str) -> Result<String, &'static str> {
    let s = raw.trim().to_lowercase();
    let (local, handle) = s
        .split_once('@')
        .ok_or("Enter a UPI ID such as name@bank.")?;
    let local_ok = (2..=64).contains(&local.len())
        && local
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    let handle_ok = (2..=64).contains(&handle.len())
        && handle.as_bytes()[0].is_ascii_lowercase()
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if local_ok && handle_ok {
        Ok(s)
    } else {
        Err("Enter a UPI ID such as name@bank (the part after @ has no dots).")
    }
}

pub fn upi_handle(normalised: &str) -> &str {
    normalised.split_once('@').map_or("", |(_, h)| h)
}

/// `ravi.kumar@okbank` → `ra********@okbank`.
pub fn mask_upi(normalised: &str) -> String {
    let (local, handle) = normalised.split_once('@').unwrap_or((normalised, ""));
    let keep: String = local.chars().take(2).collect();
    let stars = "*".repeat(local.chars().count().saturating_sub(2).max(3));
    format!("{keep}{stars}@{handle}")
}

/// Invoice references compared case- and punctuation-insensitively (`INV/2026-001` = `inv 2026 001`).
pub fn normalise_invoice_ref(raw: &str) -> Option<String> {
    let s: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_uppercase();
    (!s.is_empty() && s.len() <= 64).then_some(s)
}

/// Keep only the last four characters of a transaction reference (UTR etc.).
pub fn mask_reference(raw: &str) -> Option<String> {
    let s: String = raw.chars().filter(char::is_ascii_alphanumeric).collect();
    if s.is_empty() {
        return None;
    }
    let n = s.chars().count();
    let tail: String = s.chars().skip(n.saturating_sub(4)).collect();
    Some(format!("{}{tail}", "X".repeat(n.saturating_sub(4).min(12))))
}

pub fn normalise_vendor_code(raw: &str) -> Result<String, &'static str> {
    let s = raw.trim().to_uppercase();
    let b = s.as_bytes();
    let ok = (1..=40).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(c));
    if ok {
        Ok(s)
    } else {
        Err("Vendor code: up to 40 letters, digits, '.', '_', '/' or '-'.")
    }
}

/// Comparison key for names: lowercase words, punctuation removed, common company suffix spellings
/// unified. Used only to WARN about possible duplicates, never to merge vendors.
pub fn name_key(raw: &str) -> String {
    let cleaned: String = raw
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    cleaned
        .split_whitespace()
        .map(|w| match w {
            "pvt" | "pvtltd" => "private",
            "ltd" | "ltd." => "limited",
            "co" => "company",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Indian-format or plain amount text → paise. `2,45,000.50` → 24_500_050. Integer arithmetic only.
pub fn parse_amount_minor(raw: &str) -> Option<i64> {
    let t: String = raw.chars().filter(|c| *c != ',' && *c != ' ').collect();
    let (whole, frac) = t.split_once('.').unwrap_or((&t, ""));
    if whole.is_empty()
        || whole.len() > 13
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 2
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let frac = format!("{frac:0<2}");
    let v = whole.parse::<i64>().ok()?.checked_mul(100)? + frac.parse::<i64>().ok()?;
    (v > 0).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_normalise_safely() {
        assert_eq!(
            normalise_domain("  AcmeSteel.Example. ").unwrap().0,
            "acmesteel.example"
        );
        let (ascii, unicode) = normalise_domain("bücher.example").unwrap();
        assert_eq!(ascii, "xn--bcher-kva.example");
        assert_eq!(unicode, "bücher.example");
        assert_eq!(
            normalise_domain("xn--bcher-kva.example").unwrap().0,
            "xn--bcher-kva.example"
        );
        for bad in [
            "",
            "localhost",
            "https://acme.example",
            "acme.example/pay",
            "a@acme.example",
            "acme..example",
            "-acme.example",
            "10.0.0.1",
            "*.acme.example",
            "acme.example:443",
        ] {
            assert!(normalise_domain(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn domain_matching_is_exact_or_label_boundary_only() {
        let v = "acmesteel.example";
        assert!(domain_matches("acmesteel.example", v, false));
        assert!(!domain_matches("mail.acmesteel.example", v, false));
        assert!(domain_matches("mail.acmesteel.example", v, true));
        // attacker domains containing the supplier's name never match
        for evil in [
            "evilacmesteel.example",
            "acmesteel.example.attacker.example",
            "acmesteel-example.com",
            "acmesteel.examples",
            "xacmesteel.example",
        ] {
            assert!(!domain_matches(evil, v, true), "{evil}");
        }
    }

    #[test]
    fn lookalike_domains_are_recognised_but_never_matched() {
        assert!(domain_resembles(
            "acmesteel-payments.example",
            "acmesteel.example"
        ));
        assert!(domain_resembles("acrnesteel.example", "acmesteel.example"));
        assert!(domain_resembles("acmesteel.co", "acmesteel.example"));
        assert!(!domain_resembles("acmesteel.example", "acmesteel.example"));
        assert!(!domain_resembles(
            "mail.acmesteel.example",
            "acmesteel.example"
        ));
        assert!(!domain_resembles("unrelated.example", "acmesteel.example"));
        assert!(
            !domain_resembles("abcx.example", "abc.example"),
            "short labels are not compared"
        );
    }

    #[test]
    fn emails_and_public_domains() {
        assert_eq!(
            normalise_email("Ravi <Ravi.K@AcmeSteel.Example>").unwrap(),
            "ravi.k@acmesteel.example"
        );
        assert_eq!(
            email_domain("ravi.k@acmesteel.example"),
            Some("acmesteel.example")
        );
        assert!(normalise_email("no-at-sign").is_err());
        assert!(normalise_email("a b@x.example").is_err());
        assert!(is_public_mail_domain("gmail.com"));
        assert!(is_public_suffix("co.in"));
        assert!(!is_public_mail_domain("acmesteel.example"));
    }

    #[test]
    fn gstin_ifsc_upi_and_accounts() {
        // checksum computed independently with the ml/doc implementation
        assert_eq!(
            validate_gstin("27aapfu0939f1zv").unwrap(),
            "27AAPFU0939F1ZV"
        );
        assert!(validate_gstin("27AAPFU0939F1ZA").is_err(), "bad checksum");
        assert!(validate_gstin("27AAPFU0939F1Z").is_err(), "too short");
        assert_eq!(normalise_ifsc(" test0123456 ").unwrap(), "TEST0123456");
        assert!(normalise_ifsc("TEST1123456").is_err());
        assert_eq!(
            normalise_upi("Ravi.K@OkExample").unwrap(),
            "ravi.k@okexample"
        );
        assert!(
            normalise_upi("ravi@ok.example").is_err(),
            "handles have no dot"
        );
        assert_eq!(mask_upi("ravi.k@okexample"), "ra****@okexample");
        assert_eq!(
            normalise_account_number("1234 5678-9012").unwrap(),
            "123456789012"
        );
        assert!(normalise_account_number("12345678").is_err());
        assert!(normalise_account_number("12345678901234567890").is_err());
        assert!(normalise_account_number("1234567890O").is_err());
        assert_eq!(mask_account("123456789012"), "XXXXXXXX9012");
    }

    #[test]
    fn misc_normalisers() {
        assert_eq!(
            normalise_invoice_ref("inv/2026-001").as_deref(),
            Some("INV2026001")
        );
        assert_eq!(normalise_invoice_ref("--"), None);
        assert_eq!(
            mask_reference("UTR998877665544").as_deref(),
            Some("XXXXXXXXXXX5544")
        );
        assert_eq!(normalise_phone("98765 43210").unwrap(), "+919876543210");
        assert_eq!(
            normalise_phone("+44 20 7946 0000").unwrap(),
            "+442079460000"
        );
        assert!(normalise_phone("call me").is_err());
        assert_eq!(normalise_vendor_code(" sup-001 ").unwrap(), "SUP-001");
        assert_eq!(
            name_key("Acme Steel Pvt. Ltd."),
            name_key("ACME STEEL PRIVATE LIMITED")
        );
        assert_ne!(name_key("Acme Steel"), name_key("Acme Steels"));
        assert_eq!(parse_amount_minor("2,45,000.50"), Some(24_500_050));
        assert_eq!(parse_amount_minor("1000"), Some(100_000));
        assert_eq!(parse_amount_minor("1.234"), None);
        assert_eq!(parse_amount_minor("0"), None);
    }
}
