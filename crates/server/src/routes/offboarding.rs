//! Offboarding file for IT: IT checklist, returns and rights (preview or revocation tasks) in one place,
//! plus "fulfil now". Runs in `scoped_offboarding`: fulfillers see people with an exit there.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::System;
use model::team::{OffboardingPreview, OffboardingView};
use sqlx::PgConnection;

use super::equipment::visible_items;
use crate::auth::Viewer;
use crate::db::scoped_offboarding;
use crate::error::{ApiError, ApiResult};
use crate::fulfil::{self, TASK_SELECT, TaskRow};
use crate::state::AppState;
use crate::{access, audit, offboarding, rights};

struct Head {
    name: String,
    manager: String,
    exit_date: String,
    exit_reason: String,
    urgent: bool,
    left: bool,
    can_execute: bool,
}

/// Header of the file, if the account may see it (admin, fulfiller, "View" in the area) and an exit
/// is planned or done; otherwise 404. External staff only 30 days before contract end (like the policy).
async fn head(conn: &mut PgConnection, st: &AppState, viewer: &Viewer, id: i64) -> ApiResult<Head> {
    let row: Option<(String, String, String, String, bool, bool, i64)> = sqlx::query_as(
        "SELECT p.name, COALESCE((SELECT m.name FROM persons m WHERE m.id = p.manager_id), p.manager),
                COALESCE(to_char(p.exit_date, 'DD.MM.YYYY'), to_char(p.left_at, 'DD.MM.YYYY'), ''), p.exit_reason, p.exit_urgent,
                p.left_at IS NOT NULL, p.area_id
         FROM persons p WHERE p.id = $1 AND p.anonymized_at IS NULL
           AND (p.left_at IS NOT NULL OR (p.exit_date IS NOT NULL AND (p.kind <> 'external' OR p.exit_date <= current_date + 30)))",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let (name, manager, exit_date, exit_reason, urgent, left, area_id) = row.ok_or_else(ApiError::not_found)?;
    let fulfiller = viewer.account.is_admin || access::is_fulfiller(&st.pool, viewer.account.id).await?;
    if !fulfiller && !viewer.level(area_id).can_view() {
        return Err(ApiError::not_found());
    }
    // Offboard immediately: admin, "Manage" in the area, or the group that disables accounts (route "ad").
    let can_execute = !left
        && viewer.account.person_id != Some(id)
        && (viewer.account.is_admin
            || viewer.level(area_id).can_manage()
            || disables_accounts(&mut *conn, viewer.account.id).await?);
    Ok(Head { name, manager, exit_date, exit_reason, urgent, left, can_execute })
}

async fn disables_accounts(conn: &mut PgConnection, account_id: i64) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM group_members m JOIN fulfil_routes r ON r.group_id = m.group_id
                        WHERE r.system = 'ad' AND m.account_id = $1)",
    )
    .bind(account_id)
    .fetch_one(conn)
    .await?)
}

pub async fn view(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<OffboardingView>> {
    let mut tx = scoped_offboarding(&st.pool, viewer.account.id).await?;
    let head = head(&mut tx, &st, &viewer, id).await?;
    let checklist = visible_items(&mut tx, &viewer, true, Some(id))
        .await?
        .into_iter()
        .filter(|item| item.kind == "leave")
        .collect();
    let groups = fulfil::my_groups(&mut tx, viewer.account.id).await?;
    let rows: Vec<TaskRow> = sqlx::query_as(&format!(
        "{TASK_SELECT} WHERE t.person_id = $1 AND t.change IN ('remove', 'disable')
           AND t.created_at >= (SELECT left_at - interval '1 minute' FROM persons WHERE id = $1)
         ORDER BY t.change DESC, t.title"
    ))
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let tasks = rows
        .into_iter()
        .map(|row| {
            let can = fulfil::can_act(&row, viewer.account.is_admin, &groups);
            fulfil::view(row, can)
        })
        .collect();
    let preview: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT DISTINCT c.title, c.system, to_char(p.exit_date + 1, 'DD.MM.YYYY')
         FROM person_grants g JOIN catalog c ON c.id = g.catalog_id JOIN persons p ON p.id = g.person_id
         WHERE g.person_id = $1 AND p.left_at IS NULL ORDER BY c.title",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let (done, total) = offboarding::progress(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(OffboardingView {
        person_id: id,
        name: head.name,
        manager: head.manager,
        exit_date: head.exit_date,
        exit_reason: head.exit_reason,
        urgent: head.urgent,
        left: head.left,
        done,
        total,
        checklist,
        tasks,
        preview: preview
            .into_iter()
            .map(|(title, system, revoke_on)| OffboardingPreview { title, system: System::parse(&system), revoke_on })
            .collect(),
        can_execute: head.can_execute,
    }))
}

pub async fn execute_now(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped_offboarding(&st.pool, viewer.account.id).await?;
    let head = head(&mut tx, &st, &viewer, id).await?;
    if head.left {
        return Err(ApiError::conflict(format!("{} ist schon ausgetreten.", head.name)));
    }
    if !head.can_execute {
        return Err(ApiError::forbidden(
            "Jetzt umsetzen dürfen Admins, wer im Bereich „Verwalten“ hat, und die Gruppe, die Konten sperrt.",
        ));
    }
    let count = rights::offboard(&mut tx, id, viewer.name()).await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    tx.commit().await?;
    let reason = if head.exit_reason.is_empty() { "ohne Grund".to_string() } else { head.exit_reason };
    audit::record(
        &st,
        viewer.name(),
        "austritt_sofort_umgesetzt",
        &format!("{}: {count} Rechte entzogen · {reason}", head.name),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
