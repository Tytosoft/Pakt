//! Health check for monitoring and administration.
//!
//! - `GET /health`: without login only the overall status (`ok`, `warn`, `fail`), HTTP 503 on `fail`.
//!   With `Authorization: Bearer <PAKT_HEALTH_TOKEN>` additionally version and all individual checks.
//! - `GET /api/admin/health`: all checks and the existing backups, for administration.
//!
//! Checked are database, hourly maintenance, expiry of privileged rights, backup
//! (status from `status.json` in the backup folder, including restore test), agents and
//! ticket system. If something fails, administrators get one notification per day.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use model::dto::{BackupFile, HealthCheck, HealthReport};
use serde::Deserialize;
use sqlx::PgPool;

use crate::auth::Admin;
use crate::crypto::constant_time_eq;
use crate::error::ApiResult;
use crate::state::AppState;
use crate::{approvals, notify};

/// A backup counts as too old after 26 hours (daily plus margin), the restore test after 8 days.
const BACKUP_MAX_SECS: i64 = 26 * 3600;
const RESTORE_MAX_SECS: i64 = 8 * 24 * 3600;

/// Records a run of a background task (maintenance, expiry of privileged rights).
pub async fn record_run(pool: &PgPool, job: &str, error: Option<&str>) {
    let result = match error {
        None => {
            sqlx::query(
                "INSERT INTO maintenance_runs (job, last_ok_at, runs) VALUES ($1, now(), 1)
                 ON CONFLICT (job) DO UPDATE SET last_ok_at = now(), runs = maintenance_runs.runs + 1",
            )
            .bind(job)
            .execute(pool)
            .await
        }
        Some(error) => {
            let error: String = error.chars().take(500).collect();
            sqlx::query(
                "INSERT INTO maintenance_runs (job, last_error_at, last_error, runs) VALUES ($1, now(), $2, 1)
                 ON CONFLICT (job) DO UPDATE SET last_error_at = now(), last_error = $2, runs = maintenance_runs.runs + 1",
            )
            .bind(job)
            .bind(&error)
            .execute(pool)
            .await
        }
    };
    if let Err(err) = result {
        tracing::warn!("run of {job} not recorded: {err}");
    }
}

fn check(name: &str, state: &str, detail: impl Into<String>) -> HealthCheck {
    HealthCheck { name: name.into(), state: state.into(), detail: detail.into() }
}

fn worst(checks: &[HealthCheck]) -> String {
    let rank = |s: &str| match s {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    };
    checks.iter().map(|c| c.state.as_str()).max_by_key(|s| rank(s)).unwrap_or("ok").to_string()
}

fn now_epoch() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Format elapsed time in hours or days.
fn ago(secs: i64) -> String {
    crate::runs::ago(secs)
}

/// Status the backup script writes after each run (`tools/backup.sh`).
#[derive(Deserialize, Default)]
struct BackupStatus {
    #[serde(default)]
    last_ok_epoch: i64,
    #[serde(default)]
    last_file: String,
    #[serde(default)]
    last_size: u64,
    #[serde(default)]
    last_error: String,
    #[serde(default)]
    last_error_epoch: i64,
    #[serde(default)]
    restore_ok_epoch: i64,
    #[serde(default)]
    restore_error: String,
    /// Encrypted with age (BACKUP_AGE_RECIPIENT set).
    #[serde(default)]
    encrypted: bool,
    /// Second target (folder or rclone), empty = none.
    #[serde(default)]
    copy_target: String,
    #[serde(default)]
    copy_ok_epoch: i64,
    #[serde(default)]
    copy_error: String,
}

fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
    .replace('.', ",")
}

fn backup_checks(st: &AppState, now: i64) -> (Vec<HealthCheck>, Vec<BackupFile>) {
    let Some(dir) = &st.config.backup_dir else {
        return (vec![check("Datensicherung", "warn", "nicht eingerichtet (PAKT_BACKUP_DIR fehlt)")], Vec::new());
    };
    let mut files: Vec<(String, u64, i64)> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    let meta = e.metadata().ok()?;
                    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
                    (name.ends_with(".dump") || name.ends_with(".dump.age")).then_some((name, meta.len(), modified))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|f| std::cmp::Reverse(f.2));
    let list = files
        .iter()
        .map(|(name, size, at)| BackupFile { name: name.clone(), size: size_text(*size), at: ago(now - at) })
        .collect();
    let status: Option<BackupStatus> =
        std::fs::read_to_string(dir.join("status.json")).ok().and_then(|text| serde_json::from_str(&text).ok());
    let Some(status) = status else {
        return (vec![check("Datensicherung", "fail", "noch keine Sicherung gelaufen")], list);
    };
    let mut checks = Vec::new();
    let backup = if status.last_error_epoch > status.last_ok_epoch {
        check(
            "Datensicherung",
            "fail",
            format!("letzter Lauf fehlgeschlagen ({}): {}", ago(now - status.last_error_epoch), status.last_error),
        )
    } else if status.last_ok_epoch == 0 {
        check("Datensicherung", "fail", "noch keine erfolgreiche Sicherung")
    } else if now - status.last_ok_epoch > BACKUP_MAX_SECS {
        check(
            "Datensicherung",
            "fail",
            format!("letzte Sicherung {} – älter als 26 Stunden", ago(now - status.last_ok_epoch)),
        )
    } else {
        check(
            "Datensicherung",
            "ok",
            format!("{} · {} · {}", ago(now - status.last_ok_epoch), status.last_file, size_text(status.last_size)),
        )
    };
    checks.push(backup);
    checks.push(if status.encrypted {
        check(
            "Verschlüsselung der Sicherung",
            "ok",
            "mit age verschlüsselt, der Schlüssel zum Entschlüsseln liegt nicht auf dem Server",
        )
    } else {
        check(
            "Verschlüsselung der Sicherung",
            "warn",
            "unverschlüsselt: BACKUP_AGE_RECIPIENT fehlt, Sicherung und Hauptschlüssel liegen lesbar im Ordner",
        )
    });
    if !status.copy_target.is_empty() {
        checks.push(if !status.copy_error.is_empty() {
            check("Kopie der Sicherung", "fail", format!("{}: {}", status.copy_target, status.copy_error))
        } else if status.copy_ok_epoch == 0 || now - status.copy_ok_epoch > BACKUP_MAX_SECS {
            check("Kopie der Sicherung", "warn", format!("{}: keine aktuelle Kopie", status.copy_target))
        } else {
            check("Kopie der Sicherung", "ok", format!("{} · {}", status.copy_target, ago(now - status.copy_ok_epoch)))
        });
    }
    let restore = if !status.restore_error.is_empty() {
        check("Wiederherstellungstest", "fail", status.restore_error.clone())
    } else if status.restore_ok_epoch == 0 {
        check("Wiederherstellungstest", "warn", "noch nicht gelaufen")
    } else if now - status.restore_ok_epoch > RESTORE_MAX_SECS {
        check(
            "Wiederherstellungstest",
            "warn",
            format!("zuletzt {} – älter als eine Woche", ago(now - status.restore_ok_epoch)),
        )
    } else {
        check("Wiederherstellungstest", "ok", format!("erfolgreich {}", ago(now - status.restore_ok_epoch)))
    };
    checks.push(restore);
    (checks, list)
}

/// All checks. Never aborts: whatever cannot be checked becomes a finding itself.
pub async fn report(st: &AppState) -> HealthReport {
    let now = now_epoch();
    let mut checks = Vec::new();
    let started = Instant::now();
    match sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&st.pool).await {
        Ok(_) => checks.push(check("Datenbank", "ok", format!("antwortet in {} ms", started.elapsed().as_millis()))),
        Err(err) => {
            checks.push(check("Datenbank", "fail", format!("nicht erreichbar: {err}")));
            return HealthReport {
                status: "fail".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                checks,
                backups: Vec::new(),
            };
        }
    }
    let runs: Vec<(String, Option<i64>, Option<i64>, String)> = sqlx::query_as(
        "SELECT job, EXTRACT(EPOCH FROM now() - last_ok_at)::bigint, EXTRACT(EPOCH FROM now() - last_error_at)::bigint, last_error
         FROM maintenance_runs",
    )
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    for (job, label, max_secs) in
        [("wartung", "Wartung", 2 * 3600), ("ablauf", "Ablauf privilegierter Rechte", 15 * 60)]
    {
        let entry = runs.iter().find(|r| r.0 == job);
        checks.push(match entry {
            None => check(label, "warn", "noch kein Lauf festgehalten"),
            Some((_, ok, Some(err), error)) if ok.is_none_or(|ok| *err < ok) => {
                check(label, "fail", format!("fehlgeschlagen {}: {error}", ago(*err)))
            }
            Some((_, Some(ok), _, _)) if *ok > max_secs => {
                check(label, "fail", format!("letzter Lauf {} – überfällig", ago(*ok)))
            }
            Some((_, Some(ok), _, _)) => check(label, "ok", format!("zuletzt {}", ago(*ok))),
            Some(_) => check(label, "warn", "noch kein erfolgreicher Lauf"),
        });
    }
    let (backup, backups) = backup_checks(st, now);
    checks.extend(backup);
    let agents: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT name, last_seen_at IS NOT NULL AND last_seen_at < now() - interval '1 hour', agent_version FROM connectors WHERE active",
    )
    .fetch_all(&st.pool)
    .await
    .unwrap_or_default();
    let silent: Vec<&str> = agents.iter().filter(|a| a.1).map(|a| a.0.as_str()).collect();
    let package = crate::updates::agent_package(&st.config.agent_dir).filter(|p| p.problem.is_empty());
    let outdated: Vec<String> = match &package {
        Some(p) => agents
            .iter()
            .filter(|a| !a.2.is_empty() && crate::updates::newer(&p.version, &a.2))
            .map(|a| format!("{} ({})", a.0, a.2))
            .collect(),
        None => Vec::new(),
    };
    checks.push(match (agents.len(), silent.len(), outdated.len()) {
        (0, _, _) => check("Agenten", "ok", "keine Agenten eingerichtet"),
        (_, s, _) if s > 0 => check("Agenten", "warn", format!("länger als eine Stunde still: {}", silent.join(", "))),
        (_, _, o) if o > 0 => check(
            "Agenten",
            "warn",
            format!(
                "veraltet: {} (aktuell {})",
                outdated.join(", "),
                package.as_ref().map(|p| p.version.as_str()).unwrap_or("")
            ),
        ),
        (n, _, _) => check("Agenten", "ok", format!("{n} aktiv, alle melden sich")),
    });
    let version = crate::updates::info(st).await;
    if version.feed {
        checks.push(if !version.error.is_empty() && version.latest.is_empty() {
            check("Version", "warn", format!("Update-Feed nicht erreichbar: {}", version.error))
        } else if version.newer && version.security {
            check(
                "Version",
                "warn",
                format!("Sicherheitsupdate {} verfügbar (installiert {})", version.latest, version.installed),
            )
        } else if version.newer {
            check("Version", "ok", format!("Version {} verfügbar (installiert {})", version.latest, version.installed))
        } else {
            check("Version", "ok", format!("aktuell ({})", version.installed))
        });
    }
    checks.extend(match version.support.as_str() {
        "ended" => Some(check(
            "Unterstützung",
            "warn",
            format!("Version {} bekommt seit dem {} keine Updates mehr", version.installed, version.supported_until),
        )),
        "soon" => Some(check(
            "Unterstützung",
            "warn",
            format!(
                "Version {} wird noch {} Tage unterstützt (bis {})",
                version.installed, version.support_days, version.supported_until
            ),
        )),
        _ => None,
    });
    if st.live().ticket.is_some() {
        let failed: Option<String> = sqlx::query_scalar(
            "SELECT detail FROM connector_runs WHERE system = 'ticket' AND state = 'error' AND at > now() - interval '1 hour' ORDER BY at DESC LIMIT 1",
        )
        .fetch_optional(&st.pool)
        .await
        .unwrap_or(None);
        checks.push(match failed {
            Some(detail) => check("Ticketsystem", "warn", format!("Fehler in der letzten Stunde: {detail}")),
            None => check("Ticketsystem", "ok", "keine Fehler in der letzten Stunde"),
        });
    }
    if st.config.siem.enabled() {
        let head: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM audit").fetch_one(&st.pool).await.unwrap_or(0);
        let rows: Vec<(String, i64, i64, Option<i64>, Option<i64>, String)> = sqlx::query_as(
            "SELECT target, last_id, sent, EXTRACT(EPOCH FROM now() - last_ok_at)::bigint, EXTRACT(EPOCH FROM now() - last_error_at)::bigint, last_error
             FROM siem_targets",
        )
        .fetch_all(&st.pool)
        .await
        .unwrap_or_default();
        let targets = [
            ("syslog", st.config.siem.syslog.is_some(), "SIEM (Syslog)"),
            ("webhook", st.config.siem.webhook.is_some(), "SIEM (Webhook)"),
        ];
        for (key, on, label) in targets {
            if !on {
                continue;
            }
            let row = rows.iter().find(|r| r.0 == key);
            checks.push(match row {
                None => check(label, "warn", "noch nichts übertragen"),
                Some((_, last_id, sent, ok, error, message)) => {
                    let backlog = head - last_id;
                    let failing = error.is_some_and(|e| ok.is_none_or(|o| e < o));
                    if failing && backlog > 0 && ok.is_none_or(|o| o > 15 * 60) {
                        check(label, "fail", format!("nicht erreichbar, {backlog} Einträge im Rückstand: {message}"))
                    } else if backlog > 1000 {
                        check(label, "warn", format!("{backlog} Einträge im Rückstand"))
                    } else {
                        check(
                            label,
                            "ok",
                            format!(
                                "{sent} Einträge übertragen, zuletzt {}",
                                ok.map(ago).unwrap_or_else(|| "noch nie".into())
                            ),
                        )
                    }
                }
            });
        }
    }
    HealthReport { status: worst(&checks), version: env!("CARGO_PKG_VERSION").into(), checks, backups }
}

/// For monitoring: without a key only the overall status, with `PAKT_HEALTH_TOKEN` all checks and the version.
/// No exception for localhost: behind a proxy on the same machine every request would look like that.
pub async fn health(State(st): State<AppState>, headers: HeaderMap) -> Response {
    let full = report(&st).await;
    let code = if full.status == "fail" { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::OK };
    let sent = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let allowed = st.config.health_token.as_deref().is_some_and(|token| constant_time_eq(sent, token));
    if allowed {
        let HealthReport { status, version, checks, .. } = full;
        (code, Json(HealthReport { status, version, checks, backups: Vec::new() })).into_response()
    } else {
        (code, Json(serde_json::json!({ "status": full.status }))).into_response()
    }
}

pub async fn version(State(st): State<AppState>, Admin(_admin): Admin) -> ApiResult<Json<model::dto::VersionInfo>> {
    Ok(Json(crate::updates::info(&st).await))
}

/// Choose release channel: stable or preview.
pub async fn set_channel(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<model::dto::ChannelInput>,
) -> ApiResult<StatusCode> {
    if !matches!(input.channel.as_str(), "stable" | "preview") {
        return Err(crate::error::ApiError::invalid("Kanäle: stabil oder Vorschau."));
    }
    sqlx::query("UPDATE settings SET value = $1 WHERE key = 'update_channel'")
        .bind(&input.channel)
        .execute(&st.pool)
        .await?;
    let label = if input.channel == "preview" { "Vorschau" } else { "stabil" };
    crate::audit::record(&st, admin.name(), "update_kanal", label).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn admin_health(State(st): State<AppState>, Admin(_admin): Admin) -> ApiResult<Json<HealthReport>> {
    Ok(Json(report(&st).await))
}

/// After the hourly maintenance: if something fails, a message to the administrators once a day.
pub async fn warn_admins(st: &AppState) {
    let report = report(st).await;
    let failed: Vec<&HealthCheck> = report.checks.iter().filter(|c| c.state == "fail").collect();
    if failed.is_empty() {
        return;
    }
    let result: Result<(), sqlx::Error> = async {
        let mut conn = st.pool.acquire().await?;
        let day: String =
            sqlx::query_scalar("SELECT to_char(current_date, 'YYYY-MM-DD')").fetch_one(&mut *conn).await?;
        let admins = approvals::admins(&mut conn).await?;
        for c in failed {
            if notify::once(&mut conn, &format!("health:{}:{day}", c.name)).await? {
                notify::queue(
                    &mut conn,
                    &admins,
                    &format!("Betrieb: {} fehlgeschlagen", c.name),
                    &c.detail,
                    &notify::link(&st.config, "verwaltung-betrieb"),
                )
                .await?;
            }
        }
        Ok(())
    }
    .await;
    if let Err(err) = result {
        tracing::warn!("health check warning not sent: {err}");
    }
}
