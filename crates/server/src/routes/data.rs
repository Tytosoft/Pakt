//! People, rights, overview, catalogue, deviations and comparison. Requests live in `requests`.
//!
//! Two layers protect the data: the code checks the account's level per area, and every
//! query runs in a transaction on behalf of the account, in which PostgreSQL returns only visible rows via row-level
//! security. A forgotten filter in the code therefore exposes nothing.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::access::Level;
use model::dto::{
    BulkResult, BulkRoles, BulkRow, CatalogItem, CompareRow, CompareView, ConflictView, DriftAction, DriftView,
    EventKind, EventView, ExitInput, GrantDirect, GrantView, HistoryEntry, NamedId, Overview, PersonDetail,
    PersonInput, PersonKind, PersonRoleView, PersonSummary, ReasonInput, RequestStatus, RightKind, Risk, RoleAssign,
    Status, Step, SuspendInput, SyncSummary, System, Tone,
};
use sqlx::PgConnection;

use super::requests::{Filter, visible_requests};
use super::{clean_text, initials};
use crate::approvals::{self, Acting};
use crate::audit;
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::rights::{self, Done};
use crate::state::AppState;

// ---------------------------------------------------------------- Loading people

#[derive(sqlx::FromRow)]
struct PersonRow {
    id: i64,
    area_id: i64,
    name: String,
    initials: String,
    email: String,
    dept: String,
    function: String,
    since: String,
    manager: String,
    status: String,
    area_name: String,
    grants: i64,
    entry_date: String,
    exit_date: String,
    kind: String,
    personnel_no: String,
    cost_center: String,
    location: String,
    contract: String,
    manager_id: Option<i64>,
    sponsor_id: Option<i64>,
    sponsor_name: String,
    suspended_from: String,
    suspended_until: String,
    suspend_reason: String,
}

/// Status follows from the data: exited, dormant, starting, exiting, otherwise the stored one.
pub const PERSON_SELECT: &str = "SELECT p.id, p.area_id, p.name, p.initials, p.email, p.dept, p.function,
        CASE WHEN p.entry_date > current_date THEN 'Start ' ELSE 'seit ' END || to_char(p.entry_date, 'DD.MM.YYYY') AS since,
        COALESCE((SELECT m.name FROM persons m WHERE m.id = p.manager_id), p.manager) AS manager,
        CASE WHEN p.left_at IS NOT NULL THEN 'left'
             WHEN p.suspended_from IS NOT NULL AND p.suspended_from <= current_date
                  AND (p.suspended_until IS NULL OR p.suspended_until >= current_date) THEN 'suspended'
             WHEN p.entry_date > current_date THEN 'joining'
             WHEN p.exit_date IS NOT NULL THEN 'leaving'
             ELSE p.status END AS status,
        a.name AS area_name,
        (SELECT COUNT(DISTINCT g.catalog_id) FROM person_grants g WHERE g.person_id = p.id) AS grants,
        to_char(p.entry_date, 'YYYY-MM-DD') AS entry_date,
        COALESCE(to_char(p.exit_date, 'YYYY-MM-DD'), '') AS exit_date,
        p.kind, p.personnel_no, p.cost_center, p.location, p.contract, p.manager_id, p.sponsor_id,
        COALESCE((SELECT s.name FROM persons s WHERE s.id = p.sponsor_id), '') AS sponsor_name,
        COALESCE(to_char(p.suspended_from, 'YYYY-MM-DD'), '') AS suspended_from,
        COALESCE(to_char(p.suspended_until, 'YYYY-MM-DD'), '') AS suspended_until,
        p.suspend_reason
    FROM persons p JOIN areas a ON a.id = p.area_id";

fn summary(row: PersonRow, level: Level) -> PersonSummary {
    PersonSummary {
        id: row.id,
        name: row.name,
        initials: row.initials,
        email: row.email,
        dept: row.dept,
        function: row.function,
        since: row.since,
        manager: row.manager,
        status: Status::parse(&row.status),
        grants: row.grants as u32,
        area_id: row.area_id,
        area_name: row.area_name,
        my_level: level,
        entry_date: row.entry_date,
        exit_date: row.exit_date,
        kind: PersonKind::parse(&row.kind),
        personnel_no: row.personnel_no,
        cost_center: row.cost_center,
        location: row.location,
        contract: row.contract,
        manager_id: row.manager_id,
        sponsor_id: row.sponsor_id,
        sponsor_name: row.sponsor_name,
        suspended_from: row.suspended_from,
        suspended_until: row.suspended_until,
        suspend_reason: row.suspend_reason,
    }
}

pub async fn visible_persons(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<PersonSummary>> {
    let rows: Vec<PersonRow> =
        sqlx::query_as(&format!("{PERSON_SELECT} ORDER BY p.left_at IS NOT NULL, p.name")).fetch_all(conn).await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let level = viewer.level(row.area_id);
            level.can_view().then(|| summary(row, level))
        })
        .collect())
}

/// For 'My team' (transaction from `scoped_team`): own employees, exited ones for another 30 days.
/// The 'requests' level only applies to the functions that the team routes from `requests.rs` also use.
pub(crate) async fn team_rows(conn: &mut PgConnection, id: Option<i64>) -> Result<Vec<PersonSummary>, sqlx::Error> {
    let rows: Vec<PersonRow> = sqlx::query_as(&format!(
        "{PERSON_SELECT} WHERE p.manager_id = bt_my_person() AND p.anonymized_at IS NULL
           AND (p.left_at IS NULL OR p.left_at > now() - interval '30 days') AND ($1::bigint IS NULL OR p.id = $1)
         ORDER BY p.name"
    ))
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|row| summary(row, Level::Request)).collect())
}

/// Person, if visible. Invisible ones look like non-existent ones.
pub async fn visible_person(conn: &mut PgConnection, viewer: &Viewer, id: i64) -> ApiResult<PersonSummary> {
    let row: Option<PersonRow> =
        sqlx::query_as(&format!("{PERSON_SELECT} WHERE p.id = $1")).bind(id).fetch_optional(conn).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    let level = viewer.level(row.area_id);
    if !level.can_view() {
        return Err(ApiError::not_found());
    }
    Ok(summary(row, level))
}

/// Not exited (master data, exit and dormancy may still change).
pub fn ensure_present(person: &PersonSummary) -> ApiResult<()> {
    if person.status == Status::Left {
        return Err(ApiError::conflict(format!("{} ist ausgetreten.", person.name)));
    }
    Ok(())
}

/// Active: neither exited nor dormant. Only then are new rights possible.
pub fn ensure_active(person: &PersonSummary) -> ApiResult<()> {
    ensure_present(person)?;
    if person.status == Status::Suspended {
        return Err(ApiError::conflict(format!(
            "Die Rechte von {} ruhen gerade. Erst das Ruhen beenden.",
            person.name
        )));
    }
    Ok(())
}

/// Someone else decides on their own rights (account linked to person).
pub fn ensure_not_self(viewer: &Viewer, person: &PersonSummary) -> ApiResult<()> {
    if viewer.account.person_id == Some(person.id) {
        return Err(ApiError::forbidden("Deine eigenen Rechte ändert jemand anderes (Vier-Augen-Prinzip)."));
    }
    Ok(())
}

// ---------------------------------------------------------------- Loading deviations

async fn visible_drifts(
    conn: &mut PgConnection,
    viewer: &Viewer,
    person: Option<i64>,
    with_resolved: bool,
) -> ApiResult<Vec<DriftView>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        area_id: i64,
        person_id: Option<i64>,
        object: String,
        who: String,
        since: String,
        finding: String,
        tone: String,
        area_name: String,
        resolved: bool,
        resolution: String,
        resolved_by: String,
        kind: String,
        system: String,
        login: String,
        catalog_id: Option<i64>,
        found: String,
    }
    // Completed ones only from the last 90 days, so the list does not grow endlessly.
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT d.id, d.area_id, d.person_id, d.object, d.who, d.since, d.finding, d.tone, a.name AS area_name,
                d.resolved_at IS NOT NULL AS resolved, d.resolution, d.resolved_by, d.kind, d.system, d.login, d.catalog_id,
                to_char(d.found_at, 'DD.MM.YYYY') AS found
         FROM drifts d JOIN areas a ON a.id = d.area_id
         WHERE (d.resolved_at IS NULL OR ($1 AND d.resolved_at > now() - interval '90 days'))
         ORDER BY d.resolved_at IS NOT NULL, d.resolved_at DESC, d.tone = 'bad' DESC, d.id",
    )
    .bind(with_resolved)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| viewer.level(row.area_id).can_view() && (person.is_none() || row.person_id == person))
        .map(|row| DriftView {
            id: row.id,
            object: row.object,
            who: row.who,
            since: row.since,
            finding: row.finding,
            tone: Tone::parse(&row.tone),
            can_resolve: !row.resolved
                && viewer.level(row.area_id).can_manage()
                && viewer.account.person_id.is_none_or(|own| row.person_id != Some(own)),
            area_name: row.area_name,
            person_id: row.person_id,
            resolved: row.resolved,
            resolution: row.resolution,
            resolved_by: row.resolved_by,
            kind: row.kind,
            system: row.system,
            login: row.login,
            catalog_id: row.catalog_id,
            found: row.found,
        })
        .collect())
}

// ---------------------------------------------------------------- Read operations

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

fn weekday(isodow: i32) -> String {
    WEEKDAYS.get((isodow.clamp(1, 7) - 1) as usize).copied().unwrap_or("").to_string()
}

/// Dates of the next 14 days from entries, exits and expiring fixed terms.
async fn upcoming(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<Vec<EventView>> {
    let rows: Vec<(i32, String, String, String, i64, String, i64, String)> = sqlx::query_as(
        "SELECT EXTRACT(ISODOW FROM e.d)::int, to_char(e.d, 'DD'), to_char(e.d, 'DD.MM.'), e.kind, e.person_id,
                e.name, e.area_id, e.detail
         FROM (
             SELECT p.entry_date AS d, 'join' AS kind, p.id AS person_id, p.name, p.area_id,
                    p.dept || ' · ' || p.function || ' · '
                      || (SELECT COUNT(DISTINCT g.catalog_id) FROM person_grants g WHERE g.person_id = p.id)::text
                      || ' Rechte stehen bereit' AS detail
             FROM persons p WHERE p.left_at IS NULL AND p.entry_date BETWEEN current_date AND current_date + 14
             UNION ALL
             SELECT p.exit_date, 'leave', p.id, p.name, p.area_id,
                    CASE WHEN p.kind = 'external' THEN 'Externer Zugang endet · ' ELSE '' END
                      || (SELECT COUNT(DISTINCT g.catalog_id) FROM person_grants g WHERE g.person_id = p.id)::text
                      || ' Rechte werden am Folgetag entzogen'
             FROM persons p WHERE p.left_at IS NULL AND p.exit_date BETWEEN current_date AND current_date + 14
             UNION ALL
             SELECT g.valid_until, 'expiry', p.id, p.name, p.area_id, '„' || c.title || '“ ist befristet und endet'
             FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN catalog c ON c.id = g.catalog_id
             WHERE p.left_at IS NULL AND g.role_id IS NULL AND g.valid_until BETWEEN current_date AND current_date + 14
             UNION ALL
             SELECT pr.valid_until, 'expiry', p.id, p.name, p.area_id, 'Rolle „' || r.name || '“ ist befristet und endet'
             FROM person_roles pr JOIN persons p ON p.id = pr.person_id JOIN roles r ON r.id = pr.role_id
             WHERE p.left_at IS NULL AND pr.valid_until BETWEEN current_date AND current_date + 14
             UNION ALL
             SELECT p.suspended_until + 1, 'move', p.id, p.name, p.area_id, 'Rückkehr: Rechte gelten wieder'
             FROM persons p WHERE p.left_at IS NULL AND p.suspended_until + 1 BETWEEN current_date AND current_date + 14
         ) e
         ORDER BY e.d, e.name",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|row| viewer.level(row.6).can_view())
        .map(|(isodow, day, date, kind, person_id, person_name, _, detail)| {
            let kind = EventKind::parse(&kind);
            let (state, tone) = match kind {
                EventKind::Join => ("bereit", Tone::Ok),
                EventKind::Leave => ("geplant", Tone::Info),
                EventKind::Expiry => ("läuft ab", Tone::Neutral),
                EventKind::Move => ("Rückkehr", Tone::Warn),
            };
            EventView {
                weekday: weekday(isodow),
                day,
                date,
                time: String::new(),
                kind,
                person_id,
                person_name,
                detail,
                state: state.into(),
                tone,
            }
        })
        .collect())
}

pub async fn overview(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Overview>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let events = upcoming(&mut tx, &viewer).await?;
    let days: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT EXTRACT(ISODOW FROM d)::int, to_char(d, 'DD'), to_char(d, 'IW')
         FROM generate_series(current_date, current_date + 9, interval '1 day') AS d
         WHERE EXTRACT(ISODOW FROM d) < 6 ORDER BY d LIMIT 5",
    )
    .fetch_all(&mut *tx)
    .await?;
    let week_label = days.first().map(|d| format!("KW {}", d.2.trim_start_matches('0'))).unwrap_or_default();
    let week = days.into_iter().map(|(isodow, day, _)| (weekday(isodow), day)).collect();
    let drifts = visible_drifts(&mut tx, &viewer, None, false).await?;
    let persons = visible_persons(&mut tx, &viewer).await?;
    let requests = visible_requests(&mut tx, &viewer, &acting, Filter::Open).await?;
    Ok(Json(Overview {
        joins: events.iter().filter(|e| e.kind == EventKind::Join).count() as u32,
        leaves: events.iter().filter(|e| e.kind == EventKind::Leave).count() as u32,
        requests,
        drift_total: drifts.len() as u32,
        drifts,
        persons: persons.iter().filter(|p| p.status != Status::Left).count() as u32,
        events,
        week,
        week_label,
    }))
}

pub async fn persons(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<PersonSummary>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    Ok(Json(visible_persons(&mut tx, &viewer).await?))
}

#[derive(sqlx::FromRow)]
struct GrantRow {
    id: i64,
    catalog_id: i64,
    section: String,
    system: String,
    name: String,
    tech: String,
    level: String,
    risk: String,
    source: String,
    exception: bool,
    chain: String,
    valid_until: String,
    expires: String,
    role_id: Option<i64>,
    role_name: String,
    role_auto: bool,
    rule_depts: Vec<String>,
    rule_functions: Vec<String>,
    rule_locations: Vec<String>,
    rule_cost_centers: Vec<String>,
    rule_contracts: Vec<String>,
    rule_kinds: Vec<String>,
    role_area: String,
    owner_name: String,
    recertified: String,
    via: String,
    assigned_by: String,
    pending: bool,
    kind: String,
}

/// For rights from roles, the 'why?' chain is built from the current role.
fn grant_view(row: GrantRow) -> GrantView {
    let system = System::parse(&row.system);
    let (source, chain) = match row.role_id {
        Some(_) => {
            let rule = rights::role_rule(
                row.rule_depts,
                row.rule_functions,
                row.rule_locations,
                row.rule_cost_centers,
                row.rule_contracts,
                row.rule_kinds,
            );
            let first = if row.via == "rule" {
                ("Regel".to_string(), rights::rule_text(row.role_auto, &row.role_area, &rule))
            } else {
                ("Zuweisung".to_string(), format!("von Hand: {}", row.assigned_by))
            };
            let owner =
                if row.owner_name.is_empty() { "ohne Owner".to_string() } else { format!("Owner {}", row.owner_name) };
            let recert = if row.recertified.is_empty() {
                "noch nicht rezertifiziert".to_string()
            } else {
                format!("rezertifiziert am {}", row.recertified)
            };
            (
                crate::rights::role_title(&row.role_name),
                vec![
                    first,
                    (crate::rights::role_title(&row.role_name), format!("{owner} · {recert}")),
                    (row.tech.clone(), system.label().to_string()),
                ],
            )
        }
        None => (row.source, serde_json::from_str(&row.chain).unwrap_or_default()),
    };
    GrantView {
        id: row.id,
        catalog_id: row.catalog_id,
        section: row.section,
        system,
        name: row.name,
        tech: row.tech,
        level: row.level,
        risk: Risk::parse(&row.risk),
        source,
        exception: row.exception,
        chain,
        role_id: row.role_id,
        valid_until: if row.expires.is_empty() { row.valid_until } else { format!("{} Uhr", row.expires) },
        pending: row.pending,
        kind: RightKind::parse(&row.kind),
    }
}

pub async fn person(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<PersonDetail>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    let rows: Vec<GrantRow> = sqlx::query_as(
        "SELECT g.id, g.catalog_id, c.section, c.kind, c.system, c.name, c.tech, c.level, c.risk, g.source, g.exception,
                g.chain::text AS chain, COALESCE(to_char(g.valid_until, 'DD.MM.YYYY'), '') AS valid_until,
                COALESCE(to_char(g.expires_at, 'DD.MM.YYYY HH24:MI'), '') AS expires,
                g.role_id, COALESCE(r.name, '') AS role_name, COALESCE(r.auto, false) AS role_auto,
                COALESCE(r.rule_depts, '{}') AS rule_depts, COALESCE(r.rule_functions, '{}') AS rule_functions,
                COALESCE(r.rule_locations, '{}') AS rule_locations, COALESCE(r.rule_cost_centers, '{}') AS rule_cost_centers,
                COALESCE(r.rule_contracts, '{}') AS rule_contracts, COALESCE(r.rule_kinds, '{}') AS rule_kinds,
                COALESCE(ra.name, '') AS role_area, COALESCE(o.display_name, '') AS owner_name,
                COALESCE(to_char(r.recertified_at, 'DD.MM.YYYY'), '') AS recertified,
                COALESCE(pr.via, '') AS via, COALESCE(pr.assigned_by, '') AS assigned_by,
                NOT EXISTS (SELECT 1 FROM grant_effective e WHERE e.person_id = g.person_id AND e.catalog_id = g.catalog_id) AS pending
         FROM person_grants g
         JOIN catalog c ON c.id = g.catalog_id
         LEFT JOIN roles r ON r.id = g.role_id
         LEFT JOIN areas ra ON ra.id = r.area_id
         LEFT JOIN accounts o ON o.id = r.owner_id
         LEFT JOIN person_roles pr ON pr.person_id = g.person_id AND pr.role_id = g.role_id
         WHERE g.person_id = $1
         ORDER BY c.section, c.title, g.role_id NULLS FIRST",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let grants = rows.into_iter().map(grant_view).collect();
    let roles: Vec<(i64, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT pr.role_id, r.name, pr.via, pr.assigned_by, COALESCE(to_char(pr.valid_until, 'DD.MM.YYYY'), ''),
                (SELECT COUNT(*) FROM role_items ri WHERE ri.role_id = r.id)
         FROM person_roles pr JOIN roles r ON r.id = pr.role_id WHERE pr.person_id = $1 ORDER BY r.name",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let roles = roles
        .into_iter()
        .map(|(role_id, name, via, assigned_by, valid_until, items)| PersonRoleView {
            role_id,
            name,
            via_rule: via == "rule",
            assigned_by,
            valid_until,
            items: items as u32,
        })
        .collect();
    let requests = visible_requests(&mut tx, &viewer, &acting, Filter::Person(id)).await?;
    let mut history: Vec<HistoryEntry> = requests
        .iter()
        .map(|r| HistoryEntry {
            date: r.created.clone(),
            text: match r.status {
                RequestStatus::Open => format!("{} „{}“ beantragt von {}", r.change.label(), r.what, r.requested_by),
                status => {
                    let why = if r.decision_reason.is_empty() {
                        String::new()
                    } else {
                        format!(" · Grund: {}", r.decision_reason)
                    };
                    format!(
                        "{} „{}“ {} von {} (beantragt von {}: {}){why}",
                        r.change.label(),
                        r.what,
                        status.label(),
                        r.decided_by,
                        r.requested_by,
                        r.reason
                    )
                }
            },
        })
        .collect();
    history.push(HistoryEntry {
        date: person.since.rsplit(' ').next().unwrap_or("").to_string(),
        text: format!("Eintritt in {} · {} · {}", person.area_name, person.dept, person.function),
    });
    let drift = visible_drifts(&mut tx, &viewer, Some(id), false).await?.into_iter().next();
    let tasks = super::tasks::visible(&mut tx, &viewer, false, Some(id))
        .await?
        .into_iter()
        .filter(|t| t.status.is_open())
        .collect();
    let accounts = super::sync::person_accounts(&mut tx, id).await?;
    Ok(Json(PersonDetail {
        drift,
        open_requests: requests.into_iter().filter(|r| r.status == RequestStatus::Open).collect(),
        grants,
        roles,
        history,
        person,
        tasks,
        accounts,
    }))
}

pub async fn catalog(State(st): State<AppState>, _viewer: Viewer) -> ApiResult<Json<Vec<CatalogItem>>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        title: String,
        section: String,
        system: String,
        name: String,
        tech: String,
        level: String,
        risk: String,
        description: String,
        owner_id: Option<i64>,
        owner_name: String,
        max_days: Option<i32>,
        active: bool,
        privileged: bool,
        max_hours: Option<i32>,
        chain: Vec<String>,
        target: String,
        fulfil_group_id: Option<i64>,
        fulfil_group_name: String,
        monthly_cost: Option<f64>,
        kind: String,
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT c.id, c.title, c.section, c.system, c.name, c.tech, c.level, c.risk, c.description, c.owner_id,
                COALESCE(a.display_name, '') AS owner_name, c.max_days, c.active, c.privileged, c.max_hours, c.chain,
                c.target, c.fulfil_group_id, COALESCE(g.name, '') AS fulfil_group_name, c.monthly_cost::float8 AS monthly_cost, c.kind
         FROM catalog c LEFT JOIN accounts a ON a.id = c.owner_id LEFT JOIN groups g ON g.id = c.fulfil_group_id
         ORDER BY c.active DESC, c.section, c.title",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| CatalogItem {
                id: r.id,
                title: r.title,
                section: r.section,
                system: System::parse(&r.system),
                name: r.name,
                tech: r.tech,
                level: r.level,
                risk: Risk::parse(&r.risk),
                description: r.description,
                owner_id: r.owner_id,
                owner_name: r.owner_name,
                max_days: r.max_days,
                active: r.active,
                privileged: r.privileged,
                max_hours: r.max_hours,
                chain: approvals::parse(&r.chain),
                target: r.target,
                fulfil_group_id: r.fulfil_group_id,
                fulfil_group_name: r.fulfil_group_name,
                monthly_cost: r.monthly_cost,
                kind: RightKind::parse(&r.kind),
            })
            .collect(),
    ))
}

pub async fn conflicts(State(st): State<AppState>, _viewer: Viewer) -> ApiResult<Json<Vec<ConflictView>>> {
    let rows: Vec<(i64, i64, String, i64, String, String)> = sqlx::query_as(
        "SELECT x.id, x.a_id, ca.title, x.b_id, cb.title, x.reason
         FROM catalog_conflicts x JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         ORDER BY ca.title, cb.title",
    )
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, a_id, a_title, b_id, b_title, reason)| ConflictView { id, a_id, a_title, b_id, b_title, reason })
            .collect(),
    ))
}

pub async fn drifts(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<DriftView>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    Ok(Json(visible_drifts(&mut tx, &viewer, None, true).await?))
}

/// Rights of two people side by side: what only A has, what only B has, what both have.
pub async fn compare(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((id, other)): Path<(i64, i64)>,
) -> ApiResult<Json<CompareView>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let a = visible_person(&mut tx, &viewer, id).await?;
    let b = visible_person(&mut tx, &viewer, other).await?;
    let rows: Vec<(i64, i64, String, String, String, String)> = sqlx::query_as(
        "SELECT g.person_id, g.catalog_id, c.title, c.system, c.risk, COALESCE(regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), NULLIF(g.source, ''), 'direkt')
         FROM person_grants g JOIN catalog c ON c.id = g.catalog_id LEFT JOIN roles r ON r.id = g.role_id
         WHERE g.person_id IN ($1, $2) ORDER BY c.title",
    )
    .bind(a.id)
    .bind(b.id)
    .fetch_all(&mut *tx)
    .await?;
    let mut out: Vec<CompareRow> = Vec::new();
    for (person_id, catalog_id, title, system, risk, source) in rows {
        let index = match out.iter().position(|r| r.catalog_id == catalog_id) {
            Some(index) => index,
            None => {
                out.push(CompareRow {
                    catalog_id,
                    title,
                    system: System::parse(&system),
                    risk: Risk::parse(&risk),
                    a_source: String::new(),
                    b_source: String::new(),
                });
                out.len() - 1
            }
        };
        let target = if person_id == a.id { &mut out[index].a_source } else { &mut out[index].b_source };
        if !target.is_empty() {
            target.push_str(", ");
        }
        target.push_str(&source);
    }
    // First what A lacks, then what only A has, then what is shared.
    out.sort_by_key(|r| {
        (
            if r.a_source.is_empty() {
                0
            } else if r.b_source.is_empty() {
                1
            } else {
                2
            },
            r.title.to_lowercase(),
        )
    });
    Ok(Json(CompareView { a: NamedId { id: a.id, name: a.name }, b: NamedId { id: b.id, name: b.name }, rows: out }))
}

// ---------------------------------------------------------------- Building blocks for changes

pub struct CatalogRow {
    pub title: String,
    pub system: System,
    pub tech: String,
    pub risk: Risk,
    pub max_days: Option<i32>,
    pub active: bool,
    pub privileged: bool,
    pub max_hours: Option<i32>,
    pub chain: Vec<Step>,
}

pub async fn catalog_row(conn: &mut PgConnection, id: i64) -> ApiResult<CatalogRow> {
    let row: Option<(String, String, String, String, Option<i32>, bool, bool, Option<i32>, Vec<String>, bool)> =
        sqlx::query_as(
            "SELECT title, system, tech, risk, max_days, active, privileged, max_hours, chain,
                EXISTS (SELECT 1 FROM accounts a WHERE a.id = catalog.owner_id AND a.active)
         FROM catalog WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(conn)
        .await?;
    let (title, system, tech, risk, max_days, active, privileged, max_hours, chain, has_owner) =
        row.ok_or_else(|| ApiError::invalid("Dieses Recht gibt es im Katalog nicht."))?;
    let risk = Risk::parse(&risk);
    Ok(CatalogRow {
        title,
        system: System::parse(&system),
        tech,
        risk,
        max_days,
        active,
        privileged,
        max_hours,
        chain: approvals::chain_for(&chain, risk, has_owner),
    })
}

pub struct RoleRow {
    pub name: String,
    pub area_id: i64,
    pub risk: Risk,
    pub items: Vec<i64>,
    pub chain: Vec<Step>,
}

pub async fn role_row(conn: &mut PgConnection, id: i64) -> ApiResult<RoleRow> {
    let row: Option<(String, i64, Option<String>, Vec<String>, bool)> = sqlx::query_as(
        "SELECT name, area_id, bt_role_risk(id), chain, EXISTS (SELECT 1 FROM accounts a WHERE a.id = roles.owner_id AND a.active)
         FROM roles WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let (name, area_id, risk, chain, has_owner) = row.ok_or_else(|| ApiError::invalid("Diese Rolle gibt es nicht."))?;
    let items: Vec<i64> =
        sqlx::query_scalar("SELECT catalog_id FROM role_items WHERE role_id = $1").bind(id).fetch_all(conn).await?;
    let risk = Risk::parse(risk.as_deref().unwrap_or("low"));
    Ok(RoleRow { name, area_id, risk, items, chain: approvals::chain_for(&chain, risk, has_owner) })
}

/// Does the role apply in the person's area (the role's area or below)?
pub async fn role_applies(conn: &mut PgConnection, role_area: i64, person_area: i64) -> ApiResult<bool> {
    Ok(sqlx::query_scalar("SELECT $1 = ANY (bt_area_path($2))")
        .bind(role_area)
        .bind(person_area)
        .fetch_one(conn)
        .await?)
}

/// Origin of a right for the person: direct, via roles, not at all.
pub async fn holdings(conn: &mut PgConnection, person_id: i64, catalog_id: i64) -> ApiResult<(bool, Vec<String>)> {
    let rows: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT r.name FROM person_grants g LEFT JOIN roles r ON r.id = g.role_id WHERE g.person_id = $1 AND g.catalog_id = $2",
    )
    .bind(person_id)
    .bind(catalog_id)
    .fetch_all(conn)
    .await?;
    let direct = rows.iter().any(|row| row.is_none());
    Ok((direct, rows.into_iter().flatten().collect()))
}

pub async fn membership(conn: &mut PgConnection, person_id: i64, role_id: i64) -> ApiResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT via FROM person_roles WHERE person_id = $1 AND role_id = $2")
        .bind(person_id)
        .bind(role_id)
        .fetch_optional(conn)
        .await?)
}

pub fn conflict_error(found: &[String]) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "sod_conflict",
        format!("Funktionstrennung: {}. Nur mit ausdrücklicher Bestätigung als Ausnahme möglich.", found.join("; ")),
    )
}

pub struct NewGrant<'a> {
    pub person_id: i64,
    pub catalog_id: i64,
    pub source: &'a str,
    pub chain: &'a [(String, String)],
    pub valid_until: Option<&'a str>,
    pub hours: Option<i32>,
    pub exception: bool,
    pub granted_by: &'a str,
}

pub async fn insert_direct_grant(conn: &mut PgConnection, grant: NewGrant<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO person_grants (person_id, catalog_id, source, chain, valid_until, expires_at, exception, granted_by)
         VALUES ($1, $2, $3, $4::jsonb, $5::date,
                 CASE WHEN $6::int IS NULL THEN NULL ELSE now() + make_interval(hours => $6::int) END, $7, $8)
         ON CONFLICT (person_id, catalog_id, role_id)
         DO UPDATE SET valid_until = EXCLUDED.valid_until, expires_at = EXCLUDED.expires_at,
                       source = EXCLUDED.source, granted_by = EXCLUDED.granted_by,
                       chain = person_grants.chain || EXCLUDED.chain,
                       exception = person_grants.exception OR EXCLUDED.exception",
    )
    .bind(grant.person_id)
    .bind(grant.catalog_id)
    .bind(grant.source)
    .bind(serde_json::to_string(grant.chain).unwrap_or_else(|_| "[]".into()))
    .bind(grant.valid_until)
    .bind(grant.hours)
    .bind(grant.exception)
    .bind(grant.granted_by)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn remove_direct_grant(conn: &mut PgConnection, person_id: i64, catalog_id: i64) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query("DELETE FROM person_grants WHERE person_id = $1 AND catalog_id = $2 AND role_id IS NULL")
        .bind(person_id)
        .bind(catalog_id)
        .execute(conn)
        .await?
        .rows_affected())
}

pub async fn assign_membership(
    conn: &mut PgConnection,
    person_id: i64,
    role_id: i64,
    assigned_by: &str,
    valid_until: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO person_roles (person_id, role_id, via, assigned_by, valid_until) VALUES ($1, $2, 'manual', $3, $4::date)
         ON CONFLICT (person_id, role_id) DO UPDATE SET via = 'manual', assigned_by = EXCLUDED.assigned_by,
             valid_until = EXCLUDED.valid_until",
    )
    .bind(person_id)
    .bind(role_id)
    .bind(assigned_by)
    .bind(valid_until)
    .execute(conn)
    .await?;
    Ok(())
}

pub fn until_text(valid_until: Option<&str>) -> String {
    valid_until.map(|date| format!(", befristet bis {date}")).unwrap_or_default()
}

/// Violations of unique keys as an understandable conflict.
fn unique_violation(err: sqlx::Error, message: &str) -> ApiError {
    match &err {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => ApiError::conflict(message),
        _ => err.into(),
    }
}

// ---------------------------------------------------------------- Changing people

struct CleanPerson {
    name: String,
    email: String,
    dept: String,
    function: String,
    manager: String,
    entry_date: String,
    personnel_no: String,
    cost_center: String,
    location: String,
    contract: String,
    manager_id: Option<i64>,
    sponsor_id: Option<i64>,
}

pub(crate) fn check_email(email: &str) -> ApiResult<()> {
    let valid = email.split_once('@').is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
        && !email.contains(char::is_whitespace);
    if !valid {
        return Err(ApiError::invalid("Die E-Mail-Adresse sieht nicht gültig aus."));
    }
    Ok(())
}

/// The 'managers' step of an approval belongs to the person's manager. Whoever only has 'requests' therefore does
/// not enter themselves as another person's manager; with 'manage' in the area they could approve anyway.
/// `own_id` is the person being edited (None when created); an already existing self-assignment may stay.
pub(crate) async fn check_self_as_manager(
    conn: &mut PgConnection,
    viewer: &Viewer,
    area_id: i64,
    own_id: Option<i64>,
    manager_id: Option<i64>,
) -> ApiResult<()> {
    let Some(me) = viewer.account.person_id else { return Ok(()) };
    if manager_id != Some(me) || viewer.level(area_id).can_manage() {
        return Ok(());
    }
    let old_manager: Option<i64> = match own_id {
        Some(id) => sqlx::query_scalar("SELECT manager_id FROM persons WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?
            .flatten(),
        None => None,
    };
    if old_manager != Some(me) {
        return Err(ApiError::forbidden("Dich selbst als Führungskraft einzutragen, überlässt du jemand anderem."));
    }
    Ok(())
}

/// Only someone who is themselves actively employed can be sponsor or responsible.
pub(crate) fn check_sponsor(kind: PersonKind, left: bool) -> ApiResult<()> {
    if kind != PersonKind::Employee || left {
        return Err(ApiError::invalid("Sponsor oder verantwortlich kann nur sein, wer selbst aktiv angestellt ist."));
    }
    Ok(())
}

/// Check master data; managers and sponsor must be visible.
async fn clean_person(
    conn: &mut PgConnection,
    viewer: &Viewer,
    input: &PersonInput,
    own_id: Option<i64>,
) -> ApiResult<CleanPerson> {
    let email = clean_text(&input.email, "Die E-Mail-Adresse", 0, 200)?.to_lowercase();
    if input.kind != PersonKind::Technical || !email.is_empty() {
        check_email(&email)?;
    }
    check_self_as_manager(&mut *conn, viewer, input.area_id, own_id, input.manager_id).await?;
    let manager_id = match input.manager_id {
        Some(id) if Some(id) == own_id => return Err(ApiError::invalid("Niemand ist die eigene Führungskraft.")),
        Some(id) => Some(
            visible_person(&mut *conn, viewer, id)
                .await
                .map_err(|_| ApiError::invalid("Diese Führungskraft gibt es nicht."))?,
        ),
        None => None,
    };
    let sponsor_id = match (input.kind, input.sponsor_id) {
        (PersonKind::Employee, _) => None,
        (kind, None) => {
            return Err(ApiError::invalid(if kind == PersonKind::External {
                "Externe brauchen einen Sponsor, der den Zugang verantwortet."
            } else {
                "Technische Konten brauchen eine verantwortliche Person."
            }));
        }
        (_, Some(id)) => {
            let sponsor = visible_person(&mut *conn, viewer, id)
                .await
                .map_err(|_| ApiError::invalid("Diesen Sponsor gibt es nicht."))?;
            check_sponsor(sponsor.kind, sponsor.status == Status::Left)?;
            Some(sponsor.id)
        }
    };
    let manager_text = clean_text(&input.manager, "Die Führungskraft", 0, 120)?;
    Ok(CleanPerson {
        name: clean_text(&input.name, "Der Name", 2, 120)?,
        email,
        dept: clean_text(&input.dept, "Die Abteilung", 1, 80)?,
        function: clean_text(
            &input.function,
            if input.kind == PersonKind::Technical { "Der Zweck" } else { "Die Funktion" },
            1,
            80,
        )?,
        manager: manager_id.as_ref().map(|m| m.name.clone()).unwrap_or(manager_text),
        entry_date: rights::parse_date(&input.entry_date, "Eintritt")?
            .ok_or_else(|| ApiError::invalid("Bitte das Eintrittsdatum angeben."))?,
        personnel_no: clean_text(&input.personnel_no, "Die Personalnummer", 0, 40)?,
        cost_center: clean_text(&input.cost_center, "Die Kostenstelle", 0, 80)?,
        location: clean_text(&input.location, "Der Standort", 0, 80)?,
        contract: clean_text(&input.contract, "Die Vertragsart", 0, 80)?,
        manager_id: manager_id.map(|m| m.id),
        sponsor_id,
    })
}

/// External staff: end date mandatory, at most one year from today.
pub(crate) async fn check_external_end(conn: &mut PgConnection, value: &str) -> ApiResult<String> {
    let date = rights::parse_date(value, "Vertragsende")?
        .ok_or_else(|| ApiError::invalid("Externe brauchen ein Enddatum (höchstens ein Jahr)."))?;
    let (future, within): (bool, bool) =
        sqlx::query_as("SELECT $1::date >= current_date, $1::date <= current_date + 366")
            .bind(&date)
            .fetch_one(conn)
            .await?;
    if !future || !within {
        return Err(ApiError::invalid("Das Enddatum für Externe liegt zwischen heute und einem Jahr."));
    }
    Ok(date)
}

pub async fn create_person(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<PersonInput>,
) -> ApiResult<(StatusCode, Json<PersonSummary>)> {
    if !viewer.level(input.area_id).can_request() {
        return Err(ApiError::forbidden("Personen anlegen darf, wer im Bereich mindestens „Anfragen“ hat."));
    }
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let p = clean_person(&mut tx, &viewer, &input, None).await?;
    let exit_date = match input.kind {
        PersonKind::External => Some(check_external_end(&mut tx, &input.exit_date).await?),
        _ => rights::parse_date(&input.exit_date, "Austritt")?,
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, exit_date, kind,
                              personnel_no, cost_center, location, contract, manager_id, sponsor_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', $8::date, $9::date, $10, $11, $12, $13, $14, $15, $16) RETURNING id",
    )
    .bind(input.area_id)
    .bind(&p.name)
    .bind(initials(&p.name))
    .bind(&p.email)
    .bind(&p.dept)
    .bind(&p.function)
    .bind(&p.manager)
    .bind(&p.entry_date)
    .bind(exit_date.as_deref())
    .bind(input.kind.slug())
    .bind(&p.personnel_no)
    .bind(&p.cost_center)
    .bind(&p.location)
    .bind(&p.contract)
    .bind(p.manager_id)
    .bind(p.sponsor_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, "Diese Personalnummer gibt es schon."))?;
    let sync = rights::sync_roles(&mut tx, Some(id), None).await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    tx.commit().await?;
    let kind = if input.kind == PersonKind::Employee { String::new() } else { format!(" ({})", input.kind.label()) };
    audit::record(
        &st,
        viewer.name(),
        "person_angelegt",
        &format!(
            "{}{kind} in {} ({} · {}), Eintritt {} · {}",
            p.name,
            person.area_name,
            p.dept,
            p.function,
            person.since,
            rights::summary_detail(&sync)
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(person)))
}

pub async fn update_person(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<PersonInput>,
) -> ApiResult<Json<SyncSummary>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let before = visible_person(&mut tx, &viewer, id).await?;
    if !before.my_level.can_request() {
        return Err(ApiError::forbidden("Stammdaten ändern darf, wer im Bereich mindestens „Anfragen“ hat."));
    }
    // Department, function, location and area drive the roles with rules. Whoever could change them for themselves
    // would give themselves rights without approval.
    ensure_not_self(&viewer, &before)?;
    ensure_present(&before)?;
    if input.area_id != before.area_id && !viewer.level(input.area_id).can_request() {
        return Err(ApiError::forbidden("Im neuen Bereich fehlt dir die Stufe „Anfragen“."));
    }
    let p = clean_person(&mut tx, &viewer, &input, Some(id)).await?;
    if input.kind == PersonKind::External && before.exit_date.is_empty() {
        return Err(ApiError::invalid("Externe brauchen ein Enddatum. Bitte zuerst unter „Austritt“ eines setzen."));
    }
    sqlx::query(
        "UPDATE persons SET area_id = $1, name = $2, initials = $3, email = $4, dept = $5, function = $6, manager = $7,
                entry_date = $8::date, kind = $9, personnel_no = $10, cost_center = $11, location = $12, contract = $13,
                manager_id = $14, sponsor_id = $15,
                status = CASE WHEN area_id <> $1 OR dept <> $5 OR function <> $6 THEN 'active' ELSE status END
         WHERE id = $16",
    )
    .bind(input.area_id)
    .bind(&p.name)
    .bind(initials(&p.name))
    .bind(&p.email)
    .bind(&p.dept)
    .bind(&p.function)
    .bind(&p.manager)
    .bind(&p.entry_date)
    .bind(input.kind.slug())
    .bind(&p.personnel_no)
    .bind(&p.cost_center)
    .bind(&p.location)
    .bind(&p.contract)
    .bind(p.manager_id)
    .bind(p.sponsor_id)
    .bind(id)
    .execute(&mut *tx)
    .await
    .map_err(|err| unique_violation(err, "Diese Personalnummer gibt es schon."))?;
    let sync = rights::sync_roles(&mut tx, Some(id), None).await?;
    let after = visible_person(&mut tx, &viewer, id).await?;
    tx.commit().await?;
    let mut changes = Vec::new();
    for (label, old, new) in [
        ("Bereich", &before.area_name, &after.area_name),
        ("Abteilung", &before.dept, &after.dept),
        ("Funktion", &before.function, &after.function),
        ("Standort", &before.location, &after.location),
        ("Kostenstelle", &before.cost_center, &after.cost_center),
        ("Vertragsart", &before.contract, &after.contract),
        ("Führungskraft", &before.manager, &after.manager),
    ] {
        if old != new {
            changes.push(format!(
                "{label} {} → {}",
                if old.is_empty() { "–" } else { old },
                if new.is_empty() { "–" } else { new }
            ));
        }
    }
    if before.kind != after.kind {
        changes.push(format!("Art {} → {}", before.kind.label(), after.kind.label()));
    }
    if before.name != after.name
        || before.email != after.email
        || before.entry_date != after.entry_date
        || before.personnel_no != after.personnel_no
    {
        changes.push("weitere Stammdaten".into());
    }
    let what = if changes.is_empty() { "keine Änderung".to_string() } else { changes.join(", ") };
    audit::record(
        &st,
        viewer.name(),
        "person_geaendert",
        &format!("{}: {what} · {}", after.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(Json(sync))
}

pub async fn plan_exit(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<ExitInput>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    ensure_present(&person)?;
    ensure_not_self(&viewer, &person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    // Sponsors may extend or end the access of their external staff.
    let sponsor = person.sponsor_id.is_some() && viewer.account.person_id == person.sponsor_id;
    match rights::parse_date(&input.date, "Austritt")? {
        None => {
            if !person.my_level.can_manage() {
                return Err(ApiError::forbidden(
                    "Sofort austragen darf nur, wer hier „Verwalten“ hat. Plane den Austritt mit Datum.",
                ));
            }
            ensure_not_self(&viewer, &person)?;
            sqlx::query("UPDATE persons SET exit_reason = $1 WHERE id = $2")
                .bind(&reason)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            let count = rights::offboard(&mut tx, id, viewer.name()).await?;
            crate::checklists::sync(&mut tx, Some(id)).await?;
            tx.commit().await?;
            audit::record(
                &st,
                viewer.name(),
                "austritt_sofort",
                &format!("{}: {count} Rechte entzogen · {reason}", person.name),
            )
            .await?;
        }
        Some(date) => {
            if !person.my_level.can_request() && !sponsor {
                return Err(ApiError::forbidden(
                    "Austritte planen darf, wer hier mindestens „Anfragen“ hat oder Sponsor ist.",
                ));
            }
            let date =
                if person.kind == PersonKind::External { check_external_end(&mut tx, &date).await? } else { date };
            let ok: bool =
                sqlx::query_scalar("SELECT $1::date >= current_date").bind(&date).fetch_one(&mut *tx).await?;
            if !ok {
                return Err(ApiError::invalid("Der Austritt kann nicht in der Vergangenheit liegen."));
            }
            // For external staff the date is the contract end, not a reported exit: without a reason on the person,
            // 'My team' would show them as exiting. For employees, 'immediate' is kept when moving the date.
            sqlx::query(
                "UPDATE persons SET exit_date = $1::date, exit_planned_by = $4,
                        exit_reason = CASE WHEN kind = 'external' THEN '' ELSE $2 END,
                        exit_urgent = exit_urgent AND kind <> 'external'
                 WHERE id = $3",
            )
            .bind(&date)
            .bind(&reason)
            .bind(id)
            .bind(viewer.account.id)
            .execute(&mut *tx)
            .await?;
            crate::checklists::sync(&mut tx, Some(id)).await?;
            tx.commit().await?;
            let action = if person.kind == PersonKind::External { "externer_zugang_bis" } else { "austritt_geplant" };
            audit::record(&st, viewer.name(), action, &format!("{} zum {date}: {reason}", person.name)).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn cancel_exit(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    ensure_present(&person)?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Austritte ändern darf, wer hier mindestens „Anfragen“ hat."));
    }
    ensure_not_self(&viewer, &person)?;
    if person.kind == PersonKind::External {
        return Err(ApiError::conflict("Externe haben immer ein Enddatum. Verlängere es stattdessen."));
    }
    if person.exit_date.is_empty() {
        return Err(ApiError::conflict("Es ist kein Austritt geplant."));
    }
    sqlx::query("UPDATE persons SET exit_date = NULL, exit_reason = '', exit_urgent = false, exit_planned_by = NULL WHERE id = $1").bind(id).execute(&mut *tx).await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "austritt_aufgehoben",
        &format!("{} (war geplant zum {})", person.name, person.exit_date),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Put rights on hold: they stay stored but do not apply, and no new ones are granted.
pub async fn suspend(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<SuspendInput>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    ensure_present(&person)?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Ruhen lassen darf, wer hier mindestens „Anfragen“ hat."));
    }
    ensure_not_self(&viewer, &person)?;
    let reason = clean_text(&input.reason, "Der Grund", 3, 300)?;
    let from = rights::parse_date(&input.from, "Ruht ab")?
        .ok_or_else(|| ApiError::invalid("Bitte angeben, ab wann die Rechte ruhen."))?;
    let until = rights::parse_date(&input.until, "Ruht bis")?;
    let (from_ok, until_ok): (bool, bool) =
        sqlx::query_as("SELECT $1::date >= current_date, $2::date IS NULL OR $2::date >= $1::date")
            .bind(&from)
            .bind(until.as_deref())
            .fetch_one(&mut *tx)
            .await?;
    if !from_ok {
        return Err(ApiError::invalid("Das Ruhen beginnt frühestens heute."));
    }
    if !until_ok {
        return Err(ApiError::invalid("Das Ende des Ruhens liegt nach dem Beginn."));
    }
    sqlx::query(
        "UPDATE persons SET suspended_from = $1::date, suspended_until = $2::date, suspend_reason = $3 WHERE id = $4",
    )
    .bind(&from)
    .bind(until.as_deref())
    .bind(&reason)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let end = until.map(|u| format!(" bis {u}")).unwrap_or_else(|| " bis auf Weiteres".into());
    audit::record(&st, viewer.name(), "ruhen_geplant", &format!("{}: ab {from}{end} · {reason}", person.name)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn resume(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Das Ruhen beenden darf, wer hier mindestens „Anfragen“ hat."));
    }
    ensure_not_self(&viewer, &person)?;
    if person.suspended_from.is_empty() {
        return Err(ApiError::conflict("Die Rechte ruhen nicht."));
    }
    sqlx::query("UPDATE persons SET suspended_from = NULL, suspended_until = NULL, suspend_reason = '' WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "ruhen_beendet", &format!("{}: Rechte gelten wieder", person.name)).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Change directly ('manage' level)

fn require_manage(person: &PersonSummary) -> ApiResult<()> {
    if !person.my_level.can_manage() {
        return Err(ApiError::forbidden(
            "Direkt ändern darf nur, wer hier „Verwalten“ hat. Stelle stattdessen einen Antrag.",
        ));
    }
    Ok(())
}

fn needs_request(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "needs_request", format!("{why}: Das geht nur per Antrag mit Freigabe."))
}

pub async fn grant_direct(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(person_id): Path<i64>,
    Json(input): Json<GrantDirect>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, person_id).await?;
    require_manage(&person)?;
    ensure_not_self(&viewer, &person)?;
    ensure_active(&person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let item = catalog_row(&mut tx, input.catalog_id).await?;
    if !item.active {
        return Err(ApiError::conflict("Dieses Recht ist stillgelegt und wird nicht mehr vergeben."));
    }
    if item.risk == Risk::High {
        return Err(needs_request("Hohes Risiko"));
    }
    if item.privileged {
        return Err(needs_request("Privilegiertes Recht"));
    }
    let (direct, via_roles) = holdings(&mut tx, person_id, input.catalog_id).await?;
    if direct {
        return Err(ApiError::conflict("Die Person hat dieses Recht schon."));
    }
    if !via_roles.is_empty() {
        return Err(ApiError::conflict(format!(
            "Die Person hat dieses Recht schon über die Rolle {}.",
            via_roles.join(", ")
        )));
    }
    let valid_until = rights::check_validity(&mut tx, &input.valid_until, item.max_days, &item.title).await?;
    let found = rights::conflicts(&mut tx, person_id, &[input.catalog_id]).await?;
    if !found.is_empty() && !input.accept_conflict {
        return Err(conflict_error(&found));
    }
    let date = crate::db::today(&mut tx, &st.config.timezone).await?;
    let mut chain = vec![("Direkt erteilt".to_string(), format!("von {} am {date}: {reason}", viewer.name()))];
    if !found.is_empty() {
        chain.push(("Ausnahme Funktionstrennung".to_string(), found.join("; ")));
    }
    if let Some(until) = &valid_until {
        chain.push(("Befristet".to_string(), format!("bis {until}")));
    }
    chain.push((item.tech.clone(), item.system.label().to_string()));
    let source = format!("direkt von {}", viewer.name());
    insert_direct_grant(
        &mut tx,
        NewGrant {
            person_id,
            catalog_id: input.catalog_id,
            source: &source,
            chain: &chain,
            valid_until: valid_until.as_deref(),
            hours: None,
            exception: !found.is_empty(),
            granted_by: viewer.name(),
        },
    )
    .await?;
    rights::record_done(
        &mut tx,
        Done {
            person_id,
            catalog_id: Some(input.catalog_id),
            role_id: None,
            target_name: &item.title,
            change: "grant",
            reason: &reason,
            valid_until: valid_until.as_deref(),
            account_id: Some(viewer.account.id),
            actor: viewer.name(),
        },
    )
    .await?;
    tx.commit().await?;
    let extra =
        if found.is_empty() { String::new() } else { format!(" · Ausnahme Funktionstrennung: {}", found.join("; ")) };
    audit::record(
        &st,
        viewer.name(),
        "recht_erteilt",
        &format!("„{}“ für {}{}: {reason}{extra}", item.title, person.name, until_text(valid_until.as_deref())),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn revoke_direct(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((person_id, grant_id)): Path<(i64, i64)>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, person_id).await?;
    require_manage(&person)?;
    ensure_not_self(&viewer, &person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let row: Option<(i64, Option<String>)> = sqlx::query_as(
        "SELECT g.catalog_id, r.name FROM person_grants g LEFT JOIN roles r ON r.id = g.role_id WHERE g.id = $1 AND g.person_id = $2",
    )
    .bind(grant_id)
    .bind(person_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (catalog_id, role) = row.ok_or_else(ApiError::not_found)?;
    if let Some(role) = role {
        return Err(ApiError::conflict(format!(
            "Dieses Recht kommt aus der Rolle {role}. Entziehe die Rolle oder ändere sie."
        )));
    }
    let item = catalog_row(&mut tx, catalog_id).await?;
    remove_direct_grant(&mut tx, person_id, catalog_id).await?;
    rights::record_done(
        &mut tx,
        Done {
            person_id,
            catalog_id: Some(catalog_id),
            role_id: None,
            target_name: &item.title,
            change: "revoke",
            reason: &reason,
            valid_until: None,
            account_id: Some(viewer.account.id),
            actor: viewer.name(),
        },
    )
    .await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "recht_entzogen", &format!("„{}“ bei {}: {reason}", item.title, person.name))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn assign_role(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(person_id): Path<i64>,
    Json(input): Json<RoleAssign>,
) -> ApiResult<Json<SyncSummary>> {
    Ok(Json(assign_role_one(&st, &viewer, person_id, &input).await?))
}

/// Assign a role directly, with all checks; also for bulk actions.
async fn assign_role_one(st: &AppState, viewer: &Viewer, person_id: i64, input: &RoleAssign) -> ApiResult<SyncSummary> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, viewer, person_id).await?;
    require_manage(&person)?;
    ensure_not_self(viewer, &person)?;
    ensure_active(&person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let role = role_row(&mut tx, input.role_id).await?;
    if !role_applies(&mut tx, role.area_id, person.area_id).await? {
        return Err(ApiError::invalid("Die Rolle gilt nicht im Bereich dieser Person."));
    }
    if membership(&mut tx, person_id, input.role_id).await?.is_some() {
        return Err(ApiError::conflict("Die Person hat diese Rolle schon."));
    }
    if role.risk == Risk::High {
        return Err(needs_request("Hohes Risiko"));
    }
    let target = crate::rights::role_title(&role.name);
    let valid_until = rights::check_validity(&mut tx, &input.valid_until, None, &target).await?;
    let found = rights::conflicts(&mut tx, person_id, &role.items).await?;
    if !found.is_empty() && !input.accept_conflict {
        return Err(conflict_error(&found));
    }
    assign_membership(&mut tx, person_id, input.role_id, viewer.name(), valid_until.as_deref()).await?;
    let sync = rights::sync_roles(&mut tx, Some(person_id), None).await?;
    rights::record_done(
        &mut tx,
        Done {
            person_id,
            catalog_id: None,
            role_id: Some(input.role_id),
            target_name: &target,
            change: "grant",
            reason: &reason,
            valid_until: valid_until.as_deref(),
            account_id: Some(viewer.account.id),
            actor: viewer.name(),
        },
    )
    .await?;
    tx.commit().await?;
    let extra =
        if found.is_empty() { String::new() } else { format!(" · Ausnahme Funktionstrennung: {}", found.join("; ")) };
    audit::record(
        st,
        viewer.name(),
        "rolle_zugeordnet",
        &format!(
            "{target} für {}{}: {reason} · {}{extra}",
            person.name,
            until_text(valid_until.as_deref()),
            rights::summary_detail(&sync)
        ),
    )
    .await?;
    Ok(sync)
}

pub async fn remove_role(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((person_id, role_id)): Path<(i64, i64)>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<SyncSummary>> {
    Ok(Json(remove_role_one(&st, &viewer, person_id, role_id, &input).await?))
}

/// Revoke a manually assigned role, with all checks; also for bulk actions.
async fn remove_role_one(
    st: &AppState,
    viewer: &Viewer,
    person_id: i64,
    role_id: i64,
    input: &ReasonInput,
) -> ApiResult<SyncSummary> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, viewer, person_id).await?;
    require_manage(&person)?;
    ensure_not_self(viewer, &person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let role = role_row(&mut tx, role_id).await?;
    match membership(&mut tx, person_id, role_id).await?.as_deref() {
        Some("manual") => {}
        Some(_) => {
            return Err(ApiError::conflict(
                "Die Rolle kommt über eine Regel. Ändere die Stammdaten der Person oder die Regel der Rolle.",
            ));
        }
        None => return Err(ApiError::not_found()),
    }
    sqlx::query("DELETE FROM person_roles WHERE person_id = $1 AND role_id = $2")
        .bind(person_id)
        .bind(role_id)
        .execute(&mut *tx)
        .await?;
    let sync = rights::sync_roles(&mut tx, Some(person_id), None).await?;
    let target = crate::rights::role_title(&role.name);
    rights::record_done(
        &mut tx,
        Done {
            person_id,
            catalog_id: None,
            role_id: Some(role_id),
            target_name: &target,
            change: "revoke",
            reason: &reason,
            valid_until: None,
            account_id: Some(viewer.account.id),
            actor: viewer.name(),
        },
    )
    .await?;
    tx.commit().await?;
    audit::record(
        st,
        viewer.name(),
        "rolle_entzogen",
        &format!("{target} bei {}: {reason} · {}", person.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(sync)
}

/// At most this many people per bulk action.
const BULK_MAX: usize = 200;

/// Give or revoke a role for several people. Each person goes through the same checks
/// as otherwise; what is not possible is listed with the reason in the result, the rest is carried out.
pub async fn bulk_roles(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<BulkRoles>,
) -> ApiResult<Json<BulkResult>> {
    let mut ids = input.person_ids.clone();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Err(ApiError::invalid("Bitte mindestens eine Person wählen."));
    }
    if ids.len() > BULK_MAX {
        return Err(ApiError::invalid(format!("Höchstens {BULK_MAX} Personen auf einmal.")));
    }
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let (role_name, names): (String, Vec<(i64, String)>) = {
        let mut tx = scoped(&st.pool, viewer.account.id).await?;
        let role = role_row(&mut tx, input.role_id).await?;
        let names =
            sqlx::query_as("SELECT id, name FROM persons WHERE id = ANY ($1)").bind(&ids).fetch_all(&mut *tx).await?;
        tx.commit().await?;
        (role.name, names)
    };
    let mut result = BulkResult::default();
    for id in ids {
        let Some(name) = names.iter().find(|(pid, _)| *pid == id).map(|(_, n)| n.clone()) else {
            result.failed += 1;
            result.rows.push(BulkRow {
                person_id: id,
                person_name: format!("Person #{id}"),
                ok: false,
                detail: "nicht sichtbar".into(),
            });
            continue;
        };
        let outcome = if input.assign {
            let assign = RoleAssign {
                role_id: input.role_id,
                reason: reason.clone(),
                valid_until: input.valid_until.clone(),
                accept_conflict: false,
            };
            assign_role_one(&st, &viewer, id, &assign).await
        } else {
            remove_role_one(&st, &viewer, id, input.role_id, &ReasonInput { reason: reason.clone() }).await
        };
        match outcome {
            Ok(sync) => {
                result.done += 1;
                result.rows.push(BulkRow {
                    person_id: id,
                    person_name: name,
                    ok: true,
                    detail: rights::summary_detail(&sync),
                });
            }
            Err(err) => {
                result.failed += 1;
                result.rows.push(BulkRow { person_id: id, person_name: name, ok: false, detail: err.message.clone() });
            }
        }
    }
    let verb = if input.assign { "zugeordnet" } else { "entzogen" };
    audit::record(
        &st,
        viewer.name(),
        "rollen_massenaktion",
        &format!(
            "{}: {} {verb}, {} nicht möglich · {reason}",
            crate::rights::role_title(&role_name),
            result.done,
            result.failed
        ),
    )
    .await?;
    Ok(Json(result))
}

// ---------------------------------------------------------------- Deviations

pub async fn resolve_drift(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<DriftAction>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    #[derive(sqlx::FromRow)]
    struct Drift {
        area_id: i64,
        object: String,
        origin: String,
        kind: String,
        person_id: Option<i64>,
        catalog_id: Option<i64>,
        login: String,
        who: String,
    }
    let row: Option<Drift> = sqlx::query_as(
        "SELECT area_id, object, origin, kind, person_id, catalog_id, login, who FROM drifts WHERE id = $1 AND resolved_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let drift = row.filter(|row| viewer.level(row.area_id).can_view()).ok_or_else(ApiError::not_found)?;
    if !viewer.level(drift.area_id).can_manage() {
        return Err(ApiError::forbidden("Abweichungen klärt, wer in diesem Bereich „Verwalten“ hat."));
    }
    if drift.person_id.is_some() && drift.person_id == viewer.account.person_id {
        return Err(ApiError::forbidden("Abweichungen bei deinen eigenen Rechten klärt jemand anderes."));
    }
    let from_sync = drift.origin == "connector";
    let mut kind = "";
    let resolution = match (input.action.as_str(), from_sync, drift.kind.as_str()) {
        // Actual without target: present in the target system, adopt as a right in Pakt (counts as effective immediately).
        ("adopt", true, "extra") => {
            let (Some(person_id), Some(catalog_id)) = (drift.person_id, drift.catalog_id) else {
                return Err(ApiError::conflict(
                    "Ohne zugeordnete Person lässt sich nichts übernehmen. Bitte zuerst das Konto zuordnen.",
                ));
            };
            let person = visible_person(&mut tx, &viewer, person_id).await?;
            ensure_active(&person)?;
            let found = rights::conflicts(&mut tx, person_id, &[catalog_id]).await?;
            if !found.is_empty() {
                return Err(conflict_error(&found));
            }
            sqlx::query("INSERT INTO grant_effective (person_id, catalog_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                .bind(person_id)
                .bind(catalog_id)
                .execute(&mut *tx)
                .await?;
            let chain = vec![("Aus dem Abgleich übernommen".to_string(), format!("von {}", viewer.name()))];
            insert_direct_grant(
                &mut tx,
                NewGrant {
                    person_id,
                    catalog_id,
                    source: "aus dem Abgleich übernommen",
                    chain: &chain,
                    valid_until: None,
                    hours: None,
                    exception: false,
                    granted_by: viewer.name(),
                },
            )
            .await?;
            let title: String = sqlx::query_scalar("SELECT title FROM catalog WHERE id = $1")
                .bind(catalog_id)
                .fetch_one(&mut *tx)
                .await?;
            rights::record_done(
                &mut tx,
                Done {
                    person_id,
                    catalog_id: Some(catalog_id),
                    role_id: None,
                    target_name: &title,
                    change: "grant",
                    reason: "im Zielsystem vorhanden, aus dem Abgleich übernommen",
                    valid_until: None,
                    account_id: Some(viewer.account.id),
                    actor: viewer.name(),
                },
            )
            .await?;
            "in Pakt übernommen".to_string()
        }
        // Actual without target: have it removed in the target system.
        ("remove", true, "extra") => {
            let catalog_id =
                drift.catalog_id.ok_or_else(|| ApiError::invalid("Zu dieser Abweichung gehört kein Recht."))?;
            create_drift_task(&mut tx, &drift.who, drift.person_id, &drift.login, catalog_id, "remove").await?;
            "Entfernen beauftragt".to_string()
        }
        // Target without actual: have it carried out again.
        ("redo", true, "missing") => {
            let catalog_id =
                drift.catalog_id.ok_or_else(|| ApiError::invalid("Zu dieser Abweichung gehört kein Recht."))?;
            create_drift_task(&mut tx, &drift.who, drift.person_id, &drift.login, catalog_id, "add").await?;
            "erneute Umsetzung beauftragt".to_string()
        }
        ("exception", _, _) => {
            kind = "exception";
            "als Ausnahme behalten, wird bei der nächsten Rezertifizierung geprüft".to_string()
        }
        ("clarify", _, _) => "zur Klärung an den Owner geschickt".to_string(),
        ("adopt", false, _) => "Aufnahme in die Rolle vorgeschlagen".to_string(),
        ("remove", false, _) => "Entfernen geplant".to_string(),
        _ => return Err(ApiError::invalid("Diese Aktion passt nicht zu der Abweichung.")),
    };
    sqlx::query(
        "UPDATE drifts SET resolved_at = now(), resolved_by = $1, resolution = $2, resolution_kind = $3 WHERE id = $4",
    )
    .bind(viewer.name())
    .bind(&resolution)
    .bind(kind)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "abweichung_geklaert",
        &format!("{} ({}): {resolution}", drift.object, drift.who),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Task from the reconciliation: remains even if the target is unchanged.
async fn create_drift_task(
    conn: &mut PgConnection,
    who: &str,
    person_id: Option<i64>,
    login: &str,
    catalog_id: i64,
    change: &str,
) -> ApiResult<()> {
    let inserted = sqlx::query(
        "INSERT INTO tasks (person_id, catalog_id, change, login, person_name, person_info, title, system, tech, target, mode, group_id, origin, reason)
         SELECT $1, c.id, $2, $3, $4, COALESCE((SELECT concat_ws(' · ', NULLIF(p.personnel_no, ''), NULLIF(p.email, '')) FROM persons p WHERE p.id = $1), ''),
                c.title, c.system, c.tech, c.target,
                CASE WHEN r.mode = 'agent' AND c.target = '' THEN 'task' ELSE COALESCE(r.mode, 'task') END,
                COALESCE(c.fulfil_group_id, r.group_id), 'drift', 'aus dem Abgleich'
         FROM catalog c LEFT JOIN fulfil_routes r ON r.system = c.system WHERE c.id = $5
         ON CONFLICT DO NOTHING",
    )
    .bind(person_id)
    .bind(change)
    .bind(login)
    .bind(who)
    .bind(catalog_id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ApiError::conflict("Für dieses Recht läuft schon eine Umsetzungsaufgabe."));
    }
    Ok(())
}
