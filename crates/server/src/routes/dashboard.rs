//! Dashboard: key figures, daily values and timelines for the start page.
//!
//! Everything runs on behalf of the account (row-level security for people, requests, deviations and
//! recertification) and is additionally filtered to the visible areas. Tasks and
//! directory accounts have no row-level security; they are filtered as in `tasks` and `sync`.
//! The log only appears for accounts with 'read log'.

use axum::Json;
use axum::extract::{Query, State};
use model::access::Duty;
use model::dto::{DASHBOARD_RANGES, Dashboard, DashboardQuery, LogLine, ReviewProgress, Risk, System, SystemCount};

use super::requests::{Filter, visible_requests};
use super::sync::sees_unassigned;
use crate::approvals::Acting;
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{fulfil, rights, runs};

/// If a request waits longer, it counts as overdue in the dashboard.
pub const OVERDUE_DAYS: u32 = 3;

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

struct Vars {
    days: u32,
    end: Option<String>,
    area: Option<i64>,
    system: String,
    risk: String,
}

/// Checks the variables: unknown values are errors, an area that is not visible counts as unknown.
fn variables(viewer: &Viewer, query: &DashboardQuery) -> ApiResult<Vars> {
    let days = query.days.unwrap_or(30);
    if !DASHBOARD_RANGES.contains(&days) {
        return Err(ApiError::invalid("Zeitraum: 7, 30 oder 90 Tage."));
    }
    let end = rights::parse_date(&query.end, "Ende")?;
    if let Some(area) = query.area
        && !viewer.level(area).can_view()
    {
        return Err(ApiError::not_found());
    }
    let system = query.system.trim();
    if !system.is_empty() && !System::ALL.iter().any(|s| s.slug() == system) {
        return Err(ApiError::invalid("Unbekanntes System."));
    }
    let risk = query.risk.trim();
    if !risk.is_empty() && !Risk::ALL.iter().any(|r| r.slug() == risk) {
        return Err(ApiError::invalid("Unbekanntes Risiko."));
    }
    Ok(Vars { days, end, area: query.area, system: system.into(), risk: risk.into() })
}

/// People in the visible areas (parameter `vis`), restricted to the selected area
/// with subareas (parameter `area`, empty = all).
fn persons(vis: u8, area: u8) -> String {
    format!(
        "SELECT p.id FROM persons p WHERE p.area_id = ANY (${vis}::bigint[]) AND (${area}::bigint IS NULL OR ${area} = ANY (bt_area_path(p.area_id)))"
    )
}

/// Visible tasks as in `tasks::visible`, plus area and system. Parameters from `n`:
/// visible areas, area, system, administrator, own groups.
fn task_filter(n: u8) -> String {
    let p = persons(n, n + 1);
    let (area, system, admin, groups) = (n + 1, n + 2, n + 3, n + 4);
    format!(
        "(${system} = '' OR t.system = ${system})
         AND (${area}::bigint IS NULL OR t.person_id IN ({p}))
         AND (${admin} OR t.group_id = ANY (${groups}::bigint[]) OR t.person_id IN ({p}))"
    )
}

/// Deviations in visible areas. Parameters from `n`: visible areas, area, system.
fn drift_filter(n: u8) -> String {
    let (area, system) = (n + 1, n + 2);
    format!(
        "d.area_id = ANY (${n}::bigint[]) AND (${area}::bigint IS NULL OR ${area} = ANY (bt_area_path(d.area_id))) AND (${system} = '' OR d.system = ${system})"
    )
}

/// Days from $1 to $2 as `d`.
const DAYS: &str = "generate_series($1::date, $2::date, interval '1 day') AS g, LATERAL (SELECT g::date AS d) AS x";

pub async fn dashboard(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<DashboardQuery>,
) -> ApiResult<Json<Dashboard>> {
    let v = variables(&viewer, &query)?;
    let visible: Vec<i64> = viewer.levels.iter().filter(|(_, level)| level.can_view()).map(|(id, _)| *id).collect();
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;

    // Days of the period; the end is never in the future.
    let frame: Vec<(String, String, i32, bool, String, String)> = sqlx::query_as(
        "WITH b AS (SELECT LEAST(COALESCE($1::date, current_date), current_date) AS last)
         SELECT d::date::text, to_char(d, 'DD.MM.'), EXTRACT(ISODOW FROM d)::int, (b.last = current_date),
                to_char(b.last - ($2::int - 1), 'DD.MM.') || '–' || to_char(b.last, 'DD.MM.YYYY'), to_char(now(), 'HH24:MI:SS')
         FROM b, generate_series(b.last - ($2::int - 1), b.last, interval '1 day') AS d ORDER BY d",
    )
    .bind(&v.end)
    .bind(v.days as i32)
    .fetch_all(&mut *tx)
    .await?;
    let first = frame.first().map(|f| f.0.clone()).unwrap_or_default();
    let last = frame.last().map(|f| f.0.clone()).unwrap_or_default();

    let request_days: Vec<(i32, i32, i32)> = sqlx::query_as(&format!(
        "WITH rq AS (
            SELECT r.created_at, r.decided_at, r.status FROM requests r LEFT JOIN catalog c ON c.id = r.catalog_id
            WHERE r.person_id IN ({p})
              AND ($5 = '' OR c.system = $5)
              AND ($6 = '' OR COALESCE(c.risk, bt_role_risk(r.role_id), 'low') = $6))
         SELECT
            (SELECT COUNT(*) FROM rq WHERE rq.created_at >= d::timestamp AND rq.created_at < (d + 1)::timestamp)::int,
            (SELECT COUNT(*) FROM rq WHERE rq.status IN ('approved', 'rejected') AND rq.decided_at >= d::timestamp AND rq.decided_at < (d + 1)::timestamp)::int,
            (SELECT COUNT(*) FROM rq WHERE rq.created_at < (d + 1)::timestamp
                AND (rq.status = 'open' OR (rq.decided_at IS NOT NULL AND rq.decided_at >= (d + 1)::timestamp)))::int
         FROM {DAYS} ORDER BY d",
        p = persons(3, 4)
    ))
    .bind(&first)
    .bind(&last)
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .bind(&v.risk)
    .fetch_all(&mut *tx)
    .await?;

    let groups = fulfil::my_groups(&mut tx, viewer.account.id).await?;
    let task_days: Vec<(i32,)> = sqlx::query_as(&format!(
        "SELECT (SELECT COUNT(*) FROM tasks t WHERE {f}
            AND t.created_at < (d + 1)::timestamp
            AND (t.status IN ('open', 'sent')
                 OR (t.done_at IS NOT NULL AND t.done_at >= (d + 1)::timestamp)
                 OR (t.status IN ('failed', 'cancelled') AND t.updated_at >= (d + 1)::timestamp)))::int
         FROM {DAYS} ORDER BY d",
        f = task_filter(3)
    ))
    .bind(&first)
    .bind(&last)
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .bind(viewer.account.is_admin)
    .bind(&groups)
    .fetch_all(&mut *tx)
    .await?;
    let task_modes: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT t.mode, COUNT(*) FROM tasks t WHERE {} AND t.status IN ('open', 'sent') GROUP BY t.mode ORDER BY COUNT(*) DESC, t.mode",
        task_filter(1)
    ))
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .bind(viewer.account.is_admin)
    .bind(&groups)
    .fetch_all(&mut *tx)
    .await?;

    let drift_days: Vec<(i32,)> = sqlx::query_as(&format!(
        "SELECT (SELECT COUNT(*) FROM drifts d WHERE {}
            AND d.found_at < (x.d + 1)::timestamp AND (d.resolved_at IS NULL OR d.resolved_at >= (x.d + 1)::timestamp))::int
         FROM {DAYS} ORDER BY x.d",
        drift_filter(3)
    ))
    .bind(&first)
    .bind(&last)
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .fetch_all(&mut *tx)
    .await?;
    let (drifts, drifts_new): (i64, i64) = sqlx::query_as(&format!(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE d.found_at > now() - interval '24 hours') FROM drifts d WHERE {} AND d.resolved_at IS NULL",
        drift_filter(1)
    ))
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .fetch_one(&mut *tx)
    .await?;
    let by_system: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT d.system, COUNT(*) FROM drifts d WHERE {} AND d.resolved_at IS NULL GROUP BY d.system ORDER BY COUNT(*) DESC, d.system",
        drift_filter(1)
    ))
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .fetch_all(&mut *tx)
    .await?;
    let mut drift_systems: Vec<SystemCount> = Vec::new();
    for (slug, count) in by_system {
        let system = System::parse(&slug);
        match drift_systems.iter_mut().find(|s| s.system == system) {
            Some(entry) => entry.count += count as u32,
            None => drift_systems.push(SystemCount { system, count: count as u32 }),
        }
    }
    drift_systems.sort_by_key(|s| std::cmp::Reverse(s.count));

    // Orphaned accounts: active after exit or during the dormancy period, plus (for those allowed to see it) without a person.
    let all = sees_unassigned(&mut tx, &viewer).await?;
    let orphan_rows: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT d.system, COUNT(*) FROM directory_accounts d LEFT JOIN persons p ON p.id = d.person_id
         WHERE d.enabled AND ($3 = '' OR d.system = $3)
           AND ((p.id IS NOT NULL AND p.id IN ({})
                 AND (p.left_at IS NOT NULL OR (p.suspended_from <= current_date AND (p.suspended_until IS NULL OR p.suspended_until >= current_date))))
             OR ($4 AND $2::bigint IS NULL AND d.person_id IS NULL AND d.match = ''))
         GROUP BY d.system ORDER BY d.system",
        persons(1, 2)
    ))
    .bind(&visible)
    .bind(v.area)
    .bind(&v.system)
    .bind(all)
    .fetch_all(&mut *tx)
    .await?;
    let orphans_total: i64 = orphan_rows.iter().map(|r| r.1).sum();
    let orphans_detail =
        orphan_rows.iter().map(|(s, n)| format!("{} {n}", System::parse(s).label())).collect::<Vec<_>>().join(" · ");

    // Running recertifications in visible areas; the entries are filtered by row-level security.
    let reviews: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(
        "SELECT r.id, r.title, to_char(r.due_date, 'DD.MM.'),
                COUNT(i.id) FILTER (WHERE i.decision IS NOT NULL), COUNT(i.id)
         FROM reviews r JOIN review_items i ON i.review_id = r.id JOIN persons p ON p.id = i.person_id
         WHERE r.closed_at IS NULL AND r.area_id = ANY ($1::bigint[]) AND ($2::bigint IS NULL OR $2 = ANY (bt_area_path(p.area_id)))
         GROUP BY r.id ORDER BY r.due_date, r.id",
    )
    .bind(&visible)
    .bind(v.area)
    .fetch_all(&mut *tx)
    .await?;
    let review = reviews.first().map(|(id, title, due, _, _)| ReviewProgress {
        title: title.clone(),
        count: reviews.len() as u32,
        done: reviews.iter().map(|r| r.3 as u32).sum(),
        total: reviews.iter().map(|r| r.4 as u32).sum(),
        due: due.clone(),
        review_id: *id,
    });

    // Open requests by the variables.
    let in_area: Vec<i64> = sqlx::query_scalar(&persons(1, 2)).bind(&visible).bind(v.area).fetch_all(&mut *tx).await?;
    let requests: Vec<_> = visible_requests(&mut tx, &viewer, &acting, Filter::Open)
        .await?
        .into_iter()
        .filter(|r| v.area.is_none() || in_area.contains(&r.person_id))
        .filter(|r| v.system.is_empty() || (r.role_id.is_none() && r.system.slug() == v.system))
        .filter(|r| v.risk.is_empty() || r.risk.slug() == v.risk)
        .collect();
    let overdue: Vec<_> = requests.iter().filter(|r| r.waiting_days > OVERDUE_DAYS).collect();
    let overdue_first = overdue.iter().max_by_key(|r| r.waiting_days).map(|r| r.id);
    let overdue_count = overdue.len() as u32;

    let (lanes, lane_axis) = runs::lanes(&mut tx).await?;
    let log_audit = viewer.any_duty(Duty::Audit);
    let log = events(&mut tx, log_audit).await?;
    tx.commit().await?;

    let mode_label = |mode: &str, n: i64| match mode {
        "ticket" => format!("{n} {}", if n == 1 { "Ticket" } else { "Tickets" }),
        "agent" => format!("{n} Agent"),
        _ => format!("{n} Hand"),
    };
    Ok(Json(Dashboard {
        days: v.days,
        end: last,
        is_today: frame.first().is_some_and(|f| f.3),
        range_label: frame.first().map(|f| f.4.clone()).unwrap_or_default(),
        updated: frame.first().map(|f| f.5.clone()).unwrap_or_default(),
        labels: frame.iter().map(|f| f.1.clone()).collect(),
        weekdays: frame.iter().map(|f| WEEKDAYS[(f.2.clamp(1, 7) - 1) as usize].to_string()).collect(),
        weekend: frame.iter().map(|f| f.2 >= 6).collect(),
        requested: request_days.iter().map(|r| r.0 as u32).collect(),
        decided: request_days.iter().map(|r| r.1 as u32).collect(),
        open_series: request_days.iter().map(|r| r.2 as u32).collect(),
        task_series: task_days.iter().map(|r| r.0 as u32).collect(),
        drift_series: drift_days.iter().map(|r| r.0 as u32).collect(),
        open_mine: requests.iter().filter(|r| r.can_decide).count() as u32,
        overdue: overdue_count,
        overdue_first,
        requests,
        tasks_open: task_modes.iter().map(|m| m.1 as u32).sum(),
        tasks_detail: task_modes.iter().map(|(mode, n)| mode_label(mode, *n)).collect::<Vec<_>>().join(" · "),
        drifts: drifts as u32,
        drifts_new: drifts_new as u32,
        orphans: (all || !visible.is_empty()).then_some(orphans_total as u32),
        orphans_detail,
        review,
        drift_systems,
        lanes,
        lane_axis,
        log,
        log_audit,
    }))
}

/// The latest entries: log (if allowed) and warnings or errors of the runs (24 hours).
async fn events(conn: &mut sqlx::PgConnection, audit: bool) -> ApiResult<Vec<LogLine>> {
    const WHEN: &str =
        "CASE WHEN at::date = current_date THEN to_char(at, 'HH24:MI:SS') ELSE to_char(at, 'DD.MM. HH24:MI') END";
    let mut lines: Vec<(i64, LogLine)> = Vec::new();
    if audit {
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(&format!(
            "SELECT extract(epoch FROM at)::bigint, {WHEN}, actor, action, detail FROM audit ORDER BY id DESC LIMIT 14"
        ))
        .fetch_all(&mut *conn)
        .await?;
        lines.extend(rows.into_iter().map(|(epoch, at, actor, action, detail)| {
            let text: String = format!("{action} · {detail}").chars().take(240).collect();
            (epoch, LogLine { at, level: "audit".into(), actor, text })
        }));
    }
    let runs: Vec<(i64, String, String, String, String, String)> = sqlx::query_as(&format!(
        "SELECT extract(epoch FROM at)::bigint, {WHEN}, system, source, state, detail FROM connector_runs
         WHERE state <> 'ok' AND at > now() - interval '24 hours' ORDER BY at DESC LIMIT 14"
    ))
    .fetch_all(&mut *conn)
    .await?;
    lines.extend(runs.into_iter().map(|(epoch, at, system, source, state, detail)| {
        let text: String = format!("{} · {detail}", runs::system_label(&system)).chars().take(240).collect();
        (epoch, LogLine { at, level: state, actor: source, text })
    }));
    lines.sort_by_key(|l| std::cmp::Reverse(l.0));
    Ok(lines.into_iter().take(14).map(|(_, line)| line).collect())
}
