//! Four-eyes principle in administration: new administrators, revoked administrator roles (also when locking an
//! administrator account), switching off the 2FA or passkey requirement, changed retention periods and login with Microsoft only apply once a second administrator
//! confirms. If there is only one active administrator, the change applies immediately (logged), otherwise
//! a small installation could block itself. Open changes expire after 7 days.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use model::dto::{AdminChangeView, AdminChangesPage, ChangeOutcome, DecisionNote};
use sqlx::PgConnection;

use crate::auth::{self, Admin, Viewer};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, notify};

/// Target of a change.
#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub account_id: Option<i64>,
    pub group_id: Option<i64>,
}

async fn other_admins(conn: &mut PgConnection, except: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM accounts WHERE is_admin AND active AND id <> $1")
        .bind(except)
        .fetch_all(conn)
        .await
}

/// Response for the UI: 204 if effective immediately, 202 with a notice if it is waiting.
pub fn reply(outcome: Option<ChangeOutcome>) -> Response {
    match outcome {
        Some(outcome) if outcome.pending => (StatusCode::ACCEPTED, Json(outcome)).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

/// Request a change. Without a second active administrator it applies immediately.
pub async fn propose(
    st: &AppState,
    admin: &Viewer,
    kind: &str,
    target: Target,
    payload: serde_json::Value,
    summary: &str,
) -> ApiResult<ChangeOutcome> {
    auth::require_recent(st, admin)?;
    let mut tx = st.pool.begin().await?;
    let others = other_admins(&mut tx, admin.account.id).await?;
    if others.is_empty() {
        apply(&mut tx, kind, target, &payload).await?;
        tx.commit().await?;
        st.reload_live().await;
        audit::record(
            st,
            admin.name(),
            "verwaltung_geaendert",
            &format!("{summary} (sofort: kein zweiter Administrator)"),
        )
        .await?;
        return Ok(ChangeOutcome { pending: false, message: String::new() });
    }
    let inserted: Option<i64> = sqlx::query_scalar(
        "INSERT INTO admin_changes (kind, account_id, group_id, payload, summary, requested_by)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(kind)
    .bind(target.account_id)
    .bind(target.group_id)
    .bind(&payload)
    .bind(summary)
    .bind(admin.account.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = inserted else {
        return Err(ApiError::conflict("Für dieses Ziel wartet schon eine Änderung auf Bestätigung."));
    };
    notify::queue(
        &mut tx,
        &others,
        "Änderung in der Verwaltung wartet auf Bestätigung",
        &format!("{} hat beantragt: {summary}. Sie gilt erst, wenn ein zweiter Administrator bestätigt.", admin.name()),
        &notify::link(&st.config, "verwaltung-bestaetigungen"),
    )
    .await?;
    tx.commit().await?;
    audit::record(st, admin.name(), "aenderung_beantragt", &format!("#{id} {summary}")).await?;
    Ok(ChangeOutcome {
        pending: true,
        message: "Beantragt. Die Änderung gilt, sobald ein zweiter Administrator bestätigt.".into(),
    })
}

/// Carries out the change (on confirmation, or immediately without a second administrator).
async fn apply(conn: &mut PgConnection, kind: &str, target: Target, payload: &serde_json::Value) -> ApiResult<()> {
    match kind {
        "make_admin" => {
            let id = target.account_id.ok_or_else(ApiError::internal)?;
            let done = sqlx::query("UPDATE accounts SET is_admin = true WHERE id = $1 AND active")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            if done.rows_affected() == 0 {
                return Err(ApiError::conflict("Das Konto gibt es nicht mehr oder es ist gesperrt."));
            }
        }
        "revoke_admin" => {
            let id = target.account_id.ok_or_else(ApiError::internal)?;
            // `lock`: deactivating an administrator account revokes the role in the same confirmed step.
            let lock = payload.get("lock").and_then(|v| v.as_bool()).unwrap_or(false);
            let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE is_admin AND active AND id <> $1")
                .bind(id)
                .fetch_one(&mut *conn)
                .await?;
            if left == 0 {
                return Err(ApiError::conflict("Es muss mindestens ein aktiver Administrator bleiben."));
            }
            sqlx::query("UPDATE accounts SET is_admin = false, active = active AND NOT $2 WHERE id = $1")
                .bind(id)
                .bind(lock)
                .execute(&mut *conn)
                .await?;
        }
        "mfa_off" => {
            let id = target.group_id.ok_or_else(ApiError::internal)?;
            sqlx::query("UPDATE groups SET mfa_required = false, passkey_required = false WHERE id = $1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
        "passkey_off" => {
            let id = target.group_id.ok_or_else(ApiError::internal)?;
            sqlx::query("UPDATE groups SET passkey_required = false WHERE id = $1")
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
        "retention" => {
            for key in ["retention_months", "audit_retention_months", "notification_retention_months"] {
                let value = payload.get(key).and_then(|v| v.as_i64()).ok_or_else(ApiError::internal)?;
                sqlx::query("UPDATE settings SET value = $2 WHERE key = $1")
                    .bind(key)
                    .bind(value.to_string())
                    .execute(&mut *conn)
                    .await?;
            }
        }
        "sso" => super::settings::apply_sso(conn, payload).await?,
        "member_remove" => {
            let (account, group) =
                (target.account_id.ok_or_else(ApiError::internal)?, target.group_id.ok_or_else(ApiError::internal)?);
            sqlx::query("DELETE FROM group_members WHERE group_id = $1 AND account_id = $2")
                .bind(group)
                .bind(account)
                .execute(&mut *conn)
                .await?;
        }
        _ => return Err(ApiError::internal()),
    }
    Ok(())
}

const VIEW_SELECT: &str = "SELECT c.id, c.kind, c.summary, r.display_name, to_char(c.requested_at, 'DD.MM.YYYY HH24:MI'), c.status,
            COALESCE(d.display_name, ''), COALESCE(to_char(c.decided_at, 'DD.MM.YYYY HH24:MI'), ''), c.note, c.requested_by
     FROM admin_changes c JOIN accounts r ON r.id = c.requested_by LEFT JOIN accounts d ON d.id = c.decided_by";

type ViewRow = (i64, String, String, String, String, String, String, String, String, i64);

fn view(row: ViewRow, me: i64) -> AdminChangeView {
    let (id, kind, summary, requested_by, requested, status, decided_by, decided, note, requester) = row;
    AdminChangeView {
        id,
        kind,
        summary,
        requested_by,
        requested,
        status,
        decided_by,
        decided,
        note,
        mine: requester == me,
    }
}

async fn expire(st: &AppState) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE admin_changes SET status = 'expired', decided_at = now() WHERE status = 'open' AND requested_at < now() - interval '7 days'")
        .execute(&st.pool)
        .await?;
    Ok(())
}

/// Open changes this account could confirm (for 'My tasks').
pub async fn open_for(st: &AppState, viewer: &Viewer) -> Result<Vec<AdminChangeView>, sqlx::Error> {
    if !viewer.account.is_admin {
        return Ok(Vec::new());
    }
    expire(st).await?;
    let rows: Vec<ViewRow> =
        sqlx::query_as(&format!("{VIEW_SELECT} WHERE c.status = 'open' AND c.requested_by <> $1 ORDER BY c.id"))
            .bind(viewer.account.id)
            .fetch_all(&st.pool)
            .await?;
    Ok(rows.into_iter().map(|row| view(row, viewer.account.id)).collect())
}

pub async fn list(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<AdminChangesPage>> {
    expire(&st).await?;
    let me = admin.account.id;
    let open: Vec<ViewRow> =
        sqlx::query_as(&format!("{VIEW_SELECT} WHERE c.status = 'open' ORDER BY c.id")).fetch_all(&st.pool).await?;
    let recent: Vec<ViewRow> = sqlx::query_as(&format!(
        "{VIEW_SELECT} WHERE c.status <> 'open' AND c.decided_at > now() - interval '90 days' ORDER BY c.decided_at DESC LIMIT 50"
    ))
    .fetch_all(&st.pool)
    .await?;
    let admins: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE is_admin AND active").fetch_one(&st.pool).await?;
    Ok(Json(AdminChangesPage {
        open: open.into_iter().map(|r| view(r, me)).collect(),
        recent: recent.into_iter().map(|r| view(r, me)).collect(),
        admins: admins as u32,
    }))
}

type OpenRow = (String, Option<i64>, Option<i64>, serde_json::Value, String, i64);

async fn load_open(conn: &mut PgConnection, id: i64) -> ApiResult<OpenRow> {
    let row: Option<(String, Option<i64>, Option<i64>, serde_json::Value, String, i64, String, bool)> = sqlx::query_as(
        "SELECT kind, account_id, group_id, payload, summary, requested_by, status, requested_at < now() - interval '7 days'
         FROM admin_changes WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let (kind, account_id, group_id, payload, summary, requested_by, status, old) =
        row.ok_or_else(ApiError::not_found)?;
    if status != "open" || old {
        return Err(ApiError::conflict("Diese Änderung ist nicht mehr offen."));
    }
    Ok((kind, account_id, group_id, payload, summary, requested_by))
}

pub async fn approve(State(st): State<AppState>, Admin(admin): Admin, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let mut tx = st.pool.begin().await?;
    let (kind, account_id, group_id, payload, summary, requested_by) = load_open(&mut tx, id).await?;
    if requested_by == admin.account.id {
        return Err(ApiError::forbidden("Eigene Anträge bestätigt ein anderer Administrator (Vier-Augen-Prinzip)."));
    }
    // Whoever is affected does not confirm (e.g. their own appointment).
    if account_id == Some(admin.account.id) {
        return Err(ApiError::forbidden("Über Änderungen am eigenen Konto entscheidet ein anderer Administrator."));
    }
    apply(&mut tx, &kind, Target { account_id, group_id }, &payload).await?;
    sqlx::query("UPDATE admin_changes SET status = 'approved', decided_by = $2, decided_at = now() WHERE id = $1")
        .bind(id)
        .bind(admin.account.id)
        .execute(&mut *tx)
        .await?;
    if matches!(kind.as_str(), "revoke_admin")
        && let Some(account) = account_id
    {
        auth_end_sessions(&mut tx, account).await?;
    }
    notify::queue(
        &mut tx,
        &[requested_by],
        "Änderung bestätigt",
        &format!("{} hat bestätigt: {summary}.", admin.name()),
        &notify::link(&st.config, "verwaltung-bestaetigungen"),
    )
    .await?;
    tx.commit().await?;
    st.reload_live().await;
    audit::record(&st, admin.name(), "aenderung_bestaetigt", &format!("#{id} {summary}")).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn auth_end_sessions(conn: &mut PgConnection, account_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE account_id = $1").bind(account_id).execute(conn).await?;
    Ok(())
}

/// Reject (another administrator) or withdraw (whoever requested it).
pub async fn reject(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<DecisionNote>,
) -> ApiResult<StatusCode> {
    let note = super::clean_text(&input.note, "Die Begründung", 0, 500)?;
    let mut tx = st.pool.begin().await?;
    let (_, _, _, _, summary, requested_by) = load_open(&mut tx, id).await?;
    let mine = requested_by == admin.account.id;
    if !mine && note.is_empty() {
        return Err(ApiError::invalid("Bitte kurz begründen, warum die Änderung abgelehnt wird."));
    }
    sqlx::query("UPDATE admin_changes SET status = $2, decided_by = $3, decided_at = now(), note = $4 WHERE id = $1")
        .bind(id)
        .bind(if mine { "withdrawn" } else { "rejected" })
        .bind(admin.account.id)
        .bind(&note)
        .execute(&mut *tx)
        .await?;
    if !mine {
        notify::queue(
            &mut tx,
            &[requested_by],
            "Änderung abgelehnt",
            &format!("{} hat abgelehnt: {summary}. Grund: {note}", admin.name()),
            &notify::link(&st.config, "verwaltung-bestaetigungen"),
        )
        .await?;
    }
    tx.commit().await?;
    let action = if mine { "aenderung_zurueckgezogen" } else { "aenderung_abgelehnt" };
    let detail = if note.is_empty() { format!("#{id} {summary}") } else { format!("#{id} {summary} · Grund: {note}") };
    audit::record(&st, admin.name(), action, &detail).await?;
    Ok(StatusCode::NO_CONTENT)
}
