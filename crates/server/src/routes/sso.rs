//! Login with Microsoft: start redirects to Entra ID, the callback checks the ID token and
//! logs in the matching account. Accounts are linked via the object ID (the first time via
//! the email address). If the account is blocked in Entra, nobody gets through there; if
//! the linked person exits, Pakt blocks the account itself.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::auth::{self, ACCOUNT_COLUMNS, AccountRow, Client, Stage, Viewer};
use crate::crypto::{random_token, sha256_hex};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{access, audit, oidc};

pub fn redirect_uri(st: &AppState) -> String {
    format!("{}/api/sso/callback", st.config.base_url.trim_end_matches('/'))
}

fn redirect(location: &str, cookies: Vec<HeaderValue>) -> Response {
    let mut response = (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, HeaderValue::from_str(location).unwrap_or(HeaderValue::from_static("/")))],
    )
        .into_response();
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

/// Binds the flow to this browser. `Lax`, because the callback comes from Microsoft.
fn binding_cookie(st: &AppState, value: &str, max_age: u32) -> HeaderValue {
    let secure = if st.config.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("bt_sso={value}; Path=/api/sso; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"))
        .expect("token is URL-safe")
}

fn error_cookie(st: &AppState, code: &str) -> HeaderValue {
    let secure = if st.config.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("bt_sso_error={code}; Path=/; HttpOnly; SameSite=Lax; Max-Age=120{secure}"))
        .expect("fester Wert")
}

pub fn clear_error_cookie(st: &AppState) -> HeaderValue {
    let secure = if st.config.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("bt_sso_error=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"))
        .expect("fester Wert")
}

/// Messages for the login page; the callback only passes on the code.
pub fn error_text(code: &str) -> &'static str {
    match code {
        "" => "",
        "no_account" => "Für dieses Microsoft-Konto gibt es in Pakt kein Konto. Bitte an die Administration wenden.",
        "inactive" => "Das Konto ist gesperrt.",
        "expired" => "Die Anmeldung hat zu lange gedauert. Bitte erneut versuchen.",
        "denied" => "Die Anmeldung bei Microsoft wurde abgebrochen.",
        "ambiguous" => "Die E-Mail-Adresse passt zu mehreren Konten. Bitte an die Administration wenden.",
        "taken" => "Dieses Microsoft-Konto ist schon mit einem anderen Konto in Pakt verknüpft.",
        "link_refused" => {
            "Dieses Konto wird aus Sicherheitsgründen nicht automatisch mit Microsoft verknüpft. Bitte mit Passwort anmelden und unter Mein Konto verknüpfen."
        }
        _ => "Die Anmeldung mit Microsoft ist fehlgeschlagen.",
    }
}

fn fail(st: &AppState, code: &str) -> Response {
    redirect("/#uebersicht", vec![error_cookie(st, code), binding_cookie(st, "", 0)])
}

/// Starts the flow at Microsoft: address for the browser and cookie that binds it to this browser.
/// `link_account`: deliberate linking from 'My account' instead of login.
async fn begin(st: &AppState, link_account: Option<i64>) -> ApiResult<(String, HeaderValue)> {
    let Some(config) = st.live().oidc.clone() else { return Err(ApiError::not_found()) };
    // Against flooding the table without login: at most 300 open flows per minute.
    if link_account.is_none() {
        let recent: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM oidc_states WHERE created_at > now() - interval '1 minute'")
                .fetch_one(&st.pool)
                .await?;
        if recent > 300 {
            return Err(ApiError::too_many());
        }
    }
    let discovery = st.oidc_cache.discovery(&st.http, &config).await.map_err(|err| {
        tracing::error!("Login with Microsoft: {err}");
        ApiError::new(StatusCode::BAD_GATEWAY, "sso_unavailable", "Microsoft ist gerade nicht erreichbar.")
    })?;
    let state = random_token();
    let nonce = random_token();
    let verifier = format!("{}{}", random_token(), random_token());
    sqlx::query("INSERT INTO oidc_states (state_hash, nonce, verifier, link_account) VALUES ($1, $2, $3, $4)")
        .bind(sha256_hex(state.as_bytes()))
        .bind(&nonce)
        .bind(&verifier)
        .bind(link_account)
        .execute(&st.pool)
        .await?;
    let mut url = reqwest::Url::parse(&discovery.authorization_endpoint).map_err(|_| ApiError::internal())?;
    url.query_pairs_mut()
        .append_pair("client_id", &config.client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri(st))
        .append_pair("response_mode", "query")
        .append_pair("scope", "openid profile email")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &oidc::pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256");
    if link_account.is_some() {
        // Let the user choose the account at Microsoft instead of silently taking the one currently logged in.
        url.query_pairs_mut().append_pair("prompt", "select_account");
    }
    Ok((url.to_string(), binding_cookie(st, &state, 600)))
}

pub async fn start(State(st): State<AppState>) -> ApiResult<Response> {
    let (url, cookie) = begin(&st, None).await?;
    Ok(redirect(&url, vec![cookie]))
}

/// 'Link with Microsoft' under My account: only logged in and freshly confirmed. The callback comes
/// cross-site from Microsoft (without the session cookie, SameSite=Strict); the account is therefore fixed
/// here already, and the cookie `bt_sso` binds the flow to this browser.
pub async fn link(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Response> {
    auth::require_recent(&st, &viewer)?;
    if viewer.account.sso_subject.is_some() {
        return Err(ApiError::conflict("Dieses Konto ist schon mit Microsoft verknüpft."));
    }
    let (url, cookie) = begin(&st, Some(viewer.account.id)).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(model::dto::SsoLinkStart { url })).into_response())
}

#[derive(Deserialize)]
pub struct Callback {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(default)]
    id_token: String,
}

fn read_cookie(parts: &Parts, name: &str) -> String {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
        .unwrap_or_default()
}

pub async fn callback(State(st): State<AppState>, parts: Parts, Query(input): Query<Callback>) -> ApiResult<Response> {
    let Some(config) = st.live().oidc.clone() else { return Err(ApiError::not_found()) };
    let client = Client::from_parts(&parts);
    if !input.error.is_empty() {
        return Ok(fail(&st, "denied"));
    }
    // The flow must have started in this browser (against slipped-in logins).
    let bound = read_cookie(&parts, "bt_sso");
    if input.state.is_empty() || !crate::crypto::constant_time_eq(&bound, &input.state) {
        audit::record(
            &st,
            "Microsoft",
            "anmeldung_fehlgeschlagen",
            &format!("Rückruf ohne passenden Ablauf von {}", client.ip),
        )
        .await?;
        return Ok(fail(&st, "expired"));
    }
    let row: Option<(String, String, bool, Option<i64>)> = sqlx::query_as(
        "DELETE FROM oidc_states WHERE state_hash = $1 RETURNING nonce, verifier, created_at > now() - interval '10 minutes', link_account",
    )
    .bind(sha256_hex(input.state.as_bytes()))
    .fetch_optional(&st.pool)
    .await?;
    let Some((nonce, verifier, _, link_account)) = row.filter(|(_, _, fresh, _)| *fresh) else {
        return Ok(fail(&st, "expired"));
    };
    let discovery = match st.oidc_cache.discovery(&st.http, &config).await {
        Ok(discovery) => discovery,
        Err(err) => {
            tracing::error!("Login with Microsoft: {err}");
            return Ok(fail(&st, "error"));
        }
    };
    let redirect_to = redirect_uri(&st);
    let form = [
        ("grant_type", "authorization_code"),
        ("code", input.code.as_str()),
        ("redirect_uri", redirect_to.as_str()),
        ("client_id", config.client_id.as_str()),
        ("client_secret", config.client_secret.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    let token: Option<TokenResponse> = match st.http.post(&discovery.token_endpoint).form(&form).send().await {
        Ok(response) if response.status().is_success() => response.json().await.ok(),
        Ok(response) => {
            tracing::warn!("Login with Microsoft: token endpoint answered {}", response.status());
            None
        }
        Err(err) => {
            tracing::warn!("Login with Microsoft: {err}");
            None
        }
    };
    let Some(token) = token.filter(|t| !t.id_token.is_empty()) else { return Ok(fail(&st, "error")) };
    let kid = match oidc::token_kid(&token.id_token) {
        Ok(kid) => kid,
        Err(err) => {
            tracing::warn!("Login with Microsoft: {err}");
            return Ok(fail(&st, "error"));
        }
    };
    let key = match st.oidc_cache.key(&st.http, &config, &kid).await {
        Ok(key) => key,
        Err(err) => {
            tracing::warn!("Login with Microsoft: {err}");
            return Ok(fail(&st, "error"));
        }
    };
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let claims = match oidc::verify_id_token(&token.id_token, &key, &discovery.issuer, &config.client_id, &nonce, now) {
        Ok(claims) => claims,
        Err(err) => {
            tracing::warn!("Login with Microsoft: {err}");
            audit::record(&st, "Microsoft", "anmeldung_fehlgeschlagen", &format!("ID-Token abgelehnt: {err}")).await?;
            return Ok(fail(&st, "error"));
        }
    };

    let subject = claims.subject();
    let mail = claims.mail().to_lowercase();
    if let Some(account_id) = link_account {
        return link_finish(&st, account_id, &subject, &mail).await;
    }

    // Account: via the object ID, the first time via the email address.
    let mut account: Option<AccountRow> =
        sqlx::query_as(&format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE sso_subject = $1"))
            .bind(&subject)
            .fetch_optional(&st.pool)
            .await?;
    if account.is_none() && config.link_email && !mail.is_empty() {
        let found: Vec<AccountRow> = sqlx::query_as(&format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE sso_subject IS NULL AND (lower(email) = $1 OR username = $1)"
        ))
        .bind(&mail)
        .fetch_all(&st.pool)
        .await?;
        if !found.is_empty() && !claims.email_trusted_for_linking() {
            // 'nOAuth': guests and unverified domains could carry any address. Only log in if there is an
            // account with this address; otherwise it is treated like every 'no matching account'.
            let why = if claims.is_guest() { "Gastkonto" } else { "Domain der Adresse nicht verifiziert (xms_edov)" };
            audit::record(
                &st,
                &mail,
                "anmeldung_fehlgeschlagen",
                &format!("Microsoft: keine Verknüpfung über die E-Mail-Adresse ({why})"),
            )
            .await?;
            return Ok(fail(&st, "link_refused"));
        }
        if found.len() > 1 {
            audit::record(&st, &mail, "anmeldung_fehlgeschlagen", "Microsoft: E-Mail-Adresse passt zu mehreren Konten")
                .await?;
            return Ok(fail(&st, "ambiguous"));
        }
        if let Some(found) = found.into_iter().next() {
            // Administrator accounts never automatically: a slipped-in address would otherwise mean full control.
            // The administrator logs in once with a password and links under 'My account'.
            if found.is_admin {
                audit::record(
                    &st,
                    &found.display_name,
                    "anmeldung_fehlgeschlagen",
                    &format!("Microsoft: Administratorkonto wird nicht automatisch über die Adresse {mail} verknüpft"),
                )
                .await?;
                return Ok(fail(&st, "link_refused"));
            }
            sqlx::query("UPDATE accounts SET sso_subject = $1 WHERE id = $2 AND sso_subject IS NULL")
                .bind(&subject)
                .bind(found.id)
                .execute(&st.pool)
                .await?;
            audit::record(&st, &found.display_name, "sso_verknuepft", &format!("mit dem Microsoft-Konto {mail}"))
                .await?;
            account = Some(found);
        }
    }
    let Some(account) = account else {
        audit::record(
            &st,
            if mail.is_empty() { "Microsoft" } else { &mail },
            "anmeldung_fehlgeschlagen",
            "Microsoft: kein passendes Konto",
        )
        .await?;
        return Ok(fail(&st, "no_account"));
    };
    if !account.active {
        audit::record(&st, &account.display_name, "anmeldung_fehlgeschlagen", "Microsoft: Konto gesperrt").await?;
        return Ok(fail(&st, "inactive"));
    }

    // Second factor: comes from Entra if confirmed or explicitly trusted; otherwise our own.
    let required = access::mfa_required(&st.pool, account.id).await?;
    // With a passkey requirement Entra's MFA does not count: whether it was phishing-resistant cannot be verified.
    let passkey_only = access::passkey_required(&st.pool, account.id).await?;
    let entra_mfa = (config.trust_mfa || claims.has_mfa()) && !passkey_only;
    // With a passkey requirement an existing factor (passkey or app) is checked first; setting up a
    // passkey without any confirmed factor is only allowed for accounts that have none yet.
    let stage = if passkey_only {
        if account.mfa_enabled() { Stage::Mfa } else { Stage::Setup }
    } else if !required || entra_mfa {
        Stage::Full
    } else if account.mfa_enabled() {
        Stage::Mfa
    } else {
        Stage::Setup
    };
    let method = if entra_mfa { "Microsoft mit MFA" } else { "Microsoft" };
    let (token, _) = auth::create_session(&st, account.id, stage, &client, method).await?;
    if stage == Stage::Full {
        super::session::mark_login(&st, &account, &format!("mit Microsoft ({mail})")).await?;
    }
    Ok(redirect("/#uebersicht", vec![auth::session_cookie(&st, &token), binding_cookie(&st, "", 0)]))
}

/// Completion of the deliberate linking: the Microsoft account belongs to the account that started the flow.
async fn link_finish(st: &AppState, account_id: i64, subject: &str, mail: &str) -> ApiResult<Response> {
    let taken: Option<String> =
        sqlx::query_scalar("SELECT display_name FROM accounts WHERE sso_subject = $1 AND id <> $2")
            .bind(subject)
            .bind(account_id)
            .fetch_optional(&st.pool)
            .await?;
    if let Some(other) = taken {
        audit::record(
            st,
            &other,
            "sso_verknuepfung_abgelehnt",
            &format!("Microsoft-Konto {mail} ist schon mit diesem Konto verknüpft"),
        )
        .await?;
        return Ok(fail(st, "taken"));
    }
    let name: Option<String> = sqlx::query_scalar(
        "UPDATE accounts SET sso_subject = $1 WHERE id = $2 AND active AND sso_subject IS NULL RETURNING display_name",
    )
    .bind(subject)
    .bind(account_id)
    .fetch_optional(&st.pool)
    .await?;
    let Some(name) = name else { return Ok(fail(st, "error")) };
    audit::record(st, &name, "sso_verknuepft", &format!("bewusst unter Mein Konto, Microsoft-Konto {mail}")).await?;
    Ok(redirect("/#konto", vec![binding_cookie(st, "", 0)]))
}
