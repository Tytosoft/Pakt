//! Sign-in with Microsoft (Entra ID) via OpenID Connect: authorisation code with PKCE, ID token
//! verified with RS256 against the tenant's published keys (issuer, audience,
//! expiry, nonce). Configuration and keys are cached for an hour; an
//! unknown key triggers a reload (Microsoft rotates keys regularly).

use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::config::OidcConfig;
use crate::webauthn::{b64, unb64};

#[derive(Clone, Debug, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Jwk {
    #[serde(default)]
    pub kid: String,
    #[serde(default)]
    pub kty: String,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub e: String,
}

#[derive(Deserialize)]
struct JwkSet {
    keys: Vec<Jwk>,
}

struct Loaded {
    /// The issuer it was loaded for; if it changes in the settings, the cache is no longer valid.
    source: String,
    discovery: Discovery,
    keys: Vec<Jwk>,
    at: Instant,
}

#[derive(Default)]
pub struct Cache {
    inner: Mutex<Option<Loaded>>,
}

const TTL: Duration = Duration::from_secs(3600);

async fn fetch(client: &reqwest::Client, config: &OidcConfig) -> Result<Loaded, String> {
    let url = format!("{}/.well-known/openid-configuration", config.issuer);
    let discovery: Discovery = client
        .get(&url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Konfiguration nicht erreichbar: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Konfiguration unlesbar: {e}"))?;
    let keys: JwkSet = client
        .get(&discovery.jwks_uri)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Schlüssel nicht erreichbar: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Schlüssel unlesbar: {e}"))?;
    Ok(Loaded { source: config.issuer.clone(), discovery, keys: keys.keys, at: Instant::now() })
}

/// For "test connection": read the tenant configuration, check issuer and keys.
pub async fn check(client: &reqwest::Client, config: &OidcConfig) -> Result<String, String> {
    let loaded = fetch(client, config).await?;
    if loaded.discovery.issuer.trim_end_matches('/') != config.issuer {
        return Err(format!("der Aussteller nennt sich {} statt {}", loaded.discovery.issuer, config.issuer));
    }
    let keys = loaded.keys.iter().filter(|k| k.kty == "RSA").count();
    if keys == 0 {
        return Err("der Aussteller veröffentlicht keine RSA-Schlüssel".into());
    }
    // Without a person signing in, the secret can only be checked via the response of the token endpoint.
    let form = [
        ("grant_type", "authorization_code"),
        ("code", "pruefung"),
        ("redirect_uri", "https://localhost/"),
        ("client_id", config.client_id.as_str()),
        ("client_secret", config.client_secret.as_str()),
    ];
    let reply: serde_json::Value = match client.post(&loaded.discovery.token_endpoint).form(&form).send().await {
        Ok(response) => response.json().await.unwrap_or_default(),
        Err(_) => serde_json::Value::Null,
    };
    if reply.get("error").and_then(|e| e.as_str()) == Some("invalid_client") {
        return Err("Anwendungs-ID oder Clientschlüssel werden abgelehnt".into());
    }
    Ok(format!("Mandant erreichbar, {keys} Schlüssel veröffentlicht."))
}

impl Cache {
    pub async fn discovery(&self, client: &reqwest::Client, config: &OidcConfig) -> Result<Discovery, String> {
        let mut guard = self.inner.lock().await;
        if guard.as_ref().is_none_or(|loaded| loaded.at.elapsed() > TTL || loaded.source != config.issuer) {
            *guard = Some(fetch(client, config).await?);
        }
        Ok(guard.as_ref().map(|l| l.discovery.clone()).expect("just loaded"))
    }

    /// Key for the key ID; reloads once if it is unknown.
    pub async fn key(&self, client: &reqwest::Client, config: &OidcConfig, kid: &str) -> Result<Jwk, String> {
        let mut guard = self.inner.lock().await;
        let find = |loaded: &Loaded| loaded.keys.iter().find(|k| k.kid == kid && k.kty == "RSA").cloned();
        if let Some(key) = guard.as_ref().filter(|l| l.at.elapsed() <= TTL && l.source == config.issuer).and_then(find)
        {
            return Ok(key);
        }
        let loaded = fetch(client, config).await?;
        let key = find(&loaded);
        *guard = Some(loaded);
        key.ok_or_else(|| "Schlüssel des Tokens unbekannt".to_string())
    }
}

/// PKCE: verifier and the challenge derived from it (S256).
pub fn pkce_challenge(verifier: &str) -> String {
    b64(&Sha256::digest(verifier.as_bytes()))
}

#[derive(Debug, Default, Deserialize)]
pub struct Claims {
    #[serde(default)]
    pub iss: String,
    #[serde(default)]
    pub aud: serde_json::Value,
    #[serde(default)]
    pub exp: i64,
    #[serde(default)]
    pub nbf: Option<i64>,
    #[serde(default)]
    pub nonce: String,
    #[serde(default)]
    pub sub: String,
    /// Object ID in the tenant: stays the same even if name or address change.
    #[serde(default)]
    pub oid: String,
    #[serde(default)]
    pub tid: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub preferred_username: String,
    #[serde(default)]
    pub amr: Vec<String>,
    /// Entra: identity provider. Missing for members of the tenant, set for guests (B2B).
    #[serde(default)]
    pub idp: String,
    /// Entra (optional claim "xms_edov"): the tenant has verified the domain of the email address.
    #[serde(default)]
    pub xms_edov: serde_json::Value,
}

impl Claims {
    /// Persistent identifier: `tid:oid` for Entra, otherwise `iss:sub`.
    pub fn subject(&self) -> String {
        if self.oid.is_empty() { format!("{}|{}", self.iss, self.sub) } else { format!("{}|{}", self.tid, self.oid) }
    }

    pub fn mail(&self) -> String {
        if self.email.is_empty() { self.preferred_username.clone() } else { self.email.clone() }
    }

    pub fn has_mfa(&self) -> bool {
        self.amr.iter().any(|m| m == "mfa")
    }

    /// Guest account of a foreign tenant or provider (Entra then sets `idp`).
    pub fn is_guest(&self) -> bool {
        !self.idp.is_empty() && self.idp != self.iss
    }

    /// `xms_edov`, if in the token: Microsoft delivers it as a boolean, some configurations as text.
    pub fn email_domain_verified(&self) -> Option<bool> {
        match &self.xms_edov {
            serde_json::Value::Bool(value) => Some(*value),
            serde_json::Value::String(text) if text.eq_ignore_ascii_case("true") || text == "1" => Some(true),
            serde_json::Value::String(text) if text.eq_ignore_ascii_case("false") || text == "0" => Some(false),
            serde_json::Value::Number(n) => Some(n.as_i64() == Some(1)),
            _ => None,
        }
    }

    /// May the email address find an existing account on first sign-in? The `email` claim is not
    /// verified in Entra ("nOAuth"): guests and addresses on unverified domains do not count.
    pub fn email_trusted_for_linking(&self) -> bool {
        !self.is_guest() && self.email_domain_verified() != Some(false)
    }
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    #[serde(default)]
    kid: String,
}

/// Key ID from the token header.
pub fn token_kid(token: &str) -> Result<String, &'static str> {
    let head = token.split('.').next().ok_or("Token unlesbar")?;
    let header: Header = serde_json::from_slice(&unb64(head).ok_or("Token unlesbar")?).map_err(|_| "Token unlesbar")?;
    if header.alg != "RS256" {
        return Err("Token nicht mit RS256 signiert");
    }
    Ok(header.kid)
}

pub fn verify_id_token(
    token: &str,
    key: &Jwk,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now: i64,
) -> Result<Claims, &'static str> {
    use rsa::signature::Verifier;
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err("Token unlesbar");
    }
    let header: Header =
        serde_json::from_slice(&unb64(parts[0]).ok_or("Token unlesbar")?).map_err(|_| "Token unlesbar")?;
    if header.alg != "RS256" {
        return Err("Token nicht mit RS256 signiert");
    }
    let (Some(n), Some(e)) = (unb64(&key.n), unb64(&key.e)) else { return Err("Schlüssel unlesbar") };
    let public = rsa::RsaPublicKey::new(rsa::BigUint::from_bytes_be(&n), rsa::BigUint::from_bytes_be(&e))
        .map_err(|_| "Schlüssel unlesbar")?;
    let signature = unb64(parts[2]).ok_or("Signatur unlesbar")?;
    let signature = rsa::pkcs1v15::Signature::try_from(signature.as_slice()).map_err(|_| "Signatur unlesbar")?;
    rsa::pkcs1v15::VerifyingKey::<Sha256>::new(public)
        .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
        .map_err(|_| "Signatur stimmt nicht")?;
    let claims: Claims =
        serde_json::from_slice(&unb64(parts[1]).ok_or("Token unlesbar")?).map_err(|_| "Token unlesbar")?;
    if claims.iss != issuer {
        return Err("Aussteller stimmt nicht");
    }
    let audience_ok = match &claims.aud {
        serde_json::Value::String(aud) => aud == client_id,
        serde_json::Value::Array(list) => list.iter().any(|a| a.as_str() == Some(client_id)),
        _ => false,
    };
    if !audience_ok {
        return Err("Token ist nicht für Pakt ausgestellt");
    }
    // Two minutes of leeway for clock skew.
    if claims.exp + 120 < now {
        return Err("Token abgelaufen");
    }
    if claims.nbf.is_some_and(|nbf| nbf - 120 > now) {
        return Err("Token noch nicht gültig");
    }
    if !crate::crypto::constant_time_eq(&claims.nonce, nonce) {
        return Err("Nonce stimmt nicht");
    }
    if claims.sub.is_empty() {
        return Err("Token ohne Kennung");
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs1v15::SigningKey;
    use rsa::signature::{SignatureEncoding, Signer};
    use rsa::traits::PublicKeyParts;

    fn token(key: &rsa::RsaPrivateKey, claims: &str) -> String {
        let head = b64(br#"{"alg":"RS256","kid":"k1","typ":"JWT"}"#);
        let body = b64(claims.as_bytes());
        let signer = SigningKey::<Sha256>::new(key.clone());
        let signature = signer.sign(format!("{head}.{body}").as_bytes());
        format!("{head}.{body}.{}", b64(&signature.to_bytes()))
    }

    #[test]
    fn checks_signature_and_claims() {
        let mut rng = rsa::rand_core::OsRng;
        let private = rsa::RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let jwk = Jwk {
            kid: "k1".into(),
            kty: "RSA".into(),
            n: b64(&private.n().to_bytes_be()),
            e: b64(&private.e().to_bytes_be()),
        };
        let now = 1_800_000_000;
        let good = format!(
            r#"{{"iss":"https://login.example/t/v2.0","aud":"app","exp":{},"nonce":"n1","sub":"s","oid":"o","tid":"t","email":"a@b.example.com","amr":["pwd","mfa"]}}"#,
            now + 600
        );
        let t = token(&private, &good);
        assert_eq!(token_kid(&t).unwrap(), "k1");
        let claims = verify_id_token(&t, &jwk, "https://login.example/t/v2.0", "app", "n1", now).unwrap();
        assert_eq!(claims.subject(), "t|o");
        assert!(claims.has_mfa());
        assert_eq!(
            verify_id_token(&t, &jwk, "https://other/v2.0", "app", "n1", now).unwrap_err(),
            "Aussteller stimmt nicht"
        );
        assert_eq!(
            verify_id_token(&t, &jwk, "https://login.example/t/v2.0", "andere-app", "n1", now).unwrap_err(),
            "Token ist nicht für Pakt ausgestellt"
        );
        assert_eq!(
            verify_id_token(&t, &jwk, "https://login.example/t/v2.0", "app", "n2", now).unwrap_err(),
            "Nonce stimmt nicht"
        );
        assert_eq!(
            verify_id_token(&t, &jwk, "https://login.example/t/v2.0", "app", "n1", now + 2000).unwrap_err(),
            "Token abgelaufen"
        );
        // Modified: the signature no longer matches.
        let mut parts: Vec<String> = t.split('.').map(String::from).collect();
        parts[1] = b64(good.replace("a@b.example.com", "chef@b.example.com").as_bytes());
        assert_eq!(
            verify_id_token(&parts.join("."), &jwk, "https://login.example/t/v2.0", "app", "n1", now).unwrap_err(),
            "Signatur stimmt nicht"
        );
        // No "none".
        let none = format!("{}.{}.", b64(br#"{"alg":"none"}"#), b64(good.as_bytes()));
        assert!(verify_id_token(&none, &jwk, "https://login.example/t/v2.0", "app", "n1", now).is_err());
    }

    #[test]
    fn email_linking_only_for_verified_members() {
        let member: Claims =
            serde_json::from_str(r#"{"iss":"https://login.example/t/v2.0","email":"a@b.example.com"}"#).unwrap();
        assert!(member.email_trusted_for_linking());
        let verified: Claims =
            serde_json::from_str(r#"{"iss":"i","email":"a@b.example.com","xms_edov":true}"#).unwrap();
        assert!(verified.email_trusted_for_linking());
        let unverified: Claims =
            serde_json::from_str(r#"{"iss":"i","email":"a@b.example.com","xms_edov":false}"#).unwrap();
        assert!(!unverified.email_trusted_for_linking());
        let as_text: Claims =
            serde_json::from_str(r#"{"iss":"i","email":"a@b.example.com","xms_edov":"false"}"#).unwrap();
        assert!(!as_text.email_trusted_for_linking());
        let guest: Claims = serde_json::from_str(
            r#"{"iss":"https://login.example/t/v2.0","idp":"https://sts.windows.net/fremd/","email":"chef@b.example.com"}"#,
        )
        .unwrap();
        assert!(!guest.email_trusted_for_linking());
    }

    #[test]
    fn pkce_matches_rfc7636() {
        // Example from RFC 7636, appendix B.
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
