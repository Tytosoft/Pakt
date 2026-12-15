//! Fulfilment: every change to the target state creates a task (trigger `bt_fulfil` in the database).
//! Only once it is done does a right count as effective (`grant_effective`) or a revocation as
//! fulfilled. Tasks can be completed by the fulfillers in Pakt, the ticket system or the agent.
//!
//! The tables `tasks` and `grant_effective` have no row-level security: fulfillers often cannot see
//! the person's area. That is why name and identifiers are stored in the task itself, and every
//! route filters explicitly (fulfiller group, visible person or administrator).

use model::dto::{FulfilMode, System, TaskChange, TaskStatus, TaskView};
use sqlx::PgConnection;

#[derive(sqlx::FromRow)]
pub struct TaskRow {
    pub id: i64,
    pub person_id: Option<i64>,
    pub change: String,
    pub person_name: String,
    pub person_info: String,
    pub title: String,
    pub system: String,
    pub tech: String,
    pub target: String,
    pub mode: String,
    pub group_id: Option<i64>,
    pub group_name: String,
    pub status: String,
    pub origin: String,
    pub ticket_ref: String,
    pub ticket_url: String,
    pub note: String,
    pub created: String,
    pub updated: String,
    pub done_by: String,
    pub waiting_days: i32,
    pub logins: Vec<String>,
}

/// Accounts of the person in the directory that counts for the target system.
pub const TASK_SELECT: &str = "SELECT t.id, t.person_id, t.catalog_id, t.change, t.login, t.person_name, t.person_info, t.title,
        t.system, t.tech, t.target, t.mode, t.group_id, COALESCE(g.name, '') AS group_name, t.status, t.origin,
        t.ticket_ref, t.ticket_url, t.note,
        to_char(t.created_at, 'DD.MM.YYYY HH24:MI') AS created, to_char(t.updated_at, 'DD.MM.YYYY HH24:MI') AS updated,
        t.done_by, (current_date - t.created_at::date)::int AS waiting_days,
        CASE WHEN t.person_id IS NULL THEN ARRAY[t.login]
             ELSE COALESCE((SELECT array_agg(d.login ORDER BY d.login) FROM directory_accounts d
                            WHERE d.person_id = t.person_id
                              AND d.system = CASE t.system WHEN 'files' THEN 'ad' WHEN 'exchange' THEN 'entra' WHEN 'manual' THEN d.system ELSE t.system END),
                           ARRAY[]::text[]) END AS logins
    FROM tasks t LEFT JOIN groups g ON g.id = t.group_id";

pub fn view(row: TaskRow, can_act: bool) -> TaskView {
    TaskView {
        id: row.id,
        person_id: row.person_id,
        person_name: row.person_name,
        person_info: row.person_info,
        title: row.title,
        system: System::parse(&row.system),
        tech: row.tech,
        target: row.target,
        change: TaskChange::parse(&row.change),
        mode: FulfilMode::parse(&row.mode),
        group_name: row.group_name,
        status: TaskStatus::parse(&row.status),
        ticket_ref: row.ticket_ref,
        ticket_url: row.ticket_url,
        note: row.note,
        created: row.created,
        updated: row.updated,
        done_by: row.done_by,
        waiting_days: row.waiting_days.max(0) as u32,
        logins: row.logins,
        can_act,
        from_drift: row.origin == "drift",
    }
}

pub async fn load(conn: &mut PgConnection, id: i64) -> Result<Option<TaskRow>, sqlx::Error> {
    sqlx::query_as(&format!("{TASK_SELECT} WHERE t.id = $1")).bind(id).fetch_optional(conn).await
}

/// Task done: make effective or confirm revocation, then reconcile target and actual state again
/// (in case the target state has changed again meanwhile). Returns `false` if it was no longer open.
pub async fn complete(conn: &mut PgConnection, id: i64, actor: &str, note: &str) -> Result<bool, sqlx::Error> {
    let row: Option<(Option<i64>, Option<i64>, String, String)> = sqlx::query_as(
        "UPDATE tasks SET status = 'done', done_at = now(), updated_at = now(), done_by = $2,
                note = CASE WHEN $3 = '' THEN note ELSE $3 END
         WHERE id = $1 AND status IN ('open', 'sent', 'failed')
         RETURNING person_id, catalog_id, change, origin",
    )
    .bind(id)
    .bind(actor)
    .bind(note)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((person_id, catalog_id, change, origin)) = row else { return Ok(false) };
    if let (Some(person_id), Some(catalog_id)) = (person_id, catalog_id)
        && origin == "auto"
    {
        apply_effect(&mut *conn, person_id, catalog_id, &change).await?;
    }
    Ok(true)
}

/// Record the effect of a fulfilled change and reconcile again.
pub async fn apply_effect(
    conn: &mut PgConnection,
    person_id: i64,
    catalog_id: i64,
    change: &str,
) -> Result<(), sqlx::Error> {
    match change {
        "add" => {
            sqlx::query("INSERT INTO grant_effective (person_id, catalog_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                .bind(person_id)
                .bind(catalog_id)
                .execute(&mut *conn)
                .await?;
        }
        "remove" => {
            sqlx::query("DELETE FROM grant_effective WHERE person_id = $1 AND catalog_id = $2")
                .bind(person_id)
                .bind(catalog_id)
                .execute(&mut *conn)
                .await?;
        }
        _ => {}
    }
    sqlx::query("SELECT bt_fulfil($1, $2)").bind(person_id).bind(catalog_id).execute(&mut *conn).await?;
    Ok(())
}

/// Failed: stays open (keeps counting) until someone retries it or completes it manually.
pub async fn fail(conn: &mut PgConnection, id: i64, actor: &str, note: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE tasks SET status = 'failed', updated_at = now(), attempts = attempts + 1, note = $3, done_by = $2
         WHERE id = $1 AND status IN ('open', 'sent', 'failed')",
    )
    .bind(id)
    .bind(actor)
    .bind(note)
    .execute(conn)
    .await?
    .rows_affected()
        == 1)
}

/// Groups the account is a member of.
pub async fn my_groups(conn: &mut PgConnection, account_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT group_id FROM group_members WHERE account_id = $1")
        .bind(account_id)
        .fetch_all(conn)
        .await
}

/// May the account work on the task? Administrators always, otherwise members of the fulfiller group.
/// The agent fulfils its tasks itself; manually only by administrators.
pub fn can_act(row: &TaskRow, is_admin: bool, groups: &[i64]) -> bool {
    let open = TaskStatus::parse(&row.status).is_open();
    open && (is_admin || (row.mode != "agent" && row.group_id.is_some_and(|g| groups.contains(&g))))
}
