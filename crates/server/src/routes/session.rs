//! Sign-in, second factor, own account.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use model::dto::{
    AreaAccess, AreaKind, CodeInput, LoginNext, LoginRequest, LoginResponse, Me, MfaSetupStart, PasswordChange,
    RecoveryCodes, SessionInfo, SessionState,
};

use crate::auth::{self, ACCOUNT_COLUMNS, AccountRow, AnySession, Client, Stage, Viewer};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{access, audit, crypto, limiter, totp};

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Error message after a sign-in with Microsoft, stored in the cookie by the callback.
fn sso_error(parts: &Parts) -> String {
    let code = parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == "bt_sso_error")
        .map(|(_, value)| value.to_string())
        .unwrap_or_default();
    super::sso::error_text(&code).to_string()
}

pub async fn info(State(st): State<AppState>, parts: Parts) -> ApiResult<Response> {
    let sso = st.live().oidc.is_some();
    let error = sso_error(&parts);
    // Show the message once, then delete the cookie.
    let clear = if error.is_empty() { None } else { Some(super::sso::clear_error_cookie(&st)) };
    let reply = |info: SessionInfo| -> Response {
        match &clear {
            Some(cookie) => ([(header::SET_COOKIE, cookie.clone())], Json(info)).into_response(),
            None => Json(info).into_response(),
        }
    };
    let none = SessionInfo {
        state: SessionState::None,
        csrf: String::new(),
        sso,
        sso_error: error.clone(),
        mfa_totp: false,
        mfa_passkey: false,
        passkey_only: false,
        setup: false,
        idle_left: 0,
        absolute_left: 0,
    };
    let Some(session) = auth::current_session(&st, &parts).await? else {
        return Ok(reply(SessionInfo { setup: super::setup::open(&st).await?, ..none }));
    };
    let Some(account) = auth::load_account(&st, session.account_id).await?.filter(|account| account.active) else {
        auth::delete_session(&st, &session.token_hash).await?;
        return Ok(reply(none));
    };
    let passkey_only = access::passkey_required(&st.pool, account.id).await?;
    // Passkey required but none set up yet: the existing code confirms the login first, then the
    // passkey is set up (see `mfa_verify`).
    let code_first = passkey_only && account.passkeys == 0 && session.stage == Stage::Mfa;
    let state = match session.stage {
        Stage::Mfa => SessionState::MfaVerify,
        Stage::Setup => SessionState::MfaSetup,
        Stage::Full if !account.mfa_enabled() && access::mfa_required(&st.pool, account.id).await? => {
            SessionState::MfaSetup
        }
        Stage::Full if passkey_only && !session.passkey && account.passkeys == 0 => SessionState::MfaSetup,
        Stage::Full if passkey_only && !session.passkey => {
            sqlx::query("UPDATE sessions SET stage = 'mfa' WHERE token_hash = $1")
                .bind(&session.token_hash)
                .execute(&st.pool)
                .await?;
            SessionState::MfaVerify
        }
        Stage::Full => SessionState::Full,
    };
    Ok(reply(SessionInfo {
        state,
        csrf: session.csrf,
        sso,
        sso_error: error,
        mfa_totp: account.has_totp() && (!passkey_only || code_first),
        mfa_passkey: account.passkeys > 0,
        passkey_only: passkey_only && !code_first,
        setup: false,
        idle_left: session.idle_left,
        absolute_left: session.absolute_left,
    }))
}

fn invalid_credentials() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "bad_credentials", "Benutzername oder Passwort ist falsch.")
}

fn invalid_code() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "invalid_code", "Der Code stimmt nicht. Bitte den aktuellen Code eingeben.")
}

pub async fn mark_login(st: &AppState, account: &AccountRow, how: &str) -> ApiResult<()> {
    sqlx::query("UPDATE accounts SET last_login_at = now() WHERE id = $1").bind(account.id).execute(&st.pool).await?;
    audit::record(st, &account.display_name, "anmeldung", how).await?;
    Ok(())
}

pub fn with_cookie(st: &AppState, token: &str, body: impl IntoResponse) -> Response {
    ([(header::SET_COOKIE, auth::session_cookie(st, token))], body).into_response()
}

pub async fn login(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    client: Client,
    Json(input): Json<LoginRequest>,
) -> ApiResult<Response> {
    let name = input.username.trim().to_lowercase();
    if name.is_empty() || input.password.is_empty() {
        return Err(ApiError::invalid("Bitte Benutzername und Passwort eingeben."));
    }
    if name.chars().count() > 80 || input.password.len() > 1024 {
        return Err(invalid_credentials());
    }
    let Some(attempt) = limiter::login_attempt(&st.pool, &name, addr.ip()).await? else {
        return Err(ApiError::too_many());
    };
    let account: Option<AccountRow> =
        sqlx::query_as(&format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE username = $1"))
            .bind(&name)
            .fetch_optional(&st.pool)
            .await?;
    // Verify a hash even for an unknown name, so the response time reveals nothing.
    let hash = account.as_ref().map(|a| a.password_hash.clone()).unwrap_or_else(|| st.dummy_hash.clone());
    let password = input.password;
    let valid = match crypto::verify_password_limited(hash, password).await {
        Ok(valid) => valid,
        Err(err) => {
            attempt.forget(&st.pool).await?;
            return Err(err.into());
        }
    };
    let Some(account) = account.filter(|account| valid && account.active) else {
        audit::record(&st, &name, "anmeldung_fehlgeschlagen", &format!("von {}", addr.ip())).await?;
        return Err(invalid_credentials());
    };
    attempt.forget(&st.pool).await?;
    limiter::login_clear(&st.pool, &name).await?;
    // Accounts for Microsoft sign-in only have no password of their own.
    if account.sso_only {
        audit::record(
            &st,
            &account.display_name,
            "anmeldung_fehlgeschlagen",
            "Passwort für ein Konto nur mit Microsoft-Anmeldung",
        )
        .await?;
        return Err(sso_only_error());
    }

    let required = access::mfa_required(&st.pool, account.id).await?;
    let passkey_only = access::passkey_required(&st.pool, account.id).await?;
    let (stage, next) = stage_after_password(account.mfa_enabled(), required, passkey_only && account.passkeys == 0);
    if stage == Stage::Full {
        mark_login(&st, &account, "mit Passwort").await?;
    }
    let (token, csrf) = auth::create_session(&st, account.id, stage, &client, "Passwort").await?;
    Ok(with_cookie(&st, &token, Json(LoginResponse { next, csrf })))
}

/// Error for accounts that may only sign in with Microsoft (password and passwordless passkey login).
pub fn sso_only_error() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "sso_only",
        "Dieses Konto meldet sich mit Microsoft an. Bitte „Mit Microsoft anmelden“ wählen.",
    )
}

/// Stage after a correct password. An existing second factor is always checked first, even if the
/// group requires a passkey that is not set up yet: otherwise the password alone would open the
/// passkey setup and with it a complete session. `mfa_verify` then leads on to the setup.
fn stage_after_password(has_factor: bool, factor_required: bool, passkey_missing: bool) -> (Stage, LoginNext) {
    if has_factor {
        (Stage::Mfa, LoginNext::MfaVerify)
    } else if passkey_missing || factor_required {
        (Stage::Setup, LoginNext::MfaSetup)
    } else {
        (Stage::Full, LoginNext::Done)
    }
}

async fn use_recovery_code(st: &AppState, account_id: i64, code: &str) -> Result<bool, sqlx::Error> {
    if code.chars().filter(|c| c.is_ascii_alphanumeric()).count() != 10 {
        return Ok(false);
    }
    let result = sqlx::query(
        "UPDATE recovery_codes SET used_at = now() WHERE id = (
            SELECT id FROM recovery_codes WHERE account_id = $1 AND code_hash = $2 AND used_at IS NULL
            LIMIT 1 FOR UPDATE SKIP LOCKED)",
    )
    .bind(account_id)
    .bind(st.keys.recovery_hash(code))
    .execute(&st.pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn mfa_verify(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    client: Client,
    any: AnySession,
    Json(input): Json<CodeInput>,
) -> ApiResult<Response> {
    if any.session.stage != Stage::Mfa {
        return Err(ApiError::conflict("Der zweite Faktor wird gerade nicht erwartet."));
    }
    let account = &any.account;
    let key = format!("mfa:{}", account.id);
    let passkey_only = access::passkey_required(&st.pool, account.id).await?;
    // With a passkey set up, only the passkey counts. Without one, the code confirms the login and
    // only opens the mandatory passkey setup below.
    if passkey_only && account.passkeys > 0 {
        return Err(passkey_only_error());
    }
    let Some(attempt) = limiter::attempt(&st.pool, &key, addr.ip()).await? else {
        return Err(ApiError::too_many());
    };
    let checked = async {
        // Set up with a passkey only: recovery codes still count.
        let secret = match account.totp_secret.as_ref() {
            Some(blob) => Some(st.keys.decrypt(&format!("totp:{}", account.id), blob).ok_or_else(ApiError::internal)?),
            None => None,
        };
        if let Some(step) =
            secret.as_ref().and_then(|secret| totp::verify(secret, &input.code, now_secs(), account.totp_last_step))
        {
            // Condition in the UPDATE: a code can only count once, even with two concurrent requests.
            let updated = sqlx::query("UPDATE accounts SET totp_last_step = $1 WHERE id = $2 AND totp_last_step < $1")
                .bind(step)
                .bind(account.id)
                .execute(&st.pool)
                .await?;
            return Ok::<_, ApiError>((updated.rows_affected() == 1).then_some("mit Authenticator-App"));
        }
        Ok(use_recovery_code(&st, account.id, &input.code).await?.then_some("mit Wiederherstellungscode"))
    };
    // Server errors are not guessing attempts and do not count.
    let how = match checked.await {
        Ok(how) => how,
        Err(err) => {
            attempt.forget(&st.pool).await?;
            return Err(err);
        }
    };
    let Some(how) = how else {
        audit::record(&st, &account.display_name, "zweiter_faktor_falsch", &format!("von {}", addr.ip())).await?;
        return Err(invalid_code());
    };
    attempt.forget(&st.pool).await?;
    limiter::clear(&st.pool, &key).await?;
    let method = if how.contains("App") { auth::CODE_CONFIRMED_METHODS[0] } else { auth::CODE_CONFIRMED_METHODS[1] };
    if passkey_only {
        // The group requires a passkey and none is set up yet: the session moves on to the setup. It only
        // becomes complete with the new passkey (`passkeys::register_finish` issues a new token). Token and
        // CSRF value stay, so the page can continue directly; `method` records the confirmed factor.
        let moved =
            sqlx::query("UPDATE sessions SET stage = 'setup', method = $2 WHERE token_hash = $1 AND stage = 'mfa'")
                .bind(&any.session.token_hash)
                .bind(method)
                .execute(&st.pool)
                .await?;
        if moved.rows_affected() != 1 {
            return Err(ApiError::conflict("Der zweite Faktor wird gerade nicht erwartet."));
        }
        return Ok(Json(LoginResponse { next: LoginNext::MfaSetup, csrf: any.session.csrf.clone() }).into_response());
    }
    // New token after a successful login: any previously known session becomes worthless.
    auth::delete_session(&st, &any.session.token_hash).await?;
    let (token, csrf) = auth::create_session(&st, account.id, Stage::Full, &client, method).await?;
    mark_login(&st, account, how).await?;
    Ok(with_cookie(&st, &token, Json(LoginResponse { next: LoginNext::Done, csrf })))
}

/// Codes can be phished; when a passkey is required, only the passkey counts.
pub fn passkey_only_error() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "passkey_required",
        "Für dein Konto gilt: nur Passkey. Codes aus der App und Wiederherstellungscodes sind abgeschaltet.",
    )
}

pub async fn mfa_setup_start(State(st): State<AppState>, any: AnySession) -> ApiResult<Json<MfaSetupStart>> {
    if access::passkey_required(&st.pool, any.account.id).await? {
        return Err(passkey_only_error());
    }
    if any.session.stage == Stage::Mfa {
        return Err(ApiError::forbidden("Bitte zuerst den zweiten Faktor eingeben."));
    }
    if any.account.has_totp() {
        return Err(ApiError::conflict("Die Authenticator-App ist bereits eingerichtet."));
    }
    auth::require_recent_for_factor(&st, &any.session, &any.account).await?;
    let secret = totp::new_secret();
    let blob = st.keys.encrypt(&format!("totp-pending:{}", any.account.id), &secret);
    sqlx::query("UPDATE accounts SET totp_pending = $1 WHERE id = $2")
        .bind(blob)
        .bind(any.account.id)
        .execute(&st.pool)
        .await?;
    let uri = totp::provisioning_uri(&secret, &any.account.username);
    Ok(Json(MfaSetupStart { secret: totp::grouped(&secret), qr: totp::qr_rows(&uri), uri }))
}

pub async fn mfa_setup_finish(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    client: Client,
    any: AnySession,
    Json(input): Json<CodeInput>,
) -> ApiResult<Response> {
    if any.session.stage == Stage::Mfa {
        return Err(ApiError::forbidden("Bitte zuerst den zweiten Faktor eingeben."));
    }
    let account = &any.account;
    if account.has_totp() {
        return Err(ApiError::conflict("Die Authenticator-App ist bereits eingerichtet."));
    }
    auth::require_recent_for_factor(&st, &any.session, &any.account).await?;
    let key = format!("setup:{}", account.id);
    let pending = account
        .totp_pending
        .as_ref()
        .and_then(|blob| st.keys.decrypt(&format!("totp-pending:{}", account.id), blob))
        .ok_or_else(|| ApiError::conflict("Bitte die Einrichtung neu starten."))?;
    let Some(attempt) = limiter::attempt(&st.pool, &key, addr.ip()).await? else {
        return Err(ApiError::too_many());
    };
    let Some(step) = totp::verify(&pending, &input.code, now_secs(), 0) else {
        return Err(invalid_code());
    };
    attempt.forget(&st.pool).await?;
    limiter::clear(&st.pool, &key).await?;

    let codes: Vec<String> = (0..10).map(|_| crypto::random_recovery_code()).collect();
    let mut tx = st.pool.begin().await?;
    sqlx::query("UPDATE accounts SET totp_secret = $1, totp_pending = NULL, totp_last_step = $2 WHERE id = $3")
        .bind(st.keys.encrypt(&format!("totp:{}", account.id), &pending))
        .bind(step)
        .bind(account.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM recovery_codes WHERE account_id = $1").bind(account.id).execute(&mut *tx).await?;
    for code in &codes {
        sqlx::query("INSERT INTO recovery_codes (account_id, code_hash) VALUES ($1, $2)")
            .bind(account.id)
            .bind(st.keys.recovery_hash(code))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit::record(
        &st,
        &account.display_name,
        "zweiter_faktor_eingerichtet",
        "Authenticator-App, 10 Wiederherstellungscodes",
    )
    .await?;

    // All previous sessions end; this one is issued anew as a complete session.
    let method: String = sqlx::query_scalar("SELECT method FROM sessions WHERE token_hash = $1")
        .bind(&any.session.token_hash)
        .fetch_optional(&st.pool)
        .await?
        .unwrap_or_else(|| "Passwort".into());
    auth::end_all_sessions(&st, account.id).await?;
    let method =
        if any.session.stage == Stage::Setup { "Passwort und neue Authenticator-App".to_string() } else { method };
    let (token, _) = auth::create_session(&st, account.id, Stage::Full, &client, &method).await?;
    if any.session.stage == Stage::Setup {
        mark_login(&st, account, "mit neu eingerichteter Authenticator-App").await?;
    }
    Ok(with_cookie(&st, &token, Json(RecoveryCodes { codes })))
}

pub async fn logout(State(st): State<AppState>, parts: Parts) -> ApiResult<Response> {
    if let Some(session) = auth::current_session(&st, &parts).await? {
        auth::check_csrf(&parts, &session)?;
        auth::delete_session(&st, &session.token_hash).await?;
    }
    Ok(([(header::SET_COOKIE, auth::clear_cookie(&st))], StatusCode::NO_CONTENT).into_response())
}

pub async fn me(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Me>> {
    let rows: Vec<(i64, Option<i64>, String, String)> =
        sqlx::query_as("SELECT id, parent_id, kind, name FROM areas ORDER BY name").fetch_all(&st.pool).await?;
    let areas = rows
        .into_iter()
        .filter_map(|(id, parent, kind, name)| {
            let level = viewer.level(id);
            level.can_view().then(|| AreaAccess { id, parent, kind: AreaKind::parse(&kind), name, level })
        })
        .collect();
    let recovery_left: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM recovery_codes WHERE account_id = $1 AND used_at IS NULL")
            .bind(viewer.account.id)
            .fetch_one(&st.pool)
            .await?;
    let account = &viewer.account;
    Ok(Json(Me {
        id: account.id,
        username: account.username.clone(),
        display_name: account.display_name.clone(),
        initials: super::initials(&account.display_name),
        is_admin: account.is_admin,
        mfa_enabled: account.mfa_enabled(),
        mfa_required: access::mfa_required(&st.pool, account.id).await?,
        recovery_left: recovery_left as u32,
        groups: access::group_names(&st.pool, account.id).await?,
        csrf: viewer.session.csrf.clone(),
        areas,
        person_id: account.person_id,
        email: account.email.clone(),
        notify_email: account.notify_email,
        duties: duty_list(&st, &viewer).await?,
        theme: account.theme.clone(),
        totp: account.has_totp(),
        passkeys: account.passkeys as u32,
        sso_linked: account.sso_subject.is_some(),
        sso_only: account.sso_only,
        fulfiller: account.is_admin || access::is_fulfiller(&st.pool, account.id).await?,
        language: sqlx::query_scalar("SELECT language FROM accounts WHERE id = $1")
            .bind(account.id)
            .fetch_one(&st.pool)
            .await?,
        password_change: account.initial_password
            && !account.sso_only
            && !st.config.demo
            && !sso_session(&st, &viewer).await?,
        team_only: viewer.team_only,
        team_size: crate::team::team_size(&st.pool, account.id).await? as u32,
    }))
}

/// Additional levels as assigned (not expanded by inheritance), with area names.
async fn duty_list(st: &AppState, viewer: &Viewer) -> ApiResult<Vec<model::dto::AreaDuty>> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT DISTINCT d.area_id, a.name, d.duty FROM area_duties d JOIN areas a ON a.id = d.area_id
         WHERE d.account_id = $1 OR d.group_id IN (SELECT group_id FROM group_members WHERE account_id = $1)
         ORDER BY a.name, d.duty",
    )
    .bind(viewer.account.id)
    .fetch_all(&st.pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(area_id, area_name, duty)| {
            model::access::Duty::parse(&duty).map(|duty| model::dto::AreaDuty { area_id, area_name, duty })
        })
        .collect())
}

/// At least 12 characters, not the user name, not a single repeated character.
pub fn check_new_password(password: &str, username: &str) -> ApiResult<()> {
    let len = password.chars().count();
    if len < 12 {
        return Err(ApiError::invalid("Das neue Passwort braucht mindestens 12 Zeichen."));
    }
    if len > 128 {
        return Err(ApiError::invalid("Das neue Passwort darf höchstens 128 Zeichen haben."));
    }
    if password.to_lowercase().contains(&username.to_lowercase()) {
        return Err(ApiError::invalid("Das Passwort darf den Benutzernamen nicht enthalten."));
    }
    let mut chars = password.chars();
    let first = chars.next();
    if chars.all(|c| Some(c) == first) {
        return Err(ApiError::invalid("Das Passwort besteht nur aus einem Zeichen."));
    }
    if easily_guessed(password) {
        return Err(ApiError::invalid(
            "Dieses Passwort ist leicht zu erraten (bekanntes Wort, Jahreszahl, Zahlen- oder Tastaturfolge). Bitte z. B. drei, vier zufällige Wörter nehmen.",
        ));
    }
    Ok(())
}

/// Words at the very top of leaked password lists, padded to 12 characters with appended digits or
/// symbols ("Passwort2026!", "Sommer2026!!"). NIST SP 800-63B 3.1.1.2 and
/// BSI IT-Grundschutz ORP.4 require rejecting such passwords.
const COMMON_WORDS: &[&str] = &[
    "passwort",
    "password",
    "passwd",
    "kennwort",
    "geheim",
    "secret",
    "qwertz",
    "qwerty",
    "asdfgh",
    "yxcvbn",
    "zxcvbn",
    "willkommen",
    "welcome",
    "hallo",
    "hello",
    "admin",
    "administrator",
    "root",
    "test",
    "start",
    "login",
    "changeme",
    "letmein",
    "iloveyou",
    "ichliebedich",
    "schatz",
    "master",
    "dragon",
    "monkey",
    "football",
    "fussball",
    "sunshine",
    "sommer",
    "winter",
    "fruehling",
    "frühling",
    "herbst",
    "summer",
    "spring",
    "autumn",
    "januar",
    "februar",
    "maerz",
    "märz",
    "april",
    "mai",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "dezember",
    "january",
    "february",
    "march",
    "may",
    "june",
    "july",
    "october",
    "december",
    "deutschland",
    "germany",
    "berlin",
    "hamburg",
    "muenchen",
    "münchen",
    "koeln",
    "köln",
    "frankfurt",
    "stuttgart",
    "firma",
    "company",
    "pakt",
    "benutzer",
    "user",
    "computer",
    "internet",
    "abc",
    "abcd",
    "abcdef",
    "service",
    "support",
    "office",
    "microsoft",
    "windows",
];

/// Easy to guess: after stripping digits and special characters at the start and end, a common word
/// remains (also doubled, e.g. "passwortpasswort") or nothing; or the whole is a numeric or keyboard sequence.
pub fn easily_guessed(password: &str) -> bool {
    let lower = password.to_lowercase();
    let core: String =
        lower.trim_matches(|c: char| !c.is_alphabetic()).chars().filter(|c| !c.is_whitespace()).collect();
    if core.chars().count() < 3 {
        return true;
    }
    let folded = core
        .replace('0', "o")
        .replace('1', "i")
        .replace('3', "e")
        .replace('4', "a")
        .replace('5', "s")
        .replace('@', "a")
        .replace('$', "s");
    for word in COMMON_WORDS {
        for candidate in [&core, &folded] {
            if candidate.as_str() == *word {
                return true;
            }
            // Repeated: "sommersommer", "qwertzqwertz"
            if candidate.len() > word.len()
                && candidate.len() % word.len() == 0
                && candidate.as_str() == word.repeat(candidate.len() / word.len())
            {
                return true;
            }
        }
    }
    // Sequences on the keyboard or in the alphabet: each character follows the previous one.
    const RUNS: &[&str] = &[
        "1234567890",
        "0987654321",
        "qwertzuiopü",
        "qwertyuiop",
        "asdfghjklöä",
        "asdfghjkl",
        "yxcvbnm",
        "zxcvbnm",
        "abcdefghijklmnopqrstuvwxyz",
    ];
    let compact: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    let chars: Vec<char> = compact.chars().collect();
    if chars.len() >= 2 {
        let in_run = |a: char, b: char| {
            RUNS.iter().any(|run| {
                let r: Vec<char> = run.chars().collect();
                r.windows(2).any(|w| w[0] == a && w[1] == b)
            })
        };
        let steps = chars.windows(2).filter(|w| in_run(w[0], w[1]) || w[0] == w[1]).count();
        if steps * 10 >= (chars.len() - 1) * 8 {
            return true;
        }
    }
    false
}

/// Signed in with Microsoft: the initial password then doesn't matter.
async fn sso_session(st: &AppState, viewer: &Viewer) -> Result<bool, sqlx::Error> {
    let method: Option<String> = sqlx::query_scalar("SELECT method FROM sessions WHERE token_hash = $1")
        .bind(&viewer.session.token_hash)
        .fetch_optional(&st.pool)
        .await?;
    Ok(method.is_some_and(|m| m.starts_with("Microsoft")))
}

pub async fn change_password(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    viewer: Viewer,
    Json(input): Json<PasswordChange>,
) -> ApiResult<StatusCode> {
    check_new_password(&input.new, &viewer.account.username)?;
    if input.new == input.current {
        return Err(ApiError::invalid("Das neue Passwort muss sich vom bisherigen unterscheiden."));
    }
    // Throttled like the login: someone who only has the session cookie must not be able to brute-force the password here.
    let key = format!("password:{}", viewer.account.id);
    let Some(attempt) = limiter::attempt(&st.pool, &key, addr.ip()).await? else {
        return Err(ApiError::too_many());
    };
    let hash = viewer.account.password_hash.clone();
    let current = input.current;
    let valid = match crypto::verify_password_limited(hash, current).await {
        Ok(valid) => valid,
        Err(err) => {
            attempt.forget(&st.pool).await?;
            return Err(err.into());
        }
    };
    if !valid {
        audit::record(
            &st,
            viewer.name(),
            "passwort_aenderung_abgelehnt",
            &format!("bisheriges Passwort falsch, von {}", addr.ip()),
        )
        .await?;
        return Err(ApiError::new(StatusCode::FORBIDDEN, "bad_credentials", "Das bisherige Passwort stimmt nicht."));
    }
    attempt.forget(&st.pool).await?;
    limiter::clear(&st.pool, &key).await?;
    let new = input.new;
    let new_hash = crypto::hash_password_limited(new).await?;
    sqlx::query("UPDATE accounts SET password_hash = $1, initial_password = false WHERE id = $2")
        .bind(new_hash)
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE account_id = $1 AND token_hash <> $2")
        .bind(viewer.account.id)
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?;
    audit::record(&st, viewer.name(), "passwort_geaendert", "andere Sitzungen beendet").await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Re-authentication

/// Which methods re-authentication offers: anyone with a second factor confirms with it
/// (only by passkey when a passkey is required); the password only counts for accounts with no second factor at all.
pub async fn reauth_options(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<model::dto::ReauthOptions>> {
    let passkey_only = access::passkey_required(&st.pool, viewer.account.id).await?;
    let account = &viewer.account;
    Ok(Json(model::dto::ReauthOptions {
        totp: account.has_totp() && !passkey_only,
        passkey: account.passkeys > 0,
        password: !account.mfa_enabled() && !account.sso_only,
    }))
}

pub async fn reauth(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    viewer: Viewer,
    Json(input): Json<model::dto::ReauthInput>,
) -> ApiResult<StatusCode> {
    if viewer.api_token.is_some() {
        return Err(ApiError::forbidden("Das geht nicht über API-Schlüssel."));
    }
    let account = &viewer.account;
    let key = format!("reauth:{}", account.id);
    let Some(attempt) = limiter::attempt(&st.pool, &key, addr.ip()).await? else {
        return Err(ApiError::too_many());
    };
    // Errors that are not guessing attempts (wrong method, Microsoft only) do not count.
    let ok = match reauth_check(&st, account, &input).await {
        Ok(ok) => ok,
        Err(err) => {
            attempt.forget(&st.pool).await?;
            return Err(err);
        }
    };
    if !ok {
        audit::record(&st, viewer.name(), "bestaetigung_fehlgeschlagen", &format!("von {}", addr.ip())).await?;
        return Err(if account.mfa_enabled() {
            invalid_code()
        } else {
            ApiError::new(StatusCode::UNAUTHORIZED, "bad_credentials", "Das Passwort stimmt nicht.")
        });
    }
    attempt.forget(&st.pool).await?;
    limiter::clear(&st.pool, &key).await?;
    sqlx::query("UPDATE sessions SET reauth_at = now() WHERE token_hash = $1")
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?;
    let how = if account.mfa_enabled() { "mit Authenticator-App" } else { "mit Passwort" };
    audit::record(&st, viewer.name(), "erneut_bestaetigt", how).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Checks the re-authentication response: code from the app or (only without a second factor) the password.
async fn reauth_check(st: &AppState, account: &AccountRow, input: &model::dto::ReauthInput) -> ApiResult<bool> {
    let passkey_only = access::passkey_required(&st.pool, account.id).await?;
    Ok(if account.mfa_enabled() {
        if passkey_only || !account.has_totp() {
            return Err(ApiError::conflict("Bitte mit dem Passkey bestätigen."));
        }
        let blob = account.totp_secret.as_ref().ok_or_else(ApiError::internal)?;
        let secret = st.keys.decrypt(&format!("totp:{}", account.id), blob).ok_or_else(ApiError::internal)?;
        match totp::verify(&secret, &input.code, now_secs(), account.totp_last_step) {
            Some(step) => {
                sqlx::query("UPDATE accounts SET totp_last_step = $1 WHERE id = $2 AND totp_last_step < $1")
                    .bind(step)
                    .bind(account.id)
                    .execute(&st.pool)
                    .await?
                    .rows_affected()
                    == 1
            }
            None => false,
        }
    } else if account.sso_only {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "reauth_impossible",
            "Bitte zur Bestätigung einmal abmelden und neu mit Microsoft anmelden; danach geht dieser Schritt zehn Minuten lang ohne Rückfrage. Mit einem Passkey oder der Authenticator-App bestätigst du künftig direkt.",
        ));
    } else {
        let hash = account.password_hash.clone();
        let password = input.password.clone();
        crypto::verify_password_limited(hash, password).await?
    })
}

#[cfg(test)]
mod tests {
    use super::{LoginNext, Stage, easily_guessed, stage_after_password};

    #[test]
    fn existing_factor_is_checked_before_any_setup() {
        // Authenticator app, group requires a passkey that is missing: code first, not straight to the setup.
        assert!(matches!(stage_after_password(true, true, true), (Stage::Mfa, LoginNext::MfaVerify)));
        assert!(matches!(stage_after_password(true, false, false), (Stage::Mfa, LoginNext::MfaVerify)));
        // No factor yet: setup when required, otherwise done.
        assert!(matches!(stage_after_password(false, false, true), (Stage::Setup, LoginNext::MfaSetup)));
        assert!(matches!(stage_after_password(false, true, false), (Stage::Setup, LoginNext::MfaSetup)));
        assert!(matches!(stage_after_password(false, false, false), (Stage::Full, LoginNext::Done)));
    }

    #[test]
    fn common_passwords_are_refused() {
        for weak in [
            "Passwort2026!",
            "Sommer2026!!",
            "123456789012",
            "qwertzuiop12",
            "P@ssw0rd2026",
            "!!Willkommen1",
            "passwortpasswort",
            "abcdefghijkl",
            "aaaaaaaaaaab",
        ] {
            assert!(easily_guessed(weak), "{weak} should be rejected");
        }
        for good in ["Weiche hinter Gleis sieben", "ein langes Passwort 7", "kXp7-mQ2v-Lr9w", "Bahnhof Kaffee Wolke 3"]
        {
            assert!(!easily_guessed(good), "{good} should be accepted");
        }
    }
}
