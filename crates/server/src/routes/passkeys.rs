//! Passkeys: set up and remove under 'My account'; at login as second factor
//! instead of the code from the app, or entirely without a password (then with PIN or biometrics on the device).

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use model::dto::{
    LoginNext, LoginResponse, PasskeyAssertion, PasskeyOptions, PasskeyRegistration, PasskeyView, RecoveryCodes,
};

use super::clean_text;
use crate::auth::{self, ACCOUNT_COLUMNS, AccountRow, AnySession, Client, Stage, Viewer};
use crate::crypto::{self, random_token};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::webauthn::{self, b64, unb64};
use crate::{access, audit, limiter};

const TIMEOUT_MS: u32 = 120_000;

/// Account identifier for the authenticator: no personal data, only the number.
fn user_handle(account_id: i64) -> Vec<u8> {
    account_id.to_be_bytes().to_vec()
}

async fn new_challenge(st: &AppState, account_id: Option<i64>, purpose: &str) -> ApiResult<String> {
    let challenge = random_token();
    sqlx::query("INSERT INTO webauthn_challenges (challenge, account_id, purpose) VALUES ($1, $2, $3)")
        .bind(&challenge)
        .bind(account_id)
        .bind(purpose)
        .execute(&st.pool)
        .await?;
    Ok(challenge)
}

/// Redeem challenge: exactly once, at most five minutes old, for this purpose (and this account).
async fn take_challenge(st: &AppState, challenge: &str, purpose: &str, account_id: Option<i64>) -> ApiResult<()> {
    let row: Option<(Option<i64>, bool)> = sqlx::query_as(
        "DELETE FROM webauthn_challenges WHERE challenge = $1 AND purpose = $2
         RETURNING account_id, created_at > now() - interval '5 minutes'",
    )
    .bind(challenge)
    .bind(purpose)
    .fetch_optional(&st.pool)
    .await?;
    match row {
        Some((owner, true)) if account_id.is_none() || owner == account_id => Ok(()),
        _ => Err(ApiError::invalid("Die Anfrage ist abgelaufen. Bitte noch einmal versuchen.")),
    }
}

async fn credential_ids(st: &AppState, account_id: i64) -> ApiResult<Vec<String>> {
    let ids: Vec<Vec<u8>> = sqlx::query_scalar("SELECT credential_id FROM passkeys WHERE account_id = $1 ORDER BY id")
        .bind(account_id)
        .fetch_all(&st.pool)
        .await?;
    Ok(ids.iter().map(|id| b64(id)).collect())
}

fn options(st: &AppState, challenge: String, account: Option<&AccountRow>, credentials: Vec<String>) -> PasskeyOptions {
    PasskeyOptions {
        challenge,
        rp_id: st.config.rp_id.clone(),
        rp_name: "Pakt".into(),
        user_id: account.map(|a| b64(&user_handle(a.id))).unwrap_or_default(),
        user_name: account.map(|a| a.username.clone()).unwrap_or_default(),
        display_name: account.map(|a| a.display_name.clone()).unwrap_or_default(),
        credentials,
        timeout_ms: TIMEOUT_MS,
    }
}

// ---------------------------------------------------------------- My account

pub async fn list(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<PasskeyView>>> {
    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id, name, to_char(created_at, 'DD.MM.YYYY'), COALESCE(to_char(last_used_at, 'DD.MM.YYYY HH24:MI'), '')
         FROM passkeys WHERE account_id = $1 ORDER BY id",
    )
    .bind(viewer.account.id)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(
        rows.into_iter().map(|(id, name, created, last_used)| PasskeyView { id, name, created, last_used }).collect(),
    ))
}

/// Setup works when logged in and during mandatory setup (the group's passkey requirement),
/// but not while the second factor is still pending. If the account already has a factor, it must also be
/// confirmed during mandatory setup (`auth::require_recent_for_factor`).
fn registrant(any: AnySession) -> ApiResult<AnySession> {
    if any.session.stage == Stage::Mfa {
        return Err(ApiError::forbidden("Bitte zuerst den zweiten Faktor eingeben."));
    }
    Ok(any)
}

pub async fn register_start(State(st): State<AppState>, any: AnySession) -> ApiResult<Json<PasskeyOptions>> {
    let viewer = registrant(any)?;
    auth::require_recent_for_factor(&st, &viewer.session, &viewer.account).await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM passkeys WHERE account_id = $1")
        .bind(viewer.account.id)
        .fetch_one(&st.pool)
        .await?;
    if count >= 10 {
        return Err(ApiError::conflict("Es sind schon zehn Passkeys eingerichtet. Bitte zuerst einen entfernen."));
    }
    let challenge = new_challenge(&st, Some(viewer.account.id), "register").await?;
    let existing = credential_ids(&st, viewer.account.id).await?;
    Ok(Json(options(&st, challenge, Some(&viewer.account), existing)))
}

pub async fn register_finish(
    State(st): State<AppState>,
    client: Client,
    any: AnySession,
    Json(input): Json<PasskeyRegistration>,
) -> ApiResult<Response> {
    let viewer = registrant(any)?;
    auth::require_recent_for_factor(&st, &viewer.session, &viewer.account).await?;
    let name = clean_text(&input.name, "Der Name des Passkeys", 1, 60)?;
    let passkey_only = access::passkey_required(&st.pool, viewer.account.id).await?;
    take_challenge(&st, &input.challenge, "register", Some(viewer.account.id)).await?;
    let (Some(client_data), Some(attestation)) = (unb64(&input.client_data), unb64(&input.attestation)) else {
        return Err(ApiError::invalid("Die Antwort des Browsers ist unvollständig."));
    };
    let credential = webauthn::verify_registration(
        &client_data,
        &attestation,
        &input.challenge,
        &st.config.rp_id,
        &st.config.origins,
    )
    .map_err(|why| {
        tracing::info!("Passkey abgelehnt: {why}");
        ApiError::invalid(format!("Der Passkey wurde nicht angenommen: {why}."))
    })?;
    if unb64(&input.id).as_deref() != Some(credential.id.as_slice()) {
        return Err(ApiError::invalid("Der Passkey wurde nicht angenommen: Kennung stimmt nicht."));
    }
    let mut tx = st.pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO passkeys (account_id, credential_id, public_key, algorithm, sign_count, name)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (credential_id) DO NOTHING",
    )
    .bind(viewer.account.id)
    .bind(&credential.id)
    .bind(&credential.public_key)
    .bind(credential.algorithm as i32)
    .bind(credential.sign_count as i64)
    .bind(&name)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(ApiError::conflict("Dieser Passkey ist schon eingerichtet."));
    }
    // Without recovery codes (passkey only, no app) issue some now.
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes WHERE account_id = $1 AND used_at IS NULL")
        .bind(viewer.account.id)
        .fetch_one(&mut *tx)
        .await?;
    let mut codes = Vec::new();
    // With a passkey requirement recovery codes do not apply (they could be phished).
    if left == 0 && !passkey_only {
        codes = (0..10).map(|_| crypto::random_recovery_code()).collect();
        sqlx::query("DELETE FROM recovery_codes WHERE account_id = $1")
            .bind(viewer.account.id)
            .execute(&mut *tx)
            .await?;
        for code in &codes {
            sqlx::query("INSERT INTO recovery_codes (account_id, code_hash) VALUES ($1, $2)")
                .bind(viewer.account.id)
                .bind(st.keys.recovery_hash(code))
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    let extra = if codes.is_empty() { String::new() } else { ", 10 Wiederherstellungscodes".to_string() };
    audit::record(&st, &viewer.account.display_name, "passkey_eingerichtet", &format!("„{name}“{extra}")).await?;
    let body = (StatusCode::CREATED, Json(RecoveryCodes { codes }));
    // From mandatory setup: new, complete session (confirmed with passkey).
    if viewer.session.stage == Stage::Setup {
        auth::delete_session(&st, &viewer.session.token_hash).await?;
        let (token, _) =
            auth::create_session(&st, viewer.account.id, Stage::Full, &client, "Passwort und neuer Passkey").await?;
        super::session::mark_login(&st, &viewer.account, "mit neu eingerichtetem Passkey").await?;
        return Ok(super::session::with_cookie(&st, &token, body));
    }
    // Whoever has just set up a passkey owns it: counts for the passkey requirement.
    sqlx::query("UPDATE sessions SET passkey = true WHERE token_hash = $1")
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?;
    Ok(axum::response::IntoResponse::into_response(body))
}

pub async fn delete(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    // Deleting the victim's passkey with a stolen session would lock them out.
    auth::require_recent(&st, &viewer)?;
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM passkeys WHERE id = $1 AND account_id = $2")
        .bind(id)
        .bind(viewer.account.id)
        .fetch_optional(&st.pool)
        .await?;
    let name = name.ok_or_else(ApiError::not_found)?;
    if viewer.account.passkeys <= 1 && access::passkey_required(&st.pool, viewer.account.id).await? {
        return Err(ApiError::conflict(
            "Das ist dein einziger Passkey, und deine Gruppe verlangt einen. Bitte zuerst einen weiteren einrichten.",
        ));
    }
    let last_factor = !viewer.account.has_totp() && viewer.account.passkeys <= 1;
    if last_factor && access::mfa_required(&st.pool, viewer.account.id).await? {
        return Err(ApiError::conflict(
            "Das ist dein einziger zweiter Faktor, und deine Gruppe verlangt einen. Bitte zuerst einen weiteren einrichten.",
        ));
    }
    sqlx::query("DELETE FROM passkeys WHERE id = $1 AND account_id = $2")
        .bind(id)
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    audit::record(&st, viewer.name(), "passkey_entfernt", &format!("„{name}“")).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Login

/// Starts login with a passkey. With a half-finished session (password correct) as second
/// factor for this account, otherwise without a password with any passkey.
pub async fn login_start(State(st): State<AppState>, parts: Parts) -> ApiResult<Json<PasskeyOptions>> {
    if let Some(session) = auth::current_session(&st, &parts).await?
        && session.stage == Stage::Mfa
    {
        auth::check_csrf(&parts, &session)?;
        let credentials = credential_ids(&st, session.account_id).await?;
        if credentials.is_empty() {
            return Err(ApiError::conflict("Für dieses Konto ist kein Passkey eingerichtet."));
        }
        let challenge = new_challenge(&st, Some(session.account_id), "mfa").await?;
        return Ok(Json(options(&st, challenge, None, credentials)));
    }
    // Against flooding the table: at most 300 open logins without an account per minute.
    let recent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM webauthn_challenges WHERE purpose = 'login' AND created_at > now() - interval '1 minute'",
    )
    .fetch_one(&st.pool)
    .await?;
    if recent > 300 {
        return Err(ApiError::too_many());
    }
    let challenge = new_challenge(&st, None, "login").await?;
    Ok(Json(options(&st, challenge, None, Vec::new())))
}

pub async fn login_finish(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    parts: Parts,
    Json(input): Json<PasskeyAssertion>,
) -> ApiResult<Response> {
    let client = Client::from_parts(&parts);
    let session = auth::current_session(&st, &parts).await?.filter(|s| s.stage == Stage::Mfa);
    if let Some(session) = &session {
        auth::check_csrf(&parts, session)?;
    }
    if limiter::blocked(&st.pool, &format!("passkey:{}", addr.ip()), addr.ip()).await? {
        return Err(ApiError::too_many());
    }
    let refused = || ApiError::new(StatusCode::UNAUTHORIZED, "invalid_passkey", "Der Passkey wurde nicht angenommen.");
    let purpose = if session.is_some() { "mfa" } else { "login" };
    take_challenge(&st, &input.challenge, purpose, session.as_ref().map(|s| s.account_id)).await?;
    let (Some(id), Some(client_data), Some(auth_data), Some(signature)) =
        (unb64(&input.id), unb64(&input.client_data), unb64(&input.authenticator_data), unb64(&input.signature))
    else {
        return Err(ApiError::invalid("Die Antwort des Browsers ist unvollständig."));
    };
    let row: Option<(i64, i64, Vec<u8>, i64, String)> =
        sqlx::query_as("SELECT id, account_id, public_key, sign_count, name FROM passkeys WHERE credential_id = $1")
            .bind(&id)
            .fetch_optional(&st.pool)
            .await?;
    let Some((passkey_id, account_id, public_key, stored, name)) = row else {
        limiter::fail(&st.pool, &format!("passkey:{}", addr.ip()), addr.ip()).await?;
        return Err(refused());
    };
    // As second factor the passkey must belong to the session's account.
    if session.as_ref().is_some_and(|s| s.account_id != account_id) {
        limiter::fail(&st.pool, &format!("passkey:{}", addr.ip()), addr.ip()).await?;
        return Err(refused());
    }
    if !input.user_handle.is_empty() && unb64(&input.user_handle).as_deref() != Some(user_handle(account_id).as_slice())
    {
        limiter::fail(&st.pool, &format!("passkey:{}", addr.ip()), addr.ip()).await?;
        return Err(refused());
    }
    let assertion =
        webauthn::Assertion { client_data: &client_data, authenticator_data: &auth_data, signature: &signature };
    // Without a password the passkey replaces both factors: then verification on the device is mandatory.
    let require_uv = session.is_none();
    let count = match webauthn::verify_assertion(
        &assertion,
        &input.challenge,
        &st.config.rp_id,
        &st.config.origins,
        &public_key,
        stored.clamp(0, u32::MAX as i64) as u32,
        require_uv,
    ) {
        Ok(count) => count,
        Err(why) => {
            tracing::info!("Passkey-Anmeldung abgelehnt: {why}");
            limiter::fail(&st.pool, &format!("passkey:{}", addr.ip()), addr.ip()).await?;
            let actor: Option<String> = sqlx::query_scalar("SELECT display_name FROM accounts WHERE id = $1")
                .bind(account_id)
                .fetch_optional(&st.pool)
                .await?;
            audit::record(
                &st,
                actor.as_deref().unwrap_or("?"),
                "passkey_abgelehnt",
                &format!("„{name}“: {why}, von {}", addr.ip()),
            )
            .await?;
            return Err(refused());
        }
    };
    let account: Option<AccountRow> = sqlx::query_as(&format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = $1"))
        .bind(account_id)
        .fetch_optional(&st.pool)
        .await?;
    let Some(account) = account.filter(|a| a.active) else { return Err(refused()) };
    // Without a password the passkey replaces the whole login; accounts limited to Microsoft sign-in must not
    // bypass it this way. As second factor and for re-authentication their passkeys stay usable.
    if session.is_none() && account.sso_only {
        audit::record(
            &st,
            &account.display_name,
            "anmeldung_fehlgeschlagen",
            "Passkey ohne Passwort für ein Konto nur mit Microsoft-Anmeldung",
        )
        .await?;
        return Err(super::session::sso_only_error());
    }
    sqlx::query("UPDATE passkeys SET sign_count = $1, last_used_at = now() WHERE id = $2")
        .bind(count as i64)
        .bind(passkey_id)
        .execute(&st.pool)
        .await?;
    if let Some(session) = &session {
        auth::delete_session(&st, &session.token_hash).await?;
    }
    let (method, how) = if session.is_some() {
        ("Passwort und Passkey", format!("mit Passkey „{name}“"))
    } else {
        ("Passkey", format!("ohne Passwort mit Passkey „{name}“"))
    };
    let (token, csrf) = auth::create_session(&st, account.id, Stage::Full, &client, method).await?;
    super::session::mark_login(&st, &account, &how).await?;
    Ok(super::session::with_cookie(&st, &token, Json(LoginResponse { next: LoginNext::Done, csrf })))
}

// ---------------------------------------------------------------- Re-confirmation

/// Re-confirmation with a passkey before a critical step.
pub async fn reauth_start(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<PasskeyOptions>> {
    if viewer.api_token.is_some() {
        return Err(ApiError::forbidden("Das geht nicht über API-Schlüssel."));
    }
    let credentials = credential_ids(&st, viewer.account.id).await?;
    if credentials.is_empty() {
        return Err(ApiError::conflict("Für dieses Konto ist kein Passkey eingerichtet."));
    }
    let challenge = new_challenge(&st, Some(viewer.account.id), "reauth").await?;
    Ok(Json(options(&st, challenge, None, credentials)))
}

pub async fn reauth_finish(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    viewer: Viewer,
    Json(input): Json<PasskeyAssertion>,
) -> ApiResult<StatusCode> {
    if viewer.api_token.is_some() {
        return Err(ApiError::forbidden("Das geht nicht über API-Schlüssel."));
    }
    let key = format!("reauth:{}", viewer.account.id);
    if limiter::blocked(&st.pool, &key, addr.ip()).await? {
        return Err(ApiError::too_many());
    }
    let refused = || ApiError::new(StatusCode::UNAUTHORIZED, "invalid_passkey", "Der Passkey wurde nicht angenommen.");
    take_challenge(&st, &input.challenge, "reauth", Some(viewer.account.id)).await?;
    let (Some(id), Some(client_data), Some(auth_data), Some(signature)) =
        (unb64(&input.id), unb64(&input.client_data), unb64(&input.authenticator_data), unb64(&input.signature))
    else {
        return Err(ApiError::invalid("Die Antwort des Browsers ist unvollständig."));
    };
    let row: Option<(i64, Vec<u8>, i64)> =
        sqlx::query_as("SELECT id, public_key, sign_count FROM passkeys WHERE credential_id = $1 AND account_id = $2")
            .bind(&id)
            .bind(viewer.account.id)
            .fetch_optional(&st.pool)
            .await?;
    let Some((passkey_id, public_key, stored)) = row else {
        limiter::fail(&st.pool, &key, addr.ip()).await?;
        return Err(refused());
    };
    let assertion =
        webauthn::Assertion { client_data: &client_data, authenticator_data: &auth_data, signature: &signature };
    // Before critical steps with verification on the device (PIN or biometrics).
    let count = match webauthn::verify_assertion(
        &assertion,
        &input.challenge,
        &st.config.rp_id,
        &st.config.origins,
        &public_key,
        stored.clamp(0, u32::MAX as i64) as u32,
        true,
    ) {
        Ok(count) => count,
        Err(why) => {
            limiter::fail(&st.pool, &key, addr.ip()).await?;
            audit::record(
                &st,
                viewer.name(),
                "bestaetigung_fehlgeschlagen",
                &format!("Passkey: {why}, von {}", addr.ip()),
            )
            .await?;
            return Err(refused());
        }
    };
    limiter::clear(&st.pool, &key).await?;
    sqlx::query("UPDATE passkeys SET sign_count = $1, last_used_at = now() WHERE id = $2")
        .bind(count as i64)
        .bind(passkey_id)
        .execute(&st.pool)
        .await?;
    sqlx::query("UPDATE sessions SET reauth_at = now(), passkey = true WHERE token_hash = $1")
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?;
    audit::record(&st, viewer.name(), "erneut_bestaetigt", "mit Passkey").await?;
    Ok(StatusCode::NO_CONTENT)
}
