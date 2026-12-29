//! Encryption of secrets that the site must read again, such as the signing
//! key of a webhook. Passwords and tokens that are only compared are hashed
//! instead; use this only when the plain value is needed.

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::STANDARD};

const NONCE_LEN: usize = 12;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SecretError {
    #[error("SECRET_KEY is not set")]
    Missing,
    #[error(
        "SECRET_KEY must be 32 random bytes written in base64, for example from `openssl rand -base64 32`"
    )]
    Invalid,
    #[error(
        "the secret could not be decrypted: the key or the purpose is not the one it was made with"
    )]
    Open,
    #[error("the secret could not be encrypted")]
    Seal,
}

/// The key from the `SECRET_KEY` setting. It is never shown in `Debug`.
#[derive(Clone)]
pub struct SecretKey([u8; 32]);

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(..)")
    }
}

impl SecretKey {
    /// Reads 32 bytes written in base64.
    pub fn parse(text: &str) -> Result<Self, SecretError> {
        let bytes = STANDARD
            .decode(text.trim())
            .map_err(|_| SecretError::Invalid)?;
        let key = <[u8; 32]>::try_from(bytes).map_err(|_| SecretError::Invalid)?;
        Ok(Self(key))
    }

    /// Reads `SECRET_KEY`. `Ok(None)` when it is not set or empty.
    pub fn from_env() -> Result<Option<Self>, SecretError> {
        match std::env::var("SECRET_KEY") {
            Ok(text) if !text.trim().is_empty() => Self::parse(&text).map(Some),
            _ => Ok(None),
        }
    }

    /// Encrypts `plain`. The `purpose` (such as `webhook`) is bound to the
    /// result, so a secret saved for one use cannot be read as another. The
    /// result is the nonce followed by the ciphertext.
    pub fn seal(&self, purpose: &str, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
        let nonce: [u8; NONCE_LEN] = rand::random();
        let payload = Payload {
            msg: plain,
            aad: purpose.as_bytes(),
        };
        let encrypted = self
            .cipher()?
            .encrypt(&Nonce::from(nonce), payload)
            .map_err(|_| SecretError::Seal)?;
        let mut sealed = nonce.to_vec();
        sealed.extend(encrypted);
        Ok(sealed)
    }

    /// The reverse of [`seal`](Self::seal). Fails for another key or purpose,
    /// and for anything that was changed.
    pub fn open(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
        let (nonce, encrypted) = sealed
            .split_at_checked(NONCE_LEN)
            .ok_or(SecretError::Open)?;
        let nonce = <[u8; NONCE_LEN]>::try_from(nonce).map_err(|_| SecretError::Open)?;
        let payload = Payload {
            msg: encrypted,
            aad: purpose.as_bytes(),
        };
        self.cipher()?
            .decrypt(&Nonce::from(nonce), payload)
            .map_err(|_| SecretError::Open)
    }

    fn cipher(&self) -> Result<Aes256Gcm, SecretError> {
        Aes256Gcm::new_from_slice(&self.0).map_err(|_| SecretError::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> SecretKey {
        SecretKey([byte; 32])
    }

    #[test]
    fn a_sealed_secret_opens_again() {
        let sealed = key(1).seal("webhook", b"whsec_abc").unwrap();
        assert_eq!(key(1).open("webhook", &sealed).unwrap(), b"whsec_abc");
    }

    #[test]
    fn the_same_secret_is_sealed_differently_each_time() {
        assert_ne!(
            key(1).seal("webhook", b"x").unwrap(),
            key(1).seal("webhook", b"x").unwrap()
        );
    }

    #[test]
    fn another_key_or_purpose_cannot_open_it() {
        let sealed = key(1).seal("webhook", b"x").unwrap();
        assert_eq!(key(2).open("webhook", &sealed), Err(SecretError::Open));
        assert_eq!(key(1).open("oidc", &sealed), Err(SecretError::Open));
    }

    #[test]
    fn changed_or_short_data_is_refused() {
        let mut sealed = key(1).seal("webhook", b"x").unwrap();
        assert_eq!(key(1).open("webhook", &sealed[..5]), Err(SecretError::Open));
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert_eq!(key(1).open("webhook", &sealed), Err(SecretError::Open));
    }

    #[test]
    fn the_key_must_be_32_bytes_of_base64() {
        let good = STANDARD.encode([7u8; 32]);
        assert!(SecretKey::parse(&format!(" {good}\n")).is_ok());
        for bad in ["", "not base64!", &STANDARD.encode([7u8; 16])] {
            assert_eq!(SecretKey::parse(bad).err(), Some(SecretError::Invalid));
        }
    }

    #[test]
    fn the_key_is_not_printed() {
        assert_eq!(format!("{:?}", key(9)), "SecretKey(..)");
    }
}
