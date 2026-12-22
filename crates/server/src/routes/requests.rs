//! Requests: single or bundled, with an approval chain (managers, Manage in the area, owners,
//! second person), delegation, queries, rejection with a reason, and notifications.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::{
    Change, CommentInput, CommentView, Decision, NewBatch, NewRequest, PersonSummary, RequestImpact, RequestStatus,
    RequestView, Risk, Step, System,
};
use sqlx::PgConnection;

use super::data::{
    NewGrant, assign_membership, catalog_row, conflict_error, ensure_active, holdings, insert_direct_grant, membership,
    remove_direct_grant, role_applies, role_row, until_text, visible_person,
};
use super::{clean_text, impact};
use crate::approvals::{self, Acting, ApprovalRec, RequestCtx};
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, notify, rights};

// ---------------------------------------------------------------- Loading

#[derive(sqlx::FromRow)]
pub struct RequestRow {
    pub id: i64,
    pub person_id: i64,
    pub person_name: String,
    pub area_id: i64,
    pub area_name: String,
    change: String,
    catalog_id: Option<i64>,
    role_id: Option<i64>,
    title: String,
    system: String,
    risk: String,
    reason: String,
    requested_by: Option<i64>,
    requested_by_name: String,
    status: String,
    decided_by_name: String,
    created: String,
    valid_until: String,
    valid_until_iso: Option<String>,
    conflict: String,
    hours: Option<i32>,
    batch_id: Option<i64>,
    decision_reason: String,
    escalated: bool,
    waiting_days: i32,
    comments: i64,
    effective: bool,
    person_account: Option<i64>,
    manager_account: Option<i64>,
    manager_name: String,
    owner_account: Option<i64>,
    owner_name: String,
    chain: Vec<String>,
    approvals_json: String,
}

fn request_select() -> String {
    format!(
        "SELECT r.id, r.person_id, p.name AS person_name, p.area_id, a.name AS area_name,
            r.change, r.catalog_id, r.role_id,
            COALESCE(c.title, regexp_replace('Rolle ' || ro.name, '^Rolle Rolle ', 'Rolle '), r.target_name) AS title,
            COALESCE(c.system, 'manual') AS system,
            COALESCE(c.risk, bt_role_risk(r.role_id), 'low') AS risk,
            r.reason, r.requested_by, r.requested_by_name, r.status, r.decided_by_name,
            to_char(r.created_at, 'DD.MM.YYYY') AS created,
            COALESCE(to_char(r.valid_until, 'DD.MM.YYYY'), '') AS valid_until,
            to_char(r.valid_until, 'YYYY-MM-DD') AS valid_until_iso,
            r.conflict, r.hours, r.batch_id, r.decision_reason, r.escalated_at IS NOT NULL AS escalated,
            (current_date - r.created_at::date)::int AS waiting_days,
            (SELECT COUNT(*) FROM request_comments k WHERE k.request_id = r.id) AS comments,
            -- Effective: no open task from this decision (same direction, since decided_at).
            r.status = 'approved' AND NOT EXISTS (
                SELECT 1 FROM tasks t WHERE t.person_id = r.person_id AND t.status IN ('open', 'sent', 'failed')
                  AND t.created_at >= r.decided_at
                  AND t.change = CASE r.change WHEN 'revoke' THEN 'remove' ELSE 'add' END
                  AND t.catalog_id IN (SELECT r.catalog_id UNION SELECT ri.catalog_id FROM role_items ri WHERE ri.role_id = r.role_id)
            ) AS effective,
            {}
        FROM requests r
        JOIN persons p ON p.id = r.person_id
        JOIN areas a ON a.id = p.area_id
        LEFT JOIN catalog c ON c.id = r.catalog_id
        LEFT JOIN roles ro ON ro.id = r.role_id",
        approvals::CTX_COLUMNS
    )
}

fn parse_change(value: &str) -> Change {
    if value == "revoke" { Change::Revoke } else { Change::Grant }
}

fn parse_status(value: &str) -> RequestStatus {
    match value {
        "approved" => RequestStatus::Approved,
        "rejected" => RequestStatus::Rejected,
        "withdrawn" => RequestStatus::Withdrawn,
        _ => RequestStatus::Open,
    }
}

fn ctx_of(row: &RequestRow) -> RequestCtx {
    RequestCtx {
        area_id: row.area_id,
        area_name: row.area_name.clone(),
        person_id: row.person_id,
        person_account: row.person_account,
        requested_by: row.requested_by,
        manager_account: row.manager_account,
        manager_name: row.manager_name.clone(),
        owner_account: row.owner_account,
        owner_name: row.owner_name.clone(),
        chain: approvals::parse(&row.chain),
        approvals: approvals::parse_approvals(&row.approvals_json),
    }
}

fn request_view(row: RequestRow, viewer: &Viewer, acting: &Acting) -> RequestView {
    let ctx = ctx_of(&row);
    let status = parse_status(&row.status);
    let mine = match status {
        RequestStatus::Open => acting.choose(&ctx).map(|(_, steps)| steps).unwrap_or_default(),
        _ => Vec::new(),
    };
    let own = row.requested_by == Some(viewer.account.id);
    let open = status == RequestStatus::Open;
    let manage = viewer.level(row.area_id).can_manage();
    RequestView {
        id: row.id,
        person_id: row.person_id,
        person_name: row.person_name,
        area_name: row.area_name,
        change: parse_change(&row.change),
        what: row.title,
        catalog_id: row.catalog_id,
        role_id: row.role_id,
        system: System::parse(&row.system),
        risk: Risk::parse(&row.risk),
        reason: row.reason,
        requested_by: row.requested_by_name,
        status,
        decided_by: row.decided_by_name,
        created: row.created,
        valid_until: row.valid_until,
        approvals: ctx.approvals.iter().map(ApprovalRec::label).collect(),
        conflict: row.conflict,
        can_decide: !mine.is_empty(),
        can_withdraw: open && (own || manage),
        own,
        steps: ctx.step_views(&mine),
        waiting_for: if open { ctx.waiting_for() } else { String::new() },
        decision_reason: row.decision_reason,
        batch_id: row.batch_id,
        hours: row.hours,
        comments: row.comments as u32,
        waiting_days: if open { row.waiting_days.max(0) as u32 } else { 0 },
        escalated: open && row.escalated,
        effective: row.effective,
    }
}

pub enum Filter {
    All,
    Open,
    Person(i64),
    One(i64),
}

async fn load_requests(conn: &mut PgConnection, filter: Filter) -> ApiResult<Vec<RequestRow>> {
    let (clause, value) = match filter {
        Filter::All => ("", None),
        Filter::Open => ("WHERE r.status = 'open'", None),
        Filter::Person(id) => ("WHERE r.person_id = $1", Some(id)),
        Filter::One(id) => ("WHERE r.id = $1", Some(id)),
    };
    let sql = format!("{} {clause} ORDER BY r.id DESC LIMIT 500", request_select());
    let mut query = sqlx::query_as::<_, RequestRow>(&sql);
    if let Some(value) = value {
        query = query.bind(value);
    }
    Ok(query.fetch_all(conn).await?)
}

pub async fn visible_requests(
    conn: &mut PgConnection,
    viewer: &Viewer,
    acting: &Acting,
    filter: Filter,
) -> ApiResult<Vec<RequestView>> {
    Ok(load_requests(conn, filter)
        .await?
        .into_iter()
        .filter(|row| viewer.level(row.area_id).can_view())
        .map(|row| request_view(row, viewer, acting))
        .collect())
}

async fn visible_row(conn: &mut PgConnection, viewer: &Viewer, id: i64) -> ApiResult<RequestRow> {
    load_requests(conn, Filter::One(id))
        .await?
        .into_iter()
        .next()
        .filter(|row| viewer.level(row.area_id).can_view())
        .ok_or_else(ApiError::not_found)
}

async fn one_request(conn: &mut PgConnection, viewer: &Viewer, acting: &Acting, id: i64) -> ApiResult<RequestView> {
    visible_requests(conn, viewer, acting, Filter::One(id)).await?.into_iter().next().ok_or_else(ApiError::internal)
}

pub async fn requests(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<RequestView>>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    Ok(Json(visible_requests(&mut tx, &viewer, &acting, Filter::All).await?))
}

/// One request, with the same visibility as the list.
pub async fn request(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<RequestView>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    visible_requests(&mut tx, &viewer, &acting, Filter::One(id))
        .await?
        .into_iter()
        .next()
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

/// What changes for the person if the request is approved: only the rights that matter for the decision.
pub async fn impact(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<RequestImpact>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let row = visible_row(&mut tx, &viewer, id).await?;
    let wanted: Vec<(i64, String, String, String)> = match (row.catalog_id, row.role_id) {
        (Some(catalog_id), _) => {
            sqlx::query_as("SELECT id, title, system, name FROM catalog WHERE id = $1")
                .bind(catalog_id)
                .fetch_all(&mut *tx)
                .await?
        }
        (None, Some(role_id)) => {
            sqlx::query_as(
                "SELECT c.id, c.title, c.system, c.name FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id
                 WHERE ri.role_id = $1",
            )
            .bind(role_id)
            .fetch_all(&mut *tx)
            .await?
        }
        (None, None) => Vec::new(),
    };
    let wanted: Vec<impact::Wanted> = wanted
        .into_iter()
        .map(|(catalog_id, title, system, name)| impact::Wanted {
            group: impact::group_key(&title, &name),
            catalog_id,
            title,
            system,
        })
        .collect();
    let rows: Vec<(i64, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT g.catalog_id, c.title, c.system, c.name, r.name FROM person_grants g
         JOIN catalog c ON c.id = g.catalog_id LEFT JOIN roles r ON r.id = g.role_id
         WHERE g.person_id = $1 ORDER BY g.catalog_id",
    )
    .bind(row.person_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut held: Vec<impact::Held> = Vec::new();
    for (catalog_id, title, system, name, role) in rows {
        if held.last().is_none_or(|h| h.catalog_id != catalog_id) {
            held.push(impact::Held {
                group: impact::group_key(&title, &name),
                catalog_id,
                title,
                system,
                direct: false,
                roles: Vec::new(),
            });
        }
        let entry = held.last_mut().expect("pushed above");
        match role {
            Some(role) => entry.roles.push(rights::role_title(&role)),
            None => entry.direct = true,
        }
    }
    let ids: Vec<i64> = wanted.iter().map(|w| w.catalog_id).chain(held.iter().map(|h| h.catalog_id)).collect();
    let conflicts: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT a_id, b_id, reason FROM catalog_conflicts WHERE a_id = ANY ($1) AND b_id = ANY ($1)")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    let role_title = match row.role_id {
        Some(role_id) => sqlx::query_scalar::<_, String>("SELECT name FROM roles WHERE id = $1")
            .bind(role_id)
            .fetch_optional(&mut *tx)
            .await?
            .map(|name| rights::role_title(&name)),
        None => None,
    };
    let target = match &role_title {
        Some(title) => impact::Target::Role(title),
        None => impact::Target::Right,
    };
    let items = impact::build(parse_change(&row.change), target, &wanted, &held, &conflicts);
    Ok(Json(RequestImpact { items }))
}

// ---------------------------------------------------------------- Submitting

/// A checked request item.
pub(super) struct Prepared {
    pub(super) target: String,
    conflict: String,
    valid_until: Option<String>,
    hours: Option<i32>,
    pub(super) chain: Vec<Step>,
    catalog_id: Option<i64>,
    role_id: Option<i64>,
    /// Extension of a directly granted, time-limited right: previous end date (DD.MM.YYYY).
    extends: Option<String>,
}

pub(super) async fn prepare(
    conn: &mut PgConnection,
    person: &PersonSummary,
    catalog_id: Option<i64>,
    role_id: Option<i64>,
    change: Change,
    valid_until: &str,
    hours: Option<i32>,
) -> ApiResult<Prepared> {
    match (catalog_id, role_id) {
        (Some(catalog_id), None) => {
            let item = catalog_row(&mut *conn, catalog_id).await?;
            let (direct, via_roles) = holdings(&mut *conn, person.id, catalog_id).await?;
            match change {
                Change::Grant => {
                    if !item.active {
                        return Err(ApiError::conflict(format!(
                            "„{}“ ist stillgelegt und wird nicht mehr vergeben.",
                            item.title
                        )));
                    }
                    if !via_roles.is_empty() {
                        return Err(ApiError::conflict(format!(
                            "Die Person hat „{}“ schon über die Rolle {}.",
                            item.title,
                            via_roles.join(", ")
                        )));
                    }
                    // Already granted directly: only as an extension of a time-limited right.
                    let current: Option<(Option<String>, Option<String>, bool)> = if direct {
                        sqlx::query_as(
                            "SELECT to_char(valid_until, 'YYYY-MM-DD'), to_char(valid_until, 'DD.MM.YYYY'), expires_at IS NOT NULL
                             FROM person_grants WHERE person_id = $1 AND catalog_id = $2 AND role_id IS NULL",
                        )
                        .bind(person.id)
                        .bind(catalog_id)
                        .fetch_optional(&mut *conn)
                        .await?
                    } else {
                        None
                    };
                    let extends = match current {
                        None => None,
                        Some((Some(iso), Some(shown), false)) if !item.privileged => {
                            let wanted =
                                rights::check_validity(&mut *conn, valid_until, item.max_days, &item.title).await?;
                            match wanted {
                                Some(new_end) if new_end > iso => Some(shown),
                                _ => {
                                    return Err(ApiError::invalid(format!(
                                        "„{}“ gilt bis {shown}. Für eine Verlängerung bitte ein späteres Enddatum angeben.",
                                        item.title
                                    )));
                                }
                            }
                        }
                        Some(_) => return Err(ApiError::conflict(format!("Die Person hat „{}“ schon.", item.title))),
                    };
                    let (valid, hours) = if item.privileged {
                        let max = item.max_hours.unwrap_or(8);
                        let hours = hours.ok_or_else(|| {
                            ApiError::invalid(format!(
                                "„{}“ ist privilegiert: bitte die Dauer in Stunden angeben (höchstens {max}).",
                                item.title
                            ))
                        })?;
                        if !(1..=max).contains(&hours) {
                            return Err(ApiError::invalid(format!(
                                "„{}“ gibt es für 1 bis {max} Stunden.",
                                item.title
                            )));
                        }
                        if !valid_until.trim().is_empty() {
                            return Err(ApiError::invalid(
                                "Privilegierte Rechte gelten nur stundenweise; bitte kein Ablaufdatum angeben.",
                            ));
                        }
                        (None, Some(hours))
                    } else {
                        (rights::check_validity(&mut *conn, valid_until, item.max_days, &item.title).await?, None)
                    };
                    let found = rights::conflicts(&mut *conn, person.id, &[catalog_id]).await?;
                    Ok(Prepared {
                        target: item.title,
                        conflict: found.join("; "),
                        valid_until: valid,
                        hours,
                        chain: item.chain,
                        catalog_id: Some(catalog_id),
                        role_id: None,
                        extends,
                    })
                }
                Change::Revoke => {
                    if !direct {
                        return Err(if via_roles.is_empty() {
                            ApiError::conflict("Die Person hat dieses Recht nicht.")
                        } else {
                            ApiError::conflict(format!(
                                "Das Recht kommt aus der Rolle {}. Beantrage den Entzug der Rolle.",
                                via_roles.join(", ")
                            ))
                        });
                    }
                    Ok(Prepared {
                        target: item.title,
                        conflict: String::new(),
                        valid_until: None,
                        hours: None,
                        chain: vec![Step::Area],
                        catalog_id: Some(catalog_id),
                        role_id: None,
                        extends: None,
                    })
                }
            }
        }
        (None, Some(role_id)) => {
            let role = role_row(&mut *conn, role_id).await?;
            if !role_applies(&mut *conn, role.area_id, person.area_id).await? {
                return Err(ApiError::invalid(format!("Die Rolle {} gilt nicht im Bereich dieser Person.", role.name)));
            }
            let member = membership(&mut *conn, person.id, role_id).await?;
            let target = crate::rights::role_title(&role.name);
            match change {
                Change::Grant => {
                    if member.is_some() {
                        return Err(ApiError::conflict(format!("Die Person hat die {target} schon.")));
                    }
                    let valid = rights::check_validity(&mut *conn, valid_until, None, &target).await?;
                    let found = rights::conflicts(&mut *conn, person.id, &role.items).await?;
                    Ok(Prepared {
                        target,
                        conflict: found.join("; "),
                        valid_until: valid,
                        hours: None,
                        chain: role.chain,
                        catalog_id: None,
                        role_id: Some(role_id),
                        extends: None,
                    })
                }
                Change::Revoke => match member.as_deref() {
                    Some("manual") => Ok(Prepared {
                        target,
                        conflict: String::new(),
                        valid_until: None,
                        hours: None,
                        chain: vec![Step::Area],
                        catalog_id: None,
                        role_id: Some(role_id),
                        extends: None,
                    }),
                    Some(_) => Err(ApiError::conflict(
                        "Die Rolle kommt über eine Regel. Ändere die Stammdaten der Person oder die Regel der Rolle.",
                    )),
                    None => Err(ApiError::conflict("Die Person hat diese Rolle nicht.")),
                },
            }
        }
        _ => Err(ApiError::invalid("Bitte genau ein Recht oder eine Rolle wählen.")),
    }
}

pub(super) async fn insert_request(
    conn: &mut PgConnection,
    viewer: &Viewer,
    person: &PersonSummary,
    item: &Prepared,
    change: Change,
    reason: &str,
    batch_id: Option<i64>,
) -> ApiResult<i64> {
    let column = if item.role_id.is_some() { "role_id" } else { "catalog_id" };
    let target_id = item.role_id.or(item.catalog_id).unwrap_or_default();
    let open: i64 = sqlx::query_scalar(&format!(
        "SELECT COUNT(*) FROM requests WHERE person_id = $1 AND {column} = $2 AND status = 'open'"
    ))
    .bind(person.id)
    .bind(target_id)
    .fetch_one(&mut *conn)
    .await?;
    if open > 0 {
        return Err(ApiError::conflict(format!("Zu „{}“ gibt es schon einen offenen Antrag.", item.target)));
    }
    let chain = approvals::slugs(&item.chain);
    Ok(sqlx::query_scalar(
        "INSERT INTO requests (person_id, catalog_id, role_id, target_name, change, reason, requested_by, requested_by_name,
                               status, valid_until, approvals_needed, conflict, chain, hours, batch_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'open', $9::date, $10, $11, $12, $13, $14) RETURNING id",
    )
    .bind(person.id)
    .bind(item.catalog_id)
    .bind(item.role_id)
    .bind(&item.target)
    .bind(if change == Change::Revoke { "revoke" } else { "grant" })
    .bind(reason)
    .bind(viewer.account.id)
    .bind(viewer.name())
    .bind(item.valid_until.as_deref())
    .bind(chain.len().clamp(1, 3) as i16)
    .bind(&item.conflict)
    .bind(&chain)
    .bind(item.hours)
    .bind(batch_id)
    .fetch_one(conn)
    .await?)
}

/// Notifies everyone who can fulfil the next open step.
pub(super) async fn notify_open(
    st: &AppState,
    conn: &mut PgConnection,
    id: i64,
    subject: &str,
    body: &str,
) -> ApiResult<()> {
    if let Some(ctx) = approvals::load_ctx(&mut *conn, id).await? {
        let to = approvals::recipients(&mut *conn, &ctx).await?;
        let body = format!("{body}\nEs fehlt: {}.", ctx.waiting_for());
        notify::queue(&mut *conn, &to, subject, &body, &notify::link(&st.config, &format!("antrag{id}"))).await?;
    }
    Ok(())
}

fn duration_text(item: &Prepared) -> String {
    match item.hours {
        Some(hours) => format!(", für {hours} Stunden"),
        None => until_text(item.valid_until.as_deref()),
    }
}

pub async fn create_request(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<NewRequest>,
) -> ApiResult<(StatusCode, Json<RequestView>)> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, input.person_id).await?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Du darfst in diesem Bereich keine Anträge stellen."));
    }
    ensure_active(&person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let item =
        prepare(&mut tx, &person, input.catalog_id, input.role_id, input.change, &input.valid_until, input.hours)
            .await?;
    // Whoever decides should see at a glance that this is an extension.
    let reason = match &item.extends {
        Some(old_end) => format!("Verlängerung (bisher bis {old_end}): {reason}"),
        None => reason,
    };
    let id = insert_request(&mut tx, &viewer, &person, &item, input.change, &reason, None).await?;
    let subject = format!("Neuer Antrag: {} „{}“ für {}", input.change.label(), item.target, person.name);
    let body = format!("{} beantragt{}: {reason}", viewer.name(), duration_text(&item));
    notify_open(&st, &mut tx, id, &subject, &body).await?;
    notify::channel(&mut tx, &subject, &body, &notify::link(&st.config, &format!("antrag{id}"))).await?;
    let view = one_request(&mut tx, &viewer, &acting, id).await?;
    tx.commit().await?;
    let extra = if item.conflict.is_empty() { String::new() } else { format!(" · Konflikt: {}", item.conflict) };
    audit::record(
        &st,
        viewer.name(),
        "antrag_gestellt",
        &format!(
            "#{id} {} „{}“ für {}{}: {reason}{extra}",
            input.change.label(),
            item.target,
            person.name,
            duration_text(&item)
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Bundled request: all items or none.
pub async fn create_batch(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<NewBatch>,
) -> ApiResult<(StatusCode, Json<Vec<RequestView>>)> {
    if input.items.is_empty() || input.items.len() > 25 {
        return Err(ApiError::invalid("Ein Sammelantrag enthält 1 bis 25 Rechte oder Rollen."));
    }
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, input.person_id).await?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Du darfst in diesem Bereich keine Anträge stellen."));
    }
    ensure_active(&person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    if input.give_up.len() > 25 {
        return Err(ApiError::invalid("Ein Sammelantrag enthält 1 bis 25 Rechte oder Rollen."));
    }
    let catalog_ids: Vec<i64> = input.items.iter().filter_map(|i| i.catalog_id).collect();
    let within = rights::conflicts_within(&mut tx, &catalog_ids).await?;
    if !within.is_empty() {
        return Err(ApiError::conflict(format!("Funktionstrennung innerhalb des Antrags: {}.", within.join("; "))));
    }
    // From the cart: first choose what stays, then submit (or deliberately send along as an exception).
    if input.strict && !input.accept_conflicts {
        let open = super::shop::cart_conflicts(&mut tx, person.id, &input.items, &input.give_up).await?;
        if !open.is_empty() {
            let list: Vec<String> =
                open.iter().map(|c| format!("„{}“ und „{}“: {}", c.a.title, c.b.title, c.reason)).collect();
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "sod_conflict",
                format!("Funktionstrennung offen: {}. Bitte wählen, was bleibt.", list.join("; ")),
            ));
        }
    }
    let batch_id: i64 = sqlx::query_scalar("SELECT nextval('request_batches')").fetch_one(&mut *tx).await?;
    let mut ids = Vec::new();
    let mut targets = Vec::new();
    // Revocations first, so they can also be decided first.
    for catalog_id in &input.give_up {
        let item = prepare(&mut tx, &person, Some(*catalog_id), None, Change::Revoke, "", None).await?;
        let id = insert_request(&mut tx, &viewer, &person, &item, Change::Revoke, &reason, Some(batch_id)).await?;
        ids.push(id);
        targets.push(format!("{} (Entzug)", item.target));
    }
    for entry in &input.items {
        // The cart holds privileged and normal rights side by side: hours only for the former,
        // time limits only for the latter.
        let privileged = match entry.catalog_id {
            Some(catalog_id) => catalog_row(&mut tx, catalog_id).await?.privileged,
            None => false,
        };
        let (valid_until, hours) = match (input.strict, privileged) {
            (false, _) => (input.valid_until.as_str(), input.hours),
            (true, true) => ("", input.hours),
            (true, false) => (input.valid_until.as_str(), None),
        };
        let item =
            prepare(&mut tx, &person, entry.catalog_id, entry.role_id, Change::Grant, valid_until, hours).await?;
        let id = insert_request(&mut tx, &viewer, &person, &item, Change::Grant, &reason, Some(batch_id)).await?;
        ids.push(id);
        targets.push(item.target);
    }
    let subject = format!("Neuer Sammelantrag für {}: {} Rechte", person.name, ids.len());
    let body = format!(
        "{} beantragt {}: {reason}",
        viewer.name(),
        targets.iter().map(|t| format!("„{t}“")).collect::<Vec<_>>().join(", ")
    );
    for id in &ids {
        notify_open(&st, &mut tx, *id, &subject, &body).await?;
    }
    notify::channel(&mut tx, &subject, &body, &notify::link(&st.config, "antraege")).await?;
    let mut views = Vec::new();
    for id in &ids {
        views.push(one_request(&mut tx, &viewer, &acting, *id).await?);
    }
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "sammelantrag_gestellt",
        &format!(
            "{} Anträge (#{}) für {}: {} · {reason}",
            ids.len(),
            ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", #"),
            person.name,
            targets.join(", ")
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(views)))
}

// ---------------------------------------------------------------- Deciding

pub async fn decide(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<Decision>,
) -> ApiResult<Json<RequestView>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    // Two concurrent approvals wait for each other. Otherwise each would only see its own, and the request would stay open.
    sqlx::query("SELECT id FROM requests WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    let row = visible_row(&mut tx, &viewer, id).await?;
    if parse_status(&row.status) != RequestStatus::Open {
        return Err(ApiError::conflict("Der Antrag ist schon entschieden."));
    }
    if viewer.account.person_id == Some(row.person_id) {
        return Err(ApiError::forbidden("Über Anträge für dich selbst entscheidet jemand anderes."));
    }
    if row.requested_by == Some(viewer.account.id) {
        return Err(ApiError::forbidden("Eigene Anträge entscheidet jemand anderes (Vier-Augen-Prinzip)."));
    }
    let mut ctx = ctx_of(&row);
    let Some((ident, steps)) = acting.choose(&ctx).map(|(i, s)| (i.clone(), s)) else {
        let involved =
            ctx.approvals.iter().any(|a| a.actor == viewer.account.id || a.for_account == Some(viewer.account.id));
        return Err(if involved {
            ApiError::conflict("Du hast schon freigegeben. Die nächste Freigabe kommt von jemand anderem.")
        } else {
            ApiError::forbidden(format!("Dafür bist du nicht zuständig. Es fehlt: {}.", ctx.waiting_for()))
        });
    };
    let person = visible_person(&mut tx, &viewer, row.person_id).await?;
    let change = parse_change(&row.change);
    let label = format!("#{id} {} „{}“ für {}", change.label(), row.title, row.person_name);
    let actor_label = if ident.delegated {
        format!("{} (in Vertretung für {})", viewer.name(), ident.name)
    } else {
        viewer.name().to_string()
    };
    let requester: Vec<i64> = row.requested_by.into_iter().collect();
    let requests_link = notify::link(&st.config, &format!("antrag{id}"));

    if !input.approve {
        let reason = clean_text(&input.reason, "Die Begründung der Ablehnung", 3, 500)?;
        sqlx::query(
            "UPDATE requests SET status = 'rejected', decided_by_name = $1, decision_reason = $2, decided_at = now()
             WHERE id = $3 AND status = 'open'",
        )
        .bind(&actor_label)
        .bind(&reason)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        notify::queue(
            &mut tx,
            &requester,
            &format!("Abgelehnt: „{}“ für {}", row.title, row.person_name),
            &format!("{actor_label} hat abgelehnt: {reason}"),
            &requests_link,
        )
        .await?;
        let view = one_request(&mut tx, &viewer, &acting, id).await?;
        tx.commit().await?;
        audit::record(&st, viewer.name(), "antrag_abgelehnt", &format!("{label} · von {actor_label}: {reason}"))
            .await?;
        return Ok(Json(view));
    }

    ensure_active(&person)?;
    let step_slugs = approvals::slugs(&steps);
    let (for_account, for_name) =
        if ident.delegated { (Some(ident.account_id), ident.name.clone()) } else { (None, String::new()) };
    sqlx::query("INSERT INTO request_approvals (request_id, account_id, name, steps, for_account, for_name) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(viewer.account.id)
        .bind(viewer.name())
        .bind(&step_slugs)
        .bind(for_account)
        .bind(&for_name)
        .execute(&mut *tx)
        .await?;
    ctx.approvals.push(ApprovalRec {
        actor: viewer.account.id,
        for_account,
        name: viewer.name().into(),
        for_name,
        steps: step_slugs,
    });
    let step_text = steps.iter().map(|s| s.label()).collect::<Vec<_>>().join(", ");

    if !ctx.complete() {
        let done = ctx.approvals.len();
        notify_open(
            &st,
            &mut tx,
            id,
            &format!("Antrag wartet auf dich: „{}“ für {}", row.title, row.person_name),
            &format!(
                "{actor_label} hat freigegeben ({step_text}). Beantragt von {}: {}",
                row.requested_by_name, row.reason
            ),
        )
        .await?;
        notify::queue(
            &mut tx,
            &requester,
            &format!("Freigabe {done} von {}: „{}“", ctx.chain.len(), row.title),
            &format!("{actor_label} hat freigegeben ({step_text}). Es fehlt: {}.", ctx.waiting_for()),
            &requests_link,
        )
        .await?;
        let view = one_request(&mut tx, &viewer, &acting, id).await?;
        tx.commit().await?;
        audit::record(&st, viewer.name(), "antrag_freigegeben", &format!("{label} · {actor_label}: {step_text}"))
            .await?;
        return Ok(Json(view));
    }

    // Final approval: check segregation of duties again and fulfil.
    let approved_by = ctx.approvals.iter().map(ApprovalRec::label).collect::<Vec<_>>().join(" und ");
    let mut detail = String::new();
    let valid_until = row.valid_until_iso.as_deref();
    match (change, row.catalog_id, row.role_id) {
        (Change::Grant, Some(catalog_id), _) => {
            let item = catalog_row(&mut tx, catalog_id).await?;
            let found = rights::conflicts(&mut tx, row.person_id, &[catalog_id]).await?;
            if !found.is_empty() && !input.accept_conflict {
                return Err(conflict_error(&found));
            }
            let date = crate::db::today(&mut tx, &st.config.timezone).await?;
            let mut chain = vec![
                (format!("Antrag #{id}"), format!("beantragt von {}: {}", row.requested_by_name, row.reason)),
                ("Genehmigung".to_string(), format!("{approved_by} am {date}")),
            ];
            if !found.is_empty() {
                chain.push(("Ausnahme Funktionstrennung".to_string(), found.join("; ")));
            }
            if let Some(hours) = row.hours {
                chain.push(("Privilegiert".to_string(), format!("für {hours} Stunden ab Genehmigung")));
            } else if !row.valid_until.is_empty() {
                chain.push(("Befristet".to_string(), format!("bis {}", row.valid_until)));
            }
            chain.push((item.tech.clone(), item.system.label().to_string()));
            let source = format!("Antrag #{id}");
            insert_direct_grant(
                &mut tx,
                NewGrant {
                    person_id: row.person_id,
                    catalog_id,
                    source: &source,
                    chain: &chain,
                    valid_until,
                    hours: row.hours,
                    exception: !found.is_empty(),
                    granted_by: &approved_by,
                },
            )
            .await?;
            if !found.is_empty() {
                detail = format!(" · Ausnahme Funktionstrennung: {}", found.join("; "));
            }
        }
        (Change::Revoke, Some(catalog_id), _) => {
            remove_direct_grant(&mut tx, row.person_id, catalog_id).await?;
        }
        (Change::Grant, None, Some(role_id)) => {
            let role = role_row(&mut tx, role_id).await?;
            let found = rights::conflicts(&mut tx, row.person_id, &role.items).await?;
            if !found.is_empty() && !input.accept_conflict {
                return Err(conflict_error(&found));
            }
            assign_membership(
                &mut tx,
                row.person_id,
                role_id,
                &format!("Antrag #{id}, genehmigt von {approved_by}"),
                valid_until,
            )
            .await?;
            let sync = rights::sync_roles(&mut tx, Some(row.person_id), None).await?;
            detail = format!(" · {}", rights::summary_detail(&sync));
            if !found.is_empty() {
                detail.push_str(&format!(" · Ausnahme Funktionstrennung: {}", found.join("; ")));
            }
        }
        (Change::Revoke, None, Some(role_id)) => {
            sqlx::query("DELETE FROM person_roles WHERE person_id = $1 AND role_id = $2 AND via = 'manual'")
                .bind(row.person_id)
                .bind(role_id)
                .execute(&mut *tx)
                .await?;
            let sync = rights::sync_roles(&mut tx, Some(row.person_id), None).await?;
            detail = format!(" · {}", rights::summary_detail(&sync));
        }
        _ => return Err(ApiError::conflict("Das Ziel des Antrags gibt es nicht mehr.")),
    }
    let updated = sqlx::query(
        "UPDATE requests SET status = 'approved', decided_by_name = $1, decided_at = now() WHERE id = $2 AND status = 'open'",
    )
    .bind(&approved_by)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(ApiError::conflict("Der Antrag ist schon entschieden."));
    }
    let mut informed = requester.clone();
    informed.extend(row.person_account);
    notify::queue(
        &mut tx,
        &informed,
        &format!("Genehmigt: {} „{}“ für {}", change.label(), row.title, row.person_name),
        &format!("Freigegeben von {approved_by}."),
        &requests_link,
    )
    .await?;
    let view = one_request(&mut tx, &viewer, &acting, id).await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "antrag_genehmigt", &format!("{label} · freigegeben von {approved_by}{detail}"))
        .await?;
    Ok(Json(view))
}

pub async fn withdraw(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<RequestView>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let row = visible_row(&mut tx, &viewer, id).await?;
    if parse_status(&row.status) != RequestStatus::Open {
        return Err(ApiError::conflict("Der Antrag ist schon entschieden."));
    }
    if row.requested_by != Some(viewer.account.id) && !viewer.level(row.area_id).can_manage() {
        return Err(ApiError::forbidden("Zurückziehen darf, wer den Antrag gestellt hat oder hier „Verwalten“ hat."));
    }
    sqlx::query("UPDATE requests SET status = 'withdrawn', decided_by_name = $1, decided_at = now() WHERE id = $2")
        .bind(viewer.name())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if row.requested_by != Some(viewer.account.id) {
        let requester: Vec<i64> = row.requested_by.into_iter().collect();
        notify::queue(
            &mut tx,
            &requester,
            &format!("Zurückgezogen: „{}“ für {}", row.title, row.person_name),
            &format!("{} hat den Antrag zurückgezogen.", viewer.name()),
            &notify::link(&st.config, &format!("antrag{id}")),
        )
        .await?;
    }
    let view = one_request(&mut tx, &viewer, &acting, id).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "antrag_zurueckgezogen",
        &format!("#{id} „{}“ für {}", row.title, row.person_name),
    )
    .await?;
    Ok(Json(view))
}

// ---------------------------------------------------------------- Queries

pub async fn comments(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> ApiResult<Json<Vec<CommentView>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    visible_row(&mut tx, &viewer, id).await?;
    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id, name, text, to_char(at, 'DD.MM.YYYY HH24:MI') FROM request_comments WHERE request_id = $1 ORDER BY at, id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|(id, name, text, at)| CommentView { id, name, text, at }).collect()))
}

pub async fn add_comment(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<CommentInput>,
) -> ApiResult<(StatusCode, Json<CommentView>)> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let row = visible_row(&mut tx, &viewer, id).await?;
    let text = clean_text(&input.text, "Die Nachricht", 1, 1000)?;
    let (comment_id, at): (i64, String) = sqlx::query_as(
        "INSERT INTO request_comments (request_id, account_id, name, text) VALUES ($1, $2, $3, $4)
         RETURNING id, to_char(at, 'DD.MM.YYYY HH24:MI')",
    )
    .bind(id)
    .bind(viewer.account.id)
    .bind(viewer.name())
    .bind(&text)
    .fetch_one(&mut *tx)
    .await?;
    // Participants: requester, previous approvers and commenters, whoever decides next.
    let ctx = ctx_of(&row);
    let mut to: Vec<i64> = row.requested_by.into_iter().collect();
    to.extend(ctx.approvals.iter().map(|a| a.actor));
    let writers: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT account_id FROM request_comments WHERE request_id = $1 AND account_id IS NOT NULL",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    to.extend(writers);
    if parse_status(&row.status) == RequestStatus::Open {
        to.extend(approvals::recipients(&mut tx, &ctx).await?);
    }
    to.retain(|account| *account != viewer.account.id);
    notify::queue(
        &mut tx,
        &to,
        &format!("Rückfrage zu „{}“ für {}", row.title, row.person_name),
        &format!("{}: {text}", viewer.name()),
        &notify::link(&st.config, &format!("antrag{id}")),
    )
    .await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "antrag_kommentiert", &format!("#{id} „{}“: {text}", row.title)).await?;
    Ok((StatusCode::CREATED, Json(CommentView { id: comment_id, name: viewer.name().to_string(), text, at })))
}
