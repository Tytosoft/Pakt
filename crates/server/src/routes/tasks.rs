//! Fulfilment tasks: fulfillers see and complete their tasks, everyone else sees the status
//! for the people they may see.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use model::dto::{TaskAction, TaskView, TasksPage};
use serde::Deserialize;

use super::clean_text;
use crate::audit;
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::fulfil::{self, TASK_SELECT, TaskRow};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct ListQuery {
    /// Also done and cancelled ones from the last 30 days.
    #[serde(default)]
    all: bool,
}

/// Visible: everything for administrators, their group's for fulfillers, otherwise tasks for visible people.
pub async fn visible(
    conn: &mut sqlx::PgConnection,
    viewer: &Viewer,
    all: bool,
    person: Option<i64>,
) -> ApiResult<Vec<TaskView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let rows: Vec<TaskRow> = sqlx::query_as(&format!(
        "{TASK_SELECT}
         WHERE ($1 OR t.status IN ('open', 'sent', 'failed') OR t.updated_at > now() - interval '30 days')
           AND ($2::bigint IS NULL OR t.person_id = $2)
           AND ($3 OR t.group_id = ANY ($4::bigint[]) OR t.person_id IN (SELECT id FROM persons))
         ORDER BY t.status IN ('open', 'sent', 'failed') DESC, t.status = 'failed' DESC, t.created_at, t.id"
    ))
    .bind(all)
    .bind(person)
    .bind(viewer.account.is_admin)
    .bind(&groups)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let can = fulfil::can_act(&row, viewer.account.is_admin, &groups);
            fulfil::view(row, can)
        })
        .collect())
}

/// For "My tasks": open fulfilment tasks of the account's own group. Administrators may fulfil all of them,
/// but only get those without a responsible group and failed ones as their own tasks.
pub async fn mine(conn: &mut sqlx::PgConnection, viewer: &Viewer) -> ApiResult<Vec<TaskView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let rows: Vec<TaskRow> = sqlx::query_as(&format!(
        "{TASK_SELECT} WHERE t.status IN ('open', 'sent', 'failed') ORDER BY t.status = 'failed' DESC, t.created_at, t.id"
    ))
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| {
            let in_group = row.group_id.is_some_and(|g| groups.contains(&g));
            let unassigned = row.group_id.is_none() && row.mode != "agent";
            fulfil::can_act(row, viewer.account.is_admin, &groups) && (in_group || unassigned || row.status == "failed")
        })
        .map(|row| fulfil::view(row, true))
        .collect())
}

pub async fn list(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<TasksPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let tasks = visible(&mut tx, &viewer, query.all, None).await?;
    let mine = tasks.iter().filter(|t| t.can_act).count() as u32;
    Ok(Json(TasksPage { tasks, mine }))
}

async fn load_for(conn: &mut sqlx::PgConnection, viewer: &Viewer, id: i64) -> ApiResult<TaskRow> {
    let row = fulfil::load(&mut *conn, id).await?.ok_or_else(ApiError::not_found)?;
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let sees_person = match row.person_id {
        Some(person) => {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM persons WHERE id = $1)")
                .bind(person)
                .fetch_one(&mut *conn)
                .await?
        }
        None => false,
    };
    let in_group = row.group_id.is_some_and(|g| groups.contains(&g));
    if !(viewer.account.is_admin || in_group || sees_person) {
        return Err(ApiError::not_found());
    }
    if !fulfil::can_act(&row, viewer.account.is_admin, &groups) {
        return Err(if model::dto::TaskStatus::parse(&row.status).is_open() {
            ApiError::forbidden("Diese Aufgabe erledigen die Umsetzenden (oder der Agent).")
        } else {
            ApiError::conflict("Diese Aufgabe ist nicht mehr offen.")
        });
    }
    Ok(row)
}

pub async fn act(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<TaskAction>,
) -> ApiResult<StatusCode> {
    let note = clean_text(&input.note, "Die Notiz", if input.done { 0 } else { 3 }, 500)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let row = load_for(&mut tx, &viewer, id).await?;
    let ok = if input.done {
        fulfil::complete(&mut tx, id, viewer.name(), &note).await?
    } else {
        fulfil::fail(&mut tx, id, viewer.name(), &note).await?
    };
    if !ok {
        return Err(ApiError::conflict("Diese Aufgabe ist nicht mehr offen."));
    }
    tx.commit().await?;
    let what =
        format!("#{id} {} „{}“ bei {}", model::dto::TaskChange::parse(&row.change).label(), row.title, row.person_name);
    let note_text = if note.is_empty() { String::new() } else { format!(": {note}") };
    if input.done {
        audit::record(&st, viewer.name(), "umsetzung_erledigt", &format!("{what}{note_text}")).await?;
    } else {
        audit::record(&st, viewer.name(), "umsetzung_fehlgeschlagen", &format!("{what}{note_text}")).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Retry a failed task: create the ticket again or offer it to the agent again.
pub async fn retry(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let row = fulfil::load(&mut tx, id).await?.ok_or_else(ApiError::not_found)?;
    let groups = fulfil::my_groups(&mut tx, viewer.account.id).await?;
    let allowed = viewer.account.is_admin || row.group_id.is_some_and(|g| groups.contains(&g));
    if !allowed {
        return Err(ApiError::not_found());
    }
    if row.status != "failed" {
        return Err(ApiError::conflict("Nur fehlgeschlagene Aufgaben lassen sich neu anstoßen."));
    }
    sqlx::query("UPDATE tasks SET status = 'open', ticket_ref = '', ticket_url = '', updated_at = now(), notified_at = NULL WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "umsetzung_wiederholt",
        &format!("#{id} „{}“ bei {}", row.title, row.person_name),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
