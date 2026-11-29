//! Application-level protection of sensitive financial identifiers (bank account numbers, UPI IDs).
//!
//! Design (P-003 / OD-07, decision D-045):
//! - **Encryption:** AES-256-GCM. A fresh random 96-bit nonce from the OS CSPRNG for every
//!   encryption. Each ciphertext records the version of the key that sealed it, so keys can rotate
//!   (old versions stay configured for decryption). Associated authenticated data (AAD) binds the
//!   ciphertext to its business, vendor, payment-method row and method type, so a ciphertext moved
//!   to another row or tenant fails authentication.
//! - **Fingerprints:** HMAC-SHA-256 with a SEPARATE key. A per-business subkey is derived first
//!   (`HMAC(fingerprint_key, "netra.fp.v1|business|" || business_id)`), so equal account numbers in
//!   two businesses do not produce comparable fingerprints. Never a plain hash.
//! - **Keys** come from the environment in development (`NETRA_FIELD_ENCRYPTION_KEYS`,
//!   `NETRA_FINGERPRINT_KEY`); they are never stored in the database or logged. A cloud KMS is a
//!   production deployment requirement (OD-07).
//! - Plaintext and key material are never formatted by `Debug`, and nothing here logs.

use std::fmt;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

/// 32 bytes of key material. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyMaterial([u8; 32]);

impl KeyMaterial {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Parse 64 hexadecimal characters.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim();
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
            let s = std::str::from_utf8(chunk).ok()?;
            out[i] = u8::from_str_radix(s, 16).ok()?;
        }
        Some(Self(out))
    }

    /// Random key (tests and local development helpers only; production keys come from a KMS).
    pub fn random() -> Result<Self, VaultError> {
        let mut out = [0u8; 32];
        getrandom::fill(&mut out).map_err(|_| VaultError::Random)?;
        Ok(Self(out))
    }

    fn is_weak(&self) -> bool {
        self.0.iter().all(|b| *b == self.0[0])
    }
}

impl fmt::Debug for KeyMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyMaterial([REDACTED])")
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VaultError {
    #[error("no encryption key with version {0} is configured")]
    UnknownKeyVersion(u16),
    #[error("ciphertext failed authentication (wrong key, wrong associated data or tampering)")]
    Decrypt,
    #[error("encryption failed")]
    Encrypt,
    #[error("the operating system random number generator failed")]
    Random,
    #[error("invalid key configuration: {0}")]
    InvalidKeys(&'static str),
}

/// A sealed value as stored in the database.
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed {
    pub ciphertext: Vec<u8>,
    pub nonce: [u8; 12],
    pub key_version: u16,
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Sealed {{ key_version: {}, len: {} }}",
            self.key_version,
            self.ciphertext.len()
        )
    }
}

/// Decrypted plaintext. Not `Debug`/`Display`; zeroed on drop (best effort).
pub struct Plaintext(Vec<u8>);

impl Plaintext {
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Plaintext {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.0.zeroize();
    }
}

/// Holds the encryption keys (by version) and the fingerprint key.
pub struct FieldVault {
    encryption_keys: Vec<(u16, KeyMaterial)>,
    active_version: u16,
    fingerprint_key: KeyMaterial,
    fingerprint_version: u16,
}

impl fmt::Debug for FieldVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldVault")
            .field("active_version", &self.active_version)
            .field("fingerprint_version", &self.fingerprint_version)
            .finish_non_exhaustive()
    }
}

impl FieldVault {
    pub fn new(
        encryption_keys: Vec<(u16, KeyMaterial)>,
        active_version: u16,
        fingerprint_key: KeyMaterial,
        fingerprint_version: u16,
    ) -> Result<Self, VaultError> {
        if encryption_keys.is_empty() {
            return Err(VaultError::InvalidKeys("no encryption key"));
        }
        if active_version == 0 || fingerprint_version == 0 {
            return Err(VaultError::InvalidKeys("key versions start at 1"));
        }
        if !encryption_keys.iter().any(|(v, _)| *v == active_version) {
            return Err(VaultError::InvalidKeys(
                "the active encryption key version is not configured",
            ));
        }
        let mut versions: Vec<u16> = encryption_keys.iter().map(|(v, _)| *v).collect();
        versions.sort_unstable();
        versions.dedup();
        if versions.len() != encryption_keys.len() {
            return Err(VaultError::InvalidKeys("duplicate encryption key version"));
        }
        if encryption_keys.iter().any(|(_, k)| k.is_weak()) || fingerprint_key.is_weak() {
            return Err(VaultError::InvalidKeys("a key is trivially weak"));
        }
        if encryption_keys.iter().any(|(_, k)| *k == fingerprint_key) {
            return Err(VaultError::InvalidKeys(
                "the fingerprint key must differ from every encryption key",
            ));
        }
        Ok(Self {
            encryption_keys,
            active_version,
            fingerprint_key,
            fingerprint_version,
        })
    }

    /// Fresh random keys (integration tests and the local demo only).
    pub fn ephemeral() -> Result<Self, VaultError> {
        Self::new(
            vec![(1, KeyMaterial::random()?)],
            1,
            KeyMaterial::random()?,
            1,
        )
    }

    pub fn active_version(&self) -> u16 {
        self.active_version
    }

    pub fn fingerprint_version(&self) -> u16 {
        self.fingerprint_version
    }

    fn key(&self, version: u16) -> Result<&KeyMaterial, VaultError> {
        self.encryption_keys
            .iter()
            .find(|(v, _)| *v == version)
            .map(|(_, k)| k)
            .ok_or(VaultError::UnknownKeyVersion(version))
    }

    /// Encrypt with the active key and a fresh random nonce.
    pub fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Sealed, VaultError> {
        let key = self.key(self.active_version)?;
        let cipher =
            Aes256Gcm::new_from_slice(&key.0).map_err(|_| VaultError::InvalidKeys("key length"))?;
        let mut nonce = [0u8; 12];
        getrandom::fill(&mut nonce).map_err(|_| VaultError::Random)?;
        let ciphertext = cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| VaultError::Encrypt)?;
        Ok(Sealed {
            ciphertext,
            nonce,
            key_version: self.active_version,
        })
    }

    /// Decrypt and authenticate (ciphertext, nonce and AAD). Internal flows only; never returned
    /// to API clients.
    pub fn open(&self, sealed: &Sealed, aad: &[u8]) -> Result<Plaintext, VaultError> {
        let key = self.key(sealed.key_version)?;
        let cipher =
            Aes256Gcm::new_from_slice(&key.0).map_err(|_| VaultError::InvalidKeys("key length"))?;
        cipher
            .decrypt(
                &Nonce::from(sealed.nonce),
                Payload {
                    msg: &sealed.ciphertext,
                    aad,
                },
            )
            .map(Plaintext)
            .map_err(|_| VaultError::Decrypt)
    }

    /// Keyed, per-business fingerprint of a NORMALISED identifier. `kind` separates domains
    /// (`bank_account`, `upi`) so an account number and a UPI ID never collide.
    pub fn fingerprint(&self, business_id: Uuid, kind: &str, normalized: &str) -> [u8; 32] {
        let subkey = hmac(
            &self.fingerprint_key.0,
            &[b"netra.fp.v1|business|", business_id.as_bytes()],
        );
        hmac(&subkey, &[kind.as_bytes(), b"|", normalized.as_bytes()])
    }
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    // HMAC accepts keys of any length, so this cannot fail.
    let mut mac =
        <HmacSha256 as hmac::KeyInit>::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().into()
}

impl TryFrom<&crate::config::FieldEncryptionConfig> for FieldVault {
    type Error = VaultError;

    fn try_from(cfg: &crate::config::FieldEncryptionConfig) -> Result<Self, VaultError> {
        let fingerprint_key = cfg
            .fingerprint_key
            .clone()
            .ok_or(VaultError::InvalidKeys("no fingerprint key"))?;
        Self::new(
            cfg.encryption_keys.clone(),
            cfg.active_version,
            fingerprint_key,
            cfg.fingerprint_version,
        )
    }
}

/// AAD for a vendor payment method: binds the ciphertext to its tenant, vendor, row and type.
pub fn payment_method_aad(
    business_id: Uuid,
    vendor_id: Uuid,
    payment_method_id: Uuid,
    method_type: &str,
) -> Vec<u8> {
    format!("netra.vpm.v1|{business_id}|{vendor_id}|{payment_method_id}|{method_type}").into_bytes()
}

/// Constant-time equality for fingerprints.
pub fn fingerprints_equal(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> FieldVault {
        FieldVault::ephemeral().unwrap()
    }

    #[test]
    fn round_trip_with_matching_aad() {
        let v = vault();
        let aad = payment_method_aad(Uuid::nil(), Uuid::max(), Uuid::nil(), "bank_account");
        let sealed = v.seal(b"123456789012", &aad).unwrap();
        assert_ne!(sealed.ciphertext.as_slice(), b"123456789012");
        assert_eq!(sealed.ciphertext.len(), 12 + 16, "ciphertext + 128-bit tag");
        assert_eq!(v.open(&sealed, &aad).unwrap().expose(), b"123456789012");
    }

    #[test]
    fn wrong_aad_wrong_key_and_tampering_fail_closed() {
        let v = vault();
        let aad = payment_method_aad(Uuid::nil(), Uuid::nil(), Uuid::nil(), "bank_account");
        let sealed = v.seal(b"123456789012", &aad).unwrap();
        let other_row = payment_method_aad(Uuid::nil(), Uuid::nil(), Uuid::max(), "bank_account");
        assert_eq!(v.open(&sealed, &other_row).err(), Some(VaultError::Decrypt));
        let other_type = payment_method_aad(Uuid::nil(), Uuid::nil(), Uuid::nil(), "upi");
        assert_eq!(
            v.open(&sealed, &other_type).err(),
            Some(VaultError::Decrypt)
        );
        assert_eq!(vault().open(&sealed, &aad).err(), Some(VaultError::Decrypt));
        let mut tampered = sealed.clone();
        tampered.ciphertext[0] ^= 1;
        assert_eq!(v.open(&tampered, &aad).err(), Some(VaultError::Decrypt));
        let mut unknown = sealed;
        unknown.key_version = 9;
        assert_eq!(
            v.open(&unknown, &aad).err(),
            Some(VaultError::UnknownKeyVersion(9))
        );
    }

    #[test]
    fn nonces_are_unique() {
        let v = vault();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..2000 {
            assert!(seen.insert(v.seal(b"x", b"aad").unwrap().nonce));
        }
    }

    #[test]
    fn key_rotation_keeps_old_ciphertexts_readable() {
        let old = KeyMaterial::random().unwrap();
        let new = KeyMaterial::random().unwrap();
        let fp = KeyMaterial::random().unwrap();
        let v1 = FieldVault::new(vec![(1, old.clone())], 1, fp.clone(), 1).unwrap();
        let sealed = v1.seal(b"secret", b"a").unwrap();
        let v2 = FieldVault::new(vec![(1, old), (2, new)], 2, fp, 1).unwrap();
        assert_eq!(v2.open(&sealed, b"a").unwrap().expose(), b"secret");
        assert_eq!(v2.seal(b"secret", b"a").unwrap().key_version, 2);
    }

    #[test]
    fn fingerprints_are_stable_keyed_and_tenant_separated() {
        let v = vault();
        let (b1, b2) = (Uuid::now_v7(), Uuid::now_v7());
        let f = v.fingerprint(b1, "bank_account", "123456789012");
        assert_eq!(f, v.fingerprint(b1, "bank_account", "123456789012"));
        assert_ne!(f, v.fingerprint(b1, "bank_account", "123456789013"));
        assert_ne!(f, v.fingerprint(b1, "upi", "123456789012"));
        assert_ne!(f, v.fingerprint(b2, "bank_account", "123456789012"));
        assert_ne!(f, vault().fingerprint(b1, "bank_account", "123456789012"));
        use sha2::Digest;
        let plain: [u8; 32] = sha2::Sha256::digest(b"123456789012").into();
        assert_ne!(f, plain, "never an unkeyed hash");
        assert!(fingerprints_equal(&f, &f));
        assert!(!fingerprints_equal(&f, &plain));
    }

    #[test]
    fn invalid_key_configurations_are_rejected() {
        let k = KeyMaterial::random().unwrap();
        assert!(FieldVault::new(vec![(1, k.clone())], 1, k.clone(), 1).is_err());
        assert!(
            FieldVault::new(vec![(1, k.clone())], 2, KeyMaterial::random().unwrap(), 1).is_err()
        );
        assert!(
            FieldVault::new(
                vec![(1, KeyMaterial::from_bytes([7; 32]))],
                1,
                KeyMaterial::random().unwrap(),
                1
            )
            .is_err()
        );
        assert!(FieldVault::new(vec![], 1, k, 1).is_err());
        assert!(KeyMaterial::from_hex("zz").is_none());
        assert!(KeyMaterial::from_hex(&"ab".repeat(32)).is_some());
        assert_eq!(
            format!("{:?}", KeyMaterial::from_bytes([1; 32])),
            "KeyMaterial([REDACTED])"
        );
    }
}
