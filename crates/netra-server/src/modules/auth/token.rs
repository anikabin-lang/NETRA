//! Opaque secret tokens (sessions, invitations) and CSRF tokens.
//!
//! - Tokens are 32 bytes from the OS CSPRNG (`getrandom`), hex-encoded (64 chars).
//! - Only `SHA-256(token)` is stored. A fast hash is appropriate because the
//!   input has 256 bits of entropy, so it cannot be brute-forced.
//! - The CSRF token is derived as `SHA-256("netra-csrf-v1:" || session_token)`.
//!   Only someone holding the HttpOnly session cookie can compute it, so it is
//!   never stored (HMAC-style synchronizer token).

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub const TOKEN_BYTES: usize = 32;
const CSRF_DOMAIN: &[u8] = b"netra-csrf-v1:";

#[derive(Debug, thiserror::Error)]
#[error("operating system random number generator unavailable")]
pub struct RandomError;

/// A freshly generated secret token. `Debug` is redacted.
pub struct SecretToken(String);

impl SecretToken {
    pub fn generate() -> Result<Self, RandomError> {
        let mut bytes = [0u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| RandomError)?;
        Ok(Self(hex(&bytes)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn hash(&self) -> [u8; 32] {
        hash_token(&self.0)
    }
}

impl std::fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretToken([REDACTED])")
    }
}

/// SHA-256 of a presented token, for lookup.
pub fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Accept only well-formed tokens (64 lowercase hex chars) before hashing them.
pub fn is_well_formed(token: &str) -> bool {
    token.len() == TOKEN_BYTES * 2
        && token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// CSRF token bound to a session token.
pub fn csrf_token_for(session_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(CSRF_DOMAIN);
    hasher.update(session_token.as_bytes());
    hex(&hasher.finalize())
}

/// Constant-time CSRF comparison.
pub fn csrf_matches(session_token: &str, presented: &str) -> bool {
    let expected = csrf_token_for(session_token);
    expected.len() == presented.len() && bool::from(expected.as_bytes().ct_eq(presented.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_well_formed_and_redacted() {
        let a = SecretToken::generate().unwrap();
        let b = SecretToken::generate().unwrap();
        assert_ne!(a.as_str(), b.as_str());
        assert!(is_well_formed(a.as_str()));
        assert!(!format!("{a:?}").contains(a.as_str()));
        assert_eq!(a.hash(), hash_token(a.as_str()));
    }

    #[test]
    fn rejects_malformed_tokens() {
        assert!(!is_well_formed(""));
        assert!(!is_well_formed("ABCDEF"));
        assert!(!is_well_formed(&"g".repeat(64)));
        assert!(!is_well_formed(&"a".repeat(63)));
    }

    #[test]
    fn csrf_token_is_bound_to_the_session() {
        let s1 = SecretToken::generate().unwrap();
        let s2 = SecretToken::generate().unwrap();
        let csrf = csrf_token_for(s1.as_str());
        assert!(csrf_matches(s1.as_str(), &csrf));
        assert!(!csrf_matches(s2.as_str(), &csrf));
        assert!(!csrf_matches(s1.as_str(), ""));
        assert_ne!(csrf, s1.as_str());
    }

    #[test]
    fn hex_encodes() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
    }
}
