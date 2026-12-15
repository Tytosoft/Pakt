//! Recurring recertification: schedules per area (quarterly, half-yearly, yearly).
//! The hourly maintenance starts due reviews, assigns reviewers and notifies them.
//! Reminders before and after the due date are sent by `notify::reminders`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::access::Duty;
use model::dto::{NamedId, ReviewerMode, ScheduleInput, ScheduleView};
use sqlx::PgConnection;

use crate::auth::Viewer;
use crate::config::Config;
use crate::db::scoped_duty;
use crate::error::{ApiError, ApiResult};
use crate::routes::{clean_text, reviews};
use crate::state::AppState;
use crate::{audit, notify, rights};

fn every_text(months: i32) -> &'static str {
    match months {
        3 => "vierteljährlich",
        6 => "halbjährlich",
        _ => "jährlich",
    }
}

const MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

pub async fn list(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<ScheduleView>>> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review]).await?;
    let rows: Vec<(i64, i64, String, String, i32, String, i32, String, bool, String)> = sqlx::query_as(
        "SELECT s.id, s.area_id, a.name, s.title, s.every_months, to_char(s.next_start, 'YYYY-MM-DD'), s.days, s.reviewer, s.active,
                s.created_by_name
         FROM review_schedules s JOIN areas a ON a.id = s.area_id ORDER BY s.next_start, s.id",
    )
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .filter(|row| viewer.sees_for(row.1, Duty::Review))
            .map(|(id, area_id, area_name, title, every, next_start, days, reviewer, active, created_by)| {
                ScheduleView {
                    id,
                    area_id,
                    area_name,
                    title,
                    every_months: every as u32,
                    next_start,
                    days: days as u32,
                    reviewer: ReviewerMode::parse(&reviewer),
                    active,
                    created_by,
                    can_manage: viewer.level(area_id).can_manage(),
                }
            })
            .collect(),
    ))
}

struct Clean {
    title: String,
    next_start: String,
}

fn check(viewer: &Viewer, input: &ScheduleInput) -> ApiResult<Clean> {
    if !viewer.level(input.area_id).can_view() {
        return Err(ApiError::not_found());
    }
    if !viewer.level(input.area_id).can_manage() {
        return Err(ApiError::forbidden("Zeitpläne legt an, wer im Bereich „Verwalten“ hat."));
    }
    if ![3, 6, 12].contains(&input.every_months) {
        return Err(ApiError::invalid("Bitte vierteljährlich, halbjährlich oder jährlich wählen."));
    }
    if !(7..=90).contains(&input.days) {
        return Err(ApiError::invalid("Die Frist für die Prüfung muss zwischen 7 und 90 Tagen liegen."));
    }
    let title = clean_text(&input.title, "Der Titel", 3, 100)?;
    let next_start = rights::parse_date(&input.next_start, "Nächster Start")?
        .ok_or_else(|| ApiError::invalid("Bitte den nächsten Start angeben."))?;
    Ok(Clean { title, next_start })
}

pub async fn create(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<ScheduleInput>,
) -> ApiResult<(StatusCode, Json<NamedId>)> {
    let clean = check(&viewer, &input)?;
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review]).await?;
    let future: bool =
        sqlx::query_scalar("SELECT $1::date >= current_date").bind(&clean.next_start).fetch_one(&mut *tx).await?;
    if !future {
        return Err(ApiError::invalid("Der nächste Start kann nicht in der Vergangenheit liegen."));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO review_schedules (area_id, title, every_months, next_start, days, reviewer, active, created_by_name)
         VALUES ($1, $2, $3, $4::date, $5, $6, $7, $8) RETURNING id",
    )
    .bind(input.area_id)
    .bind(&clean.title)
    .bind(input.every_months as i32)
    .bind(&clean.next_start)
    .bind(input.days as i32)
    .bind(input.reviewer.slug())
    .bind(input.active)
    .bind(viewer.name())
    .fetch_one(&mut *tx)
    .await?;
    let area: String =
        sqlx::query_scalar("SELECT name FROM areas WHERE id = $1").bind(input.area_id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "zeitplan_angelegt",
        &format!(
            "„{}“ für {area}: {}, ab {}, {} Tage, prüft {}",
            clean.title,
            every_text(input.every_months as i32),
            clean.next_start,
            input.days,
            input.reviewer.label()
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(NamedId { id, name: clean.title })))
}

pub async fn update(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<ScheduleInput>,
) -> ApiResult<StatusCode> {
    let clean = check(&viewer, &input)?;
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review]).await?;
    let area: Option<i64> = sqlx::query_scalar("SELECT area_id FROM review_schedules WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    area.filter(|a| viewer.level(*a).can_manage()).ok_or_else(ApiError::not_found)?;
    sqlx::query(
        "UPDATE review_schedules SET area_id = $2, title = $3, every_months = $4, next_start = $5::date, days = $6, reviewer = $7, active = $8
         WHERE id = $1",
    )
    .bind(id)
    .bind(input.area_id)
    .bind(&clean.title)
    .bind(input.every_months as i32)
    .bind(&clean.next_start)
    .bind(input.days as i32)
    .bind(input.reviewer.slug())
    .bind(input.active)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let state = if input.active { "aktiv" } else { "pausiert" };
    audit::record(
        &st,
        viewer.name(),
        "zeitplan_geaendert",
        &format!(
            "„{}“: {}, nächster Start {}, {state}",
            clean.title,
            every_text(input.every_months as i32),
            clean.next_start
        ),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Review]).await?;
    let row: Option<(i64, String)> = sqlx::query_as("SELECT area_id, title FROM review_schedules WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let (_, title) = row.filter(|(area, _)| viewer.level(*area).can_manage()).ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM review_schedules WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "zeitplan_geloescht", &format!("„{title}“")).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Maintenance: start due schedules. Runs as the owner role in maintenance mode.
pub async fn start_due(conn: &mut PgConnection, config: &Config) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let due: Vec<(i64, i64, String, i32, i32, String, i32, i32, String)> = sqlx::query_as(
        "SELECT s.id, s.area_id, s.title, s.every_months, s.days, s.reviewer,
                EXTRACT(MONTH FROM current_date)::int, EXTRACT(YEAR FROM current_date)::int, a.name
         FROM review_schedules s JOIN areas a ON a.id = s.area_id
         WHERE s.active AND s.next_start <= current_date ORDER BY s.id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut entries = Vec::new();
    for (schedule, area_id, title, every, days, reviewer, month, year, area) in due {
        let mode = ReviewerMode::parse(&reviewer);
        let name = format!("{title} · {} {year}", MONTHS[(month.clamp(1, 12) - 1) as usize]);
        let (review, due_text): (i64, String) = sqlx::query_as(
            "INSERT INTO reviews (area_id, title, due_date, created_by_name, schedule_id, reviewer)
             VALUES ($1, $2, current_date + $3, 'Zeitplan', $4, $5) RETURNING id, to_char(due_date, 'DD.MM.YYYY')",
        )
        .bind(area_id)
        .bind(&name)
        .bind(days)
        .bind(schedule)
        .bind(mode.slug())
        .fetch_one(&mut *conn)
        .await?;
        let count = reviews::fill_items(&mut *conn, review, area_id, mode).await?;
        // Next date: keep advancing until it lies in the future.
        sqlx::query(
            "UPDATE review_schedules SET next_start = (
                 SELECT min(d)::date FROM generate_series(next_start::timestamp, (current_date + make_interval(months => every_months))::timestamp,
                                                      make_interval(months => every_months)) AS d
                 WHERE d > current_date)
             WHERE id = $1",
        )
        .bind(schedule)
        .execute(&mut *conn)
        .await?;
        if count == 0 {
            sqlx::query("UPDATE reviews SET closed_at = now(), closed_by_name = 'Zeitplan' WHERE id = $1")
                .bind(review)
                .execute(&mut *conn)
                .await?;
            entries.push((
                "rezertifizierung_gestartet",
                format!("„{name}“ für {area}: nichts zu prüfen, gleich abgeschlossen"),
            ));
            continue;
        }
        let to = reviews::reviewers(&mut *conn, review, area_id, false).await?;
        notify::queue(
            &mut *conn,
            &to,
            &format!("Rezertifizierung gestartet: {name}"),
            &format!("Der Zeitplan „{title}“ hat die Prüfung für {area} gestartet: {count} Einträge, fällig am {due_text}. Bitte jeden Eintrag behalten oder entziehen."),
            &notify::link(config, &format!("pruefung{review}")),
        )
        .await?;
        entries.push((
            "rezertifizierung_gestartet",
            format!(
                "„{name}“ für {area} ({}), {count} Einträge, fällig {due_text}, prüft {}",
                every_text(every),
                mode.label()
            ),
        ));
    }
    Ok(entries)
}
