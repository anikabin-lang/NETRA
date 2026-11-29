//! Input validation and normalisation for identity data.

use crate::error::FieldError;
use crate::modules::auth::password::{MAX_PASSWORD_CHARS, MIN_PASSWORD_CHARS};

pub const MAX_EMAIL_CHARS: usize = 254;
pub const MAX_NAME_CHARS: usize = 100;

/// Trim and lowercase an email, then apply a deliberately simple structural
/// check (one `@`, non-empty local part, dotted domain, no whitespace or
/// control characters). Deliverability is not verified (email verification is
/// deferred).
pub fn normalise_email(raw: &str) -> Result<String, FieldError> {
    let email = raw.trim().to_lowercase();
    let invalid = || FieldError::new("email", "invalid_format", "Enter a valid email address.");
    if email.is_empty() || email.chars().count() > MAX_EMAIL_CHARS {
        return Err(invalid());
    }
    if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid());
    };
    let domain_ok = domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && domain
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    if local.is_empty() || local.len() > 64 || !domain_ok {
        return Err(invalid());
    }
    Ok(email)
}

/// Person name: trimmed, 1–100 characters, no control characters.
pub fn validate_name(raw: &str) -> Result<String, FieldError> {
    let name = raw.trim();
    let n = name.chars().count();
    if n == 0 || n > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(FieldError::new(
            "name",
            "invalid_length",
            format!("Name must be 1 to {MAX_NAME_CHARS} characters."),
        ));
    }
    Ok(name.to_owned())
}

/// New-password policy (NIST SP 800-63B style): length only, no composition
/// rules. Spaces are allowed so passphrases work.
pub fn validate_new_password(password: &str, email: &str) -> Result<(), FieldError> {
    let n = password.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&n) {
        return Err(FieldError::new(
            "password",
            "invalid_length",
            format!("Password must be {MIN_PASSWORD_CHARS} to {MAX_PASSWORD_CHARS} characters."),
        ));
    }
    if password.chars().any(char::is_control) {
        return Err(FieldError::new(
            "password",
            "invalid_characters",
            "Password must not contain control characters.",
        ));
    }
    if password.trim().eq_ignore_ascii_case(email) {
        return Err(FieldError::new(
            "password",
            "too_similar",
            "Password must not be your email address.",
        ));
    }
    Ok(())
}

/// Business name: trimmed, 2–200 characters, no control characters.
pub fn validate_business_name(raw: &str) -> Result<String, FieldError> {
    let name = raw.trim();
    let n = name.chars().count();
    if !(2..=200).contains(&n) || name.chars().any(char::is_control) {
        return Err(FieldError::new(
            "business_name",
            "invalid_length",
            "Business name must be 2 to 200 characters.",
        ));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_valid_emails() {
        assert_eq!(
            normalise_email("  Priya.Nair@Kaveri.Example ").unwrap(),
            "priya.nair@kaveri.example"
        );
    }

    #[test]
    fn rejects_invalid_emails() {
        for bad in [
            "",
            "no-at-sign",
            "a@b",
            "@kaveri.example",
            "a@@b.example",
            "a b@c.example",
            "a@.example",
            "a@example.",
            "a@ex..ample",
        ] {
            assert!(normalise_email(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn validates_names() {
        assert_eq!(validate_name("  Priya Nair ").unwrap(), "Priya Nair");
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"x".repeat(101)).is_err());
        assert!(validate_name("bad\u{0007}name").is_err());
    }

    #[test]
    fn password_policy_is_length_based() {
        assert!(validate_new_password("short", "a@b.example").is_err());
        assert!(validate_new_password(&"x".repeat(129), "a@b.example").is_err());
        assert!(validate_new_password("correct horse battery", "a@b.example").is_ok());
        assert!(validate_new_password("priya@kaveri.example", "priya@kaveri.example").is_err());
    }

    #[test]
    fn validates_business_names() {
        assert_eq!(
            validate_business_name(" Kaveri Precision Works ").unwrap(),
            "Kaveri Precision Works"
        );
        assert!(validate_business_name("K").is_err());
    }
}
