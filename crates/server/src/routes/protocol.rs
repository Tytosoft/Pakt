//! Search and export the audit log: by text, action and time range, paginated; as CSV with the
//! previous hash and the hash of each entry, so auditors can recompute the chain themselves.
//! For administrators and accounts with the extra level "Read audit log".

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use model::access::Duty;
use model::dto::{AuditPage, AuditQuery, AuditView};

use crate::auth::Viewer;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, rights};

const PAGE: i64 = 200;
const EXPORT_MAX: i64 = 100_000;

fn allowed(viewer: &Viewer) -> ApiResult<()> {
    if viewer.any_duty(Duty::Audit) {
        Ok(())
    } else {
        Err(ApiError::forbidden("Das Protokoll sehen Administratoren und wer „Protokoll lesen“ hat."))
    }
}

struct Filter {
    q: String,
    action: String,
    from: Option<String>,
    to: Option<String>,
    before: Option<i64>,
}

fn filter(query: &AuditQuery) -> ApiResult<Filter> {
    let q: String = query.q.trim().chars().filter(|c| !c.is_control()).take(100).collect();
    // For ILIKE: treat wildcards in the search text literally.
    let q = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    Ok(Filter {
        q,
        action: query.action.trim().chars().take(60).collect(),
        from: rights::parse_date(&query.from, "Von")?,
        to: rights::parse_date(&query.to, "Bis")?,
        before: query.before,
    })
}

const WHERE: &str =
    "($1 = '' OR actor ILIKE '%' || $1 || '%' OR detail ILIKE '%' || $1 || '%' OR action ILIKE '%' || $1 || '%')
      AND ($2 = '' OR action = $2)
      AND ($3::date IS NULL OR at >= ($3::date)::timestamp AT TIME ZONE $5)
      AND ($4::date IS NULL OR at < ($4::date + 1)::timestamp AT TIME ZONE $5)";

pub async fn search(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Json<AuditPage>> {
    allowed(&viewer)?;
    let f = filter(&query)?;
    let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as(&format!(
        "SELECT id, to_char(at AT TIME ZONE $5, 'DD.MM.YYYY HH24:MI:SS'), actor, action, detail FROM audit
         WHERE {WHERE} AND ($6::bigint IS NULL OR id < $6)
         ORDER BY id DESC LIMIT $7"
    ))
    .bind(&f.q)
    .bind(&f.action)
    .bind(&f.from)
    .bind(&f.to)
    .bind(&st.config.timezone)
    .bind(f.before)
    .bind(PAGE + 1)
    .fetch_all(&st.pool)
    .await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM audit WHERE {WHERE}"))
        .bind(&f.q)
        .bind(&f.action)
        .bind(&f.from)
        .bind(&f.to)
        .bind(&st.config.timezone)
        .fetch_one(&st.pool)
        .await?;
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT action FROM audit ORDER BY action").fetch_all(&st.pool).await?;
    let more = rows.len() as i64 > PAGE;
    let anchor = audit::anchor(&st)
        .await?
        .map(|(id, _, at)| format!("nach Eintrag {id} (ältere Monate am {at} gelöscht)"))
        .unwrap_or_default();
    Ok(Json(AuditPage {
        chain_ok: audit::chain_ok(&st).await?,
        entries: rows
            .into_iter()
            .take(PAGE as usize)
            .map(|(id, at, actor, action, detail)| AuditView { id, at, actor, action, detail })
            .collect(),
        total: total as u32,
        more,
        actions,
        anchor,
    }))
}

pub async fn export(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Response> {
    allowed(&viewer)?;
    let f = filter(&query)?;
    let rows: Vec<(i64, String, String, String, String, String, String)> = sqlx::query_as(&format!(
        "SELECT id, to_char(at AT TIME ZONE $5, 'YYYY-MM-DD HH24:MI:SS.US'), actor, action, detail, prev_hash, hash FROM audit
         WHERE {WHERE} ORDER BY id LIMIT $6"
    ))
    .bind(&f.q)
    .bind(&f.action)
    .bind(&f.from)
    .bind(&f.to)
    .bind(&st.config.timezone)
    .bind(EXPORT_MAX)
    .fetch_all(&st.pool)
    .await?;
    let chain = audit::chain_ok(&st).await?;
    let mut out = String::from("\u{feff}");
    out.push_str("\"Nr\";\"Zeit\";\"Wer\";\"Aktion\";\"Details\";\"Vorgänger-Hash\";\"Hash\"\r\n");
    for (id, at, actor, action, detail, prev, hash) in &rows {
        let cells =
            [id.to_string(), at.clone(), actor.clone(), action.clone(), detail.clone(), prev.clone(), hash.clone()];
        out.push_str(&cells.iter().map(|c| super::reports::cell(c)).collect::<Vec<_>>().join(";"));
        out.push_str("\r\n");
    }
    let date: String = sqlx::query_scalar("SELECT to_char(current_date, 'YYYY-MM-DD')").fetch_one(&st.pool).await?;
    let filters = [
        (!query.q.trim().is_empty()).then(|| format!("Text „{}“", query.q.trim())),
        (!f.action.is_empty()).then(|| format!("Aktion {}", f.action)),
        f.from.as_ref().map(|d| format!("ab {d}")),
        f.to.as_ref().map(|d| format!("bis {d}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    audit::record(
        &st,
        viewer.name(),
        "protokoll_exportiert",
        &format!(
            "{} Einträge als CSV{}",
            rows.len(),
            if filters.is_empty() { String::new() } else { format!(" ({filters})") }
        ),
    )
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"protokoll-{date}.csv\"")),
            (header::HeaderName::from_static("x-chain-ok"), if chain { "1".to_string() } else { "0".to_string() }),
        ],
        out,
    )
        .into_response())
}
