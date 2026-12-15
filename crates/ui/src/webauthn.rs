//! Passkeys in the browser: `navigator.credentials.create` and `.get`. The options come from the server,
//! binary values travel as Base64url. Verification is done exclusively by the server.

use data_encoding::BASE64URL_NOPAD;
use js_sys::{Array, Object, Reflect, Uint8Array};
use model::dto::{PasskeyAssertion, PasskeyOptions, PasskeyRegistration};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

fn bytes(value: &str) -> Uint8Array {
    let raw = BASE64URL_NOPAD.decode(value.trim_end_matches('=').as_bytes()).unwrap_or_default();
    Uint8Array::from(raw.as_slice())
}

fn b64(value: &JsValue) -> String {
    if value.is_null() || value.is_undefined() {
        return String::new();
    }
    BASE64URL_NOPAD.encode(&Uint8Array::new(value).to_vec())
}

fn set(target: &Object, key: &str, value: impl Into<JsValue>) {
    let _ = Reflect::set(target, &JsValue::from_str(key), &value.into());
}

fn get(target: &JsValue, key: &str) -> JsValue {
    Reflect::get(target, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

fn credential_list(ids: &[String]) -> Array {
    ids.iter()
        .map(|id| {
            let item = Object::new();
            set(&item, "type", "public-key");
            set(&item, "id", bytes(id));
            JsValue::from(item)
        })
        .collect()
}

fn container() -> Option<web_sys::CredentialsContainer> {
    let window = web_sys::window()?;
    let has = Reflect::has(&window.navigator(), &JsValue::from_str("credentials")).unwrap_or(false)
        && Reflect::has(&window, &JsValue::from_str("PublicKeyCredential")).unwrap_or(false);
    has.then(|| window.navigator().credentials())
}

/// Can this browser do passkeys? (Only over HTTPS or on localhost.)
pub fn supported() -> bool {
    container().is_some()
}

/// Error message for humans; 'aborted' is the most common case.
fn explain(err: JsValue) -> String {
    let name = get(&err, "name").as_string().unwrap_or_default();
    match name.as_str() {
        "NotAllowedError" => "Abgebrochen oder Zeit abgelaufen.".into(),
        "InvalidStateError" => "Dieser Passkey ist auf dem Gerät schon eingerichtet.".into(),
        "SecurityError" => "Passkeys gehen nur über HTTPS mit der richtigen Adresse.".into(),
        "NotSupportedError" => "Dieses Gerät unterstützt keinen passenden Passkey.".into(),
        _ => get(&err, "message").as_string().unwrap_or_else(|| "Der Passkey hat nicht geklappt.".into()),
    }
}

pub async fn create(options: &PasskeyOptions, name: String) -> Result<PasskeyRegistration, String> {
    let credentials = container().ok_or("Dieser Browser kann keine Passkeys.")?;
    let public_key = Object::new();
    set(&public_key, "challenge", bytes(&options.challenge));
    let rp = Object::new();
    set(&rp, "id", options.rp_id.as_str());
    set(&rp, "name", options.rp_name.as_str());
    set(&public_key, "rp", rp);
    let user = Object::new();
    set(&user, "id", bytes(&options.user_id));
    set(&user, "name", options.user_name.as_str());
    set(&user, "displayName", options.display_name.as_str());
    set(&public_key, "user", user);
    let params: Array = [-7, -257]
        .into_iter()
        .map(|alg| {
            let item = Object::new();
            set(&item, "type", "public-key");
            set(&item, "alg", alg);
            JsValue::from(item)
        })
        .collect();
    set(&public_key, "pubKeyCredParams", params);
    set(&public_key, "timeout", options.timeout_ms);
    set(&public_key, "attestation", "none");
    set(&public_key, "excludeCredentials", credential_list(&options.credentials));
    let selection = Object::new();
    set(&selection, "residentKey", "preferred");
    set(&selection, "userVerification", "required");
    set(&public_key, "authenticatorSelection", selection);
    let request = Object::new();
    set(&request, "publicKey", public_key);
    let promise = credentials
        .create_with_options(request.unchecked_ref::<web_sys::CredentialCreationOptions>())
        .map_err(explain)?;
    let credential = JsFuture::from(promise).await.map_err(explain)?;
    let response = get(&credential, "response");
    Ok(PasskeyRegistration {
        name,
        challenge: options.challenge.clone(),
        id: b64(&get(&credential, "rawId")),
        client_data: b64(&get(&response, "clientDataJSON")),
        attestation: b64(&get(&response, "attestationObject")),
    })
}

pub async fn sign_in(options: &PasskeyOptions) -> Result<PasskeyAssertion, String> {
    let credentials = container().ok_or("Dieser Browser kann keine Passkeys.")?;
    let public_key = Object::new();
    set(&public_key, "challenge", bytes(&options.challenge));
    set(&public_key, "rpId", options.rp_id.as_str());
    set(&public_key, "timeout", options.timeout_ms);
    set(&public_key, "userVerification", if options.credentials.is_empty() { "required" } else { "preferred" });
    if !options.credentials.is_empty() {
        set(&public_key, "allowCredentials", credential_list(&options.credentials));
    }
    let request = Object::new();
    set(&request, "publicKey", public_key);
    let promise =
        credentials.get_with_options(request.unchecked_ref::<web_sys::CredentialRequestOptions>()).map_err(explain)?;
    let credential = JsFuture::from(promise).await.map_err(explain)?;
    let response = get(&credential, "response");
    Ok(PasskeyAssertion {
        challenge: options.challenge.clone(),
        id: b64(&get(&credential, "rawId")),
        client_data: b64(&get(&response, "clientDataJSON")),
        authenticator_data: b64(&get(&response, "authenticatorData")),
        signature: b64(&get(&response, "signature")),
        user_handle: b64(&get(&response, "userHandle")),
    })
}
