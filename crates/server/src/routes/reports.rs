//! Reports: key figures, high-risk rights, expiring fixed terms, violations of
//! segregation of duties, roles without current recertification, recertification status and a
//! CSV export of all visible rights. All only via areas the account may see.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use model::dto::{CostLine, CostReport, ReportData, ReportGrant, Risk, SodFinding, StaleRole};

use super::reviews::visible_reviews;
use crate::audit;
use crate::auth::Viewer;
use crate::db::scoped_duty;
use crate::error::ApiResult;
use crate::state::AppState;
use model::access::Duty;

/// Origin of a right for reports: role or stored source.
const SOURCE: &str =
    "COALESCE(regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), NULLIF(g.source, ''), 'direkt')";

#[derive(sqlx::FromRow)]
struct GrantLine {
    person_id: i64,
    person_name: String,
    email: String,
    area_id: i64,
    area_name: String,
    dept: String,
    function: String,
    title: String,
    system: String,
    tech: String,
    level: String,
    risk: String,
    source: String,
    valid_until: String,
    expiring: bool,
}

async fn grant_lines(conn: &mut sqlx::PgConnection, viewer: &Viewer) -> ApiResult<Vec<GrantLine>> {
    let rows: Vec<GrantLine> = sqlx::query_as(&format!(
        "SELECT p.id AS person_id, p.name AS person_name, p.email, p.area_id, a.name AS area_name, p.dept, p.function,
                c.title, c.system, c.tech, c.level, c.risk, {SOURCE} AS source,
                COALESCE(to_char(COALESCE(g.valid_until, pr.valid_until), 'DD.MM.YYYY'), '') AS valid_until,
                COALESCE(COALESCE(g.valid_until, pr.valid_until) <= current_date + 30, false) AS expiring
         FROM person_grants g
         JOIN persons p ON p.id = g.person_id
         JOIN areas a ON a.id = p.area_id
         JOIN catalog c ON c.id = g.catalog_id
         LEFT JOIN roles r ON r.id = g.role_id
         LEFT JOIN person_roles pr ON pr.person_id = g.person_id AND pr.role_id = g.role_id
         WHERE p.left_at IS NULL
         ORDER BY p.name, c.section, c.title"
    ))
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter(|row| viewer.sees_for(row.area_id, Duty::Reports)).collect())
}

fn report_grant(line: &GrantLine) -> ReportGrant {
    ReportGrant {
        person_id: line.person_id,
        person_name: line.person_name.clone(),
        area_name: line.area_name.clone(),
        title: line.title.clone(),
        risk: Risk::parse(&line.risk),
        source: line.source.clone(),
        valid_until: line.valid_until.clone(),
    }
}

pub async fn overview(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<ReportData>> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Reports, Duty::Review]).await?;
    Ok(Json(report_data(&mut tx, &viewer).await?))
}

async fn report_data(tx: &mut sqlx::PgConnection, viewer: &Viewer) -> ApiResult<ReportData> {
    let lines = grant_lines(&mut *tx, viewer).await?;
    let persons: Vec<(i64, bool)> =
        sqlx::query_as("SELECT area_id, left_at IS NULL FROM persons").fetch_all(&mut *tx).await?;
    let direct_unlimited: Vec<i64> = sqlx::query_scalar(
        "SELECT p.area_id FROM person_grants g JOIN persons p ON p.id = g.person_id
         WHERE g.role_id IS NULL AND g.valid_until IS NULL AND p.left_at IS NULL",
    )
    .fetch_all(&mut *tx)
    .await?;
    let sod: Vec<(i64, String, i64, String, String, String, String)> = sqlx::query_as(
        "SELECT DISTINCT p.id, p.name, p.area_id, a.name, ca.title, cb.title, x.reason
         FROM catalog_conflicts x
         JOIN person_grants ga ON ga.catalog_id = x.a_id
         JOIN person_grants gb ON gb.catalog_id = x.b_id AND gb.person_id = ga.person_id
         JOIN persons p ON p.id = ga.person_id
         JOIN areas a ON a.id = p.area_id
         JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         WHERE p.left_at IS NULL
         ORDER BY p.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let stale: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT r.id, r.area_id, r.name, COALESCE(o.display_name, ''), COALESCE(to_char(r.recertified_at, 'DD.MM.YYYY'), '')
         FROM roles r LEFT JOIN accounts o ON o.id = r.owner_id
         WHERE r.recertified_at IS NULL OR r.recertified_at < now() - interval '365 days'
         ORDER BY r.recertified_at NULLS FIRST, r.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let roles: Vec<i64> = sqlx::query_scalar("SELECT area_id FROM roles").fetch_all(&mut *tx).await?;
    let reviews = visible_reviews(&mut *tx, viewer).await?;
    let costs = cost_report(&mut *tx, viewer).await?;
    Ok(ReportData {
        persons: persons.iter().filter(|p| p.1 && viewer.sees_for(p.0, Duty::Reports)).count() as u32,
        grants: lines.len() as u32,
        roles: roles.iter().filter(|area| viewer.sees_for(**area, Duty::Reports)).count() as u32,
        direct_unlimited: direct_unlimited.iter().filter(|area| viewer.sees_for(**area, Duty::Reports)).count() as u32,
        high_risk: lines.iter().filter(|l| l.risk == "high").map(report_grant).collect(),
        expiring: lines.iter().filter(|l| l.expiring).map(report_grant).collect(),
        sod: sod
            .into_iter()
            .filter(|row| viewer.sees_for(row.2, Duty::Reports))
            .map(|(person_id, person_name, _, area_name, a, b, reason)| SodFinding {
                person_id,
                person_name,
                area_name,
                a,
                b,
                reason,
            })
            .collect(),
        stale_roles: stale
            .into_iter()
            .filter(|row| viewer.sees_for(row.1, Duty::Reports))
            .map(|(id, _, name, owner_name, recertified)| StaleRole { id, name, owner_name, recertified })
            .collect(),
        reviews,
        costs,
    })
}

/// Costs per month from the catalogue: once per right and person, for active people in the
/// areas the account sees for reports. Empty as long as no costs are stored.
async fn cost_report(tx: &mut sqlx::PgConnection, viewer: &Viewer) -> ApiResult<Option<CostReport>> {
    let rows: Vec<(i64, String, String, f64)> = sqlx::query_as(
        "SELECT DISTINCT ON (g.person_id, g.catalog_id) p.area_id, a.name, c.title, c.monthly_cost::float8
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN areas a ON a.id = p.area_id JOIN catalog c ON c.id = g.catalog_id
         WHERE c.monthly_cost IS NOT NULL AND p.left_at IS NULL",
    )
    .fetch_all(&mut *tx)
    .await?;
    let rows: Vec<_> = rows.into_iter().filter(|r| viewer.sees_for(r.0, Duty::Reports)).collect();
    if rows.is_empty() {
        return Ok(None);
    }
    let mut by_area: Vec<CostLine> = Vec::new();
    let mut by_item: Vec<CostLine> = Vec::new();
    for (_, area, title, cost) in &rows {
        for (list, name) in [(&mut by_area, area), (&mut by_item, title)] {
            match list.iter_mut().find(|l| &l.name == name) {
                Some(line) => {
                    line.count += 1;
                    line.monthly += cost;
                }
                None => list.push(CostLine { name: name.clone(), count: 1, monthly: *cost }),
            }
        }
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    for line in by_area.iter_mut().chain(by_item.iter_mut()) {
        line.monthly = round(line.monthly);
    }
    by_area.sort_by(|a, b| b.monthly.total_cmp(&a.monthly));
    by_item.sort_by(|a, b| b.monthly.total_cmp(&a.monthly));
    Ok(Some(CostReport { total: round(rows.iter().map(|r| r.3).sum()), by_area, by_item }))
}

/// Cell for CSV with semicolon: in quotation marks, and formulas are defused so that a
/// spreadsheet executes nothing.
pub fn cell(value: &str) -> String {
    let guarded =
        if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_string() };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

fn csv(lines: &[GrantLine]) -> String {
    let mut out = String::from("\u{feff}");
    let header = [
        "Person",
        "E-Mail",
        "Bereich",
        "Abteilung",
        "Funktion",
        "Recht",
        "System",
        "Technisch",
        "Stufe",
        "Risiko",
        "Herkunft",
        "Befristet bis",
    ];
    out.push_str(&header.iter().map(|h| cell(h)).collect::<Vec<_>>().join(";"));
    out.push_str("\r\n");
    for l in lines {
        let system = model::dto::System::parse(&l.system).label();
        let risk = Risk::parse(&l.risk).label();
        let row: [&str; 12] = [
            &l.person_name,
            &l.email,
            &l.area_name,
            &l.dept,
            &l.function,
            &l.title,
            system,
            &l.tech,
            &l.level,
            risk,
            &l.source,
            &l.valid_until,
        ];
        out.push_str(&row.iter().map(|v| cell(v)).collect::<Vec<_>>().join(";"));
        out.push_str("\r\n");
    }
    out
}

pub async fn grants_csv(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Response> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Reports, Duty::Review]).await?;
    let lines = grant_lines(&mut tx, &viewer).await?;
    drop(tx);
    let date: String = sqlx::query_scalar("SELECT to_char(current_date, 'YYYY-MM-DD')").fetch_one(&st.pool).await?;
    audit::record(&st, viewer.name(), "bericht_exportiert", &format!("Rechte als CSV, {} Zeilen", lines.len())).await?;
    let disposition = format!("attachment; filename=\"rechte-{date}.csv\"");
    Ok((
        [(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, disposition)],
        csv(&lines),
    )
        .into_response())
}

#[derive(serde::Deserialize)]
pub struct PdfQuery {
    /// Only this area (with everything below it); empty means everything visible.
    #[serde(default)]
    area: Option<i64>,
}

/// Audit report as PDF: key figures, roles, recertifications, segregation of duties, exceptions,
/// high-risk rights, open fulfilment and deviations, status of the log chain,
/// plus a field for the signature.
pub async fn audit_pdf(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<PdfQuery>,
) -> ApiResult<Response> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Reports, Duty::Review]).await?;
    // Area: must be visible; then only people in this subtree count.
    let scope: Option<(i64, String)> = match query.area {
        Some(area) if viewer.sees_for(area, Duty::Reports) => Some((
            area,
            sqlx::query_scalar("SELECT name FROM areas WHERE id = $1").bind(area).fetch_one(&mut *tx).await?,
        )),
        Some(_) => return Err(crate::error::ApiError::not_found()),
        None => None,
    };
    let subtree: Vec<i64> = match &scope {
        Some((area, _)) => {
            sqlx::query_scalar(
                "WITH RECURSIVE t AS (SELECT id FROM areas WHERE id = $1 UNION SELECT a.id FROM areas a JOIN t ON a.parent_id = t.id)
                 SELECT id FROM t",
            )
            .bind(area)
            .fetch_all(&mut *tx)
            .await?
        }
        None => sqlx::query_scalar("SELECT id FROM areas").fetch_all(&mut *tx).await?,
    };
    let in_scope = |area: i64| subtree.contains(&area) && viewer.sees_for(area, Duty::Reports);
    let data = report_data(&mut tx, &viewer).await?;
    let all_lines = grant_lines(&mut tx, &viewer).await?;
    let lines: Vec<&GrantLine> = all_lines.iter().filter(|l| in_scope(l.area_id)).collect();
    let names_in_scope: std::collections::HashSet<i64> = lines.iter().map(|l| l.person_id).collect();

    let roles: Vec<(i64, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT r.area_id, r.name, a.name, COALESCE(o.display_name, '–'),
                COALESCE(to_char(r.recertified_at, 'DD.MM.YYYY'), 'nie'),
                (SELECT COUNT(*) FROM person_roles pr WHERE pr.role_id = r.id)
         FROM roles r JOIN areas a ON a.id = r.area_id LEFT JOIN accounts o ON o.id = r.owner_id ORDER BY a.name, r.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let exceptions: Vec<(i64, String, String, String, String)> = sqlx::query_as(
        "SELECT p.area_id, p.name, c.title, g.source, COALESCE(to_char(g.valid_until, 'DD.MM.YYYY'), 'unbefristet')
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN catalog c ON c.id = g.catalog_id
         WHERE g.exception AND p.left_at IS NULL ORDER BY p.name, c.title",
    )
    .fetch_all(&mut *tx)
    .await?;
    let open: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM requests r JOIN persons p ON p.id = r.person_id WHERE r.status = 'open' AND p.area_id = ANY ($1)),
                (SELECT COUNT(*) FROM tasks t JOIN persons p ON p.id = t.person_id
                 WHERE t.status IN ('open', 'sent', 'failed') AND p.area_id = ANY ($1)),
                (SELECT COUNT(*) FROM tasks t JOIN persons p ON p.id = t.person_id
                 WHERE t.status IN ('open', 'sent', 'failed') AND t.created_at < now() - interval '7 days' AND p.area_id = ANY ($1)),
                (SELECT COUNT(*) FROM drifts d WHERE d.resolved_at IS NULL AND d.area_id = ANY ($1))",
    )
    .bind(&subtree)
    .fetch_one(&mut *tx)
    .await?;
    let stamp: String = sqlx::query_scalar("SELECT to_char(now(), 'DD.MM.YYYY HH24:MI')").fetch_one(&mut *tx).await?;
    let date: String = sqlx::query_scalar("SELECT to_char(current_date, 'YYYY-MM-DD')").fetch_one(&mut *tx).await?;
    drop(tx);
    let chain = audit::chain_ok(&st).await?;
    let entries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit").fetch_one(&st.pool).await?;

    let scope_name = scope.as_ref().map(|(_, name)| name.clone()).unwrap_or_else(|| "alle sichtbaren Bereiche".into());
    let mut doc = crate::pdf::Doc::new("Prüfbericht Berechtigungen");
    doc.title(
        "Prüfbericht Berechtigungen",
        &format!("Pakt · Stand {stamp} · Geltungsbereich: {scope_name} · erstellt von {}", viewer.name()),
    );
    doc.heading("1. Überblick");
    let high = lines.iter().filter(|l| l.risk == "high").count();
    let sod: Vec<&SodFinding> = data.sod.iter().filter(|f| names_in_scope.contains(&f.person_id)).collect();
    let reviews: Vec<&model::dto::ReviewSummary> = data.reviews.iter().filter(|r| in_scope(r.area_id)).collect();
    let overdue = reviews.iter().filter(|r| r.overdue).count();
    let kpis = vec![
        vec!["Personen mit Rechten".into(), names_in_scope.len().to_string()],
        vec!["Vergebene Rechte".into(), lines.len().to_string()],
        vec!["davon hohes Risiko".into(), high.to_string()],
        vec!["Verstöße gegen die Funktionstrennung".into(), sod.len().to_string()],
        vec!["Offene Anträge".into(), open.0.to_string()],
        vec!["Offene Umsetzungsaufgaben (davon älter als 7 Tage)".into(), format!("{} ({})", open.1, open.2)],
        vec!["Offene Abweichungen aus dem Abgleich".into(), open.3.to_string()],
        vec!["Rezertifizierungen (davon überfällig)".into(), format!("{} ({overdue})", reviews.len())],
        vec![
            "Protokoll".into(),
            format!("{entries} Einträge, Hash-Kette {}", if chain { "intakt" } else { "GEBROCHEN" }),
        ],
    ];
    doc.table(&["Kennzahl", "Wert"], &[0.7, 0.3], &kpis, "");

    doc.heading("2. Rollen");
    let role_rows: Vec<Vec<String>> = roles
        .iter()
        .filter(|r| in_scope(r.0))
        .map(|(_, name, area, owner, recert, members)| {
            vec![name.clone(), area.clone(), owner.clone(), members.to_string(), recert.clone()]
        })
        .collect();
    doc.table(
        &["Rolle", "Bereich", "Owner", "Mitglieder", "Rezertifiziert"],
        &[0.28, 0.22, 0.22, 0.12, 0.16],
        &role_rows,
        "Keine Rollen.",
    );

    doc.heading("3. Rezertifizierungen");
    let review_rows: Vec<Vec<String>> = reviews
        .iter()
        .map(|r| {
            let state = if r.closed {
                "abgeschlossen"
            } else if r.overdue {
                "überfällig"
            } else {
                "läuft"
            };
            vec![
                r.title.clone(),
                r.area_name.clone(),
                r.due.clone(),
                format!("{} von {} entschieden, {} entzogen", r.decided, r.total, r.revoked),
                state.into(),
            ]
        })
        .collect();
    doc.table(
        &["Prüfung", "Bereich", "Fällig", "Stand", "Status"],
        &[0.3, 0.18, 0.12, 0.26, 0.14],
        &review_rows,
        "Keine Rezertifizierungen.",
    );

    doc.heading("4. Funktionstrennung");
    let sod_rows: Vec<Vec<String>> = sod
        .iter()
        .map(|f| vec![f.person_name.clone(), f.area_name.clone(), format!("{} + {}", f.a, f.b), f.reason.clone()])
        .collect();
    doc.table(&["Person", "Bereich", "Rechte", "Regel"], &[0.2, 0.18, 0.34, 0.28], &sod_rows, "Keine Verstöße.");

    doc.heading("5. Bestätigte Ausnahmen");
    let exception_rows: Vec<Vec<String>> = exceptions
        .iter()
        .filter(|e| in_scope(e.0))
        .map(|(_, person, title, source, until)| vec![person.clone(), title.clone(), source.clone(), until.clone()])
        .collect();
    doc.table(
        &["Person", "Recht", "Begründung", "Befristet"],
        &[0.2, 0.3, 0.34, 0.16],
        &exception_rows,
        "Keine Ausnahmen.",
    );

    doc.heading("6. Rechte mit hohem Risiko");
    let high_rows: Vec<Vec<String>> = lines
        .iter()
        .filter(|l| l.risk == "high")
        .map(|l| {
            let until = if l.valid_until.is_empty() { "unbefristet".to_string() } else { l.valid_until.clone() };
            vec![l.person_name.clone(), l.title.clone(), l.source.clone(), until]
        })
        .collect();
    doc.table(&["Person", "Recht", "Herkunft", "Befristet"], &[0.22, 0.32, 0.3, 0.16], &high_rows, "Keine.");

    doc.heading("7. Bestätigung");
    doc.paragraph(
        "Der Bericht gibt den Stand in Pakt zum oben genannten Zeitpunkt wieder. Rechte gelten als wirksam, sobald ihre \
         Umsetzung bestätigt ist; offene Umsetzungen und Abweichungen sind oben gezählt. Das Protokoll ist nur anhängend \
         und über eine Hash-Kette gesichert.",
        true,
    );
    doc.signature(&["Geprüft von (Name, Funktion)", "Ort, Datum", "Unterschrift"]);
    let pdf = doc.finish();
    audit::record(&st, viewer.name(), "bericht_exportiert", &format!("Prüfbericht als PDF, {scope_name}")).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"pruefbericht-{date}.pdf\"")),
        ],
        pdf,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::cell;

    #[test]
    fn cells_are_quoted_and_formulas_defused() {
        assert_eq!(cell("Anna"), "\"Anna\"");
        assert_eq!(cell("Sag \"Hallo\""), "\"Sag \"\"Hallo\"\"\"");
        assert_eq!(cell("=HYPERLINK(1)"), "\"'=HYPERLINK(1)\"");
        assert_eq!(cell("-1+1"), "\"'-1+1\"");
        assert_eq!(cell("@SUM"), "\"'@SUM\"");
    }
}
