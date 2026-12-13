use std::collections::BTreeMap;

use poph_types::{IntegrationId, OrgId, Secret};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::hmac::{HMAC_SHA256, Key as HmacKey, sign as hmac_sign};
use ring::rand::{SecureRandom, SystemRandom};

pub const KEY_VAR: &str = "POPH_CIPHER_KEY";

const SAL: &[u8] = b"poph/integracao/segredos/v1";
const INFO: &[u8] = b"aes-256-gcm";
const WEBHOOK_SAL: &[u8] = b"poph/evolution/webhook/v1";
const WEBHOOK_INFO: &[u8] = b"hmac-sha256";
const NONCE_LEN: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CipherFailure {
    MissingKey,
    InvalidBlob,
    CannotDecipher,
}

impl std::fmt::Display for CipherFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingKey => write!(f, "`{KEY_VAR}` is not defined in this process"),
            Self::InvalidBlob => write!(f, "the stored secret does not have the expected format"),
            Self::CannotDecipher => write!(
                f,
                "the stored secret does not open with the current key (`{KEY_VAR}` changed?)"
            ),
        }
    }
}

impl std::error::Error for CipherFailure {}

struct TrintaEDois;

impl KeyType for TrintaEDois {
    fn len(&self) -> usize {
        32
    }
}

#[derive(Clone)]
pub struct CipherKey {
    key: LessSafeKey,
    webhook_hmac_key: [u8; 32],
}

impl std::fmt::Debug for CipherKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChaveDeCifra(…)")
    }
}

impl CipherKey {
    pub fn derive(value: &str) -> Result<Self, CipherFailure> {
        if value.trim().is_empty() {
            return Err(CipherFailure::MissingKey);
        }
        let salt = Salt::new(HKDF_SHA256, SAL);
        let prk = salt.extract(value.as_bytes());
        let okm = prk
            .expand(&[INFO], TrintaEDois)
            .map_err(|_| CipherFailure::MissingKey)?;
        let mut bytes = [0u8; 32];
        okm.fill(&mut bytes)
            .map_err(|_| CipherFailure::MissingKey)?;
        let without_key =
            UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| CipherFailure::MissingKey)?;
        let webhook_salt = Salt::new(HKDF_SHA256, WEBHOOK_SAL);
        let webhook_prk = webhook_salt.extract(value.as_bytes());
        let webhook_okm = webhook_prk
            .expand(&[WEBHOOK_INFO], TrintaEDois)
            .map_err(|_| CipherFailure::MissingKey)?;
        let mut webhook_hmac_key = [0u8; 32];
        webhook_okm
            .fill(&mut webhook_hmac_key)
            .map_err(|_| CipherFailure::MissingKey)?;
        Ok(Self {
            key: LessSafeKey::new(without_key),
            webhook_hmac_key,
        })
    }

    pub fn webhook_secret(&self, org: OrgId, integration: IntegrationId) -> Secret {
        let message = format!("{}\0{}", org, integration);
        let key = HmacKey::new(HMAC_SHA256, &self.webhook_hmac_key);
        let signature = hmac_sign(&key, message.as_bytes());
        let mut hex = String::with_capacity(64);
        for byte in signature.as_ref() {
            hex.push_str(&format!("{byte:02x}"));
        }
        Secret::new(hex)
    }

    pub fn from_environment() -> Option<Self> {
        let value = std::env::var(KEY_VAR).ok()?;
        match Self::derive(&value) {
            Ok(key) => Some(key),
            Err(failure) => {
                tracing::warn!("failure" = %failure, "cipher key ignored: integration secrets cannot be written");
                None
            }
        }
    }

    pub fn cifrar(&self, secrets: &BTreeMap<String, String>) -> Result<Vec<u8>, CipherFailure> {
        let claro = serde_json::to_vec(secrets).map_err(|_| CipherFailure::CannotDecipher)?;
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce_bytes)
            .map_err(|_| CipherFailure::CannotDecipher)?;
        let mut em_buffer = claro;
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce_bytes),
                Aad::empty(),
                &mut em_buffer,
            )
            .map_err(|_| CipherFailure::CannotDecipher)?;
        let mut blob = Vec::with_capacity(NONCE_LEN + em_buffer.len());
        blob.extend_from_slice(&nonce_bytes);
        blob.extend_from_slice(&em_buffer);
        Ok(blob)
    }

    pub fn decifrar(&self, blob: &[u8]) -> Result<BTreeMap<String, String>, CipherFailure> {
        if blob.len() <= NONCE_LEN {
            return Err(CipherFailure::InvalidBlob);
        }
        let (nonce_bytes, cifrado) = blob.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce_bytes
            .try_into()
            .map_err(|_| CipherFailure::InvalidBlob)?;
        let mut em_buffer = cifrado.to_vec();
        let claro = self
            .key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut em_buffer,
            )
            .map_err(|_| CipherFailure::CannotDecipher)?;
        serde_json::from_slice(claro).map_err(|_| CipherFailure::InvalidBlob)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn cipher_round_trip_keeps_map_without_plaintext() {
        let key = CipherKey::derive("test-key-of-hr44c").expect("chave");
        let original = map(&[("token", "SECRET-THAT-CANNOT-LEAK")]);
        let blob = key.cifrar(&original).expect("cipher");
        assert!(
            !String::from_utf8_lossy(&blob).contains("SECRET-THAT-CANNOT-LEAK"),
            "the blob may not contain the clear text"
        );
        assert_eq!(key.decifrar(&blob).expect("decifra"), original);
    }

    #[test]
    fn nonce_differs_per_write() {
        let key = CipherKey::derive("test-key-of-hr44c").expect("chave");
        let secrets = map(&[("token", "same-value")]);
        let um = key.cifrar(&secrets).expect("first");
        let two = key.cifrar(&secrets).expect("second");
        assert_ne!(um, two, "two equal blobs would reveal a repeated value");
        assert_eq!(key.decifrar(&um).unwrap(), key.decifrar(&two).unwrap());
    }

    #[test]
    fn other_key_cannot_open() {
        let um = CipherKey::derive("key-one").expect("chave");
        let other = CipherKey::derive("key-two").expect("chave");
        let blob = um.cifrar(&map(&[("token", "x")])).expect("cipher");
        assert_eq!(other.decifrar(&blob), Err(CipherFailure::CannotDecipher));
    }

    #[test]
    fn empty_key_and_short_blob_are_refused() {
        assert!(matches!(
            CipherKey::derive("   "),
            Err(CipherFailure::MissingKey)
        ));
        let key = CipherKey::derive("chave").expect("chave");
        assert_eq!(key.decifrar(&[0u8; 3]), Err(CipherFailure::InvalidBlob));
    }

    #[test]
    fn webhook_secret_is_deterministic_and_scoped() {
        let key = CipherKey::derive("test-key-of-hr44c").expect("chave");
        let org = OrgId::generate();
        let integration = IntegrationId::generate();
        let secret = key.webhook_secret(org, integration);
        let value = secret.expose().clone();
        assert_eq!(value.len(), 64);
        assert!(
            value
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(key.webhook_secret(org, integration).expose().clone(), value);
        assert_ne!(
            key.webhook_secret(OrgId::generate(), integration)
                .expose()
                .clone(),
            value
        );
        assert_ne!(
            key.webhook_secret(org, IntegrationId::generate())
                .expose()
                .clone(),
            value
        );
        let other = CipherKey::derive("other-key").expect("chave");
        assert_ne!(
            other.webhook_secret(org, integration).expose().clone(),
            value
        );
        assert!(!format!("{secret:?}").contains(&value));
    }

    #[test]
    fn debug_of_key_shows_nothing() {
        let key = CipherKey::derive("KEY-SENTINEL-123").expect("chave");
        assert!(!format!("{key:?}").contains("SENTINELA"));
    }
}
