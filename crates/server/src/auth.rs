//! Sessions and the check of every request.
//!
//! A session has a stage: `mfa` (password correct, second factor missing), `setup`
//! (second factor mandatory but not yet set up) or `full`. Only `full` may
//! see data. The cookie contains a random token; only its hash is stored.
//! State-changing requests additionally need the session's CSRF value in the `X-CSRF-Token` header.

use std::collections::HashMap;

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::IntoResponse;
use model::access::{Duty, Level};

use crate::access;
use crate::crypto::{constant_time_eq, random_token, sha256_hex};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// After 30 minutes without a request the session ends, at the latest after 10 hours.
const IDLE_SECS: i64 = 30 * 60;
const ABSOLUTE_SECS: i64 = 10 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Mfa,
    Setup,
    Full,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Mfa => "mfa",
            Stage::Setup => "setup",
            Stage::Full => "full",
        }
    }

    fn parse(value: &str) -> Option<Stage> {
        match value {
            "mfa" => Some(Stage::Mfa),
            "setup" => Some(Stage::Setup),
            "full" => Some(Stage::Full),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct AccountRow {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub is_admin: bool,
    pub active: bool,
    pub totp_secret: Option<Vec<u8>>,
    pub totp_pending: Option<Vec<u8>>,
    pub totp_last_step: i64,
    pub person_id: Option<i64>,
    pub email: String,
    pub notify_email: bool,
    pub theme: String,
    pub sso_subject: Option<String>,
    pub sso_only: bool,
    pub passkeys: i64,
    /// Initial password from the administrator, not yet changed.
    pub initial_password: bool,
}

pub const ACCOUNT_COLUMNS: &str = "id, username, display_name, password_hash, is_admin, active, totp_secret, totp_pending, \
     totp_last_step, person_id, email, notify_email, theme, sso_subject, sso_only, initial_password, \
     (SELECT COUNT(*) FROM passkeys k WHERE k.account_id = accounts.id) AS passkeys";

impl AccountRow {
    /// Second factor present: authenticator app or at least one passkey.
    pub fn mfa_enabled(&self) -> bool {
        self.has_totp() || self.passkeys > 0
    }

    pub fn has_totp(&self) -> bool {
        self.totp_secret.is_some()
    }
}

pub async fn load_account(st: &AppState, id: i64) -> Result<Option<AccountRow>, sqlx::Error> {
    sqlx::query_as(&format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = $1"))
        .bind(id)
        .fetch_optional(&st.pool)
        .await
}

#[derive(Clone, Debug)]
pub struct Session {
    pub token_hash: String,
    pub account_id: i64,
    pub stage: Stage,
    pub csrf: String,
    /// Signed in or confirmed with a passkey (for groups that require a passkey).
    pub passkey: bool,
    /// Seconds since login or the last re-confirmation.
    pub reauth_age: i64,
    /// Seconds until the session ends without activity.
    pub idle_left: i64,
    /// Seconds until the fixed end of the session (maximum lifetime), regardless of activity.
    pub absolute_left: i64,
}

/// Header with which the UI marks background requests (bell): they do not count as
/// activity, otherwise an open tab would keep the session alive indefinitely.
pub const BACKGROUND_HEADER: &str = "x-pakt-background";

/// Address of the request (after `web::real_ip`, i.e. the real one behind the proxy).
pub fn client_ip(parts: &Parts) -> Option<std::net::IpAddr> {
    parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|ConnectInfo(addr)| addr.ip())
}

/// Who is asking: address and browser, for the list of sessions.
#[derive(Clone, Debug, Default)]
pub struct Client {
    pub ip: String,
    pub agent: String,
}

impl Client {
    pub fn from_parts(parts: &Parts) -> Self {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip().to_string())
            .unwrap_or_default();
        let agent: String = parts
            .headers
            .get(header::USER_AGENT)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect();
        Self { ip, agent }
    }
}

impl FromRequestParts<AppState> for Client {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _st: &AppState) -> Result<Self, Self::Rejection> {
        Ok(Client::from_parts(parts))
    }
}

pub fn cookie_name(st: &AppState) -> &'static str {
    if st.config.secure { "__Host-bt" } else { "bt" }
}

pub fn session_cookie(st: &AppState, token: &str) -> HeaderValue {
    let secure = if st.config.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{}={token}; Path=/; HttpOnly; SameSite=Strict{secure}", cookie_name(st)))
        .expect("token is URL-safe")
}

pub fn clear_cookie(st: &AppState) -> HeaderValue {
    let secure = if st.config.secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}", cookie_name(st)))
        .expect("fixed value")
}

fn read_cookie(parts: &Parts, name: &str) -> Option<String> {
    parts
        .headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_string())
}

/// Create a session and return the cookie token and CSRF value.
/// `method` identifies the sign-in method.
pub async fn create_session(
    st: &AppState,
    account_id: i64,
    stage: Stage,
    client: &Client,
    method: &str,
) -> Result<(String, String), sqlx::Error> {
    let token = random_token();
    let csrf = random_token();
    sqlx::query(
        "INSERT INTO sessions (token_hash, account_id, stage, csrf, ip, user_agent, method, passkey)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(sha256_hex(token.as_bytes()))
    .bind(account_id)
    .bind(stage.as_str())
    .bind(&csrf)
    .bind(&client.ip)
    .bind(&client.agent)
    .bind(method)
    .bind(method.contains("Passkey"))
    .execute(&st.pool)
    .await?;
    Ok((token, csrf))
}

pub async fn delete_session(st: &AppState, token_hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(token_hash).execute(&st.pool).await?;
    Ok(())
}

pub async fn end_all_sessions(st: &AppState, account_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE account_id = $1").bind(account_id).execute(&st.pool).await?;
    Ok(())
}

/// Session from the cookie, if valid. Expired ones are deleted.
pub async fn current_session(st: &AppState, parts: &Parts) -> Result<Option<Session>, sqlx::Error> {
    let Some(token) = read_cookie(parts, cookie_name(st)) else { return Ok(None) };
    let token_hash = sha256_hex(token.as_bytes());
    // Age and idle time are computed by the database so that all instances use the same clock.
    let row: Option<(i64, String, String, i64, i64, bool, i64)> = sqlx::query_as(
        "SELECT account_id, stage, csrf,
                EXTRACT(EPOCH FROM now() - created_at)::bigint,
                EXTRACT(EPOCH FROM now() - last_seen_at)::bigint,
                passkey,
                EXTRACT(EPOCH FROM now() - reauth_at)::bigint
         FROM sessions WHERE token_hash = $1",
    )
    .bind(&token_hash)
    .fetch_optional(&st.pool)
    .await?;
    let Some((account_id, stage, csrf, age, idle, passkey, reauth_age)) = row else { return Ok(None) };
    let Some(stage) = Stage::parse(&stage) else {
        delete_session(st, &token_hash).await?;
        return Ok(None);
    };
    // Incomplete sign-ins expire after 10 minutes.
    let idle_limit = if stage == Stage::Full { IDLE_SECS } else { 10 * 60 };
    if idle > idle_limit || age > ABSOLUTE_SECS {
        delete_session(st, &token_hash).await?;
        return Ok(None);
    }
    let background = parts.headers.contains_key(BACKGROUND_HEADER);
    // The time is written at most every 30 seconds; until then the measured idle time applies.
    let idle = if !background && idle > 30 {
        sqlx::query("UPDATE sessions SET last_seen_at = now() WHERE token_hash = $1")
            .bind(&token_hash)
            .execute(&st.pool)
            .await?;
        0
    } else {
        idle
    };
    let absolute_left = (ABSOLUTE_SECS - age).max(0);
    let idle_left = (idle_limit - idle).min(absolute_left).max(0);
    Ok(Some(Session { token_hash, account_id, stage, csrf, passkey, reauth_age, idle_left, absolute_left }))
}

pub fn check_csrf(parts: &Parts, session: &Session) -> ApiResult<()> {
    if matches!(parts.method, Method::GET | Method::HEAD) {
        return Ok(());
    }
    let sent = parts.headers.get("x-csrf-token").and_then(|value| value.to_str().ok()).unwrap_or("");
    if constant_time_eq(sent, &session.csrf) {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::FORBIDDEN, "csrf", "Die Anfrage ist abgelaufen. Bitte die Seite neu laden."))
    }
}

/// Session in any stage, for the second factor and its setup.
pub struct AnySession {
    pub session: Session,
    pub account: AccountRow,
}

impl FromRequestParts<AppState> for AnySession {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let session = current_session(st, parts).await?.ok_or_else(ApiError::unauthorized)?;
        let Some(account) = load_account(st, session.account_id).await?.filter(|account| account.active) else {
            delete_session(st, &session.token_hash).await?;
            return Err(ApiError::unauthorized());
        };
        check_csrf(parts, &session)?;
        if session.stage == Stage::Full {
            initial_password_gate(parts, st, &session, &account).await?;
        }
        Ok(Self { session, account })
    }
}

/// Fully logged-in account with its levels and additional levels per area.
pub struct Viewer {
    pub session: Session,
    pub account: AccountRow,
    pub levels: HashMap<i64, Level>,
    pub duties: HashMap<i64, Vec<Duty>>,
    /// Signed in via an API key (its ID) instead of a browser session.
    pub api_token: Option<i64>,
    /// Pure manager: sees only "My team" (allowlist in `team::allowed`).
    pub team_only: bool,
}

impl Viewer {
    pub fn level(&self, area_id: i64) -> Level {
        self.levels.get(&area_id).copied().unwrap_or_default()
    }

    /// Does the account have the additional level in this area (administrators always)?
    pub fn duty(&self, area_id: i64, duty: Duty) -> bool {
        self.duties.get(&area_id).is_some_and(|duties| duties.contains(&duty))
    }

    /// Does the account have the additional level anywhere?
    pub fn any_duty(&self, duty: Duty) -> bool {
        self.account.is_admin || self.duties.values().any(|duties| duties.contains(&duty))
    }

    /// See or the additional level: for pages that an additional level opens.
    pub fn sees_for(&self, area_id: i64, duty: Duty) -> bool {
        self.level(area_id).can_view() || self.duty(area_id, duty)
    }

    pub fn name(&self) -> &str {
        &self.account.display_name
    }
}

impl FromRequestParts<AppState> for Viewer {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        if let Some(token) = api_bearer(parts) {
            return token_viewer(parts, st, &token).await;
        }
        let AnySession { session, mut account } = AnySession::from_request_parts(parts, st).await?;
        account.is_admin &= !crate::db::admin_off();
        match session.stage {
            Stage::Full => {}
            Stage::Mfa => {
                return Err(ApiError::new(
                    StatusCode::UNAUTHORIZED,
                    "mfa_pending",
                    "Bitte den zweiten Faktor eingeben.",
                ));
            }
            Stage::Setup => return Err(ApiError::mfa_setup_required()),
        }
        // Also applies if the account only joined a group with this requirement during the session.
        if !account.mfa_enabled() && access::mfa_required(&st.pool, account.id).await? {
            return Err(ApiError::mfa_setup_required());
        }
        // Passkey requirement: without a passkey, set one up; with a passkey (but signed in differently), confirm.
        if !session.passkey && access::passkey_required(&st.pool, account.id).await? {
            if account.passkeys == 0 {
                return Err(ApiError::mfa_setup_required());
            }
            sqlx::query("UPDATE sessions SET stage = 'mfa' WHERE token_hash = $1")
                .bind(&session.token_hash)
                .execute(&st.pool)
                .await?;
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "mfa_pending", "Bitte mit dem Passkey bestätigen."));
        }
        let levels = access::levels_for(&st.pool, account.id, account.is_admin).await?;
        let duties = access::duties_for(&st.pool, account.id, account.is_admin).await?;
        let team_only = team_gate(parts, st, &account, &levels, &duties).await?;
        Ok(Self { session, account, levels, duties, api_token: None, team_only })
    }
}

/// The administrator knows the initial password, and possibly a chat history does too: until the user sets their own password,
/// nothing but logging out and changing the password is allowed. Not in the demo instance (PAKT_DEMO), where the logins stay fixed.
async fn initial_password_gate(parts: &Parts, st: &AppState, session: &Session, account: &AccountRow) -> ApiResult<()> {
    if !account.initial_password || account.sso_only || st.config.demo || password_change_allowed(&api_path(parts)) {
        return Ok(());
    }
    // Whoever signed in with Microsoft does not know the initial password and cannot "change" it.
    let method: Option<String> = sqlx::query_scalar("SELECT method FROM sessions WHERE token_hash = $1")
        .bind(&session.token_hash)
        .fetch_optional(&st.pool)
        .await?;
    if method.is_some_and(|m| m.starts_with("Microsoft")) {
        return Ok(());
    }
    Err(ApiError::new(StatusCode::FORBIDDEN, "password_change_required", "Bitte zuerst das Startpasswort ändern."))
}

/// Allowed with an initial password: the session, logging out, loading the own account and changing the password.
fn password_change_allowed(path: &str) -> bool {
    matches!(path, "/session" | "/logout" | "/me" | "/me/password")
}

/// Prefix of API keys for other systems (agents have `rga_`).
pub const API_TOKEN_PREFIX: &str = "rgt_";

fn api_bearer(parts: &Parts) -> Option<String> {
    let value = parts.headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?.trim();
    token.starts_with(API_TOKEN_PREFIX).then(|| token.to_string())
}

/// Login via an API key: acts on behalf of its account, with its levels and under
/// the same row-level security. Read-only keys may only GET; CSRF is not needed because no cookie is involved.
async fn token_viewer(parts: &Parts, st: &AppState, token: &str) -> ApiResult<Viewer> {
    let invalid = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Der API-Schlüssel ist ungültig, abgelaufen oder widerrufen.",
        )
    };
    let row: Option<(i64, i64, String, bool, i64, Vec<String>)> = sqlx::query_as(
        "SELECT id, account_id, scope,
                revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now()),
                COALESCE(EXTRACT(EPOCH FROM now() - last_used_at)::bigint, 1000000),
                networks
         FROM api_tokens WHERE token_hash = $1",
    )
    .bind(sha256_hex(token.as_bytes()))
    .fetch_optional(&st.pool)
    .await?;
    let Some((id, account_id, scope, valid, idle, networks)) = row else { return Err(invalid()) };
    if !valid {
        return Err(invalid());
    }
    if !crate::net::allowed(&networks, client_ip(parts)) {
        return Err(ApiError::forbidden("Dieser API-Schlüssel gilt nicht aus diesem Netz."));
    }
    if scope != "write" && !matches!(parts.method, Method::GET | Method::HEAD) {
        return Err(ApiError::forbidden("Dieser API-Schlüssel darf nur lesen."));
    }
    // Own account (password, sessions, passkeys) and administration never via keys.
    let path = api_path(parts);
    if ["/me", "/passkeys", "/admin", "/notifications", "/views", "/export"]
        .iter()
        .any(|p| path == *p || path.starts_with(&format!("{p}/")))
    {
        return Err(ApiError::forbidden("Das eigene Konto und die Verwaltung gehen nicht über API-Schlüssel."));
    }
    let mut account = load_account(st, account_id).await?.filter(|account| account.active).ok_or_else(invalid)?;
    // A key has neither a second factor nor re-confirmation. With an administrator's levels it may therefore
    // only read: whoever steals it cannot approve, assign or revoke anything with it.
    if account.is_admin && !matches!(parts.method, Method::GET | Method::HEAD) {
        return Err(ApiError::forbidden(
            "Der Schlüssel eines Administratorkontos darf nur lesen. Für schreibende Anbindungen gibt es ein eigenes Konto mit den nötigen Stufen.",
        ));
    }
    account.is_admin &= !crate::db::admin_off();
    if idle > 60 {
        sqlx::query("UPDATE api_tokens SET last_used_at = now() WHERE id = $1").bind(id).execute(&st.pool).await?;
    }
    let levels = access::levels_for(&st.pool, account.id, account.is_admin).await?;
    let duties = access::duties_for(&st.pool, account.id, account.is_admin).await?;
    let team_only = team_gate(parts, st, &account, &levels, &duties).await?;
    let session = Session {
        token_hash: format!("api:{id}"),
        account_id,
        stage: Stage::Full,
        csrf: String::new(),
        passkey: false,
        reauth_age: i64::MAX,
        idle_left: i64::MAX,
        absolute_left: i64::MAX,
    };
    Ok(Viewer { session, account, levels, duties, api_token: Some(id), team_only })
}

/// Path of the request without `/api` (in nested routers `/api` is missing anyway).
fn api_path(parts: &Parts) -> String {
    let path = parts
        .extensions
        .get::<axum::extract::OriginalUri>()
        .map(|uri| uri.path().to_string())
        .unwrap_or_else(|| parts.uri.path().to_string());
    path.strip_prefix("/api").map(str::to_string).unwrap_or(path)
}

/// Pure managers may only do what is on the allowlist. Returns whether the account is one.
async fn team_gate(
    parts: &Parts,
    st: &AppState,
    account: &AccountRow,
    levels: &HashMap<i64, Level>,
    duties: &HashMap<i64, Vec<Duty>>,
) -> ApiResult<bool> {
    let team_only = crate::team::team_only(&st.pool, account, levels, duties).await?;
    if team_only && !crate::team::allowed(&api_path(parts)) {
        return Err(ApiError::forbidden("Diese Seite gibt es für Führungskräfte nicht."));
    }
    Ok(team_only)
}

/// Administrators only.
pub struct Admin(pub Viewer);

impl FromRequestParts<AppState> for Admin {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let viewer = Viewer::from_request_parts(parts, st).await?;
        if viewer.api_token.is_some() {
            return Err(ApiError::forbidden("Verwaltung geht nicht über API-Schlüssel."));
        }
        if crate::db::admin_off() {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "admin_network",
                "Die Verwaltung ist aus diesem Netz nicht erreichbar.",
            ));
        }
        if !viewer.account.is_admin {
            return Err(ApiError::forbidden("Das dürfen nur Administratoren."));
        }
        Ok(Self(viewer))
    }
}

/// Middleware for `/api`: outside the administration networks no account counts as admin, neither in the service
/// nor in row-level security (`db::ADMIN_OFF`, `bt.no_admin`). A stolen admin cookie does not help there.
pub async fn admin_net(
    State(st): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let ip = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|ConnectInfo(addr)| addr.ip());
    let off = match admin_networks(&st).await {
        Ok(networks) => !crate::net::allowed(&networks, ip),
        Err(err) => return ApiError::from(err).into_response(),
    };
    crate::db::ADMIN_OFF.scope(off, next.run(request)).await
}

/// Networks from which administration is reachable (empty = everywhere).
pub async fn admin_networks(st: &AppState) -> Result<Vec<String>, sqlx::Error> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'admin_networks'").fetch_optional(&st.pool).await?;
    Ok(value.unwrap_or_default().split(',').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect())
}

/// Session methods (`sessions.method`) after a second factor confirmed with a code. `session::mfa_verify`
/// also uses them for a session that moves on to the mandatory passkey setup.
pub const CODE_CONFIRMED_METHODS: [&str; 2] = ["Passwort und Authenticator-App", "Passwort und Wiederherstellungscode"];

/// Whether a session in stage `setup` may add a factor: without an existing factor there is nothing to
/// confirm; with one, it must have been confirmed in this session (code entered in `mfa_verify`).
pub fn setup_may_add_factor(has_factor: bool, method: &str) -> bool {
    !has_factor || CODE_CONFIRMED_METHODS.contains(&method)
}

/// New or removed login method (passkey, authenticator app): whoever has only stolen a session cookie
/// must not be able to set up their own permanent access with it. In a full session the same
/// time limit as for critical steps therefore applies. During the mandatory setup (stage `setup`) the
/// session only lasts a few minutes anyway; if the account already has a factor there, it must have been
/// confirmed in this session (otherwise the password alone would open a new login method).
pub async fn require_recent_for_factor(st: &AppState, session: &Session, account: &AccountRow) -> ApiResult<()> {
    match session.stage {
        Stage::Full if session.reauth_age > st.config.reauth_secs => {
            Err(ApiError::new(StatusCode::FORBIDDEN, "reauth_required", "Bitte zur Sicherheit erneut bestätigen."))
        }
        Stage::Full => Ok(()),
        Stage::Mfa => Err(ApiError::forbidden("Bitte zuerst den zweiten Faktor eingeben.")),
        Stage::Setup if !account.mfa_enabled() => Ok(()),
        Stage::Setup => {
            let method: Option<String> = sqlx::query_scalar("SELECT method FROM sessions WHERE token_hash = $1")
                .bind(&session.token_hash)
                .fetch_optional(&st.pool)
                .await?;
            if setup_may_add_factor(true, method.as_deref().unwrap_or("")) {
                Ok(())
            } else {
                Err(ApiError::forbidden("Bitte zuerst den zweiten Faktor eingeben."))
            }
        }
    }
}

/// Critical step: requires a fresh login or re-confirmation (passkey, code or,
/// without a second factor, password). The UI asks on `reauth_required` and retries.
pub fn require_recent(st: &AppState, viewer: &Viewer) -> ApiResult<()> {
    if viewer.api_token.is_some() {
        return Err(ApiError::forbidden("Das geht nicht über API-Schlüssel."));
    }
    if viewer.session.reauth_age > st.config.reauth_secs {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "reauth_required", "Bitte zur Sicherheit erneut bestätigen."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::setup_may_add_factor;

    #[test]
    fn setup_with_existing_factor_needs_confirmed_code() {
        // No factor yet: the mandatory setup is the only way in.
        assert!(setup_may_add_factor(false, "Passwort"));
        // Existing factor: only after the code was entered in this session.
        assert!(!setup_may_add_factor(true, "Passwort"));
        assert!(!setup_may_add_factor(true, ""));
        assert!(setup_may_add_factor(true, "Passwort und Authenticator-App"));
        assert!(setup_may_add_factor(true, "Passwort und Wiederherstellungscode"));
    }
}
