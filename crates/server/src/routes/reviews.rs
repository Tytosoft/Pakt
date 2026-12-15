//! Recertification: anyone with "Manage" in the area starts a review (or a schedule starts it
//! every six months or every year). It records all directly granted rights and manually assigned
//! roles of the people in the area; rights from rules are confirmed via the role itself. Reviewers
//! are "Manage in the area", the managers or the owners; anyone with the additional level
//! "Recertify only" takes part in decisions in the area. Each item is kept or revoked; anyone who
//! doesn't know forwards it. The reconciliation yields a recommendation per item (unused for a long
//! time: revoke, recently used: keep), which can be applied in bulk.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::access::Duty;
use std::collections::HashMap;

use model::dto::{
    ForwardOption, ForwardOptions, NamedId, NewReview, ReviewBulk, ReviewBulkResult, ReviewDecision, ReviewDetail,
    ReviewForward, ReviewItemView, ReviewSummary, ReviewerMode, Risk,
};
use sqlx::PgConnection;

use super::clean_text;
use crate::audit;
use crate::auth::Viewer;
use crate::db::scoped_duty;
use crate::error::{ApiError, ApiResult};
use crate::rights::{self, Done};
use crate::state::AppState;
use crate::{approvals, notify};

#[derive(sqlx::FromRow)]
struct ReviewRow {
    id: i64,
    area_id: i64,
    area_name: String,
    title: String,
    due: String,
    created_by: String,
    created: String,
    closed: bool,
    overdue: bool,
    reviewer: String,
    schedule: String,
}

const REVIEW_SELECT: &str = "SELECT v.id, v.area_id, a.name AS area_name, v.title, to_char(v.due_date, 'DD.MM.YYYY') AS due,
        v.created_by_name AS created_by, to_char(v.created_at, 'DD.MM.YYYY') AS created,
        v.closed_at IS NOT NULL AS closed, (v.closed_at IS NULL AND v.due_date < current_date) AS overdue,
        v.reviewer, COALESCE(CASE s.every_months WHEN 12 THEN 'jährlich' WHEN 6 THEN 'halbjährlich' WHEN 3 THEN 'vierteljährlich' END, '') AS schedule
    FROM reviews v JOIN areas a ON a.id = v.area_id LEFT JOIN review_schedules s ON s.id = v.schedule_id";

/// Does the account see the recertifications of this area (level or additional level)?
/// "Reports only" sees them too, without deciding.
fn sees(viewer: &Viewer, area_id: i64) -> bool {
    viewer.sees_for(area_id, Duty::Review) || viewer.duty(area_id, Duty::Reports)
}

/// Counts only items the account sees (row-level security and level).
async fn counts(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<(i64, i64, bool, bool)>> {
    let rows: Vec<(i64, i64, bool, bool, Option<i64>)> = sqlx::query_as(
        "SELECT i.review_id, p.area_id, i.decision IS NOT NULL, COALESCE(i.decision = 'revoke', false), i.reviewer_id
         FROM review_items i JOIN persons p ON p.id = i.person_id",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| sees(viewer, row.1) || row.4 == Some(viewer.account.id))
        .map(|row| (row.0, row.1, row.2, row.3))
        .collect())
}

/// Records the items and assigns reviewers. Managers and owners only if they see the area and are
/// not affected themselves; otherwise "Manage in the area" decides.
pub async fn fill_items(
    conn: &mut PgConnection,
    review_id: i64,
    area_id: i64,
    reviewer: ReviewerMode,
) -> Result<u64, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO review_items (review_id, person_id, catalog_id, role_id, is_role, what, source)
         SELECT $1, g.person_id, g.catalog_id, NULL, false, c.title,
                g.source || CASE WHEN g.valid_until IS NULL THEN '' ELSE ' · bis ' || to_char(g.valid_until, 'DD.MM.YYYY') END
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN catalog c ON c.id = g.catalog_id
         WHERE g.role_id IS NULL AND p.left_at IS NULL AND $2 = ANY (bt_area_path(p.area_id))
         UNION ALL
         SELECT $1, pr.person_id, NULL, pr.role_id, true, regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), 'von Hand: ' || pr.assigned_by
         FROM person_roles pr JOIN persons p ON p.id = pr.person_id JOIN roles r ON r.id = pr.role_id
         WHERE pr.via = 'manual' AND p.left_at IS NULL AND $2 = ANY (bt_area_path(p.area_id))",
    )
    .bind(review_id)
    .bind(area_id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    match reviewer {
        ReviewerMode::Area => {}
        ReviewerMode::Manager => {
            sqlx::query(
                "UPDATE review_items i SET reviewer_id = a.id, reviewer_name = a.display_name
                 FROM persons p JOIN accounts a ON a.person_id = p.manager_id AND a.active
                 WHERE i.review_id = $1 AND p.id = i.person_id AND a.person_id <> i.person_id
                   AND bt_account_sees(a.id, p.area_id)",
            )
            .bind(review_id)
            .execute(&mut *conn)
            .await?;
        }
        ReviewerMode::Owner => {
            sqlx::query(
                "UPDATE review_items i SET reviewer_id = a.id, reviewer_name = a.display_name
                 FROM persons p, accounts a
                 WHERE i.review_id = $1 AND p.id = i.person_id AND a.active
                   AND a.id = COALESCE((SELECT owner_id FROM catalog WHERE id = i.catalog_id), (SELECT owner_id FROM roles WHERE id = i.role_id))
                   AND a.person_id IS DISTINCT FROM i.person_id AND bt_account_sees(a.id, p.area_id)",
            )
            .bind(review_id)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(inserted)
}

/// Who is notified: assigned reviewers and, for items without one, "Manage in the area".
pub async fn reviewers(
    conn: &mut PgConnection,
    review_id: i64,
    area_id: i64,
    open_only: bool,
) -> Result<Vec<i64>, sqlx::Error> {
    let assigned: Vec<Option<i64>> = sqlx::query_scalar(
        "SELECT DISTINCT reviewer_id FROM review_items WHERE review_id = $1 AND (NOT $2 OR decision IS NULL)",
    )
    .bind(review_id)
    .bind(open_only)
    .fetch_all(&mut *conn)
    .await?;
    let mut to: Vec<i64> = assigned.iter().flatten().copied().collect();
    if assigned.iter().any(Option::is_none) {
        to.extend(approvals::area_managers(&mut *conn, area_id).await?);
    }
    to.sort_unstable();
    to.dedup();
    Ok(to)
}

fn summary(row: ReviewRow, counts: &[(i64, i64, bool, bool)], viewer: &Viewer) -> ReviewSummary {
    let mine: Vec<&(i64, i64, bool, bool)> = counts.iter().filter(|c| c.0 == row.id).collect();
    ReviewSummary {
        id: row.id,
        area_id: row.area_id,
        title: row.title,
        due: row.due,
        created_by: row.created_by,
        created: row.created,
        closed: row.closed,
        overdue: row.overdue,
        total: mine.len() as u32,
        decided: mine.iter().filter(|c| c.2).count() as u32,
        revoked: mine.iter().filter(|c| c.3).count() as u32,
        can_manage: !row.closed && viewer.level(row.area_id).can_manage(),
        area_name: row.area_name,
        reviewer: ReviewerMode::parse(&row.reviewer),
        schedule: row.schedule,
    }
}

pub async fn visible_reviews(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<ReviewSummary>> {
    let rows: Vec<ReviewRow> =
        sqlx::query_as(&format!("{REVIEW_SELECT} ORDER BY v.closed_at IS NOT NULL, v.due_date, v.id"))
            .fetch_all(&mut *conn)
            .await?;
    let counts = counts(conn, viewer).await?;
    Ok(rows
        .into_iter()
        .filter(|row| sees(viewer, row.area_id) || counts.iter().any(|c| c.0 == row.id))
        .map(|row| summary(row, &counts, viewer))
        .collect())
}

pub async fn list(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<ReviewSummary>>> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    Ok(Json(visible_reviews(&mut tx, &viewer).await?))
}

async fn load(conn: &mut PgConnection, viewer: &Viewer, id: i64) -> ApiResult<ReviewSummary> {
    let row: Option<ReviewRow> =
        sqlx::query_as(&format!("{REVIEW_SELECT} WHERE v.id = $1")).bind(id).fetch_optional(&mut *conn).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    let counts = counts(conn, viewer).await?;
    if !(sees(viewer, row.area_id) || counts.iter().any(|c| c.0 == row.id)) {
        return Err(ApiError::not_found());
    }
    Ok(summary(row, &counts, viewer))
}

/// May the account decide this item? Never on its own rights. With an assigned reviewer only that
/// person (or administrators), otherwise "Manage" or "Recertify only".
pub fn may_decide(viewer: &Viewer, area_id: i64, person_id: i64, reviewer: Option<i64>) -> bool {
    if viewer.account.person_id == Some(person_id) {
        return false;
    }
    match reviewer {
        Some(reviewer) => reviewer == viewer.account.id || viewer.account.is_admin,
        None => viewer.level(area_id).can_manage() || viewer.duty(area_id, Duty::Review),
    }
}

#[derive(sqlx::FromRow)]
struct ItemRow {
    id: i64,
    person_id: i64,
    person_name: String,
    area_id: i64,
    area_name: String,
    what: String,
    is_role: bool,
    risk: String,
    source: String,
    decision: Option<String>,
    note: String,
    decided_by_name: String,
    reviewer_id: Option<i64>,
    reviewer_name: String,
    forwards: i16,
    forwarded_by: String,
    forward_note: String,
}

/// How often an item can be forwarded; after that someone has to decide.
const MAX_FORWARDS: i16 = 3;

/// Recommendation per open item based on usage in the target system: keep or revoke, with a reason.
/// Roles count by their content; without usage data (e.g. manual work) there is no recommendation.
async fn advice(conn: &mut PgConnection, review_id: i64) -> ApiResult<HashMap<i64, (Option<bool>, String)>> {
    let days = crate::db::setting(&mut *conn, "unused_days", 90).await?;
    let rows: Vec<(i64, bool, bool, Option<String>, Option<i32>, bool)> = sqlx::query_as(
        "WITH item AS (SELECT id, person_id, catalog_id, role_id FROM review_items WHERE review_id = $1 AND decision IS NULL),
              held AS (
                 SELECT i.id, i.person_id, i.catalog_id FROM item i WHERE i.catalog_id IS NOT NULL
                 UNION SELECT i.id, i.person_id, ri.catalog_id FROM item i JOIN role_items ri ON ri.role_id = i.role_id),
              usage AS (
                 SELECT h.id, h.person_id,
                        (SELECT max(m.last_used) FROM directory_members m JOIN directory_accounts d
                            ON d.system = m.system AND lower(d.login) = lower(m.login)
                         WHERE d.person_id = h.person_id AND c.target <> '' AND lower(m.group_name) = lower(c.target)) AS used,
                        (SELECT max(d.last_logon) FROM directory_accounts d WHERE d.person_id = h.person_id
                           AND d.system = CASE c.system WHEN 'files' THEN 'ad' WHEN 'exchange' THEN 'entra' ELSE c.system END) AS logon,
                        EXISTS (SELECT 1 FROM directory_accounts d WHERE d.person_id = h.person_id
                           AND d.system = CASE c.system WHEN 'files' THEN 'ad' WHEN 'exchange' THEN 'entra' ELSE c.system END) AS known
                 FROM held h JOIN catalog c ON c.id = h.catalog_id WHERE c.system IN ('ad', 'entra', 'files', 'exchange'))
         SELECT u.id, bool_or(u.known), bool_or(u.used IS NOT NULL),
                to_char(max(COALESCE(u.used, u.logon)), 'DD.MM.YYYY'), (current_date - max(COALESCE(u.used, u.logon))::date)::int,
                bool_and(p.entry_date <= current_date - $2::int)
         FROM usage u JOIN persons p ON p.id = u.person_id GROUP BY u.id",
    )
    .bind(review_id)
    .bind(days as i32)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| row.1)
        .map(|(id, _, group, last, ago, settled)| {
            let basis = if group { "Nutzung der Gruppe" } else { "letzte Anmeldung" };
            let result = match (last, ago) {
                (Some(last), Some(ago)) if i64::from(ago) < days => {
                    (Some(true), format!("zuletzt am {last} ({basis})"))
                }
                _ if !settled => (None, "noch zu neu für eine Empfehlung".to_string()),
                (_, Some(ago)) => (Some(false), format!("seit {ago} Tagen ungenutzt ({basis})")),
                _ => (Some(false), "nie genutzt (keine Anmeldung im Zielsystem)".to_string()),
            };
            (id, result)
        })
        .collect())
}

pub async fn detail(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<ReviewDetail>> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    let rows: Vec<ItemRow> = sqlx::query_as(
        "SELECT i.id, i.person_id, p.name AS person_name, p.area_id, a.name AS area_name, i.what, i.is_role,
                COALESCE(c.risk, bt_role_risk(i.role_id), 'low') AS risk, i.source, i.decision, i.note, i.decided_by_name,
                i.reviewer_id, i.reviewer_name, i.forwards, i.forwarded_by, i.forward_note
         FROM review_items i JOIN persons p ON p.id = i.person_id JOIN areas a ON a.id = p.area_id
         LEFT JOIN catalog c ON c.id = i.catalog_id
         WHERE i.review_id = $1 ORDER BY p.name, i.is_role DESC, i.what",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let mut advice = advice(&mut tx, id).await?;
    let items = rows
        .into_iter()
        .filter(|row| sees(&viewer, row.area_id) || row.reviewer_id == Some(viewer.account.id))
        .map(|row| {
            let can_decide = !review.closed
                && row.decision.is_none()
                && may_decide(&viewer, row.area_id, row.person_id, row.reviewer_id);
            let (advice, advice_text) =
                if row.decision.is_none() { advice.remove(&row.id).unwrap_or_default() } else { Default::default() };
            ReviewItemView {
                id: row.id,
                person_id: row.person_id,
                person_name: row.person_name,
                area_name: row.area_name,
                what: row.what,
                is_role: row.is_role,
                risk: Risk::parse(&row.risk),
                source: row.source,
                can_decide,
                keep: row.decision.map(|d| d == "keep"),
                note: row.note,
                decided_by: row.decided_by_name,
                reviewer_name: row.reviewer_name,
                advice,
                advice_text,
                can_forward: can_decide && row.forwards < MAX_FORWARDS,
                forwarded_by: row.forwarded_by,
                forward_note: row.forward_note,
            }
        })
        .collect();
    Ok(Json(ReviewDetail { review, items }))
}

pub async fn create(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<NewReview>,
) -> ApiResult<(StatusCode, Json<NamedId>)> {
    if !viewer.level(input.area_id).can_view() {
        return Err(ApiError::not_found());
    }
    if !viewer.level(input.area_id).can_manage() {
        return Err(ApiError::forbidden("Eine Rezertifizierung startet, wer im Bereich „Verwalten“ hat."));
    }
    let title = clean_text(&input.title, "Der Titel", 3, 120)?;
    let due = rights::parse_date(&input.due_date, "Fällig am")?
        .ok_or_else(|| ApiError::invalid("Bitte ein Fälligkeitsdatum angeben."))?;
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let ok: bool = sqlx::query_scalar("SELECT $1::date >= current_date").bind(&due).fetch_one(&mut *tx).await?;
    if !ok {
        return Err(ApiError::invalid("Das Fälligkeitsdatum kann nicht in der Vergangenheit liegen."));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO reviews (area_id, title, due_date, created_by_name, reviewer) VALUES ($1, $2, $3::date, $4, $5) RETURNING id",
    )
    .bind(input.area_id)
    .bind(&title)
    .bind(&due)
    .bind(viewer.name())
    .bind(input.reviewer.slug())
    .fetch_one(&mut *tx)
    .await?;
    let inserted = fill_items(&mut tx, id, input.area_id, input.reviewer).await?;
    if inserted == 0 {
        return Err(ApiError::conflict(
            "Im Bereich gibt es nichts zu prüfen: keine direkt vergebenen Rechte und keine von Hand zugeordneten Rollen.",
        ));
    }
    let area: String =
        sqlx::query_scalar("SELECT name FROM areas WHERE id = $1").bind(input.area_id).fetch_one(&mut *tx).await?;
    let mut to = reviewers(&mut tx, id, input.area_id, false).await?;
    to.retain(|account| *account != viewer.account.id);
    notify::queue(
        &mut tx,
        &to,
        &format!("Rezertifizierung gestartet: {title}"),
        &format!("{} hat „{title}“ für {area} gestartet: {inserted} Einträge, fällig am {due}.", viewer.name()),
        &notify::link(&st.config, &format!("pruefung{id}")),
    )
    .await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "rezertifizierung_gestartet",
        &format!("„{title}“ für {area}, fällig {due}, {inserted} Einträge"),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(NamedId { id, name: title })))
}

/// An item the account may decide (or forward).
#[derive(sqlx::FromRow)]
struct OpenItem {
    person_id: i64,
    catalog_id: Option<i64>,
    role_id: Option<i64>,
    what: String,
    decision: Option<String>,
    reviewer_id: Option<i64>,
    area_id: i64,
    person_name: String,
    forwards: i16,
}

async fn open_item(
    conn: &mut PgConnection,
    viewer: &Viewer,
    review: &ReviewSummary,
    item_id: i64,
) -> ApiResult<OpenItem> {
    if review.closed {
        return Err(ApiError::conflict("Diese Rezertifizierung ist abgeschlossen."));
    }
    // Lock the item until the transaction ends, so concurrent decisions or forwards wait and then see the
    // decision made in the meantime instead of recording a second one.
    let item: Option<OpenItem> = sqlx::query_as(
        "SELECT i.person_id, i.catalog_id, i.role_id, i.what, i.decision, i.reviewer_id, p.area_id, p.name AS person_name, i.forwards
         FROM review_items i JOIN persons p ON p.id = i.person_id WHERE i.id = $1 AND i.review_id = $2
         FOR UPDATE OF i",
    )
    .bind(item_id)
    .bind(review.id)
    .fetch_optional(conn)
    .await?;
    let item = item.ok_or_else(ApiError::not_found)?;
    if !(sees(viewer, item.area_id) || item.reviewer_id == Some(viewer.account.id)) {
        return Err(ApiError::not_found());
    }
    if viewer.account.person_id == Some(item.person_id) {
        return Err(ApiError::forbidden("Deine eigenen Rechte prüft jemand anderes."));
    }
    if !may_decide(viewer, item.area_id, item.person_id, item.reviewer_id) {
        return Err(ApiError::forbidden(match item.reviewer_id {
            Some(_) => "Diesen Eintrag prüft die zugewiesene Person.",
            None => "Entscheiden darf, wer im Bereich der Person „Verwalten“ oder „Nur Rezertifizieren“ hat.",
        }));
    }
    if item.decision.is_some() {
        return Err(ApiError::conflict("Dieser Eintrag ist schon entschieden."));
    }
    Ok(item)
}

/// Executes a decision; returns the action and the text for the audit log.
async fn decide_item(
    conn: &mut PgConnection,
    viewer: &Viewer,
    review: &ReviewSummary,
    item_id: i64,
    keep: bool,
    note: &str,
) -> ApiResult<(&'static str, String)> {
    let item = open_item(&mut *conn, viewer, review, item_id).await?;
    let note = clean_text(note, "Die Notiz", if keep { 0 } else { 3 }, 300)?;
    let mut detail = String::new();
    if !keep {
        let reason = format!("Rezertifizierung „{}“: {note}", review.title);
        match (item.catalog_id, item.role_id) {
            (Some(catalog_id), _) => {
                sqlx::query("DELETE FROM person_grants WHERE person_id = $1 AND catalog_id = $2 AND role_id IS NULL")
                    .bind(item.person_id)
                    .bind(catalog_id)
                    .execute(&mut *conn)
                    .await?;
            }
            (None, Some(role_id)) => {
                sqlx::query("DELETE FROM person_roles WHERE person_id = $1 AND role_id = $2 AND via = 'manual'")
                    .bind(item.person_id)
                    .bind(role_id)
                    .execute(&mut *conn)
                    .await?;
                let sync = rights::sync_roles(&mut *conn, Some(item.person_id), None).await?;
                detail = format!(" · {}", rights::summary_detail(&sync));
            }
            (None, None) => {}
        }
        rights::record_done(
            &mut *conn,
            Done {
                person_id: item.person_id,
                catalog_id: item.catalog_id,
                role_id: item.role_id,
                target_name: &item.what,
                change: "revoke",
                reason: &reason,
                valid_until: None,
                account_id: Some(viewer.account.id),
                actor: viewer.name(),
            },
        )
        .await?;
    }
    sqlx::query(
        "UPDATE review_items SET decision = $1, note = $2, decided_by_name = $3, decided_at = now() WHERE id = $4",
    )
    .bind(if keep { "keep" } else { "revoke" })
    .bind(&note)
    .bind(viewer.name())
    .bind(item_id)
    .execute(&mut *conn)
    .await?;
    let verb = if keep { "behalten" } else { "entzogen" };
    let note_text = if note.is_empty() { String::new() } else { format!(": {note}") };
    Ok((
        if keep { "rezertifizierung_behalten" } else { "rezertifizierung_entzogen" },
        format!("„{}“ · {} bei {} {verb}{note_text}{detail}", review.title, item.what, item.person_name),
    ))
}

pub async fn decide(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((id, item_id)): Path<(i64, i64)>,
    Json(input): Json<ReviewDecision>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    let (action, text) = decide_item(&mut tx, &viewer, &review, item_id, input.keep, &input.note).await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), action, &text).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Apply recommendations for selected items. The service recomputes the recommendation itself; items
/// without one or that the account may not decide stay open.
pub async fn apply_advice(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<ReviewBulk>,
) -> ApiResult<Json<ReviewBulkResult>> {
    if input.items.is_empty() || input.items.len() > 500 {
        return Err(ApiError::invalid("Bitte 1 bis 500 Einträge markieren."));
    }
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    if review.closed {
        return Err(ApiError::conflict("Diese Rezertifizierung ist abgeschlossen."));
    }
    let advice = advice(&mut tx, id).await?;
    let mut result = ReviewBulkResult::default();
    let mut entries = Vec::new();
    for item_id in input.items {
        let Some((Some(keep), text)) = advice.get(&item_id) else {
            result.skipped += 1;
            continue;
        };
        match decide_item(&mut tx, &viewer, &review, item_id, *keep, &format!("Empfehlung: {text}")).await {
            Ok(entry) => {
                if *keep {
                    result.kept += 1;
                } else {
                    result.revoked += 1;
                }
                entries.push(entry);
            }
            Err(err) if err.status == StatusCode::INTERNAL_SERVER_ERROR => return Err(err),
            Err(_) => result.skipped += 1,
        }
    }
    tx.commit().await?;
    for (action, text) in entries {
        audit::record(&st, viewer.name(), action, &text).await?;
    }
    Ok(Json(result))
}

// ---------------------------------------------------------------- Forwarding ("Don't know")

/// Who can review the item instead: owners, managers, Manage in the area. Never the affected
/// person, never whoever is forwarding it, and only those who see the area.
async fn forward_options(conn: &mut PgConnection, viewer: &Viewer, item: &OpenItem) -> ApiResult<Vec<ForwardOption>> {
    let mut managers = approvals::area_managers(&mut *conn, item.area_id).await?;
    managers.sort_unstable();
    let rows: Vec<(i64, String, i32)> = sqlx::query_as(
        "WITH owner AS (SELECT COALESCE((SELECT owner_id FROM catalog WHERE id = $2), (SELECT owner_id FROM roles WHERE id = $3)) AS id),
              manager AS (SELECT a.id FROM persons p JOIN accounts a ON a.person_id = p.manager_id WHERE p.id = $1),
              list AS (SELECT id, 1 AS why FROM owner WHERE id IS NOT NULL
                       UNION ALL SELECT id, 2 FROM manager
                       UNION ALL SELECT unnest($4::bigint[]), 3)
         SELECT a.id, a.display_name, min(l.why) FROM list l JOIN accounts a ON a.id = l.id
         WHERE a.active AND a.id <> $5 AND a.id IS DISTINCT FROM $6 AND a.person_id IS DISTINCT FROM $1 AND bt_account_sees(a.id, $7)
         GROUP BY a.id, a.display_name ORDER BY 3, 2",
    )
    .bind(item.person_id)
    .bind(item.catalog_id)
    .bind(item.role_id)
    .bind(&managers)
    .bind(viewer.account.id)
    .bind(item.reviewer_id)
    .bind(item.area_id)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, why)| ForwardOption {
            id,
            name,
            role: match why {
                1 => "Owner",
                2 => "Vorgesetzte",
                _ => "Verwalten im Bereich",
            }
            .into(),
        })
        .collect())
}

pub async fn options(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((id, item_id)): Path<(i64, i64)>,
) -> ApiResult<Json<ForwardOptions>> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    let item = open_item(&mut tx, &viewer, &review, item_id).await?;
    let options = forward_options(&mut tx, &viewer, &item).await?;
    let next = options.first().map(|o| o.name.clone()).unwrap_or_default();
    Ok(Json(ForwardOptions { next, options }))
}

pub async fn forward(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((id, item_id)): Path<(i64, i64)>,
    Json(input): Json<ReviewForward>,
) -> ApiResult<StatusCode> {
    let note = clean_text(&input.note, "Die Notiz", 0, 300)?;
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    let item = open_item(&mut tx, &viewer, &review, item_id).await?;
    if item.forwards >= MAX_FORWARDS {
        return Err(ApiError::conflict("Der Eintrag wurde schon dreimal weitergegeben. Bitte entscheiden."));
    }
    let options = forward_options(&mut tx, &viewer, &item).await?;
    let target = match input.account_id {
        Some(account) => options
            .into_iter()
            .find(|o| o.id == account)
            .ok_or_else(|| ApiError::invalid("Diese Person kann den Eintrag nicht prüfen."))?,
        None => options.into_iter().next().ok_or_else(|| {
            ApiError::conflict("Es gibt niemanden sonst, der diesen Eintrag prüfen kann. Bitte entscheiden.")
        })?,
    };
    sqlx::query(
        "UPDATE review_items SET reviewer_id = $2, reviewer_name = $3, forwards = forwards + 1, forwarded_by = $4, forward_note = $5 WHERE id = $1",
    )
    .bind(item_id)
    .bind(target.id)
    .bind(&target.name)
    .bind(viewer.name())
    .bind(&note)
    .execute(&mut *tx)
    .await?;
    let note_text = if note.is_empty() { String::new() } else { format!(" Notiz: {note}") };
    notify::queue(
        &mut tx,
        &[target.id],
        &format!("Rezertifizierung: bitte prüfen, {} bei {}", item.what, item.person_name),
        &format!(
            "{} ist sich nicht sicher und gibt den Eintrag aus „{}“ an dich weiter.{note_text}",
            viewer.name(),
            review.title
        ),
        &notify::link(&st.config, &format!("pruefung{id}")),
    )
    .await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "rezertifizierung_weitergegeben",
        &format!(
            "„{}“ · {} bei {} an {} ({}){}",
            review.title,
            item.what,
            item.person_name,
            target.name,
            target.role,
            if note.is_empty() { String::new() } else { format!(": {note}") }
        ),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn close(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review, Duty::Reports]).await?;
    let review = load(&mut tx, &viewer, id).await?;
    if review.closed {
        return Err(ApiError::conflict("Diese Rezertifizierung ist schon abgeschlossen."));
    }
    if !viewer.level(review.area_id).can_manage() {
        return Err(ApiError::forbidden("Abschließen darf, wer im Bereich „Verwalten“ hat."));
    }
    sqlx::query("UPDATE reviews SET closed_at = now(), closed_by_name = $1 WHERE id = $2")
        .bind(viewer.name())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let open = review.total - review.decided;
    audit::record(
        &st,
        viewer.name(),
        "rezertifizierung_abgeschlossen",
        &format!(
            "„{}“: {} von {} entschieden, {} entzogen{}",
            review.title,
            review.decided,
            review.total,
            review.revoked,
            if open > 0 { format!(", {open} offen geblieben") } else { String::new() }
        ),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
