//! Passkeys per WebAuthn Level 2, without a third-party service.
//!
//! Registration: the browser creates a key pair in the authenticator (Windows Hello,
//! fingerprint, security key). Pakt checks origin, challenge and the domain and
//! stores only the public key (COSE). An attestation from the manufacturer is
//! not required (`attestation: none`).
//!
//! Login: the authenticator signs `authenticatorData || SHA-256(clientDataJSON)`.
//! Checked are signature, origin, challenge, domain, "user present", and for login without
//! password also "user verified" (PIN or biometrics), plus the counter against cloned keys.
//! Supported are ES256 (P-256) and RS256, which Windows Hello and common keys use.

use data_encoding::BASE64URL_NOPAD;
use sha2::{Digest, Sha256};

pub const ES256: i64 = -7;
pub const RS256: i64 = -257;

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_AT: u8 = 0x40;

pub fn b64(data: &[u8]) -> String {
    BASE64URL_NOPAD.encode(data)
}

pub fn unb64(value: &str) -> Option<Vec<u8>> {
    BASE64URL_NOPAD.decode(value.trim_end_matches('=').as_bytes()).ok()
}

// ---------------------------------------------------------------- CBOR (only what WebAuthn needs)

#[derive(Clone, Debug, PartialEq)]
pub enum Cbor {
    Int(i128),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Bool(bool),
    Null,
    Float,
}

impl Cbor {
    fn get(&self, key: &Cbor) -> Option<&Cbor> {
        match self {
            Cbor::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn int_key(&self, key: i128) -> Option<&Cbor> {
        self.get(&Cbor::Int(key))
    }

    fn text_key(&self, key: &str) -> Option<&Cbor> {
        self.get(&Cbor::Text(key.to_string()))
    }

    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Cbor::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    fn as_int(&self) -> Option<i128> {
        match self {
            Cbor::Int(value) => Some(*value),
            _ => None,
        }
    }
}

/// Reads a CBOR value and returns it together with the number of bytes consumed.
pub fn cbor_decode(data: &[u8]) -> Result<(Cbor, usize), &'static str> {
    decode_at(data, 0, 0)
}

fn read_len(data: &[u8], pos: usize, info: u8) -> Result<(u64, usize), &'static str> {
    let need = |n: usize| -> Result<&[u8], &'static str> { data.get(pos..pos + n).ok_or("CBOR zu kurz") };
    match info {
        0..=23 => Ok((info as u64, pos)),
        24 => Ok((need(1)?[0] as u64, pos + 1)),
        25 => Ok((u16::from_be_bytes(need(2)?.try_into().map_err(|_| "CBOR")?) as u64, pos + 2)),
        26 => Ok((u32::from_be_bytes(need(4)?.try_into().map_err(|_| "CBOR")?) as u64, pos + 4)),
        27 => Ok((u64::from_be_bytes(need(8)?.try_into().map_err(|_| "CBOR")?), pos + 8)),
        _ => Err("CBOR: unbestimmte Länge wird nicht unterstützt"),
    }
}

fn decode_at(data: &[u8], pos: usize, depth: u32) -> Result<(Cbor, usize), &'static str> {
    if depth > 16 {
        return Err("CBOR zu tief verschachtelt");
    }
    let first = *data.get(pos).ok_or("CBOR zu kurz")?;
    let major = first >> 5;
    let info = first & 0x1f;
    let (value, mut pos) = read_len(data, pos + 1, info)?;
    let length = usize::try_from(value).map_err(|_| "CBOR zu groß")?;
    match major {
        0 => Ok((Cbor::Int(value as i128), pos)),
        1 => Ok((Cbor::Int(-1 - value as i128), pos)),
        2 | 3 => {
            let end = pos.checked_add(length).ok_or("CBOR zu groß")?;
            let bytes = data.get(pos..end).ok_or("CBOR zu kurz")?.to_vec();
            if major == 2 {
                Ok((Cbor::Bytes(bytes), end))
            } else {
                Ok((Cbor::Text(String::from_utf8(bytes).map_err(|_| "CBOR: Text ist kein UTF-8")?), end))
            }
        }
        4 => {
            if length > 1024 {
                return Err("CBOR: Liste zu lang");
            }
            let mut items = Vec::with_capacity(length);
            for _ in 0..length {
                let (item, next) = decode_at(data, pos, depth + 1)?;
                items.push(item);
                pos = next;
            }
            Ok((Cbor::Array(items), pos))
        }
        5 => {
            if length > 1024 {
                return Err("CBOR: Tabelle zu lang");
            }
            let mut entries = Vec::with_capacity(length);
            for _ in 0..length {
                let (key, next) = decode_at(data, pos, depth + 1)?;
                let (value, next) = decode_at(data, next, depth + 1)?;
                entries.push((key, value));
                pos = next;
            }
            Ok((Cbor::Map(entries), pos))
        }
        6 => decode_at(data, pos, depth + 1),
        _ => match info {
            20 => Ok((Cbor::Bool(false), pos)),
            21 => Ok((Cbor::Bool(true), pos)),
            22 | 23 => Ok((Cbor::Null, pos)),
            25..=27 => Ok((Cbor::Float, pos)),
            _ => Err("CBOR: unbekannter Wert"),
        },
    }
}

// ---------------------------------------------------------------- Authenticator data

pub struct AuthData {
    pub rp_id_hash: [u8; 32],
    pub flags: u8,
    pub sign_count: u32,
    /// On registration: credential ID and public key (COSE).
    pub credential: Option<(Vec<u8>, Vec<u8>)>,
}

pub fn parse_auth_data(data: &[u8]) -> Result<AuthData, &'static str> {
    if data.len() < 37 {
        return Err("Authenticator-Daten zu kurz");
    }
    let mut rp_id_hash = [0u8; 32];
    rp_id_hash.copy_from_slice(&data[..32]);
    let flags = data[32];
    let sign_count = u32::from_be_bytes([data[33], data[34], data[35], data[36]]);
    let mut credential = None;
    if flags & FLAG_AT != 0 {
        // AAGUID (16), credential ID length (2), credential ID, public key as CBOR.
        let len_pos = 37 + 16;
        let id_len =
            u16::from_be_bytes([*data.get(len_pos).ok_or("zu kurz")?, *data.get(len_pos + 1).ok_or("zu kurz")?])
                as usize;
        if id_len == 0 || id_len > 1023 {
            return Err("Kennung des Schlüssels ungültig");
        }
        let id_start = len_pos + 2;
        let id = data.get(id_start..id_start + id_len).ok_or("Kennung zu kurz")?.to_vec();
        let key_start = id_start + id_len;
        let (_, used) = cbor_decode(&data[key_start..])?;
        credential = Some((id, data[key_start..key_start + used].to_vec()));
    }
    Ok(AuthData { rp_id_hash, flags, sign_count, credential })
}

// ---------------------------------------------------------------- Keys and signatures

/// Algorithm of the public key (COSE), if supported.
pub fn cose_algorithm(cose: &[u8]) -> Result<i64, &'static str> {
    let (key, _) = cbor_decode(cose)?;
    let alg = key.int_key(3).and_then(Cbor::as_int).ok_or("Schlüssel ohne Algorithmus")?;
    let kty = key.int_key(1).and_then(Cbor::as_int).ok_or("Schlüssel ohne Typ")?;
    match (alg as i64, kty) {
        (ES256, 2) => {
            let crv = key.int_key(-1).and_then(Cbor::as_int);
            let x = key.int_key(-2).and_then(Cbor::as_bytes).map(<[u8]>::len);
            let y = key.int_key(-3).and_then(Cbor::as_bytes).map(<[u8]>::len);
            if crv == Some(1) && x == Some(32) && y == Some(32) { Ok(ES256) } else { Err("EC-Schlüssel ungültig") }
        }
        (RS256, 3) => {
            let n = key.int_key(-1).and_then(Cbor::as_bytes).map(<[u8]>::len).unwrap_or(0);
            if n >= 256 { Ok(RS256) } else { Err("RSA-Schlüssel zu kurz (mindestens 2048 Bit)") }
        }
        _ => Err("Algorithmus wird nicht unterstützt (nur ES256 und RS256)"),
    }
}

pub fn verify_signature(cose: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok((key, _)) = cbor_decode(cose) else { return false };
    match key.int_key(3).and_then(Cbor::as_int).map(|a| a as i64) {
        Some(ES256) => {
            use p256::ecdsa::signature::Verifier;
            let (Some(x), Some(y)) =
                (key.int_key(-2).and_then(Cbor::as_bytes), key.int_key(-3).and_then(Cbor::as_bytes))
            else {
                return false;
            };
            let mut point = Vec::with_capacity(65);
            point.push(0x04);
            point.extend_from_slice(x);
            point.extend_from_slice(y);
            let Ok(public) = p256::ecdsa::VerifyingKey::from_sec1_bytes(&point) else { return false };
            let Ok(signature) = p256::ecdsa::Signature::from_der(signature) else { return false };
            public.verify(message, &signature).is_ok()
        }
        Some(RS256) => {
            use rsa::signature::Verifier;
            let (Some(n), Some(e)) =
                (key.int_key(-1).and_then(Cbor::as_bytes), key.int_key(-2).and_then(Cbor::as_bytes))
            else {
                return false;
            };
            let Ok(public) = rsa::RsaPublicKey::new(rsa::BigUint::from_bytes_be(n), rsa::BigUint::from_bytes_be(e))
            else {
                return false;
            };
            let verifier = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(public);
            let Ok(signature) = rsa::pkcs1v15::Signature::try_from(signature) else { return false };
            verifier.verify(message, &signature).is_ok()
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- Verification

/// What the browser confirms about the request (clientDataJSON).
fn check_client_data(client_data: &[u8], kind: &str, challenge: &str, origins: &[String]) -> Result<(), &'static str> {
    let value: serde_json::Value = serde_json::from_slice(client_data).map_err(|_| "clientDataJSON unlesbar")?;
    if value.get("type").and_then(|v| v.as_str()) != Some(kind) {
        return Err("falscher Vorgang");
    }
    let sent = value.get("challenge").and_then(|v| v.as_str()).unwrap_or("");
    if !crate::crypto::constant_time_eq(sent.trim_end_matches('='), challenge) {
        return Err("Challenge stimmt nicht");
    }
    let origin = value.get("origin").and_then(|v| v.as_str()).unwrap_or("");
    if !origins.iter().any(|allowed| allowed == origin) {
        return Err("Herkunft stimmt nicht");
    }
    if value.get("crossOrigin").and_then(|v| v.as_bool()) == Some(true) {
        return Err("Aufruf aus fremdem Rahmen");
    }
    Ok(())
}

pub struct NewCredential {
    pub id: Vec<u8>,
    pub public_key: Vec<u8>,
    pub algorithm: i64,
    pub sign_count: u32,
}

pub fn verify_registration(
    client_data: &[u8],
    attestation: &[u8],
    challenge: &str,
    rp_id: &str,
    origins: &[String],
) -> Result<NewCredential, &'static str> {
    check_client_data(client_data, "webauthn.create", challenge, origins)?;
    let (object, _) = cbor_decode(attestation)?;
    let auth = object.text_key("authData").and_then(Cbor::as_bytes).ok_or("authData fehlt")?;
    let data = parse_auth_data(auth)?;
    if data.rp_id_hash[..] != Sha256::digest(rp_id.as_bytes())[..] {
        return Err("Domäne stimmt nicht");
    }
    if data.flags & FLAG_UP == 0 {
        return Err("Nutzer nicht anwesend");
    }
    if data.flags & FLAG_UV == 0 {
        return Err("Nutzer nicht verifiziert (PIN oder Biometrie nötig)");
    }
    let (id, public_key) = data.credential.ok_or("Schlüssel fehlt")?;
    let algorithm = cose_algorithm(&public_key)?;
    Ok(NewCredential { id, public_key, algorithm, sign_count: data.sign_count })
}

pub struct Assertion<'a> {
    pub client_data: &'a [u8],
    pub authenticator_data: &'a [u8],
    pub signature: &'a [u8],
}

/// Verifies a login and returns the new counter value.
pub fn verify_assertion(
    assertion: &Assertion<'_>,
    challenge: &str,
    rp_id: &str,
    origins: &[String],
    public_key: &[u8],
    stored_count: u32,
    require_uv: bool,
) -> Result<u32, &'static str> {
    check_client_data(assertion.client_data, "webauthn.get", challenge, origins)?;
    let data = parse_auth_data(assertion.authenticator_data)?;
    if data.rp_id_hash[..] != Sha256::digest(rp_id.as_bytes())[..] {
        return Err("Domäne stimmt nicht");
    }
    if data.flags & FLAG_UP == 0 {
        return Err("Nutzer nicht anwesend");
    }
    if require_uv && data.flags & FLAG_UV == 0 {
        return Err("Nutzer nicht verifiziert (PIN oder Biometrie nötig)");
    }
    let mut message = assertion.authenticator_data.to_vec();
    message.extend_from_slice(&Sha256::digest(assertion.client_data));
    if !verify_signature(public_key, &message, assertion.signature) {
        return Err("Signatur stimmt nicht");
    }
    // Counter: must increase as soon as the authenticator keeps one (0 means: keeps none).
    if (data.sign_count != 0 || stored_count != 0) && data.sign_count <= stored_count {
        return Err("Zähler gesunken: möglicherweise kopierter Schlüssel");
    }
    Ok(data.sign_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::{Signature, SigningKey};

    fn cbor_head(major: u8, value: u64, out: &mut Vec<u8>) {
        let m = major << 5;
        if value < 24 {
            out.push(m | value as u8);
        } else if value < 256 {
            out.extend([m | 24, value as u8]);
        } else {
            out.push(m | 25);
            out.extend((value as u16).to_be_bytes());
        }
    }

    fn cbor_int(value: i64, out: &mut Vec<u8>) {
        if value >= 0 { cbor_head(0, value as u64, out) } else { cbor_head(1, (-1 - value) as u64, out) }
    }

    fn cbor_bytes(bytes: &[u8], out: &mut Vec<u8>) {
        cbor_head(2, bytes.len() as u64, out);
        out.extend_from_slice(bytes);
    }

    fn cbor_text(text: &str, out: &mut Vec<u8>) {
        cbor_head(3, text.len() as u64, out);
        out.extend_from_slice(text.as_bytes());
    }

    fn cose_es256(key: &SigningKey) -> Vec<u8> {
        let point = key.verifying_key().to_encoded_point(false);
        let mut out = Vec::new();
        cbor_head(5, 5, &mut out);
        cbor_int(1, &mut out);
        cbor_int(2, &mut out);
        cbor_int(3, &mut out);
        cbor_int(-7, &mut out);
        cbor_int(-1, &mut out);
        cbor_int(1, &mut out);
        cbor_int(-2, &mut out);
        cbor_bytes(point.x().unwrap(), &mut out);
        cbor_int(-3, &mut out);
        cbor_bytes(point.y().unwrap(), &mut out);
        out
    }

    fn auth_data(rp_id: &str, flags: u8, count: u32, credential: Option<(&[u8], &[u8])>) -> Vec<u8> {
        let mut out = Sha256::digest(rp_id.as_bytes()).to_vec();
        out.push(flags);
        out.extend(count.to_be_bytes());
        if let Some((id, cose)) = credential {
            out.extend([0u8; 16]);
            out.extend((id.len() as u16).to_be_bytes());
            out.extend_from_slice(id);
            out.extend_from_slice(cose);
        }
        out
    }

    fn client(kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
        format!(r#"{{"type":"{kind}","challenge":"{challenge}","origin":"{origin}","crossOrigin":false}}"#).into_bytes()
    }

    fn attestation(auth: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        cbor_head(5, 3, &mut out);
        cbor_text("fmt", &mut out);
        cbor_text("none", &mut out);
        cbor_text("attStmt", &mut out);
        cbor_head(5, 0, &mut out);
        cbor_text("authData", &mut out);
        cbor_bytes(auth, &mut out);
        out
    }

    const ORIGIN: &str = "https://pakt.example.com";
    const RP: &str = "pakt.example.com";

    fn origins() -> Vec<String> {
        vec![ORIGIN.to_string()]
    }

    #[test]
    fn registers_and_signs_in() {
        let key = SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
        let cose = cose_es256(&key);
        let id = [9u8; 20];
        let auth = auth_data(RP, FLAG_UP | FLAG_UV | FLAG_AT, 0, Some((&id, &cose)));
        let cred =
            verify_registration(&client("webauthn.create", "abc", ORIGIN), &attestation(&auth), "abc", RP, &origins())
                .unwrap();
        assert_eq!(cred.id, id);
        assert_eq!(cred.algorithm, ES256);
        assert_eq!(cred.public_key, cose);

        let auth = auth_data(RP, FLAG_UP | FLAG_UV, 5, None);
        let client_data = client("webauthn.get", "xyz", ORIGIN);
        let mut message = auth.clone();
        message.extend_from_slice(&Sha256::digest(&client_data));
        let signature: Signature = key.sign(&message);
        let der = signature.to_der();
        let assertion = Assertion { client_data: &client_data, authenticator_data: &auth, signature: der.as_bytes() };
        assert_eq!(verify_assertion(&assertion, "xyz", RP, &origins(), &cose, 4, true), Ok(5));
        assert!(
            verify_assertion(&assertion, "xyz", RP, &origins(), &cose, 5, true).is_err(),
            "counter must not stand still"
        );
        assert!(verify_assertion(&assertion, "andere", RP, &origins(), &cose, 0, true).is_err());
        assert!(verify_assertion(&assertion, "xyz", "evil.example", &origins(), &cose, 0, true).is_err());
        assert!(verify_assertion(&assertion, "xyz", RP, &["https://evil.example".into()], &cose, 0, true).is_err());

        // A foreign signature fails.
        let other = SigningKey::from_bytes(&[8u8; 32].into()).unwrap();
        let forged: Signature = other.sign(&message);
        let der = forged.to_der();
        let forged = Assertion { client_data: &client_data, authenticator_data: &auth, signature: der.as_bytes() };
        assert_eq!(verify_assertion(&forged, "xyz", RP, &origins(), &cose, 0, true), Err("Signatur stimmt nicht"));
    }

    #[test]
    fn registration_needs_verified_user_and_right_domain() {
        let key = SigningKey::from_bytes(&[7u8; 32].into()).unwrap();
        let cose = cose_es256(&key);
        let id = [1u8; 16];
        let without_uv = auth_data(RP, FLAG_UP | FLAG_AT, 0, Some((&id, &cose)));
        assert!(
            verify_registration(
                &client("webauthn.create", "c", ORIGIN),
                &attestation(&without_uv),
                "c",
                RP,
                &origins()
            )
            .is_err()
        );
        let other_rp = auth_data("evil.example", FLAG_UP | FLAG_UV | FLAG_AT, 0, Some((&id, &cose)));
        assert!(
            verify_registration(&client("webauthn.create", "c", ORIGIN), &attestation(&other_rp), "c", RP, &origins())
                .is_err()
        );
        let ok = auth_data(RP, FLAG_UP | FLAG_UV | FLAG_AT, 0, Some((&id, &cose)));
        assert!(
            verify_registration(&client("webauthn.get", "c", ORIGIN), &attestation(&ok), "c", RP, &origins()).is_err()
        );
    }

    #[test]
    fn cbor_rejects_garbage() {
        assert!(cbor_decode(&[]).is_err());
        assert!(cbor_decode(&[0x5f]).is_err(), "indefinite length");
        assert!(cbor_decode(&[0x58, 0xff]).is_err(), "length beyond the end");
        assert_eq!(cbor_decode(&[0x38, 0x18]).unwrap().0, Cbor::Int(-25));
        assert_eq!(cbor_decode(&[0x39, 0x01, 0x00]).unwrap().0, Cbor::Int(-257));
    }
}
