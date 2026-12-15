//! Cryptography: master key, derived keys per purpose, encryption of secrets,
//! password hashes and random values.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

/// Reads the master key or creates it on first start (readable only by the service).
pub fn load_or_create_key(path: &Path) -> std::io::Result<[u8; 32]> {
    if path.exists() {
        let bytes = std::fs::read(path)?;
        return bytes.try_into().map_err(|_| std::io::Error::other("secret.key hat nicht genau 32 Byte"));
    }
    let key: [u8; 32] = random_bytes();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&key)?;
    file.sync_all()?;
    tracing::info!("New master key created: {}", path.display());
    Ok(key)
}

/// Separate keys per purpose, derived from the master key.
pub struct Keys {
    encryption: [u8; 32],
    recovery: [u8; 32],
}

impl Keys {
    pub fn derive(master: &[u8; 32]) -> Self {
        Self { encryption: hmac(master, b"bt/encryption/v1"), recovery: hmac(master, b"bt/recovery-codes/v1") }
    }

    /// XChaCha20-Poly1305 with random nonce; `aad` binds the secret to its purpose and its account.
    pub fn encrypt(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&self.encryption));
        let nonce: [u8; 24] = random_bytes();
        let sealed = cipher
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain, aad: aad.as_bytes() })
            .expect("encryption does not fail with a valid key");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        out
    }

    pub fn decrypt(&self, aad: &str, blob: &[u8]) -> Option<Vec<u8>> {
        if blob.len() < 24 {
            return None;
        }
        let (nonce, sealed) = blob.split_at(24);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&self.encryption));
        cipher.decrypt(XNonce::from_slice(nonce), Payload { msg: sealed, aad: aad.as_bytes() }).ok()
    }

    /// Recovery codes are stored only as HMAC.
    pub fn recovery_hash(&self, code: &str) -> String {
        let normalized: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
        HEXLOWER.encode(&hmac(&self.recovery, normalized.as_bytes()))
    }
}

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("operating system random source unavailable");
    buf
}

/// 256 bits, URL-safe: for sessions and CSRF protection.
pub fn random_token() -> String {
    BASE64URL_NOPAD.encode(&random_bytes::<32>())
}

pub fn sha256_hex(data: &[u8]) -> String {
    HEXLOWER.encode(&Sha256::digest(data))
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// Characters that cannot be confused (no 0/O, 1/l/I).
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";

fn random_string(len: usize, alphabet: &[u8]) -> String {
    let mut out = String::with_capacity(len);
    // Reject instead of modulo so that all characters are equally likely.
    let limit = 256 - (256 % alphabet.len());
    while out.len() < len {
        for byte in random_bytes::<32>() {
            if (byte as usize) < limit && out.len() < len {
                out.push(alphabet[byte as usize % alphabet.len()] as char);
            }
        }
    }
    out
}

/// One-time password for new accounts and resets: 18 characters, about 105 bits.
pub fn random_password() -> String {
    random_string(18, ALPHABET)
}

/// One-time code for typing (setup, agent enrolment).
pub fn random_code(len: usize) -> String {
    random_string(len, b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789")
}

/// Recovery code in the format XXXX-XXXX-XX.
pub fn random_recovery_code() -> String {
    let raw = random_string(10, b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789");
    format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..10])
}

fn argon2() -> Argon2<'static> {
    // OWASP recommendation for Argon2id: 19 MiB, 2 iterations, 1 thread.
    let params = Params::new(19 * 1024, 2, 1, None).expect("valid Argon2 parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).expect("16 bytes are a valid salt");
    argon2().hash_password(password.as_bytes(), &salt).expect("Argon2 with valid parameters").to_string()
}

/// At most as many concurrent Argon2 runs as cores (at least 2): each takes 19 MiB and one thread.
fn hashing() -> Arc<tokio::sync::Semaphore> {
    static GATE: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| {
        Arc::new(tokio::sync::Semaphore::new(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).max(2)))
    })
    .clone()
}

/// Runs `job` in the background with a limit. The permit moves into the thread so that an
/// aborted request does not release it while Argon2 is still computing.
async fn limited<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T, tokio::task::JoinError> {
    let permit = hashing().acquire_owned().await.expect("the limit is never closed");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
}

pub async fn verify_password_limited(hash: String, password: String) -> Result<bool, tokio::task::JoinError> {
    limited(move || verify_password(&hash, &password)).await
}

pub async fn hash_password_limited(password: String) -> Result<String, tokio::task::JoinError> {
    limited(move || hash_password(&password)).await
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .map(|parsed| argon2().verify_password(password.as_bytes(), &parsed).is_ok())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encryption_roundtrip_and_binding() {
        let keys = Keys::derive(&[7u8; 32]);
        let blob = keys.encrypt("totp:1", b"geheim");
        assert_eq!(keys.decrypt("totp:1", &blob).as_deref(), Some(&b"geheim"[..]));
        assert_eq!(keys.decrypt("totp:2", &blob), None, "another account must not decrypt");
    }

    #[test]
    fn password_hash_roundtrip() {
        let hash = hash_password("ein langes Passwort");
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password(&hash, "ein langes Passwort"));
        assert!(!verify_password(&hash, "falsch"));
    }

    #[test]
    fn recovery_hash_ignores_format() {
        let keys = Keys::derive(&[1u8; 32]);
        assert_eq!(keys.recovery_hash("ABCD-EFGH-JK"), keys.recovery_hash("abcdefghjk"));
    }

    #[test]
    fn random_values_have_expected_shape() {
        assert_eq!(random_password().len(), 18);
        let code = random_recovery_code();
        assert_eq!(code.len(), 12);
        assert_eq!(code.matches('-').count(), 2);
    }
}
