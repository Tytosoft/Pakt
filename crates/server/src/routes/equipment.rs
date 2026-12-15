//! Equipment and checklists: manage keys, access cards and devices like rights (who has
//! what, return on exit) and tick off the items of the onboarding and exit checklists.
//!
//! The tables have no row-level security, because responsible groups (e.g. facility management) work
//! through their items without seeing the person's area. Filtering happens explicitly here:
//! equipment is visible to anyone who sees the area or is in the responsible group; checklist items
//! to anyone who sees the person or is in the responsible group. Administrators see everything.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use model::dto::{
    AssetInput, AssetIssueInput, AssetIssueView, AssetKind, AssetReturnInput, AssetView, AssetsPage, ChecklistAction,
    ChecklistItemView, ChecklistTemplateInput, ChecklistTemplateView, ChecklistsPage, NamedId,
};
use serde::Deserialize;
use sqlx::PgConnection;

use super::clean_text;
use super::data::{ensure_present, visible_person};
use crate::auth::{Admin, Viewer};
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, checklists, fulfil, rights};

// ---------------------------------------------------------------- Equipment

#[derive(sqlx::FromRow)]
struct AssetRow {
    id: i64,
    area_id: i64,
    area_name: String,
    kind: String,
    label: String,
    description: String,
    group_id: Option<i64>,
    group_name: String,
    status: String,
}

const ASSET_SELECT: &str = "SELECT a.id, a.area_id, ar.name AS area_name, a.kind, a.label, a.description, a.group_id,
        COALESCE(g.name, '') AS group_name, a.status
    FROM assets a JOIN areas ar ON ar.id = a.area_id LEFT JOIN groups g ON g.id = a.group_id";

#[derive(sqlx::FromRow)]
struct IssueRow {
    id: i64,
    asset_id: i64,
    asset_label: String,
    asset_kind: String,
    person_id: i64,
    person_name: String,
    issued: String,
    issued_by: String,
    due_back: String,
    overdue: bool,
    returned: String,
    outcome: String,
    note: String,
}

/// `persons` provides the name under row-level security; anyone who cannot see the person reads "Person #id".
const ISSUE_SELECT: &str = "SELECT i.id, i.asset_id, a.label AS asset_label, a.kind AS asset_kind, i.person_id,
        COALESCE((SELECT p.name FROM persons p WHERE p.id = i.person_id), 'Person #' || i.person_id) AS person_name,
        to_char(i.issued_at, 'DD.MM.YYYY') AS issued, i.issued_by,
        COALESCE(to_char(i.due_back, 'DD.MM.YYYY'), '') AS due_back,
        COALESCE(i.returned_at IS NULL AND i.due_back < current_date, false) AS overdue,
        COALESCE(to_char(i.returned_at, 'DD.MM.YYYY'), '') AS returned, i.outcome, i.note
    FROM asset_issues i JOIN assets a ON a.id = i.asset_id";

fn issue_view(row: IssueRow) -> AssetIssueView {
    AssetIssueView {
        id: row.id,
        asset_id: row.asset_id,
        asset_label: row.asset_label,
        asset_kind: AssetKind::parse(&row.asset_kind),
        person_id: row.person_id,
        person_name: row.person_name,
        issued: row.issued,
        issued_by: row.issued_by,
        due_back: row.due_back,
        overdue: row.overdue,
        returned: row.returned,
        outcome: row.outcome,
        note: row.note,
    }
}

/// May the account issue, take back and change this equipment?
fn can_manage(viewer: &Viewer, groups: &[i64], area_id: i64, group_id: Option<i64>) -> bool {
    viewer.account.is_admin || viewer.level(area_id).can_manage() || group_id.is_some_and(|g| groups.contains(&g))
}

fn sees_asset(viewer: &Viewer, groups: &[i64], area_id: i64, group_id: Option<i64>) -> bool {
    viewer.account.is_admin || viewer.level(area_id).can_view() || group_id.is_some_and(|g| groups.contains(&g))
}

async fn asset_views(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<AssetView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let rows: Vec<AssetRow> =
        sqlx::query_as(&format!("{ASSET_SELECT} ORDER BY a.status = 'retired', a.kind, lower(a.label)"))
            .fetch_all(&mut *conn)
            .await?;
    let open: Vec<IssueRow> =
        sqlx::query_as(&format!("{ISSUE_SELECT} WHERE i.returned_at IS NULL")).fetch_all(&mut *conn).await?;
    let mut open: Vec<AssetIssueView> = open.into_iter().map(issue_view).collect();
    Ok(rows
        .into_iter()
        .filter(|r| sees_asset(viewer, &groups, r.area_id, r.group_id))
        .map(|r| {
            let holder = open.iter().position(|i| i.asset_id == r.id).map(|pos| open.swap_remove(pos));
            AssetView {
                can_manage: can_manage(viewer, &groups, r.area_id, r.group_id),
                id: r.id,
                area_id: r.area_id,
                area_name: r.area_name,
                kind: AssetKind::parse(&r.kind),
                label: r.label,
                description: r.description,
                group_id: r.group_id,
                group_name: r.group_name,
                status: r.status,
                holder,
            }
        })
        .collect())
}

pub async fn assets(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<AssetsPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let assets = asset_views(&mut tx, &viewer).await?;
    let groups: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM groups ORDER BY name").fetch_all(&mut *tx).await?;
    let areas: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM areas ORDER BY name").fetch_all(&mut *tx).await?;
    Ok(Json(AssetsPage {
        assets,
        groups: groups.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
        areas: areas
            .into_iter()
            .filter(|(id, _)| viewer.account.is_admin || viewer.level(*id).can_manage())
            .map(|(id, name)| NamedId { id, name })
            .collect(),
    }))
}

async fn load_asset(conn: &mut PgConnection, id: i64) -> ApiResult<AssetRow> {
    sqlx::query_as(&format!("{ASSET_SELECT} WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// Loads the equipment and checks that the account may manage it (otherwise 404 or 403).
async fn managed_asset(conn: &mut PgConnection, viewer: &Viewer, id: i64) -> ApiResult<AssetRow> {
    let asset = load_asset(&mut *conn, id).await?;
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    if !sees_asset(viewer, &groups, asset.area_id, asset.group_id) {
        return Err(ApiError::not_found());
    }
    if !can_manage(viewer, &groups, asset.area_id, asset.group_id) {
        return Err(ApiError::forbidden(
            "Ausstattung verwalten darf, wer im Bereich „Verwalten“ hat oder zur zuständigen Gruppe gehört.",
        ));
    }
    Ok(asset)
}

struct CleanAsset {
    label: String,
    description: String,
}

fn clean_asset(input: &AssetInput) -> ApiResult<CleanAsset> {
    Ok(CleanAsset {
        label: clean_text(&input.label, "Die Bezeichnung", 1, 80)?,
        description: clean_text(&input.description, "Die Beschreibung", 0, 200)?,
    })
}

fn unique(err: sqlx::Error) -> ApiError {
    match &err {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => {
            ApiError::conflict("Diese Bezeichnung gibt es schon.")
        }
        _ => err.into(),
    }
}

pub async fn create_asset(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<AssetInput>,
) -> ApiResult<(StatusCode, Json<AssetView>)> {
    if !(viewer.account.is_admin || viewer.level(input.area_id).can_manage()) {
        return Err(ApiError::forbidden("Ausstattung anlegen darf, wer im Bereich „Verwalten“ hat."));
    }
    let a = clean_asset(&input)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO assets (area_id, kind, label, description, group_id) VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(input.area_id)
    .bind(input.kind.slug())
    .bind(&a.label)
    .bind(&a.description)
    .bind(input.group_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(unique)?;
    let view = asset_views(&mut tx, &viewer).await?.into_iter().find(|v| v.id == id).ok_or_else(ApiError::internal)?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "ausstattung_angelegt",
        &format!("{} {} ({})", input.kind.label(), a.label, view.area_name),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)))
}

pub async fn update_asset(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<AssetInput>,
) -> ApiResult<StatusCode> {
    let a = clean_asset(&input)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let asset = managed_asset(&mut tx, &viewer, id).await?;
    if input.area_id != asset.area_id && !(viewer.account.is_admin || viewer.level(input.area_id).can_manage()) {
        return Err(ApiError::forbidden("In diesen Bereich verschieben darf, wer dort „Verwalten“ hat."));
    }
    let status = match (input.retired, asset.status.as_str()) {
        (true, "issued") => {
            return Err(ApiError::conflict("Ausgegebene Ausstattung erst zurücknehmen, dann ausmustern."));
        }
        (true, _) => "retired",
        (false, "retired") => "available",
        (false, other) => other,
    };
    sqlx::query("UPDATE assets SET area_id = $2, kind = $3, label = $4, description = $5, group_id = $6, status = $7 WHERE id = $1")
        .bind(id)
        .bind(input.area_id)
        .bind(input.kind.slug())
        .bind(&a.label)
        .bind(&a.description)
        .bind(input.group_id)
        .bind(status)
        .execute(&mut *tx)
        .await
        .map_err(unique)?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "ausstattung_geaendert",
        &format!("{} {} ({status})", input.kind.label(), a.label),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn issue_asset(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<AssetIssueInput>,
) -> ApiResult<StatusCode> {
    let note = clean_text(&input.note, "Die Notiz", 0, 300)?;
    let due_back = rights::parse_date(&input.due_back, "Rückgabe bis")?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let asset = managed_asset(&mut tx, &viewer, id).await?;
    if asset.status != "available" {
        return Err(ApiError::conflict(match asset.status.as_str() {
            "issued" => "Das ist schon ausgegeben.",
            "lost" => "Das ist als verloren gemeldet.",
            _ => "Das ist ausgemustert.",
        }));
    }
    let person = visible_person(&mut tx, &viewer, input.person_id).await?;
    ensure_present(&person)?;
    sqlx::query(
        "INSERT INTO asset_issues (asset_id, person_id, issued_by, due_back, note) VALUES ($1, $2, $3, $4::date, $5)",
    )
    .bind(id)
    .bind(person.id)
    .bind(viewer.name())
    .bind(due_back.as_deref())
    .bind(&note)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE assets SET status = 'issued' WHERE id = $1").bind(id).execute(&mut *tx).await?;
    // If the exit is already fixed, the return goes straight onto the checklist.
    checklists::sync(&mut tx, Some(person.id)).await?;
    tx.commit().await?;
    let until = due_back.map(|d| format!(" bis {d}")).unwrap_or_default();
    audit::record(&st, viewer.name(), "ausstattung_ausgegeben", &format!("{} an {}{until}", asset.label, person.name))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Return (or loss) within the open transaction; ticks off the return on the checklist.
async fn close_issue(
    conn: &mut PgConnection,
    asset_id: i64,
    actor: &str,
    lost: bool,
    note: &str,
) -> ApiResult<(String, String)> {
    let row: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT i.id, i.person_id, a.label FROM asset_issues i JOIN assets a ON a.id = i.asset_id
         WHERE i.asset_id = $1 AND i.returned_at IS NULL",
    )
    .bind(asset_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((issue_id, person_id, label)) = row else {
        return Err(ApiError::conflict("Das ist gerade nicht ausgegeben."));
    };
    let outcome = if lost { "lost" } else { "returned" };
    sqlx::query("UPDATE asset_issues SET returned_at = now(), returned_by = $2, outcome = $3, note = CASE WHEN $4 = '' THEN note ELSE $4 END WHERE id = $1")
        .bind(issue_id)
        .bind(actor)
        .bind(outcome)
        .bind(note)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE assets SET status = $2 WHERE id = $1")
        .bind(asset_id)
        .bind(if lost { "lost" } else { "available" })
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE checklist_items SET done_at = now(), done_by = $2, note = $3 WHERE issue_id = $1 AND done_at IS NULL",
    )
    .bind(issue_id)
    .bind(actor)
    .bind(if lost { "verloren gemeldet" } else { "zurückgegeben" })
    .execute(&mut *conn)
    .await?;
    let person: Option<String> =
        sqlx::query_scalar("SELECT name FROM persons WHERE id = $1").bind(person_id).fetch_optional(&mut *conn).await?;
    Ok((label, person.unwrap_or_else(|| format!("Person #{person_id}"))))
}

pub async fn return_asset(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<AssetReturnInput>,
) -> ApiResult<StatusCode> {
    let note = clean_text(&input.note, "Die Notiz", 0, 300)?;
    if input.lost && note.chars().count() < 3 {
        return Err(ApiError::invalid("Beim Verlust bitte kurz notieren, was passiert ist."));
    }
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    managed_asset(&mut tx, &viewer, id).await?;
    let (label, person) = close_issue(&mut tx, id, viewer.name(), input.lost, &note).await?;
    tx.commit().await?;
    let action = if input.lost { "ausstattung_verloren" } else { "ausstattung_zurueck" };
    audit::record(
        &st,
        viewer.name(),
        action,
        &format!("{label} von {person}{}", if note.is_empty() { String::new() } else { format!(": {note}") }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn person_assets(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<AssetIssueView>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    visible_person(&mut tx, &viewer, id).await?;
    let rows: Vec<IssueRow> = sqlx::query_as(&format!(
        "{ISSUE_SELECT} WHERE i.person_id = $1 ORDER BY i.returned_at IS NOT NULL, i.issued_at DESC"
    ))
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(issue_view).collect()))
}

/// Issued items whose return is due in the next few days or overdue and which
/// this account may take back (for "My tasks").
pub async fn due_returns(conn: &mut PgConnection, viewer: &Viewer, days: i32) -> ApiResult<Vec<AssetIssueView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let rows: Vec<(i64, Option<i64>, i64)> = sqlx::query_as(
        "SELECT a.area_id, a.group_id, i.id FROM asset_issues i JOIN assets a ON a.id = i.asset_id
         WHERE i.returned_at IS NULL AND i.due_back <= current_date + $1::int",
    )
    .bind(days)
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<i64> = rows.into_iter().filter(|r| can_manage(viewer, &groups, r.0, r.1)).map(|r| r.2).collect();
    let issues: Vec<IssueRow> = sqlx::query_as(&format!("{ISSUE_SELECT} WHERE i.id = ANY ($1) ORDER BY i.due_back"))
        .bind(&ids)
        .fetch_all(&mut *conn)
        .await?;
    Ok(issues.into_iter().map(issue_view).collect())
}

// ---------------------------------------------------------------- Checklists

#[derive(sqlx::FromRow)]
struct ItemRow {
    id: i64,
    person_id: i64,
    visible_area: Option<i64>,
    person_name: String,
    person_info: String,
    kind: String,
    title: String,
    hint: String,
    group_id: Option<i64>,
    group_name: String,
    due: String,
    overdue: bool,
    done: bool,
    done_by: String,
    done_at: String,
    note: String,
    is_return: bool,
}

/// `persons` is under row-level security: `visible_area` is empty if the account cannot see the person.
const ITEM_SELECT: &str = "SELECT c.id, c.person_id, p.area_id AS visible_area, c.person_name, c.person_info, c.kind, c.title, c.hint,
        c.group_id, COALESCE(g.name, '') AS group_name, COALESCE(to_char(c.due_date, 'DD.MM.YYYY'), '') AS due,
        COALESCE(c.done_at IS NULL AND c.due_date < current_date, false) AS overdue, c.done_at IS NOT NULL AS done, c.done_by,
        COALESCE(to_char(c.done_at, 'DD.MM.YYYY'), '') AS done_at, c.note, c.issue_id IS NOT NULL AS is_return
    FROM checklist_items c LEFT JOIN persons p ON p.id = c.person_id LEFT JOIN groups g ON g.id = c.group_id";

fn item_allowed(viewer: &Viewer, groups: &[i64], row: &ItemRow) -> (bool, bool) {
    let in_group = row.group_id.is_some_and(|g| groups.contains(&g));
    let sees = viewer.account.is_admin || in_group || row.visible_area.is_some();
    let can_act =
        viewer.account.is_admin || in_group || row.visible_area.is_some_and(|area| viewer.level(area).can_manage());
    (sees, can_act)
}

/// `akte`: the account may open exit records even without seeing the person (administrators, fulfillers).
fn item_view(row: ItemRow, can_act: bool, exit_file: bool) -> ChecklistItemView {
    let leave_person = (row.kind == "leave" && (exit_file || row.visible_area.is_some())).then_some(row.person_id);
    ChecklistItemView {
        id: row.id,
        person_id: row.visible_area.map(|_| row.person_id),
        person_name: row.person_name,
        person_info: row.person_info,
        kind: row.kind,
        title: row.title,
        hint: row.hint,
        group_name: row.group_name,
        due: row.due,
        overdue: row.overdue,
        done: row.done,
        done_by: row.done_by,
        done_at: row.done_at,
        note: row.note,
        can_act,
        is_return: row.is_return,
        leave_person,
    }
}

/// Visible items: open ones, with `all` also those completed in the last 90 days; for a person, all of them.
/// For "My tasks": open items the account is responsible for (its group or no group
/// assigned), plus overdue ones it may tick off. Anyone who manages in the area may also tick off items
/// of other groups, but does not get them as their own task (those are listed under equipment).
/// Like the header of the exit record: administrators and fulfillers open it even without access to the area.
async fn opens_exit_file(conn: &mut PgConnection, viewer: &Viewer) -> Result<bool, sqlx::Error> {
    if viewer.account.is_admin {
        return Ok(true);
    }
    sqlx::query_scalar("SELECT bt_is_fulfiller()").fetch_one(conn).await
}

pub async fn my_items(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<ChecklistItemView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let exit_file = opens_exit_file(&mut *conn, viewer).await?;
    let rows: Vec<ItemRow> = sqlx::query_as(&format!(
        "{ITEM_SELECT} WHERE c.done_at IS NULL ORDER BY c.due_date NULLS LAST, c.person_name, c.kind, c.id"
    ))
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let (sees, can_act) = item_allowed(viewer, &groups, &row);
            let in_group = row.group_id.is_some_and(|g| groups.contains(&g));
            let mine = in_group || row.group_id.is_none() || row.overdue;
            (sees && can_act && mine).then(|| item_view(row, can_act, exit_file))
        })
        .collect())
}

pub async fn visible_items(
    conn: &mut PgConnection,
    viewer: &Viewer,
    all: bool,
    person: Option<i64>,
) -> ApiResult<Vec<ChecklistItemView>> {
    let groups = fulfil::my_groups(&mut *conn, viewer.account.id).await?;
    let exit_file = opens_exit_file(&mut *conn, viewer).await?;
    let rows: Vec<ItemRow> = sqlx::query_as(&format!(
        "{ITEM_SELECT}
         WHERE (c.done_at IS NULL OR $2::bigint IS NOT NULL OR ($1 AND c.done_at > now() - interval '90 days'))
           AND ($2::bigint IS NULL OR c.person_id = $2)
         ORDER BY c.done_at IS NOT NULL, c.due_date NULLS LAST, c.person_name, c.kind, c.id"
    ))
    .bind(all)
    .bind(person)
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let (sees, can_act) = item_allowed(viewer, &groups, &row);
            sees.then(|| item_view(row, can_act, exit_file))
        })
        .collect())
}

#[derive(Deserialize)]
pub struct ItemsQuery {
    #[serde(default)]
    all: bool,
}

pub async fn checklist(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ItemsQuery>,
) -> ApiResult<Json<ChecklistsPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let items = visible_items(&mut tx, &viewer, query.all, None).await?;
    let mine = items.iter().filter(|i| i.can_act && !i.done).count() as u32;
    Ok(Json(ChecklistsPage { items, mine }))
}

pub async fn person_checklist(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<ChecklistItemView>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    visible_person(&mut tx, &viewer, id).await?;
    Ok(Json(visible_items(&mut tx, &viewer, true, Some(id)).await?))
}

pub async fn act_item(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<ChecklistAction>,
) -> ApiResult<StatusCode> {
    let note = clean_text(&input.note, "Die Notiz", 0, 300)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let groups = fulfil::my_groups(&mut tx, viewer.account.id).await?;
    let row: ItemRow = sqlx::query_as(&format!("{ITEM_SELECT} WHERE c.id = $1"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (sees, can_act) = item_allowed(&viewer, &groups, &row);
    if !sees {
        return Err(ApiError::not_found());
    }
    if !can_act {
        return Err(ApiError::forbidden("Abhaken darf die zuständige Gruppe oder wer im Bereich „Verwalten“ hat."));
    }
    // Someone else ticks off one's own return and one's own exit checklist; otherwise it would count as done even without the device.
    if (row.is_return || row.kind == "leave") && viewer.account.person_id == Some(row.person_id) {
        return Err(ApiError::forbidden("Deine eigene Rückgabe und deine Austrittsliste hakt jemand anderes ab."));
    }
    let (title, person) = (row.title.clone(), row.person_name.clone());
    let action = if row.is_return {
        if !input.done {
            return Err(ApiError::conflict(
                "Eine Rückgabe lässt sich nicht wieder öffnen. Gib die Sache bei Bedarf neu aus.",
            ));
        }
        if row.done {
            return Err(ApiError::conflict("Schon erledigt."));
        }
        if input.lost && note.chars().count() < 3 {
            return Err(ApiError::invalid("Beim Verlust bitte kurz notieren, was passiert ist."));
        }
        let asset_id: i64 = sqlx::query_scalar(
            "SELECT i.asset_id FROM checklist_items c JOIN asset_issues i ON i.id = c.issue_id WHERE c.id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        close_issue(&mut tx, asset_id, viewer.name(), input.lost, &note).await?;
        if input.lost { "ausstattung_verloren" } else { "checkliste_erledigt" }
    } else if input.done {
        if input.lost {
            return Err(ApiError::invalid("Verlust gibt es nur bei Rückgaben."));
        }
        sqlx::query(
            "UPDATE checklist_items SET done_at = now(), done_by = $2, note = $3 WHERE id = $1 AND done_at IS NULL",
        )
        .bind(id)
        .bind(viewer.name())
        .bind(&note)
        .execute(&mut *tx)
        .await?;
        "checkliste_erledigt"
    } else {
        sqlx::query("UPDATE checklist_items SET done_at = NULL, done_by = '', note = $2 WHERE id = $1")
            .bind(id)
            .bind(&note)
            .execute(&mut *tx)
            .await?;
        "checkliste_geoeffnet"
    };
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        action,
        &format!("„{title}“ für {person}{}", if note.is_empty() { String::new() } else { format!(": {note}") }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Templates (administration)

pub async fn templates(
    State(st): State<AppState>,
    Admin(viewer): Admin,
) -> ApiResult<Json<Vec<ChecklistTemplateView>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let rows: Vec<(i64, String, String, String, Option<i64>, String, Option<i64>, String, i32, i32, bool, bool)> = sqlx::query_as(
        "SELECT t.id, t.kind, t.title, t.hint, t.group_id, COALESCE(g.name, ''), t.area_id, COALESCE(a.name, ''), t.days, t.position, t.active,
                t.ask_manager
         FROM checklist_templates t LEFT JOIN groups g ON g.id = t.group_id LEFT JOIN areas a ON a.id = t.area_id
         ORDER BY t.kind, t.position, t.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(
                    id,
                    kind,
                    title,
                    hint,
                    group_id,
                    group_name,
                    area_id,
                    area_name,
                    days,
                    position,
                    active,
                    ask_manager,
                )| ChecklistTemplateView {
                    id,
                    kind,
                    title,
                    hint,
                    group_id,
                    group_name,
                    area_id,
                    area_name,
                    days,
                    position,
                    active,
                    ask_manager,
                },
            )
            .collect(),
    ))
}

struct CleanTemplate {
    title: String,
    hint: String,
}

fn clean_template(input: &ChecklistTemplateInput) -> ApiResult<CleanTemplate> {
    if !matches!(input.kind.as_str(), "join" | "leave") {
        return Err(ApiError::invalid("Art: Eintritt oder Austritt."));
    }
    if !(-90..=90).contains(&input.days) {
        return Err(ApiError::invalid("Fälligkeit: höchstens 90 Tage vor oder nach dem Stichtag."));
    }
    Ok(CleanTemplate {
        title: clean_text(&input.title, "Der Titel", 2, 120)?,
        hint: clean_text(&input.hint, "Der Hinweis", 0, 300)?,
    })
}

pub async fn create_template(
    State(st): State<AppState>,
    Admin(viewer): Admin,
    Json(input): Json<ChecklistTemplateInput>,
) -> ApiResult<StatusCode> {
    let t = clean_template(&input)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    sqlx::query(
        "INSERT INTO checklist_templates (kind, title, hint, group_id, area_id, days, position, active, ask_manager)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(&input.kind)
    .bind(&t.title)
    .bind(&t.hint)
    .bind(input.group_id)
    .bind(input.area_id)
    .bind(input.days)
    .bind(input.position)
    .bind(input.active)
    .bind(input.ask_manager && input.kind == "join")
    .execute(&mut *tx)
    .await?;
    // Also applies immediately to upcoming onboardings and exits.
    let added = checklists::sync(&mut tx, None).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "checklistenvorlage_angelegt",
        &format!("{} ({}) · {added} Punkte erzeugt", t.title, kind_label(&input.kind)),
    )
    .await?;
    Ok(StatusCode::CREATED)
}

pub async fn update_template(
    State(st): State<AppState>,
    Admin(viewer): Admin,
    Path(id): Path<i64>,
    Json(input): Json<ChecklistTemplateInput>,
) -> ApiResult<StatusCode> {
    let t = clean_template(&input)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let updated = sqlx::query(
        "UPDATE checklist_templates SET kind = $2, title = $3, hint = $4, group_id = $5, area_id = $6, days = $7, position = $8, active = $9,
                ask_manager = $10 WHERE id = $1",
    )
    .bind(id)
    .bind(&input.kind)
    .bind(&t.title)
    .bind(&t.hint)
    .bind(input.group_id)
    .bind(input.area_id)
    .bind(input.days)
    .bind(input.position)
    .bind(input.active)
    .bind(input.ask_manager && input.kind == "join")
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::not_found());
    }
    if input.active {
        checklists::sync(&mut tx, None).await?;
    }
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "checklistenvorlage_geaendert",
        &format!("{} ({})", t.title, kind_label(&input.kind)),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_template(
    State(st): State<AppState>,
    Admin(viewer): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let title: Option<String> = sqlx::query_scalar("DELETE FROM checklist_templates WHERE id = $1 RETURNING title")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let title = title.ok_or_else(ApiError::not_found)?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "checklistenvorlage_geloescht", &format!("{title} (erzeugte Punkte bleiben)"))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn kind_label(kind: &str) -> &'static str {
    if kind == "join" { "Eintritt" } else { "Austritt" }
}
