//! Preview and apply HR imports from delimited files. Match people by personnel number.
//! Create or update matching records and report missing people without deleting them.
//! The header must include personnel number, name, area, department, job function
//! and start date. Identify managers and sponsors by number or name.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use model::dto::{ImportRequest, ImportResult, ImportRow, PersonKind};
use sqlx::PgConnection;

use super::data::{check_external_end, check_self_as_manager, check_sponsor};
use super::{clean_text, initials};
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, rights};

/// Splits CSV into rows and fields; quotes with doubled quotes inside.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let delimiter = [';', '\t', ','].into_iter().max_by_key(|d| first.matches(*d).count()).unwrap_or(';');
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if field.is_empty() => quoted = true,
            (c, false) if c == delimiter => row.push(std::mem::take(&mut field)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut field));
                if row.iter().any(|f| !f.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            (c, _) => field.push(c),
        }
    }
    row.push(field);
    if row.iter().any(|f| !f.trim().is_empty()) {
        rows.push(row);
    }
    rows
}

fn column(header: &str) -> Option<&'static str> {
    let key: String = header.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    Some(match key.as_str() {
        "personalnummer" | "persnr" | "personalnr" | "nr" | "personnelno" => "no",
        "name" | "vollername" => "name",
        "email" | "mail" | "emailadresse" => "email",
        "bereich" | "area" | "organisation" => "area",
        "abteilung" | "dept" | "department" => "dept",
        "funktion" | "function" | "position" | "stelle" => "function",
        "führungskraft" | "fuehrungskraft" | "vorgesetzte" | "vorgesetzter" | "manager" => "manager",
        "eintritt" | "eintrittsdatum" | "entry" => "entry",
        "austritt" | "austrittsdatum" | "vertragsende" | "exit" => "exit",
        "kostenstelle" | "costcenter" => "cost",
        "standort" | "location" | "ort" => "location",
        "vertragsart" | "contract" | "vertrag" => "contract",
        "art" | "typ" | "personenart" | "kind" => "kind",
        "sponsor" | "verantwortlich" => "sponsor",
        _ => return None,
    })
}

/// `DD.MM.YYYY` or `YYYY-MM-DD` as `YYYY-MM-DD`.
fn date(value: &str, label: &str) -> ApiResult<Option<String>> {
    let value = value.trim();
    if let Some((d, rest)) = value.split_once('.')
        && let Some((m, y)) = rest.split_once('.')
    {
        return rights::parse_date(&format!("{y:0>4}-{m:0>2}-{d:0>2}"), label);
    }
    rights::parse_date(value, label)
}

fn kind(value: &str) -> ApiResult<PersonKind> {
    let key = value.trim().to_lowercase();
    Ok(match key.as_str() {
        "" | "mitarbeitende" | "mitarbeiter" | "mitarbeiterin" | "intern" | "angestellt" | "employee" => {
            PersonKind::Employee
        }
        "extern" | "externe" | "dienstleister" | "external" => PersonKind::External,
        "technisch" | "technisches konto" | "dienstkonto" | "technical" => PersonKind::Technical,
        _ => {
            return Err(ApiError::invalid(format!("Unbekannte Art „{value}“ (Mitarbeitende, Extern oder Technisch).")));
        }
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Record {
    no: String,
    name: String,
    email: String,
    area_id: i64,
    dept: String,
    function: String,
    entry: String,
    exit: Option<String>,
    cost: String,
    location: String,
    contract: String,
    kind: PersonKind,
    manager_ref: String,
    sponsor_ref: String,
}

#[derive(sqlx::FromRow, Clone)]
struct Existing {
    id: i64,
    personnel_no: String,
    name: String,
    email: String,
    area_id: i64,
    dept: String,
    function: String,
    entry: String,
    exit: Option<String>,
    cost_center: String,
    location: String,
    contract: String,
    kind: String,
    left: bool,
}

/// Where a manager or sponsor reference points: a personnel number (from the file or the stock) or a
/// stock person found by name.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    No(String),
    Id(i64),
}

#[derive(Debug, PartialEq)]
struct Found {
    target: Target,
    /// Id of the person if it already exists.
    id: Option<i64>,
    kind: PersonKind,
    left: bool,
}

/// Reference to a manager or sponsor: personnel number from the file or the stock, otherwise a unique name.
fn resolve(
    reference: &str,
    file_kinds: &HashMap<String, PersonKind>,
    by_no: &HashMap<String, Existing>,
    existing: &[Existing],
) -> ApiResult<Option<Found>> {
    if reference.is_empty() {
        return Ok(None);
    }
    let key = reference.to_lowercase();
    if let Some(kind) = file_kinds.get(&key) {
        return Ok(Some(Found {
            target: Target::No(key.clone()),
            id: by_no.get(&key).map(|p| p.id),
            kind: *kind,
            left: false,
        }));
    }
    if let Some(p) = by_no.get(&key) {
        return Ok(Some(Found {
            target: Target::No(key),
            id: Some(p.id),
            kind: PersonKind::parse(&p.kind),
            left: p.left,
        }));
    }
    let mut matches = existing.iter().filter(|p| !p.left && p.name.to_lowercase() == key);
    match (matches.next(), matches.next()) {
        (None, _) => Ok(None),
        (Some(p), None) => {
            Ok(Some(Found { target: Target::Id(p.id), id: Some(p.id), kind: PersonKind::parse(&p.kind), left: false }))
        }
        (Some(_), Some(_)) => Err(ApiError::invalid(format!(
            "„{reference}“ passt auf mehrere Personen; bitte die Personalnummer angeben."
        ))),
    }
}

#[derive(Clone, Debug, Default)]
struct Links {
    manager: Option<Target>,
    sponsor: Option<Target>,
}

/// Manager and sponsor of a row, following the same rules as when creating and editing by hand.
async fn check_links(
    conn: &mut PgConnection,
    viewer: &Viewer,
    record: &Record,
    current: Option<&Existing>,
    file_kinds: &HashMap<String, PersonKind>,
    by_no: &HashMap<String, Existing>,
    existing: &[Existing],
) -> ApiResult<Links> {
    let own_id = current.map(|c| c.id);
    let manager = resolve(&record.manager_ref, file_kinds, by_no, existing)?;
    if let Some(m) = &manager {
        if m.target == Target::No(record.no.to_lowercase()) || (m.id.is_some() && m.id == own_id) {
            return Err(ApiError::invalid("Niemand ist die eigene Führungskraft."));
        }
        check_self_as_manager(conn, viewer, record.area_id, own_id, m.id).await?;
    }
    let sponsor = if record.kind == PersonKind::Employee {
        None
    } else {
        let sponsor = resolve(&record.sponsor_ref, file_kinds, by_no, existing)?
            .ok_or_else(|| ApiError::invalid(format!("Sponsor „{}“ gibt es nicht.", record.sponsor_ref)))?;
        check_sponsor(sponsor.kind, sponsor.left)?;
        Some(sponsor.target)
    };
    Ok(Links { manager: manager.map(|m| m.target), sponsor })
}

pub async fn import(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<ImportRequest>,
) -> ApiResult<Json<ImportResult>> {
    if input.csv.len() > 2_000_000 {
        return Err(ApiError::invalid("Die Datei ist zu groß (höchstens 2 MB)."));
    }
    let rows = parse_csv(&input.csv);
    if rows.len() < 2 {
        return Err(ApiError::invalid("Die Datei braucht eine Kopfzeile und mindestens eine Person."));
    }
    if rows.len() > 5001 {
        return Err(ApiError::invalid("Höchstens 5000 Personen je Import."));
    }
    let header: Vec<Option<&str>> = rows[0].iter().map(|h| column(h)).collect();
    for required in ["no", "name", "area", "dept", "function", "entry"] {
        if !header.contains(&Some(required)) {
            let label = match required {
                "no" => "Personalnummer",
                "name" => "Name",
                "area" => "Bereich",
                "dept" => "Abteilung",
                "function" => "Funktion",
                _ => "Eintritt",
            };
            return Err(ApiError::invalid(format!("Die Spalte „{label}“ fehlt in der Kopfzeile.")));
        }
    }

    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let areas: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM areas").fetch_all(&mut *tx).await?;
    let mut area_by_name: HashMap<String, Vec<i64>> = HashMap::new();
    for (id, name) in &areas {
        if viewer.level(*id).can_request() {
            area_by_name.entry(name.to_lowercase()).or_default().push(*id);
        }
    }
    let existing: Vec<Existing> = sqlx::query_as(
        "SELECT id, personnel_no, name, email, area_id, dept, function, to_char(entry_date, 'YYYY-MM-DD') AS entry,
                to_char(exit_date, 'YYYY-MM-DD') AS exit, cost_center, location, contract, kind,
                left_at IS NOT NULL AS left
         FROM persons",
    )
    .fetch_all(&mut *tx)
    .await?;
    let existing: Vec<Existing> = existing.into_iter().filter(|p| viewer.level(p.area_id).can_view()).collect();
    let by_no: HashMap<String, Existing> = existing
        .iter()
        .filter(|p| !p.personnel_no.is_empty())
        .map(|p| (p.personnel_no.to_lowercase(), p.clone()))
        .collect();

    // First pass: check every row.
    let mut out: Vec<ImportRow> = Vec::new();
    let mut records: Vec<(u32, Record, Option<Existing>)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (index, fields) in rows.iter().enumerate().skip(1) {
        let line = index as u32 + 1;
        let get = |key: &str| {
            header
                .iter()
                .position(|h| *h == Some(key))
                .and_then(|i| fields.get(i))
                .map(|v| v.trim().to_string())
                .unwrap_or_default()
        };
        let no = get("no");
        let name = get("name");
        let result: ApiResult<Record> = (|| {
            if no.is_empty() {
                return Err(ApiError::invalid("Personalnummer fehlt."));
            }
            if seen.contains(&no.to_lowercase()) {
                return Err(ApiError::invalid("Personalnummer steht mehrfach in der Datei."));
            }
            let area_name = get("area");
            let area_id = match area_by_name.get(&area_name.to_lowercase()).map(|ids| ids.as_slice()) {
                Some([id]) => *id,
                Some(_) => return Err(ApiError::invalid(format!("Bereich „{area_name}“ ist nicht eindeutig."))),
                None => {
                    return Err(ApiError::invalid(format!(
                        "Bereich „{area_name}“ gibt es nicht oder du darfst dort nicht anfragen."
                    )));
                }
            };
            let kind = kind(&get("kind"))?;
            let email = get("email").to_lowercase();
            if (kind != PersonKind::Technical || !email.is_empty())
                && !(email.contains('@') && email.split('@').nth(1).is_some_and(|d| d.contains('.')))
            {
                return Err(ApiError::invalid("E-Mail-Adresse fehlt oder sieht nicht gültig aus."));
            }
            let exit = date(&get("exit"), "Austritt")?;
            if kind == PersonKind::External && exit.is_none() {
                return Err(ApiError::invalid("Externe brauchen ein Austritts- bzw. Vertragsende."));
            }
            let sponsor_ref = get("sponsor");
            if kind != PersonKind::Employee && sponsor_ref.is_empty() {
                return Err(ApiError::invalid("Externe und technische Konten brauchen einen Sponsor."));
            }
            Ok(Record {
                no: clean_text(&no, "Personalnummer", 1, 40)?,
                name: clean_text(&name, "Name", 2, 120)?,
                email,
                area_id,
                dept: clean_text(&get("dept"), "Abteilung", 1, 80)?,
                function: clean_text(&get("function"), "Funktion", 1, 80)?,
                entry: date(&get("entry"), "Eintritt")?.ok_or_else(|| ApiError::invalid("Eintritt fehlt."))?,
                exit,
                cost: clean_text(&get("cost"), "Kostenstelle", 0, 80)?,
                location: clean_text(&get("location"), "Standort", 0, 80)?,
                contract: clean_text(&get("contract"), "Vertragsart", 0, 80)?,
                kind,
                manager_ref: get("manager"),
                sponsor_ref,
            })
        })();
        match result {
            Err(err) => {
                out.push(ImportRow { line, personnel_no: no, name, action: "Fehler".into(), detail: err.message })
            }
            Ok(record) => {
                seen.push(record.no.to_lowercase());
                let current = by_no.get(&record.no.to_lowercase()).cloned();
                if let Some(current) = &current {
                    if current.left {
                        out.push(ImportRow {
                            line,
                            personnel_no: no,
                            name,
                            action: "Fehler".into(),
                            detail: "Person ist ausgetreten.".into(),
                        });
                        continue;
                    }
                    if viewer.account.person_id == Some(current.id) {
                        out.push(ImportRow {
                            line,
                            personnel_no: no,
                            name,
                            action: "Fehler".into(),
                            detail: "Deine eigenen Stammdaten ändert jemand anderes (Vier-Augen-Prinzip).".into(),
                        });
                        continue;
                    }
                    if !viewer.level(current.area_id).can_request() {
                        out.push(ImportRow {
                            line,
                            personnel_no: no,
                            name,
                            action: "Fehler".into(),
                            detail: "Im bisherigen Bereich fehlt dir „Anfragen“.".into(),
                        });
                        continue;
                    }
                }
                // Same end-date rule as for externals entered by hand, whenever the end date is set or changed.
                if record.kind == PersonKind::External
                    && current.as_ref().is_none_or(|c| c.exit != record.exit || c.kind != PersonKind::External.slug())
                    && let Err(err) = check_external_end(&mut tx, record.exit.as_deref().unwrap_or_default()).await
                {
                    out.push(ImportRow { line, personnel_no: no, name, action: "Fehler".into(), detail: err.message });
                    continue;
                }
                records.push((line, record, current));
            }
        }
    }

    // Check manager and sponsor references. A row dropped here may be the target of another row,
    // so repeat until no further row drops out.
    let mut records: Vec<(u32, Record, Option<Existing>, Links)> =
        records.into_iter().map(|(line, record, current)| (line, record, current, Links::default())).collect();
    loop {
        let file_kinds: HashMap<String, PersonKind> =
            records.iter().map(|(_, r, _, _)| (r.no.to_lowercase(), r.kind)).collect();
        let mut kept = Vec::with_capacity(records.len());
        for (line, record, current, _) in std::mem::take(&mut records) {
            match check_links(&mut tx, &viewer, &record, current.as_ref(), &file_kinds, &by_no, &existing).await {
                Ok(links) => kept.push((line, record, current, links)),
                Err(err) => out.push(ImportRow {
                    line,
                    personnel_no: record.no.clone(),
                    name: record.name.clone(),
                    action: "Fehler".into(),
                    detail: err.message,
                }),
            }
        }
        let dropped = kept.len() < file_kinds.len();
        records = kept;
        if !dropped {
            break;
        }
    }
    let mut ids: HashMap<String, i64> = by_no.iter().map(|(no, p)| (no.clone(), p.id)).collect();

    let mut created = 0u32;
    let mut updated = 0u32;
    let mut unchanged = 0u32;
    let mut touched: Vec<i64> = Vec::new();
    let area_name = |id: i64| areas.iter().find(|(a, _)| *a == id).map(|(_, n)| n.clone()).unwrap_or_default();
    for (line, record, current, _) in &records {
        let (action, detail) = match current {
            None => {
                created += 1;
                (
                    "neu",
                    format!(
                        "{} · {} · {} · Eintritt {}",
                        area_name(record.area_id),
                        record.dept,
                        record.function,
                        record.entry
                    ),
                )
            }
            Some(p) => {
                let mut changes = Vec::new();
                for (label, old, new) in [
                    ("Name", p.name.as_str(), record.name.as_str()),
                    ("E-Mail", p.email.as_str(), record.email.as_str()),
                    ("Abteilung", p.dept.as_str(), record.dept.as_str()),
                    ("Funktion", p.function.as_str(), record.function.as_str()),
                    ("Eintritt", p.entry.as_str(), record.entry.as_str()),
                    ("Kostenstelle", p.cost_center.as_str(), record.cost.as_str()),
                    ("Standort", p.location.as_str(), record.location.as_str()),
                    ("Vertragsart", p.contract.as_str(), record.contract.as_str()),
                    ("Art", p.kind.as_str(), record.kind.slug()),
                ] {
                    if old != new {
                        changes.push(format!(
                            "{label}: {} → {}",
                            if old.is_empty() { "–" } else { old },
                            if new.is_empty() { "–" } else { new }
                        ));
                    }
                }
                if p.area_id != record.area_id {
                    changes.push(format!("Bereich: {} → {}", area_name(p.area_id), area_name(record.area_id)));
                }
                if p.exit != record.exit {
                    changes.push(format!(
                        "Austritt: {} → {}",
                        p.exit.as_deref().unwrap_or("–"),
                        record.exit.as_deref().unwrap_or("–")
                    ));
                }
                if changes.is_empty() {
                    unchanged += 1;
                    ("unverändert", String::new())
                } else {
                    updated += 1;
                    ("geändert", changes.join(", "))
                }
            }
        };
        out.push(ImportRow {
            line: *line,
            personnel_no: record.no.clone(),
            name: record.name.clone(),
            action: action.into(),
            detail,
        });
    }
    let errors = out.iter().filter(|r| r.action == "Fehler").count() as u32;
    let missing: Vec<&Existing> = existing
        .iter()
        .filter(|p| !p.left && !p.personnel_no.is_empty() && viewer.level(p.area_id).can_request())
        .filter(|p| !seen.contains(&p.personnel_no.to_lowercase()))
        .take(50)
        .collect();
    for p in missing {
        out.push(ImportRow {
            line: 0,
            personnel_no: p.personnel_no.clone(),
            name: p.name.clone(),
            action: "fehlt in Datei".into(),
            detail: "nichts geändert; ein Austritt wird nur über das Austrittsdatum gesetzt".into(),
        });
    }

    if !input.apply {
        out.sort_by_key(|r| (r.line == 0, r.line));
        return Ok(Json(ImportResult { applied: false, created, updated, unchanged, errors, rows: out }));
    }

    // Apply: create and update, then set references, then reconcile roles.
    for (line, record, current, _) in &records {
        let mut savepoint = sqlx::Acquire::begin(&mut tx).await?;
        let result = match current {
            None => {
                sqlx::query_scalar::<_, i64>(
                    "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, exit_date,
                                          kind, personnel_no, cost_center, location, contract)
                     VALUES ($1, $2, $3, $4, $5, $6, '', 'active', $7::date, $8::date, $9, $10, $11, $12, $13) RETURNING id",
                )
                .bind(record.area_id)
                .bind(&record.name)
                .bind(initials(&record.name))
                .bind(&record.email)
                .bind(&record.dept)
                .bind(&record.function)
                .bind(&record.entry)
                .bind(record.exit.as_deref())
                .bind(record.kind.slug())
                .bind(&record.no)
                .bind(&record.cost)
                .bind(&record.location)
                .bind(&record.contract)
                .fetch_one(&mut *savepoint)
                .await
            }
            Some(p) => {
                sqlx::query_scalar::<_, i64>(
                    "UPDATE persons SET area_id = $1, name = $2, initials = $3, email = $4, dept = $5, function = $6,
                            entry_date = $7::date, exit_date = $8::date, kind = $9, cost_center = $10, location = $11, contract = $12
                     WHERE id = $13 RETURNING id",
                )
                .bind(record.area_id)
                .bind(&record.name)
                .bind(initials(&record.name))
                .bind(&record.email)
                .bind(&record.dept)
                .bind(&record.function)
                .bind(&record.entry)
                .bind(record.exit.as_deref())
                .bind(record.kind.slug())
                .bind(&record.cost)
                .bind(&record.location)
                .bind(&record.contract)
                .bind(p.id)
                .fetch_one(&mut *savepoint)
                .await
            }
        };
        match result {
            Ok(id) => {
                savepoint.commit().await?;
                ids.insert(record.no.to_lowercase(), id);
                touched.push(id);
            }
            Err(err) => {
                savepoint.rollback().await?;
                let detail = match &err {
                    sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => {
                        "Die Personalnummer gehört zu einer Person außerhalb deiner Bereiche.".to_string()
                    }
                    _ => {
                        tracing::warn!("Import row {line}: {err}");
                        "Konnte nicht gespeichert werden.".to_string()
                    }
                };
                if let Some(row) = out.iter_mut().find(|r| r.line == *line) {
                    row.action = "Fehler".into();
                    row.detail = detail;
                }
            }
        }
    }
    let id_of = |target: &Target| match target {
        Target::No(no) => ids.get(no).copied(),
        Target::Id(id) => Some(*id),
    };
    for (_, record, _, links) in &records {
        let Some(id) = ids.get(&record.no.to_lowercase()).copied() else { continue };
        if !touched.contains(&id) {
            continue;
        }
        let manager_id = links.manager.as_ref().and_then(id_of).filter(|m| *m != id);
        let sponsor_id = links.sponsor.as_ref().and_then(id_of).filter(|s| *s != id);
        let manager_text = if manager_id.is_none() { record.manager_ref.clone() } else { String::new() };
        sqlx::query(
            "UPDATE persons SET manager_id = $1, sponsor_id = $2,
                    manager = COALESCE((SELECT m.name FROM persons m WHERE m.id = $1), $3)
             WHERE id = $4",
        )
        .bind(manager_id)
        .bind(sponsor_id.filter(|_| record.kind != PersonKind::Employee))
        .bind(&manager_text)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    let mut role_changes = 0usize;
    for id in &touched {
        let sync = rights::sync_roles(&mut tx, Some(*id), None).await?;
        role_changes += sync.added.len() + sync.removed.len();
        crate::checklists::sync(&mut tx, Some(*id)).await?;
    }
    tx.commit().await?;
    let errors = out.iter().filter(|r| r.action == "Fehler").count() as u32;
    let created = out.iter().filter(|r| r.action == "neu").count() as u32;
    let updated = out.iter().filter(|r| r.action == "geändert").count() as u32;
    audit::record(
        &st,
        viewer.name(),
        "personen_importiert",
        &format!("{created} neu, {updated} geändert, {unchanged} unverändert, {errors} Fehler · {role_changes} Rechteänderungen aus Rollen"),
    )
    .await?;
    out.sort_by_key(|r| (r.line == 0, r.line));
    Ok(Json(ImportResult { applied: true, created, updated, unchanged, errors, rows: out }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_with_quotes_and_semicolons() {
        let rows = parse_csv(
            "\u{feff}Personalnummer;Name;Funktion\r\nP-1;\"Becker, Anna\";\"sagt \"\"hallo\"\"\"\r\n\r\nP-2;Weber;Innendienst\n",
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["P-1", "Becker, Anna", "sagt \"hallo\""]);
        assert_eq!(rows[2][2], "Innendienst");
    }

    #[test]
    fn comma_files_and_headers() {
        let rows = parse_csv("E-Mail,Name,Eintritt\na@b.example.com,X Y,01.02.2026");
        assert_eq!(rows[1], vec!["a@b.example.com", "X Y", "01.02.2026"]);
        assert_eq!(column("E-Mail"), Some("email"));
        assert_eq!(column("Führungskraft"), Some("manager"));
        assert_eq!(column("Unbekannt"), None);
        assert_eq!(date("1.2.2026", "x").unwrap().as_deref(), Some("2026-02-01"));
        assert_eq!(date("2026-02-01", "x").unwrap().as_deref(), Some("2026-02-01"));
        assert!(date("31.02.2026", "x").is_err());
    }

    fn person(id: i64, no: &str, name: &str, kind: &str, left: bool) -> Existing {
        Existing {
            id,
            personnel_no: no.into(),
            name: name.into(),
            email: String::new(),
            area_id: 1,
            dept: String::new(),
            function: String::new(),
            entry: String::new(),
            exit: None,
            cost_center: String::new(),
            location: String::new(),
            contract: String::new(),
            kind: kind.into(),
            left,
        }
    }

    #[test]
    fn references_by_number_and_unique_name() {
        let existing = vec![
            person(1, "P-1", "Anna Becker", "employee", false),
            person(2, "P-2", "Jonas Weber", "employee", false),
            person(3, "P-3", "Jonas Weber", "employee", false),
            person(4, "P-4", "Lea Alt", "employee", true),
            person(5, "", "Extern GmbH", "external", false),
        ];
        let by_no: HashMap<String, Existing> = existing
            .iter()
            .filter(|p| !p.personnel_no.is_empty())
            .map(|p| (p.personnel_no.to_lowercase(), p.clone()))
            .collect();
        let file =
            HashMap::from([("p-9".to_string(), PersonKind::Technical), ("p-2".to_string(), PersonKind::External)]);

        assert_eq!(resolve("", &file, &by_no, &existing).unwrap(), None);
        // Number from the file wins over the stock: its kind is the one after the import.
        let found = resolve("P-2", &file, &by_no, &existing).unwrap().unwrap();
        assert_eq!((found.target, found.id, found.kind), (Target::No("p-2".into()), Some(2), PersonKind::External));
        let found = resolve("p-9", &file, &by_no, &existing).unwrap().unwrap();
        assert_eq!((found.id, found.kind), (None, PersonKind::Technical));
        // Exited persons are found by number, but reported as left.
        assert!(resolve("P-4", &file, &by_no, &existing).unwrap().unwrap().left);
        // Names: unique match only, exited persons do not count.
        assert_eq!(resolve("anna becker", &file, &by_no, &existing).unwrap().unwrap().target, Target::Id(1));
        assert!(resolve("Jonas Weber", &file, &by_no, &existing).is_err());
        assert_eq!(resolve("Lea Alt", &file, &by_no, &existing).unwrap(), None);
        assert_eq!(resolve("Extern GmbH", &file, &by_no, &existing).unwrap().unwrap().kind, PersonKind::External);
    }
}
