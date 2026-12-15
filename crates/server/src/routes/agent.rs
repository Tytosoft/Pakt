//! Interface for the agent in the company network (tools/agent/pakt-agent.ps1).
//!
//! The agent authenticates with its own key (`Authorization: Bearer rga_…`), which an
//! administrator creates under Administration → Connections. It delivers snapshots from Active
//! Directory, Entra ID, file servers and Exchange and, if it is allowed to write, fetches approved
//! changes. Pakt itself never connects into the company network and holds no credentials for it.
//!
//! Each snapshot replaces the previous state per system. Afterwards the database matches accounts to
//! people (`bt_match_directory`) and recomputes the deviations (`bt_refresh_drifts`).

use std::collections::HashSet;

use axum::Json;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::crypto::{random_token, sha256_hex};
use crate::error::{ApiError, ApiResult};
use crate::fulfil::{self, TASK_SELECT, TaskRow};
use crate::state::AppState;

/// Maximum amounts per delivery, so a faulty agent cannot flood the database.
const MAX_ROWS: usize = 500_000;

pub fn new_token() -> String {
    format!("rga_{}{}", random_token(), random_token())
}

pub struct Agent {
    pub id: i64,
    pub name: String,
    pub writes: bool,
}

impl FromRequestParts<AppState> for Agent {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|t| t.starts_with("rga_") && t.len() < 200)
            .ok_or_else(ApiError::unauthorized)?;
        let row: Option<(i64, String, bool, Vec<String>)> =
            sqlx::query_as("SELECT id, name, writes, networks FROM connectors WHERE token_hash = $1 AND active")
                .bind(sha256_hex(token.as_bytes()))
                .fetch_optional(&st.pool)
                .await?;
        let (id, name, writes, networks) = row.ok_or_else(ApiError::unauthorized)?;
        if !crate::net::allowed(&networks, crate::auth::client_ip(parts)) {
            let ip = crate::auth::client_ip(parts).map(|ip| ip.to_string()).unwrap_or_default();
            crate::audit::record(st, &name, "agent_abgewiesen", &format!("Anfrage aus nicht erlaubtem Netz ({ip})"))
                .await?;
            return Err(ApiError::forbidden("Dieser Agent gilt nicht aus diesem Netz."));
        }
        let agent = parts.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
        let version: String = agent.strip_prefix("pakt-agent/").unwrap_or("").chars().take(40).collect();
        sqlx::query("UPDATE connectors SET last_seen_at = now(), agent_version = CASE WHEN $2 = '' THEN agent_version ELSE $2 END WHERE id = $1")
            .bind(id)
            .bind(version)
            .execute(&st.pool)
            .await?;
        Ok(Agent { id, name, writes })
    }
}

// ---------------------------------------------------------------- Sign-in with one-time code

/// Alphabet without ambiguous characters, in groups of four: "7K4M-QX2P-9HTR-C3WD" (80 bits).
pub fn new_code() -> String {
    let raw = crate::crypto::random_code(16);
    raw.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
}

pub fn code_hash(code: &str) -> String {
    let normal: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    sha256_hex(normal.as_bytes())
}

/// The agent exchanges the one-time code for its key. The code is valid once and for 24 hours; after
/// that only the agent knows the key, only its hash is stored here.
pub async fn enroll(
    State(st): State<AppState>,
    parts: Parts,
    Json(input): Json<model::dto::EnrollInput>,
) -> ApiResult<Json<model::dto::EnrollResult>> {
    let ip = crate::auth::client_ip(&parts).ok_or_else(ApiError::unauthorized)?;
    if crate::limiter::blocked(&st.pool, &format!("enroll:{ip}"), ip).await? {
        return Err(ApiError::too_many());
    }
    let mut tx = st.pool.begin().await?;
    let row: Option<(i64, i64, String, Vec<String>)> = sqlx::query_as(
        "UPDATE connector_enrollments e SET used_at = now(), used_from = $2
         FROM connectors c WHERE e.code_hash = $1 AND e.used_at IS NULL AND e.expires_at > now() AND c.id = e.connector_id AND c.active
         RETURNING e.id, c.id, c.name, c.networks",
    )
    .bind(code_hash(&input.code))
    .bind(ip.to_string())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((_, connector, name, networks)) = row else {
        drop(tx);
        crate::limiter::fail(&st.pool, &format!("enroll:{ip}"), ip).await?;
        audit::record(
            &st,
            "Agent",
            "agent_anmeldung_abgelehnt",
            &format!("Einmal-Code ungültig, verbraucht oder abgelaufen, von {ip}"),
        )
        .await?;
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "bad_code",
            "Der Einmal-Code ist ungültig, verbraucht oder abgelaufen.",
        ));
    };
    if !crate::net::allowed(&networks, Some(ip)) {
        drop(tx);
        audit::record(&st, &name, "agent_abgewiesen", &format!("Anmeldung aus nicht erlaubtem Netz ({ip})")).await?;
        return Err(ApiError::forbidden("Dieser Agent gilt nicht aus diesem Netz."));
    }
    let token = new_token();
    sqlx::query("UPDATE connectors SET token_hash = $2, host = CASE WHEN $3 = '' THEN host ELSE $3 END WHERE id = $1")
        .bind(connector)
        .bind(sha256_hex(token.as_bytes()))
        .bind(text(&input.host, 100))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(
        &st,
        &format!("Agent {name}"),
        "agent_angemeldet",
        &format!(
            "mit Einmal-Code von {ip}{}",
            if input.host.is_empty() { String::new() } else { format!(" ({})", text(&input.host, 100)) }
        ),
    )
    .await?;
    Ok(Json(model::dto::EnrollResult { token, name }))
}

// ---------------------------------------------------------------- Self-update

/// New version of the agent: only if the package has a valid signature.
pub async fn update_info(State(st): State<AppState>, _agent: Agent) -> axum::Json<model::dto::AgentUpdate> {
    let info = match crate::updates::agent_package(&st.config.agent_dir) {
        Some(p) if p.problem.is_empty() => {
            model::dto::AgentUpdate { available: true, version: p.version, sha256: p.sha256, signature: p.signature }
        }
        _ => model::dto::AgentUpdate::default(),
    };
    axum::Json(info)
}

pub async fn update_script(State(st): State<AppState>, agent: Agent) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let package = crate::updates::agent_package(&st.config.agent_dir)
        .filter(|p| p.problem.is_empty())
        .ok_or_else(ApiError::not_found)?;
    crate::audit::record(&st, &agent.name, "agent_aktualisierung", &format!("Version {} geladen", package.version))
        .await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], package.bytes).into_response())
}

// ---------------------------------------------------------------- Snapshot

#[derive(Deserialize, Default)]
pub struct DirAccount {
    pub id: String,
    pub login: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mail: String,
    #[serde(default)]
    pub employee_id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// ISO 8601, e.g. `2026-11-03T08:12:00Z`
    #[serde(default)]
    pub last_logon: String,
    #[serde(default)]
    pub created: String,
    /// Organisational unit from top to bottom, e.g. "Firma/Vertrieb" (agent 1.2 and later).
    #[serde(default)]
    pub ou: String,
    #[serde(default)]
    pub department: String,
    #[serde(default)]
    pub title: String,
    /// Sign-in name of the manager.
    #[serde(default)]
    pub manager: String,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Default)]
pub struct DirGroup {
    pub name: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub description: String,
    /// Groups the account is a direct member of (for access paths, agent 1.2 and later).
    #[serde(default)]
    pub groups: Vec<String>,
    /// Last use per account, if the agent knows it (e.g. from an application's sign-in logs).
    #[serde(default)]
    pub usage: std::collections::HashMap<String, String>,
}

#[derive(Deserialize, Default)]
pub struct Directory {
    #[serde(default)]
    pub accounts: Vec<DirAccount>,
    #[serde(default)]
    pub groups: Vec<DirGroup>,
}

#[derive(Deserialize)]
pub struct Ace {
    pub path: String,
    pub identity: String,
    #[serde(default)]
    pub sid: String,
    pub kind: String,
    pub rights: String,
    #[serde(default)]
    pub inherited: bool,
    #[serde(default)]
    pub deny: bool,
}

#[derive(Deserialize, Default)]
pub struct Files {
    #[serde(default)]
    pub acls: Vec<Ace>,
}

#[derive(Deserialize)]
pub struct MailboxPermission {
    pub mailbox: String,
    pub login: String,
    pub right: String,
}

#[derive(Deserialize, Default)]
pub struct Exchange {
    #[serde(default)]
    pub permissions: Vec<MailboxPermission>,
}

#[derive(Deserialize, Default)]
pub struct Systems {
    pub ad: Option<Directory>,
    pub entra: Option<Directory>,
    pub files: Option<Files>,
    pub exchange: Option<Exchange>,
}

#[derive(Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub host: String,
    pub systems: Systems,
    /// Error while reading, e.g. an unreachable file server.
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Serialize)]
pub struct SnapshotResult {
    pub systems: Vec<String>,
    pub accounts: usize,
    pub matched: i64,
    pub drifts: i32,
}

fn text(value: &str, max: usize) -> String {
    value.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

/// ISO timestamp; invalid or empty values become "unknown".
fn timestamp(value: &str) -> Option<String> {
    let value = value.trim();
    let ok = value.len() >= 10
        && value.len() <= 40
        && value.get(..4).is_some_and(|year| year.bytes().all(|b| b.is_ascii_digit()))
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "-:.+ ".contains(c));
    ok.then(|| value.to_string())
}

async fn claim_system(conn: &mut sqlx::PgConnection, agent: &Agent, system: &str) -> ApiResult<()> {
    let owner: Option<(i64, String)> = sqlx::query_as(
        "SELECT s.connector_id, c.name FROM snapshot_systems s JOIN connectors c ON c.id = s.connector_id WHERE s.system = $1 AND c.active",
    )
    .bind(system)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((owner, name)) = owner
        && owner != agent.id
    {
        return Err(ApiError::conflict(format!("{system} meldet schon der Agent „{name}“.")));
    }
    Ok(())
}

async fn store_directory(
    conn: &mut sqlx::PgConnection,
    agent: &Agent,
    system: &str,
    dir: &Directory,
) -> ApiResult<String> {
    if dir.accounts.len() > MAX_ROWS || dir.groups.iter().map(|g| g.members.len()).sum::<usize>() > MAX_ROWS {
        return Err(ApiError::invalid("Zu viele Einträge in einer Lieferung."));
    }
    claim_system(&mut *conn, agent, system).await?;
    sqlx::query("DELETE FROM directory_accounts WHERE system = $1").bind(system).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM directory_members WHERE system = $1").bind(system).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM directory_groups WHERE system = $1").bind(system).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM directory_nesting WHERE system = $1").bind(system).execute(&mut *conn).await?;
    let mut seen = HashSet::new();
    let (mut ids, mut logins, mut names, mut mails, mut employees, mut enabled, mut logons, mut created) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut ous, mut departments, mut titles, mut managers) = (vec![], vec![], vec![], vec![]);
    for account in &dir.accounts {
        let id = text(&account.id, 200);
        let login = text(&account.login, 256);
        if id.is_empty() || login.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        ids.push(id);
        logins.push(login);
        names.push(text(&account.name, 200));
        mails.push(text(&account.mail, 200).to_lowercase());
        employees.push(text(&account.employee_id, 64));
        enabled.push(account.enabled);
        logons.push(timestamp(&account.last_logon));
        created.push(timestamp(&account.created));
        ous.push(text(&account.ou, 500));
        departments.push(text(&account.department, 120));
        titles.push(text(&account.title, 120));
        managers.push(text(&account.manager, 256));
    }
    sqlx::query(
        "INSERT INTO directory_accounts (connector_id, system, ext_id, login, display_name, mail, employee_id, enabled, last_logon, created,
                                         ou, department, job_title, manager_login)
         SELECT $1, $2, i, l, n, m, e, en, lo::timestamptz, cr::timestamptz, ou, de, ti, ma
         FROM unnest($3::text[], $4::text[], $5::text[], $6::text[], $7::text[], $8::bool[], $9::text[], $10::text[],
                     $11::text[], $12::text[], $13::text[], $14::text[])
              AS x(i, l, n, m, e, en, lo, cr, ou, de, ti, ma)",
    )
    .bind(agent.id)
    .bind(system)
    .bind(&ids)
    .bind(&logins)
    .bind(&names)
    .bind(&mails)
    .bind(&employees)
    .bind(&enabled)
    .bind(&logons)
    .bind(&created)
    .bind(&ous)
    .bind(&departments)
    .bind(&titles)
    .bind(&managers)
    .execute(&mut *conn)
    .await
    .map_err(|err| {
        tracing::warn!("Snapshot {system}: {err}");
        ApiError::invalid("Die Konten ließen sich nicht übernehmen (ungültige Zeitangabe?).")
    })?;
    let (mut groups, mut members, mut used) = (vec![], vec![], vec![]);
    let (mut group_names, mut group_texts, mut outer, mut inner) = (vec![], vec![], vec![], vec![]);
    let mut pairs = HashSet::new();
    for group in &dir.groups {
        let name = text(&group.name, 256);
        if name.is_empty() {
            continue;
        }
        group_names.push(name.clone());
        group_texts.push(text(&group.description, 300));
        for nested in group.groups.iter().take(2000) {
            let nested = text(nested, 256);
            if !nested.is_empty() && !nested.eq_ignore_ascii_case(&name) {
                outer.push(name.clone());
                inner.push(nested);
            }
        }
        for member in &group.members {
            let login = text(member, 256);
            if login.is_empty() || !pairs.insert((name.to_lowercase(), login.to_lowercase())) {
                continue;
            }
            let last = group.usage.get(member).and_then(|v| timestamp(v));
            groups.push(name.clone());
            members.push(login);
            used.push(last);
        }
    }
    sqlx::query(
        "INSERT INTO directory_members (system, group_name, login, last_used)
         SELECT $1, g, l, u::timestamptz FROM unnest($2::text[], $3::text[], $4::text[]) AS x(g, l, u)
         ON CONFLICT DO NOTHING",
    )
    .bind(system)
    .bind(&groups)
    .bind(&members)
    .bind(&used)
    .execute(&mut *conn)
    .await
    .map_err(|err| {
        tracing::warn!("Snapshot {system}: {err}");
        ApiError::invalid("Die Mitgliedschaften ließen sich nicht übernehmen.")
    })?;
    sqlx::query("INSERT INTO directory_groups (system, name, description) SELECT $1, n, d FROM unnest($2::text[], $3::text[]) AS x(n, d) ON CONFLICT DO NOTHING")
        .bind(system)
        .bind(&group_names)
        .bind(&group_texts)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO directory_nesting (system, group_name, member_group) SELECT $1, o, i FROM unnest($2::text[], $3::text[]) AS x(o, i) ON CONFLICT DO NOTHING")
        .bind(system)
        .bind(&outer)
        .bind(&inner)
        .execute(&mut *conn)
        .await?;
    Ok(format!("{} Konten, {} Gruppen, {} Mitgliedschaften", ids.len(), dir.groups.len(), members.len()))
}

async fn store_files(conn: &mut sqlx::PgConnection, agent: &Agent, files: &Files) -> ApiResult<String> {
    if files.acls.len() > MAX_ROWS {
        return Err(ApiError::invalid("Zu viele Einträge in einer Lieferung."));
    }
    claim_system(&mut *conn, agent, "files").await?;
    sqlx::query("DELETE FROM file_acls").execute(&mut *conn).await?;
    let (mut paths, mut identities, mut sids, mut kinds, mut rights, mut inherited, mut deny) =
        (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
    for ace in &files.acls {
        let kind = match ace.kind.as_str() {
            "group" | "user" | "everyone" | "orphan" | "builtin" => ace.kind.clone(),
            _ => continue,
        };
        let path = text(&ace.path, 1000);
        if path.is_empty() {
            continue;
        }
        paths.push(path);
        identities.push(text(&ace.identity, 256));
        sids.push(text(&ace.sid, 200));
        kinds.push(kind);
        rights.push(text(&ace.rights, 200));
        inherited.push(ace.inherited);
        deny.push(ace.deny);
    }
    sqlx::query(
        "INSERT INTO file_acls (path, identity, sid, kind, rights, inherited, deny)
         SELECT * FROM unnest($1::text[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bool[], $7::bool[])",
    )
    .bind(&paths)
    .bind(&identities)
    .bind(&sids)
    .bind(&kinds)
    .bind(&rights)
    .bind(&inherited)
    .bind(&deny)
    .execute(&mut *conn)
    .await?;
    let folders: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
    Ok(format!("{} Ordner, {} Einträge", folders.len(), paths.len()))
}

async fn store_exchange(conn: &mut sqlx::PgConnection, agent: &Agent, exchange: &Exchange) -> ApiResult<String> {
    if exchange.permissions.len() > MAX_ROWS {
        return Err(ApiError::invalid("Zu viele Einträge in einer Lieferung."));
    }
    claim_system(&mut *conn, agent, "exchange").await?;
    sqlx::query("DELETE FROM mailbox_perms").execute(&mut *conn).await?;
    let (mut mailboxes, mut logins, mut rights) = (vec![], vec![], vec![]);
    for p in &exchange.permissions {
        let right = match p.right.as_str() {
            "FullAccess" | "SendAs" | "SendOnBehalf" => p.right.clone(),
            _ => continue,
        };
        let (mailbox, login) = (text(&p.mailbox, 256).to_lowercase(), text(&p.login, 256).to_lowercase());
        if mailbox.is_empty() || login.is_empty() {
            continue;
        }
        mailboxes.push(mailbox);
        logins.push(login);
        rights.push(right);
    }
    sqlx::query(
        "INSERT INTO mailbox_perms (mailbox, login, \"right\")
         SELECT * FROM unnest($1::text[], $2::text[], $3::text[]) ON CONFLICT DO NOTHING",
    )
    .bind(&mailboxes)
    .bind(&logins)
    .bind(&rights)
    .execute(&mut *conn)
    .await?;
    let boxes: HashSet<&String> = mailboxes.iter().collect();
    let boxes = match boxes.len() {
        1 => "1 Postfach".to_string(),
        n => format!("{n} Postfächer"),
    };
    let rights = match mailboxes.len() {
        1 => "1 Berechtigung".to_string(),
        n => format!("{n} Berechtigungen"),
    };
    Ok(format!("{boxes}, {rights}"))
}

pub async fn snapshot(
    State(st): State<AppState>,
    agent: Agent,
    Json(input): Json<Snapshot>,
) -> ApiResult<Json<SnapshotResult>> {
    let mut tx = st.pool.begin().await?;
    let (result, summary) = ingest(&mut tx, &agent, &input).await?;
    tx.commit().await?;
    audit::record(&st, &format!("Agent {}", agent.name), "abgleich", &summary).await?;
    Ok(Json(result))
}

/// Applies a snapshot within the open transaction and reconciles again. Returns the result
/// and a sentence for the audit log (also used for the sample data).
pub async fn ingest(
    tx: &mut sqlx::PgConnection,
    agent: &Agent,
    input: &Snapshot,
) -> ApiResult<(SnapshotResult, String)> {
    let mut parts = Vec::new();
    let mut systems = Vec::new();
    let mut accounts = 0;
    for (system, dir) in [("ad", &input.systems.ad), ("entra", &input.systems.entra)] {
        if let Some(dir) = dir {
            let counts = store_directory(&mut *tx, agent, system, dir).await?;
            accounts += dir.accounts.len();
            parts.push(format!("{system}: {counts}"));
            systems.push((system, counts));
        }
    }
    if let Some(files) = &input.systems.files {
        let counts = store_files(&mut *tx, agent, files).await?;
        parts.push(format!("files: {counts}"));
        systems.push(("files", counts));
    }
    if let Some(exchange) = &input.systems.exchange {
        let counts = store_exchange(&mut *tx, agent, exchange).await?;
        parts.push(format!("exchange: {counts}"));
        systems.push(("exchange", counts));
    }
    if systems.is_empty() {
        return Err(ApiError::invalid("Die Lieferung enthält kein System."));
    }
    for (system, counts) in &systems {
        sqlx::query(
            "INSERT INTO snapshot_systems (system, connector_id, at, counts) VALUES ($1, $2, now(), $3)
             ON CONFLICT (system) DO UPDATE SET connector_id = EXCLUDED.connector_id, at = now(), counts = EXCLUDED.counts",
        )
        .bind(system)
        .bind(agent.id)
        .bind(counts)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("SELECT bt_match_directory()").execute(&mut *tx).await?;
    let drifts: i32 = sqlx::query_scalar("SELECT bt_refresh_drifts()").fetch_one(&mut *tx).await?;
    let matched: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM directory_accounts WHERE person_id IS NOT NULL")
        .fetch_one(&mut *tx)
        .await?;
    let names: Vec<String> = systems.iter().map(|(s, _)| s.to_string()).collect();
    let errors = input.errors.iter().map(|e| text(e, 300)).collect::<Vec<_>>().join("; ");
    let before: Vec<String> = sqlx::query_scalar("SELECT unnest(systems) FROM connectors WHERE id = $1")
        .bind(agent.id)
        .fetch_all(&mut *tx)
        .await?;
    record_runs(&mut *tx, agent, &names, &before, &errors).await?;
    sqlx::query(
        "UPDATE connectors SET last_snapshot_at = now(), host = $2, last_error = $3,
                systems = ARRAY(SELECT DISTINCT unnest(systems || $4::text[]) ORDER BY 1)
         WHERE id = $1",
    )
    .bind(agent.id)
    .bind(text(&input.host, 100))
    .bind(&errors)
    .bind(&names)
    .execute(&mut *tx)
    .await?;
    let error_text = if errors.is_empty() { String::new() } else { format!(" · Fehler: {errors}") };
    let summary = format!("{} · {drifts} Abweichungen{error_text}", parts.join(" · "));
    Ok((SnapshotResult { systems: names, accounts, matched, drifts }, summary))
}

/// One run per delivered system for the timeline on the dashboard: with the agent's error messages
/// as a warning. Systems this agent usually delivers that are missing this time count as errors.
async fn record_runs(
    conn: &mut sqlx::PgConnection,
    agent: &Agent,
    delivered: &[String],
    before: &[String],
    errors: &str,
) -> ApiResult<()> {
    let (state, detail) = if errors.is_empty() { ("ok", String::new()) } else { ("warn", errors.to_string()) };
    for system in delivered {
        crate::runs::record(&mut *conn, system, Some(agent.id), &agent.name, state, &detail).await?;
    }
    for system in before.iter().filter(|s| !delivered.contains(s)) {
        crate::runs::record(&mut *conn, system, Some(agent.id), &agent.name, "error", "fehlt in der Lieferung").await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- Tasks

#[derive(Serialize)]
pub struct AgentTask {
    pub id: i64,
    /// add, remove, disable
    pub change: String,
    /// ad, entra, files, exchange
    pub system: String,
    /// Group or "mailbox@domain:Right"
    pub target: String,
    pub logins: Vec<String>,
    pub person: String,
    pub info: String,
}

/// Fetches open tasks for this agent's systems and marks them as "in progress". Stuck ones
/// (in progress for more than 30 minutes) are offered again.
pub async fn tasks(State(st): State<AppState>, agent: Agent) -> ApiResult<Json<Vec<AgentTask>>> {
    if !agent.writes {
        return Ok(Json(Vec::new()));
    }
    let mut tx = st.pool.begin().await?;
    let ids: Vec<i64> = sqlx::query_scalar(
        "UPDATE tasks SET status = 'sent', updated_at = now(), attempts = attempts + 1
         WHERE id IN (
             SELECT t.id FROM tasks t
             WHERE t.mode = 'agent'
               AND (t.status = 'open' OR (t.status = 'sent' AND t.updated_at < now() - interval '30 minutes'))
               AND CASE t.system WHEN 'files' THEN 'ad' ELSE t.system END IN (
                   SELECT system FROM snapshot_systems WHERE connector_id = $1)
             ORDER BY t.id LIMIT 100 FOR UPDATE SKIP LOCKED)
         RETURNING id",
    )
    .bind(agent.id)
    .fetch_all(&mut *tx)
    .await?;
    let rows: Vec<TaskRow> = sqlx::query_as(&format!("{TASK_SELECT} WHERE t.id = ANY ($1) ORDER BY t.id"))
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| AgentTask {
                id: row.id,
                change: row.change,
                system: row.system,
                target: row.target,
                logins: row.logins,
                person: row.person_name,
                info: row.person_info,
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct AgentResult {
    pub ok: bool,
    #[serde(default)]
    pub message: String,
}

pub async fn task_result(
    State(st): State<AppState>,
    agent: Agent,
    Path(id): Path<i64>,
    Json(input): Json<AgentResult>,
) -> ApiResult<StatusCode> {
    if !agent.writes {
        return Err(ApiError::forbidden("Dieser Agent darf nur lesen."));
    }
    let message = text(&input.message, 500);
    let mut tx = st.pool.begin().await?;
    let row = fulfil::load(&mut tx, id)
        .await?
        .filter(|row| row.mode == "agent" && row.status == "sent")
        .ok_or_else(ApiError::not_found)?;
    // Only the agent that owns the system (as when fetching in `tasks`) reports the result.
    let owns: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM snapshot_systems WHERE connector_id = $2
                        AND system = CASE $1 WHEN 'files' THEN 'ad' ELSE $1 END)",
    )
    .bind(&row.system)
    .bind(agent.id)
    .fetch_one(&mut *tx)
    .await?;
    if !owns {
        drop(tx);
        audit::record(
            &st,
            &format!("Agent {}", agent.name),
            "agent_abgewiesen",
            &format!("Ergebnis für Aufgabe #{id} ({}) abgelehnt: fremdes System", row.system),
        )
        .await?;
        return Err(ApiError::not_found());
    }
    let actor = format!("Agent {}", agent.name);
    let changed = if input.ok {
        fulfil::complete(&mut tx, id, &actor, &message).await?
    } else {
        fulfil::fail(&mut tx, id, &actor, if message.is_empty() { "ohne Angabe" } else { &message }).await?
    };
    tx.commit().await?;
    if changed {
        let what = format!(
            "#{id} {} „{}“ bei {}",
            model::dto::TaskChange::parse(&row.change).label(),
            row.title,
            row.person_name
        );
        let action = if input.ok { "umsetzung_erledigt" } else { "umsetzung_fehlgeschlagen" };
        let note = if message.is_empty() { String::new() } else { format!(": {message}") };
        audit::record(&st, &actor, action, &format!("{what}{note}")).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamps_are_checked() {
        assert_eq!(super::timestamp("2026-11-03T08:12:00Z").as_deref(), Some("2026-11-03T08:12:00Z"));
        assert_eq!(super::timestamp(""), None);
        assert_eq!(super::timestamp("gestern'); DROP"), None);
        // Multibyte characters within the first four bytes must not panic.
        assert_eq!(super::timestamp("20€6-11-03T08:12"), None);
        assert_eq!(super::timestamp("ääääääääää"), None);
        assert!(super::new_token().starts_with("rga_"));
    }
}
