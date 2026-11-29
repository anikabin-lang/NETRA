//! Argon2id password hashing (RustCrypto `argon2`; no custom cryptography).
//!
//! Parameters follow the OWASP Password Storage Cheat Sheet minimum for
//! Argon2id: m = 19 MiB, t = 2, p = 1. Hashes are PHC strings
//! (`$argon2id$v=19$m=19456,t=2,p=1$<salt>$<hash>`) with a random 16-byte salt.
//! Verification uses the parameters stored in each hash, so they can be raised
//! later without breaking existing accounts.
//!
//! Hashing is CPU- and memory-heavy, so the async helpers run on Tokio's
//! blocking pool. Passwords are never logged.

use std::sync::OnceLock;

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

pub const MIN_PASSWORD_CHARS: usize = 12;
pub const MAX_PASSWORD_CHARS: usize = 128;

const M_COST_KIB: u32 = 19 * 1024;
const T_COST: u32 = 2;
const P_COST: u32 = 1;

#[derive(Debug, thiserror::Error)]
#[error("password hashing failed")]
pub struct PasswordHashError;

fn argon2() -> Argon2<'static> {
    let params =
        Params::new(M_COST_KIB, T_COST, P_COST, None).expect("static Argon2 parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Hash a password into a PHC string. Blocking; prefer [`hash_password_async`].
pub fn hash_password(password: &str) -> Result<String, PasswordHashError> {
    argon2()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| PasswordHashError)
}

/// Verify a password against a stored PHC string. Malformed hashes never verify.
pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => argon2()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub async fn hash_password_async(password: String) -> Result<String, PasswordHashError> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|_| PasswordHashError)?
}

pub async fn verify_password_async(password: String, stored_hash: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password(&password, &stored_hash))
        .await
        .unwrap_or(false)
}

/// Run a verification of comparable cost when the account does not exist, so
/// response timing does not reveal whether an email is registered.
pub async fn verify_against_dummy(password: String) {
    static DUMMY: OnceLock<String> = OnceLock::new();
    let dummy = DUMMY
        .get_or_init(|| {
            hash_password("netra-timing-equaliser-not-a-real-password").unwrap_or_default()
        })
        .clone();
    let _ = verify_password_async(password, dummy).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_argon2id_with_expected_params_and_random_salt() {
        let a = hash_password("correct horse battery staple").unwrap();
        let b = hash_password("correct horse battery staple").unwrap();
        assert!(a.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{a}");
        assert_ne!(a, b, "salts must differ");
        assert!(!a.contains("correct horse"));
    }

    #[test]
    fn verifies_correct_password_and_rejects_wrong_or_malformed() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password("correct horse battery staple", &hash));
        assert!(!verify_password("correct horse battery stapler", &hash));
        assert!(!verify_password("anything", "not-a-phc-string"));
        assert!(!verify_password("anything", ""));
    }

    #[tokio::test]
    async fn async_helpers_round_trip() {
        let hash = hash_password_async("a-long-enough-password".into())
            .await
            .unwrap();
        assert!(verify_password_async("a-long-enough-password".into(), hash.clone()).await);
        assert!(!verify_password_async("wrong-password-123".into(), hash).await);
    }
}
