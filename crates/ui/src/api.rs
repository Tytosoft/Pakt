//! API calls. Cookies are sent automatically (same origin); state-changing requests carry the session's CSRF
//! value in the `X-CSRF-Token` header.

use gloo_net::http::{Request, RequestBuilder};
use model::dto::ApiProblem;
use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Clone, Debug)]
pub enum ApiError {
    /// No valid session.
    Unauthorized,
    /// Password correct, second factor missing.
    MfaPending,
    /// Second factor is required but not set up.
    MfaSetup,
    /// The account still has its initial password and must set its own first.
    PasswordChange,
    /// Domain error with code and message from the server.
    Problem { code: String, message: String },
    /// Server unreachable or response unreadable.
    Network,
}

impl ApiError {
    /// Machine-readable code of domain errors, otherwise empty.
    pub fn code(&self) -> &str {
        match self {
            ApiError::Problem { code, .. } => code,
            _ => "",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ApiError::Unauthorized => crate::i18n::t("Bitte melde dich an.").into(),
            ApiError::MfaPending => crate::i18n::t("Bitte den zweiten Faktor eingeben.").into(),
            ApiError::MfaSetup => crate::i18n::t("Bitte zuerst die Zwei-Faktor-Anmeldung einrichten.").into(),
            ApiError::PasswordChange => crate::i18n::t("Bitte zuerst das Startpasswort ändern.").into(),
            ApiError::Problem { message, .. } => crate::i18n::tr(message),
            ApiError::Network => crate::i18n::t("Keine Verbindung zum Server.").into(),
        }
    }
}

#[derive(Clone, Copy)]
enum Verb {
    Get,
    Post,
    Patch,
    Delete,
}

fn builder(verb: Verb, path: &str) -> RequestBuilder {
    match verb {
        Verb::Get => Request::get(path),
        Verb::Post => Request::post(path),
        Verb::Patch => Request::patch(path),
        Verb::Delete => Request::delete(path),
    }
}

/// Request with status. If the service asks for re-authentication (`reauth_required`), the dialog prompts for
/// it and the request is then sent again.
async fn send_status(verb: Verb, path: &str, csrf: &str, body: Option<String>) -> Result<(u16, String), ApiError> {
    let mut retried = false;
    loop {
        match send_once(builder(verb, path), csrf, body.clone()).await {
            Err(ApiError::Problem { code, .. }) if code == "reauth_required" && !retried => {
                retried = true;
                if !crate::reauth::prompt().await {
                    return Err(ApiError::Problem {
                        code: "reauth_cancelled".into(),
                        message: crate::i18n::t("Nicht bestätigt, der Schritt wurde nicht ausgeführt.").into(),
                    });
                }
            }
            other => return other,
        }
    }
}

async fn send(verb: Verb, path: &str, csrf: &str, body: Option<String>) -> Result<String, ApiError> {
    send_status(verb, path, csrf, body).await.map(|(_, text)| text)
}

thread_local! {
    /// Time (ms) of the last request that counts as activity. From this the UI estimates when the session
    /// ends due to inactivity (shortly before, it asks the server for the exact time).
    static LAST_ACTIVE: std::cell::Cell<f64> = std::cell::Cell::new(js_sys::Date::now());
}

/// Time (ms) of the last request that extended the session.
pub fn last_active() -> f64 {
    LAST_ACTIVE.with(|cell| cell.get())
}

async fn send_once(builder: RequestBuilder, csrf: &str, body: Option<String>) -> Result<(u16, String), ApiError> {
    LAST_ACTIVE.with(|cell| cell.set(js_sys::Date::now()));
    let builder = if csrf.is_empty() { builder } else { builder.header("X-CSRF-Token", csrf) };
    let request = match body {
        Some(body) => builder.header("Content-Type", "application/json").body(body).map_err(|_| ApiError::Network)?,
        None => builder.build().map_err(|_| ApiError::Network)?,
    };
    let response = request.send().await.map_err(|_| ApiError::Network)?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        return Ok((status, text));
    }
    let problem: Option<ApiProblem> = serde_json::from_str(&text).ok();
    Err(match problem {
        Some(problem) => match problem.code.as_str() {
            "unauthorized" => ApiError::Unauthorized,
            "mfa_pending" => ApiError::MfaPending,
            "mfa_setup_required" => ApiError::MfaSetup,
            "password_change_required" => ApiError::PasswordChange,
            _ => ApiError::Problem { code: problem.code, message: problem.message },
        },
        None if status == 401 => ApiError::Unauthorized,
        None => ApiError::Network,
    })
}

/// Read a response; with the English UI, its texts go through the translation first.
fn parse<T: DeserializeOwned>(text: &str) -> Result<T, ApiError> {
    if !crate::i18n::is_english() {
        return serde_json::from_str(text).map_err(|_| ApiError::Network);
    }
    let mut value: serde_json::Value = serde_json::from_str(text).map_err(|_| ApiError::Network)?;
    crate::i18n::tr_json(&mut value);
    serde_json::from_value(value).map_err(|_| ApiError::Network)
}

fn encode<B: Serialize>(body: &B) -> Option<String> {
    serde_json::to_string(body).ok()
}

pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, ApiError> {
    parse(&send(Verb::Get, path, "", None).await?)
}

/// Background request (bell, session check): does not extend the session.
pub async fn get_background<T: DeserializeOwned>(path: &str) -> Result<T, ApiError> {
    let request = Request::get(path).header("X-Pakt-Background", "1").build().map_err(|_| ApiError::Network)?;
    let response = request.send().await.map_err(|_| ApiError::Network)?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        return parse(&text);
    }
    let problem: Option<ApiProblem> = serde_json::from_str(&text).ok();
    Err(match problem {
        Some(problem) if problem.code == "unauthorized" => ApiError::Unauthorized,
        Some(problem) => ApiError::Problem { code: problem.code, message: problem.message },
        None if status == 401 => ApiError::Unauthorized,
        None => ApiError::Network,
    })
}

pub async fn post<B: Serialize, T: DeserializeOwned>(path: &str, csrf: &str, body: &B) -> Result<T, ApiError> {
    parse(&send(Verb::Post, path, csrf, encode(body)).await?)
}

/// Only the logout endpoint's 204 confirms that the session and cookie were cleared.
pub async fn logout(csrf: &str) -> Result<(), ApiError> {
    match send_status(Verb::Post, "/api/logout", csrf, encode(&())).await? {
        (204, _) => Ok(()),
        _ => Err(ApiError::Network),
    }
}

/// For responses without a body (204).
pub async fn post_unit<B: Serialize>(path: &str, csrf: &str, body: &B) -> Result<(), ApiError> {
    send(Verb::Post, path, csrf, encode(body)).await.map(|_| ())
}

pub async fn patch<B: Serialize, T: DeserializeOwned>(path: &str, csrf: &str, body: &B) -> Result<T, ApiError> {
    parse(&send(Verb::Patch, path, csrf, encode(body)).await?)
}

pub async fn delete<T: DeserializeOwned>(path: &str, csrf: &str) -> Result<T, ApiError> {
    parse(&send(Verb::Delete, path, csrf, None).await?)
}

pub async fn patch_unit<B: Serialize>(path: &str, csrf: &str, body: &B) -> Result<(), ApiError> {
    send(Verb::Patch, path, csrf, encode(body)).await.map(|_| ())
}

pub async fn delete_unit(path: &str, csrf: &str) -> Result<(), ApiError> {
    send(Verb::Delete, path, csrf, None).await.map(|_| ())
}

/// DELETE with a body (e.g. to remove an assignment by system and account).
pub async fn delete_with<B: Serialize>(path: &str, csrf: &str, body: &B) -> Result<(), ApiError> {
    send(Verb::Delete, path, csrf, encode(body)).await.map(|_| ())
}

/// File from the service: name (from Content-Disposition) and content.
pub async fn download<B: Serialize>(path: &str, csrf: &str, body: &B) -> Result<(String, Vec<u8>), ApiError> {
    let request = Request::post(path)
        .header("X-CSRF-Token", csrf)
        .header("Content-Type", "application/json")
        .body(encode(body).unwrap_or_default())
        .map_err(|_| ApiError::Network)?;
    let response = request.send().await.map_err(|_| ApiError::Network)?;
    if !(200..300).contains(&response.status()) {
        let problem: Option<ApiProblem> = serde_json::from_str(&response.text().await.unwrap_or_default()).ok();
        return Err(match problem {
            Some(p) if p.code == "unauthorized" => ApiError::Unauthorized,
            Some(p) => ApiError::Problem { code: p.code, message: p.message },
            None => ApiError::Network,
        });
    }
    let name = response
        .headers()
        .get("content-disposition")
        .and_then(|v| v.split("filename=\"").nth(1).and_then(|r| r.split('"').next()).map(String::from))
        .unwrap_or_else(|| "export".into());
    let bytes = response.binary().await.map_err(|_| ApiError::Network)?;
    Ok((name, bytes))
}

/// Change that may need confirmation by a second administrator: 204 = in effect, 202 = pending (with a note).
pub async fn change<B: Serialize>(
    verb: &str,
    path: &str,
    csrf: &str,
    body: &B,
) -> Result<Option<model::dto::ChangeOutcome>, ApiError> {
    let verb = match verb {
        "patch" => Verb::Patch,
        "delete" => Verb::Delete,
        _ => Verb::Post,
    };
    let (status, text) = send_status(verb, path, csrf, encode(body)).await?;
    if status == 202 { parse(&text).map(Some) } else { Ok(None) }
}
