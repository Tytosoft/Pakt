//! Saved views and export of the displayed lists.
//!
//! A view contains only filter values. When shared (with one of the user's account groups or everyone)
//! it applies with each user's own rights. On export the UI sends exactly the rows it displays;
//! the service turns them into CSV or Excel and records the export in the audit log.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use model::dto::{ExportInput, NamedId, SavedView, SavedViewInput, SavedViewsPage, VIEW_PAGES};
use serde::Deserialize;

use super::clean_text;
use crate::auth::Viewer;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, zip};

const MAX_VIEWS: i64 = 60;
const MAX_ROWS: usize = 20_000;
const MAX_COLUMNS: usize = 40;

#[derive(Deserialize)]
pub struct ViewQuery {
    #[serde(default)]
    page: String,
}

fn check_page(page: &str) -> ApiResult<()> {
    if VIEW_PAGES.contains(&page) {
        Ok(())
    } else {
        Err(ApiError::invalid("Für diese Seite gibt es keine Ansichten."))
    }
}

pub async fn list(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ViewQuery>,
) -> ApiResult<Json<SavedViewsPage>> {
    check_page(&query.page)?;
    let me = viewer.account.id;
    let rows: Vec<(i64, String, String, serde_json::Value, String, String, i64, String)> = sqlx::query_as(
        "SELECT v.id, v.page, v.name, v.filters, v.shared, COALESCE(g.name, ''), v.account_id, a.display_name
         FROM saved_views v JOIN accounts a ON a.id = v.account_id LEFT JOIN groups g ON g.id = v.group_id
         WHERE v.page = $1 AND (v.account_id = $2 OR v.shared = 'all'
               OR v.group_id IN (SELECT group_id FROM group_members WHERE account_id = $2))
         ORDER BY v.account_id <> $2, lower(v.name)",
    )
    .bind(&query.page)
    .bind(me)
    .fetch_all(&st.pool)
    .await?;
    let groups: Vec<(i64, String)> = sqlx::query_as(
        "SELECT g.id, g.name FROM groups g JOIN group_members m ON m.group_id = g.id WHERE m.account_id = $1 ORDER BY g.name",
    )
    .bind(me)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(SavedViewsPage {
        views: rows
            .into_iter()
            .map(|(id, page, name, filters, shared, group_name, owner, by)| SavedView {
                id,
                page,
                name,
                filters: serde_json::from_value(filters).unwrap_or_default(),
                shared,
                group_name,
                own: owner == me,
                by,
            })
            .collect(),
        groups: groups.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
    }))
}

fn check_filters(filters: &BTreeMap<String, String>) -> ApiResult<()> {
    let ok = filters.len() <= 20
        && filters.iter().all(|(k, v)| {
            k.len() <= 40
                && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                && v.chars().count() <= 200
                && !v.chars().any(char::is_control)
        });
    if ok { Ok(()) } else { Err(ApiError::invalid("Die Filter dieser Ansicht sind ungültig.")) }
}

/// Create, or replace (same name).
pub async fn save(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<SavedViewInput>,
) -> ApiResult<StatusCode> {
    check_page(&input.page)?;
    check_filters(&input.filters)?;
    let name = clean_text(&input.name, "Der Name der Ansicht", 2, 60)?;
    let me = viewer.account.id;
    let group_id = match input.shared.as_str() {
        "private" | "all" => None,
        "group" => {
            let group = input.group_id.ok_or_else(|| ApiError::invalid("Bitte die Kontogruppe wählen."))?;
            let member: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM group_members WHERE group_id = $1 AND account_id = $2)",
            )
            .bind(group)
            .bind(me)
            .fetch_one(&st.pool)
            .await?;
            if !member {
                return Err(ApiError::forbidden("Teilen geht nur mit eigenen Kontogruppen."));
            }
            Some(group)
        }
        _ => return Err(ApiError::invalid("Unbekannte Freigabe.")),
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM saved_views WHERE account_id = $1")
        .bind(me)
        .fetch_one(&st.pool)
        .await?;
    if count >= MAX_VIEWS {
        return Err(ApiError::conflict(format!(
            "Es gibt schon {MAX_VIEWS} eigene Ansichten. Bitte zuerst eine löschen."
        )));
    }
    let filters = serde_json::to_value(&input.filters).map_err(|_| ApiError::internal())?;
    sqlx::query(
        "INSERT INTO saved_views (account_id, page, name, filters, shared, group_id) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (account_id, page, lower(name)) DO UPDATE
         SET name = EXCLUDED.name, filters = EXCLUDED.filters, shared = EXCLUDED.shared, group_id = EXCLUDED.group_id",
    )
    .bind(me)
    .bind(&input.page)
    .bind(&name)
    .bind(&filters)
    .bind(&input.shared)
    .bind(group_id)
    .execute(&st.pool)
    .await?;
    if input.shared != "private" {
        audit::record(
            &st,
            viewer.name(),
            "ansicht_geteilt",
            &format!(
                "„{name}“ auf {} für {}",
                input.page,
                if group_id.is_some() { "eine Kontogruppe" } else { "alle" }
            ),
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Delete own views; shared ones may also be removed by an administrator.
pub async fn delete(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let removed =
        sqlx::query("DELETE FROM saved_views WHERE id = $1 AND (account_id = $2 OR ($3 AND shared <> 'private'))")
            .bind(id)
            .bind(viewer.account.id)
            .bind(viewer.account.is_admin)
            .execute(&st.pool)
            .await?
            .rows_affected();
    if removed == 0 { Err(ApiError::not_found()) } else { Ok(StatusCode::NO_CONTENT) }
}

// ---------------------------------------------------------------- Export

fn file_name(list: &str) -> String {
    let plain: String = list
        .to_lowercase()
        .replace('ä', "ae")
        .replace('ö', "oe")
        .replace('ü', "ue")
        .replace('ß', "ss")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let plain = plain.trim_matches('-').to_string();
    if plain.is_empty() { "liste".into() } else { plain }
}

pub async fn export(State(st): State<AppState>, viewer: Viewer, Json(input): Json<ExportInput>) -> ApiResult<Response> {
    let list = clean_text(&input.list, "Der Name der Liste", 2, 60)?;
    let filters = clean_text(&input.filters, "Die Filter", 0, 300)?;
    if input.columns.is_empty() || input.columns.len() > MAX_COLUMNS || input.rows.len() > MAX_ROWS {
        return Err(ApiError::invalid("Der Export hat höchstens 40 Spalten und 20.000 Zeilen."));
    }
    let too_long = |v: &String| v.chars().count() > 5000;
    if input.columns.iter().any(too_long)
        || input.rows.iter().any(|row| row.len() != input.columns.len() || row.iter().any(too_long))
    {
        return Err(ApiError::invalid("Die Zeilen passen nicht zu den Spalten."));
    }
    let date: String = sqlx::query_scalar("SELECT to_char(current_date, 'YYYY-MM-DD')").fetch_one(&st.pool).await?;
    let name = file_name(&list);
    let (bytes, kind, ending) = match input.format.as_str() {
        "csv" => {
            let line = |cells: &[String]| {
                format!("{}\r\n", cells.iter().map(|c| super::reports::cell(c)).collect::<Vec<_>>().join(";"))
            };
            let mut out = String::from("\u{feff}");
            out.push_str(&line(&input.columns));
            for row in &input.rows {
                out.push_str(&line(row));
            }
            (out.into_bytes(), "text/csv; charset=utf-8", "csv")
        }
        "xlsx" => (
            zip::xlsx(&list, &input.columns, &input.rows),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "xlsx",
        ),
        _ => return Err(ApiError::invalid("Exportiert wird als csv oder xlsx.")),
    };
    let detail = format!(
        "{list}: {} Zeilen als {ending}{}",
        input.rows.len(),
        if filters.is_empty() { String::new() } else { format!(" ({filters})") }
    );
    audit::record(&st, viewer.name(), "liste_exportiert", &detail).await?;
    Ok((
        [
            (header::CONTENT_TYPE, kind.to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}-{date}.{ending}\"")),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_for_files() {
        assert_eq!(super::file_name("Anträge"), "antraege");
        assert_eq!(super::file_name("../../x"), "x");
        assert_eq!(super::file_name("„“"), "liste");
    }
}
