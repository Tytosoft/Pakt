//! "My tasks": everything waiting for the account, on one page. Approvals, open items in
//! recertifications, fulfilment tasks, checklist items, soon-expiring temporary rights of the
//! account's own people and due returns. Each list uses the same checks as its own page.

use axum::Json;
use axum::extract::State;
use model::access::Duty;
use model::dto::{ExpiringGrant, MyReview, MyWork, RequestStatus};

use super::equipment::{due_returns, my_items};
use super::requests::{Filter, visible_requests};
use super::reviews::may_decide;
use super::tasks;
use crate::approvals::Acting;
use crate::auth::Viewer;
use crate::db::scoped_duty;
use crate::error::ApiResult;
use crate::state::AppState;

/// How far ahead "My tasks" shows expiring rights and due returns.
const AHEAD_DAYS: i32 = 14;

pub async fn my_work(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<MyWork>> {
    let acting = Acting::load(&st.pool, &viewer).await?;
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review]).await?;

    let decide: Vec<_> = visible_requests(&mut tx, &viewer, &acting, Filter::Open)
        .await?
        .into_iter()
        .filter(|r| r.can_decide && r.status == RequestStatus::Open)
        .collect();

    // Open items of running recertifications that exactly this account may decide.
    let items: Vec<(i64, String, String, String, bool, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT v.id, v.title, a.name, to_char(v.due_date, 'DD.MM.YYYY'), v.due_date < current_date, p.area_id, i.person_id, i.reviewer_id
         FROM review_items i JOIN reviews v ON v.id = i.review_id JOIN persons p ON p.id = i.person_id JOIN areas a ON a.id = v.area_id
         WHERE v.closed_at IS NULL AND i.decision IS NULL
         ORDER BY v.due_date, v.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut reviews: Vec<MyReview> = Vec::new();
    for (id, title, area_name, due, overdue, area_id, person_id, reviewer) in items {
        if !may_decide(&viewer, area_id, person_id, reviewer) {
            continue;
        }
        match reviews.iter_mut().find(|r| r.id == id) {
            Some(review) => review.open_for_me += 1,
            None => reviews.push(MyReview { id, title, area_name, due, overdue, open_for_me: 1 }),
        }
    }

    let tasks = tasks::mine(&mut tx, &viewer).await?;
    let checklist = my_items(&mut tx, &viewer).await?;

    // Temporary rights ending soon: for managers, sponsors and whoever manages the area.
    type Row =
        (i64, String, i64, String, String, String, i32, Option<i64>, Option<i64>, Option<i64>, String, Option<i32>);
    let grants: Vec<Row> = sqlx::query_as(
        "SELECT DISTINCT ON (p.id, g.catalog_id) p.id, p.name, p.area_id, a.name, c.title, to_char(g.valid_until, 'DD.MM.YYYY'),
                (g.valid_until - current_date)::int, p.manager_id, p.sponsor_id,
                CASE WHEN g.role_id IS NULL AND g.expires_at IS NULL AND c.active
                          AND (c.max_days IS NULL OR current_date + c.max_days > g.valid_until) THEN c.id END,
                to_char(g.valid_until, 'YYYY-MM-DD'), c.max_days
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN areas a ON a.id = p.area_id JOIN catalog c ON c.id = g.catalog_id
         WHERE p.left_at IS NULL AND g.valid_until BETWEEN current_date AND current_date + $1::int
         ORDER BY p.id, g.catalog_id, g.valid_until",
    )
    .bind(AHEAD_DAYS)
    .fetch_all(&mut *tx)
    .await?;
    let me = viewer.account.person_id;
    let mut expiring: Vec<ExpiringGrant> = grants
        .into_iter()
        .filter(|g| Some(g.0) != me)
        .filter_map(
            |(
                person_id,
                person_name,
                area_id,
                area_name,
                title,
                valid_until,
                days_left,
                manager,
                sponsor,
                catalog_id,
                valid_until_iso,
                max_days,
            )| {
                let why = if me.is_some() && manager == me {
                    "Führungskraft"
                } else if me.is_some() && sponsor == me {
                    "Sponsor"
                } else if viewer.level(area_id).can_manage() {
                    "Verwalten im Bereich"
                } else {
                    return None;
                };
                // Extending means requesting: only for those with at least "Request" in the area.
                let catalog_id = catalog_id.filter(|_| viewer.level(area_id).can_request());
                Some(ExpiringGrant {
                    person_id,
                    person_name,
                    area_name,
                    title,
                    valid_until,
                    days_left,
                    why: why.into(),
                    catalog_id,
                    valid_until_iso,
                    max_days,
                })
            },
        )
        .collect();
    expiring.sort_by(|a, b| a.days_left.cmp(&b.days_left).then(a.person_name.cmp(&b.person_name)));

    let returns = due_returns(&mut tx, &viewer, AHEAD_DAYS).await?;
    tx.commit().await?;
    let admin_changes = super::changes::open_for(&st, &viewer).await?;
    let total = (decide.len()
        + reviews.iter().map(|r| r.open_for_me as usize).sum::<usize>()
        + tasks.len()
        + checklist.len()
        + expiring.len()
        + returns.len()
        + admin_changes.len()) as u32;
    Ok(Json(MyWork { decide, reviews, tasks, checklist, expiring, returns, admin_changes, total }))
}
