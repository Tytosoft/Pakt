//! Import areas, catalogue entries and roles from CSV during setup.
//! Preview changes before applying them. Match existing entries by name and never
//! delete missing entries. Column order and case do not matter.
//! List parent areas before children. Separate multiple rights or filters with a pipe.

use axum::Json;
use axum::extract::State;
use model::dto::{AdminImportRequest, AdminImportResult, AdminImportRow, AreaKind, Risk, System};
use sqlx::PgConnection;

use super::import::parse_csv;
use crate::auth::Admin;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, rights};

const MAX_ROWS: usize = 2000;

fn norm(value: &str) -> String {
    value.trim().to_lowercase().replace(['_', '-'], " ")
}

/// Column from the header row: first matching name from `names`.
fn col(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|h| names.contains(&norm(h).as_str()))
}

fn field(fields: &[String], index: Option<usize>) -> String {
    index
        .and_then(|i| fields.get(i))
        .map(|v| v.trim().chars().filter(|c| !c.is_control()).collect())
        .unwrap_or_default()
}

fn too_long(value: &str, label: &str, max: usize) -> Result<(), String> {
    if value.chars().count() > max { Err(format!("{label} darf höchstens {max} Zeichen haben.")) } else { Ok(()) }
}

fn row(line: u32, key: &str, action: &str, detail: impl Into<String>) -> AdminImportRow {
    AdminImportRow { line, key: key.into(), action: action.into(), detail: detail.into() }
}

fn finish(applied: bool, rows: Vec<AdminImportRow>) -> AdminImportResult {
    let count = |a: &str| rows.iter().filter(|r| r.action == a).count() as u32;
    AdminImportResult {
        applied,
        created: count("neu"),
        updated: count("geändert"),
        unchanged: count("unverändert"),
        errors: count("Fehler"),
        rows,
    }
}

pub async fn admin_import(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<AdminImportRequest>,
) -> ApiResult<Json<AdminImportResult>> {
    if input.csv.len() > 2_000_000 {
        return Err(ApiError::invalid("Die Datei ist zu groß (höchstens 2 MB)."));
    }
    let rows = parse_csv(&input.csv);
    if rows.len() < 2 {
        return Err(ApiError::invalid("Die Datei braucht eine Kopfzeile und mindestens eine Zeile."));
    }
    if rows.len() > MAX_ROWS + 1 {
        return Err(ApiError::invalid(format!("Höchstens {MAX_ROWS} Zeilen je Import.")));
    }
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let (result, what) = match input.kind.as_str() {
        "areas" => (areas(&mut tx, &rows, input.apply).await?, "Bereiche"),
        "catalog" => (catalog(&mut tx, &rows, input.apply).await?, "Rechtekatalog"),
        "roles" => (roles(&mut tx, &rows, input.apply).await?, "Rollen"),
        _ => return Err(ApiError::invalid("Was importiert wird: Bereiche, Katalog oder Rollen.")),
    };
    if input.apply {
        tx.commit().await?;
        audit::record(
            &st,
            admin.name(),
            "erstbefuellung_importiert",
            &format!(
                "{what}: {} neu, {} geändert, {} unverändert, {} Fehler",
                result.created, result.updated, result.unchanged, result.errors
            ),
        )
        .await?;
    }
    Ok(Json(result))
}

// ---------------------------------------------------------------- Areas

fn area_kind(value: &str) -> Option<AreaKind> {
    match norm(value).as_str() {
        "firma" | "company" | "holding" => Some(AreaKind::Company),
        "tochterfirma" | "tochter" | "subsidiary" | "gesellschaft" => Some(AreaKind::Subsidiary),
        "bereich" | "abteilung" | "einheit" | "unit" | "team" => Some(AreaKind::Unit),
        _ => None,
    }
}

async fn areas(tx: &mut PgConnection, rows: &[Vec<String>], apply: bool) -> ApiResult<AdminImportResult> {
    let header = &rows[0];
    let (c_name, c_kind, c_parent) = (
        col(header, &["name", "bereich", "bezeichnung"]),
        col(header, &["art", "typ", "kind"]),
        col(header, &["gehört zu", "gehoert zu", "übergeordnet", "uebergeordnet", "parent", "darüber"]),
    );
    if c_name.is_none() || c_kind.is_none() {
        return Err(ApiError::invalid("Die Spalten „Name“ und „Art“ fehlen in der Kopfzeile."));
    }
    // Known and (in the preview) planned areas: id (negative = planned), parent, kind, name.
    let mut known: Vec<(i64, Option<i64>, AreaKind, String)> =
        sqlx::query_as::<_, (i64, Option<i64>, String, String)>("SELECT id, parent_id, kind, name FROM areas")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|(id, parent, kind, name)| (id, parent, AreaKind::parse(&kind), name))
            .collect();
    let mut next_planned = -1i64;
    let mut out = Vec::new();
    for (index, fields) in rows.iter().enumerate().skip(1) {
        let line = index as u32 + 1;
        let name = field(fields, c_name);
        let parent_name = field(fields, c_parent);
        let checked: Result<(AreaKind, Option<i64>), String> = (|| {
            if name.is_empty() {
                return Err("Der Name fehlt.".to_string());
            }
            too_long(&name, "Der Name", 120)?;
            let kind = area_kind(&field(fields, c_kind)).ok_or("Art: Firma, Tochterfirma oder Bereich.")?;
            let parent = if parent_name.is_empty() {
                None
            } else {
                let matches: Vec<&(i64, Option<i64>, AreaKind, String)> =
                    known.iter().filter(|a| a.3.to_lowercase() == parent_name.to_lowercase()).collect();
                match matches.as_slice() {
                    [] => {
                        return Err(format!(
                            "Den übergeordneten Bereich „{parent_name}“ gibt es nicht (weiter oben in der Datei nennen)."
                        ));
                    }
                    [one] => {
                        if kind == AreaKind::Subsidiary && one.2 == AreaKind::Unit {
                            return Err("Eine Tochterfirma gehört unter eine Firma oder Tochterfirma.".into());
                        }
                        Some(one.0)
                    }
                    _ => {
                        return Err(format!(
                            "„{parent_name}“ ist mehrdeutig; Bereiche mit gleichem Namen bitte umbenennen."
                        ));
                    }
                }
            };
            match (kind, parent) {
                (AreaKind::Company, Some(_)) => {
                    Err("Eine Firma steht ganz oben und hat keinen übergeordneten Bereich.".into())
                }
                (AreaKind::Subsidiary | AreaKind::Unit, None) => Err("Bitte „Gehört zu“ angeben.".into()),
                _ => Ok((kind, parent)),
            }
        })();
        let (kind, parent) = match checked {
            Ok(v) => v,
            Err(detail) => {
                out.push(row(line, &name, "Fehler", detail));
                continue;
            }
        };
        let existing = known.iter().position(|a| a.1 == parent && a.3.to_lowercase() == name.to_lowercase());
        match existing {
            Some(pos) if known[pos].2 == kind => out.push(row(line, &name, "unverändert", kind.label())),
            Some(pos) => {
                let id = known[pos].0;
                if apply {
                    sqlx::query("UPDATE areas SET kind = $2 WHERE id = $1")
                        .bind(id)
                        .bind(kind.slug())
                        .execute(&mut *tx)
                        .await?;
                }
                out.push(row(line, &name, "geändert", format!("Art: {} → {}", known[pos].2.label(), kind.label())));
                known[pos].2 = kind;
            }
            None => {
                let id = if apply {
                    sqlx::query_scalar("INSERT INTO areas (parent_id, kind, name) VALUES ($1, $2, $3) RETURNING id")
                        .bind(parent)
                        .bind(kind.slug())
                        .bind(&name)
                        .fetch_one(&mut *tx)
                        .await?
                } else {
                    next_planned -= 1;
                    next_planned
                };
                let under = parent
                    .and_then(|p| known.iter().find(|a| a.0 == p))
                    .map(|a| format!(" unter {}", a.3))
                    .unwrap_or_default();
                out.push(row(line, &name, "neu", format!("{}{under}", kind.label())));
                known.push((id, parent, kind, name.clone()));
            }
        }
    }
    Ok(finish(apply, out))
}

// ---------------------------------------------------------------- Catalogue

fn system(value: &str) -> Option<System> {
    match norm(value).as_str() {
        "ad" | "active directory" => Some(System::Ad),
        "entra" | "entra id" | "azure ad" | "microsoft 365" | "m365" => Some(System::Entra),
        "files" | "dateiserver" | "datei" | "fileserver" | "ordner" => Some(System::Files),
        "exchange" | "exchange online" | "postfach" => Some(System::Exchange),
        "manual" | "handarbeit" | "hand" | "von hand" | "manuell" | "anwendung" => Some(System::Manual),
        _ => None,
    }
}

fn risk(value: &str) -> Option<Risk> {
    match norm(value).as_str() {
        "" | "gering" | "niedrig" | "low" => Some(Risk::Low),
        "mittel" | "medium" => Some(Risk::Medium),
        "hoch" | "high" => Some(Risk::High),
        _ => None,
    }
}

fn money(value: &str) -> Result<Option<f64>, String> {
    let cleaned = value.replace(['€', ' '], "");
    if cleaned.is_empty() {
        return Ok(None);
    }
    // Allow 1.234,50 (German) and 1234.50 (English).
    let normalized = if cleaned.contains(',') { cleaned.replace('.', "").replace(',', ".") } else { cleaned };
    let cost: f64 = normalized.parse().map_err(|_| format!("Kosten „{value}“ sind keine Zahl."))?;
    if !(0.0..=100_000.0).contains(&cost) {
        return Err("Kosten je Monat zwischen 0 und 100.000 €.".into());
    }
    Ok(Some((cost * 100.0).round() / 100.0))
}

async fn account_by_name(tx: &mut PgConnection, value: &str) -> ApiResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM accounts WHERE active AND (lower(username) = lower($1) OR lower(display_name) = lower($1)) ORDER BY id LIMIT 1")
        .bind(value)
        .fetch_optional(&mut *tx)
        .await?)
}

#[derive(Clone, PartialEq)]
struct Item {
    title: String,
    section: String,
    system: String,
    name: String,
    tech: String,
    level: String,
    risk: String,
    description: String,
    owner_id: Option<i64>,
    target: String,
    cost: Option<f64>,
}

async fn catalog(tx: &mut PgConnection, rows: &[Vec<String>], apply: bool) -> ApiResult<AdminImportResult> {
    let h = &rows[0];
    let c = |names: &[&str]| col(h, names);
    let (c_title, c_section, c_system, c_level) = (
        c(&["titel", "recht", "bezeichnung", "title"]),
        c(&["abschnitt", "kategorie", "gruppe", "section"]),
        c(&["system", "zielsystem"]),
        c(&["stufe", "berechtigung", "level"]),
    );
    let (c_risk, c_name, c_tech, c_owner, c_target, c_cost, c_desc) = (
        c(&["risiko", "risk"]),
        c(&["kurzname", "name"]),
        c(&["technisch", "technischer name", "tech"]),
        c(&["owner", "verantwortlich"]),
        c(&["ziel", "technisches ziel", "target"]),
        c(&["kosten", "kosten je monat", "kosten/monat", "monatlich"]),
        c(&["beschreibung", "description"]),
    );
    if c_title.is_none() || c_section.is_none() || c_system.is_none() || c_level.is_none() {
        return Err(ApiError::invalid("Die Spalten „Titel“, „Abschnitt“, „System“ und „Stufe“ braucht der Katalog."));
    }
    let existing: Vec<(i64, String, String, String, String, String, String, String, String, Option<i64>, String, Option<f64>)> = sqlx::query_as(
        "SELECT id, title, section, system, name, tech, level, risk, description, owner_id, target, monthly_cost::float8 FROM catalog",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (index, fields) in rows.iter().enumerate().skip(1) {
        let line = index as u32 + 1;
        let title = field(fields, c_title);
        let before = existing.iter().find(|e| e.1.to_lowercase() == title.to_lowercase());
        // Missing optional columns keep the previous value.
        let keep = |value: String, col: Option<usize>, old: Option<String>| {
            if col.is_none() { old.unwrap_or_default() } else { value }
        };
        let checked: Result<Item, String> = async {
            if title.is_empty() {
                return Err("Der Titel fehlt.".to_string());
            }
            if seen.contains(&title.to_lowercase()) {
                return Err("Der Titel steht doppelt in der Datei.".into());
            }
            too_long(&title, "Der Titel", 120)?;
            let section = field(fields, c_section);
            if section.is_empty() {
                return Err("Der Abschnitt fehlt.".into());
            }
            let system = system(&field(fields, c_system))
                .ok_or("System: AD, Entra ID, Dateiserver, Exchange oder Handarbeit.")?;
            let level = field(fields, c_level);
            if level.is_empty() {
                return Err("Die Stufe fehlt (z. B. Lesen, Benutzer).".into());
            }
            let risk = if c_risk.is_none() {
                before.map(|b| Risk::parse(&b.7)).unwrap_or(Risk::Low)
            } else {
                risk(&field(fields, c_risk)).ok_or("Risiko: gering, mittel oder hoch.")?
            };
            let owner_text = field(fields, c_owner);
            let owner_id = if c_owner.is_none() {
                before.and_then(|b| b.9)
            } else if owner_text.is_empty() {
                None
            } else {
                Some(
                    account_by_name(&mut *tx, &owner_text)
                        .await
                        .map_err(|e| e.message)?
                        .ok_or(format!("Owner „{owner_text}“: kein aktives Konto mit diesem Namen."))?,
                )
            };
            let target = keep(field(fields, c_target), c_target, before.map(|b| b.10.clone()));
            if system == System::Exchange && !target.is_empty() {
                let right = target.rsplit_once(':').map(|(_, r)| r).unwrap_or("");
                if !matches!(right, "FullAccess" | "SendAs" | "SendOnBehalf") || !target.contains('@') {
                    return Err("Ziel für Exchange: postfach@domain:FullAccess, :SendAs oder :SendOnBehalf.".into());
                }
            }
            if system == System::Manual && !target.is_empty() {
                return Err("Was von Hand umgesetzt wird, braucht kein technisches Ziel.".into());
            }
            let cost = if c_cost.is_none() { before.and_then(|b| b.11) } else { money(&field(fields, c_cost))? };
            let item = Item {
                name: {
                    let n = keep(field(fields, c_name), c_name, before.map(|b| b.4.clone()));
                    if n.is_empty() { title.clone() } else { n }
                },
                tech: keep(field(fields, c_tech), c_tech, before.map(|b| b.5.clone())),
                description: keep(field(fields, c_desc), c_desc, before.map(|b| b.8.clone())),
                title: title.clone(),
                section,
                system: system.slug().into(),
                level,
                risk: risk.slug().into(),
                owner_id,
                target,
                cost,
            };
            for (value, label, max) in [
                (&item.section, "Der Abschnitt", 80),
                (&item.name, "Der Kurzname", 120),
                (&item.tech, "Technisch", 200),
                (&item.level, "Die Stufe", 60),
                (&item.description, "Die Beschreibung", 500),
                (&item.target, "Das Ziel", 256),
            ] {
                too_long(value, label, max)?;
            }
            Ok(item)
        }
        .await;
        let item = match checked {
            Ok(item) => item,
            Err(detail) => {
                out.push(row(line, &title, "Fehler", detail));
                continue;
            }
        };
        seen.push(title.to_lowercase());
        match before {
            None => {
                if apply {
                    sqlx::query(
                        "INSERT INTO catalog (title, section, system, name, tech, level, risk, description, owner_id, target, monthly_cost, active)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, round($11::numeric, 2), true)",
                    )
                    .bind(&item.title)
                    .bind(&item.section)
                    .bind(&item.system)
                    .bind(&item.name)
                    .bind(&item.tech)
                    .bind(&item.level)
                    .bind(&item.risk)
                    .bind(&item.description)
                    .bind(item.owner_id)
                    .bind(&item.target)
                    .bind(item.cost)
                    .execute(&mut *tx)
                    .await?;
                }
                out.push(row(
                    line,
                    &item.title,
                    "neu",
                    format!(
                        "{} · {} · Risiko {}",
                        System::parse(&item.system).label(),
                        item.level,
                        Risk::parse(&item.risk).label()
                    ),
                ));
            }
            Some(b) => {
                let old = Item {
                    title: b.1.clone(),
                    section: b.2.clone(),
                    system: b.3.clone(),
                    name: b.4.clone(),
                    tech: b.5.clone(),
                    level: b.6.clone(),
                    risk: b.7.clone(),
                    description: b.8.clone(),
                    owner_id: b.9,
                    target: b.10.clone(),
                    cost: b.11,
                };
                let mut changed = Vec::new();
                for (label, differs) in [
                    ("Abschnitt", old.section != item.section),
                    ("System", old.system != item.system),
                    ("Kurzname", old.name != item.name),
                    ("Technisch", old.tech != item.tech),
                    ("Stufe", old.level != item.level),
                    ("Risiko", old.risk != item.risk),
                    ("Beschreibung", old.description != item.description),
                    ("Owner", old.owner_id != item.owner_id),
                    ("Ziel", old.target != item.target),
                    ("Kosten", old.cost != item.cost),
                ] {
                    if differs {
                        changed.push(label);
                    }
                }
                if changed.is_empty() {
                    out.push(row(line, &item.title, "unverändert", ""));
                    continue;
                }
                if apply {
                    sqlx::query(
                        "UPDATE catalog SET section = $2, system = $3, name = $4, tech = $5, level = $6, risk = $7, description = $8,
                                owner_id = $9, target = $10, monthly_cost = round($11::numeric, 2)
                         WHERE id = $1",
                    )
                    .bind(b.0)
                    .bind(&item.section)
                    .bind(&item.system)
                    .bind(&item.name)
                    .bind(&item.tech)
                    .bind(&item.level)
                    .bind(&item.risk)
                    .bind(&item.description)
                    .bind(item.owner_id)
                    .bind(&item.target)
                    .bind(item.cost)
                    .execute(&mut *tx)
                    .await?;
                }
                out.push(row(line, &item.title, "geändert", changed.join(", ")));
            }
        }
    }
    Ok(finish(apply, out))
}

// ---------------------------------------------------------------- Roles

fn list(value: &str) -> Vec<String> {
    value.split('|').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
}

fn yes_no(value: &str) -> Option<bool> {
    match norm(value).as_str() {
        "ja" | "j" | "yes" | "y" | "x" | "1" | "true" | "wahr" => Some(true),
        "nein" | "n" | "no" | "0" | "false" | "falsch" => Some(false),
        _ => None,
    }
}

async fn roles(tx: &mut PgConnection, rows: &[Vec<String>], apply: bool) -> ApiResult<AdminImportResult> {
    let h = &rows[0];
    let c = |names: &[&str]| col(h, names);
    let (c_name, c_area, c_desc, c_items, c_owner, c_depts, c_functions, c_auto) = (
        c(&["rolle", "name", "role"]),
        c(&["bereich", "area"]),
        c(&["beschreibung", "description"]),
        c(&["rechte", "inhalt", "items"]),
        c(&["owner", "verantwortlich"]),
        c(&["abteilungen", "abteilung", "regel abteilungen", "regel abteilung"]),
        c(&["funktionen", "funktion", "regel funktionen", "regel funktion"]),
        c(&["automatisch", "regel", "auto"]),
    );
    if c_name.is_none() || c_area.is_none() {
        return Err(ApiError::invalid("Die Spalten „Rolle“ und „Bereich“ fehlen in der Kopfzeile."));
    }
    let areas: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM areas").fetch_all(&mut *tx).await?;
    let catalog: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, title FROM catalog WHERE active").fetch_all(&mut *tx).await?;
    let existing: Vec<(i64, String, i64, String, Option<i64>, bool, Vec<String>, Vec<String>)> =
        sqlx::query_as("SELECT id, name, area_id, description, owner_id, auto, rule_depts, rule_functions FROM roles")
            .fetch_all(&mut *tx)
            .await?;
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut touched: Vec<i64> = Vec::new();
    for (index, fields) in rows.iter().enumerate().skip(1) {
        let line = index as u32 + 1;
        let name = field(fields, c_name);
        let checked: Result<(i64, Vec<i64>, String, Option<i64>, Vec<String>, Vec<String>, bool), String> = async {
            if name.is_empty() {
                return Err("Der Name der Rolle fehlt.".to_string());
            }
            if seen.contains(&name.to_lowercase()) {
                return Err("Die Rolle steht doppelt in der Datei.".into());
            }
            too_long(&name, "Der Name", 80)?;
            let area_name = field(fields, c_area);
            let found: Vec<i64> =
                areas.iter().filter(|a| a.1.to_lowercase() == area_name.to_lowercase()).map(|a| a.0).collect();
            let area_id = match found.as_slice() {
                [one] => *one,
                [] => return Err(format!("Den Bereich „{area_name}“ gibt es nicht.")),
                _ => return Err(format!("Der Bereich „{area_name}“ ist mehrdeutig.")),
            };
            let mut items = Vec::new();
            let mut unknown = Vec::new();
            for title in list(&field(fields, c_items)) {
                match catalog.iter().find(|c| c.1.to_lowercase() == title.to_lowercase()) {
                    Some(c) => items.push(c.0),
                    None => unknown.push(title),
                }
            }
            if !unknown.is_empty() {
                return Err(format!(
                    "Unbekannte Rechte (Titel aus dem Katalog, mit | getrennt): {}",
                    unknown.join(", ")
                ));
            }
            let description = field(fields, c_desc);
            too_long(&description, "Die Beschreibung", 300)?;
            let owner_text = field(fields, c_owner);
            let owner = if owner_text.is_empty() {
                None
            } else {
                Some(
                    account_by_name(&mut *tx, &owner_text)
                        .await
                        .map_err(|e| e.message)?
                        .ok_or(format!("Owner „{owner_text}“: kein aktives Konto mit diesem Namen."))?,
                )
            };
            let (depts, functions) = (list(&field(fields, c_depts)), list(&field(fields, c_functions)));
            let auto = match field(fields, c_auto) {
                v if v.is_empty() => !depts.is_empty() || !functions.is_empty(),
                v => yes_no(&v).ok_or("Automatisch: ja oder nein.")?,
            };
            Ok((area_id, items, description, owner, depts, functions, auto))
        }
        .await;
        let (area_id, items, description, owner, depts, functions, auto) = match checked {
            Ok(v) => v,
            Err(detail) => {
                out.push(row(line, &name, "Fehler", detail));
                continue;
            }
        };
        seen.push(name.to_lowercase());
        match existing.iter().find(|e| e.1.to_lowercase() == name.to_lowercase()) {
            Some(e) if e.2 != area_id => {
                let area = areas.iter().find(|a| a.0 == e.2).map(|a| a.1.clone()).unwrap_or_default();
                out.push(row(line, &name, "Fehler", format!("Die Rolle gibt es schon im Bereich „{area}“.")));
            }
            Some(e) => {
                let id = e.0;
                let have: Vec<i64> = sqlx::query_scalar("SELECT catalog_id FROM role_items WHERE role_id = $1")
                    .bind(id)
                    .fetch_all(&mut *tx)
                    .await?;
                let missing: Vec<i64> = items.iter().copied().filter(|i| !have.contains(i)).collect();
                let mut changed = Vec::new();
                if !missing.is_empty() {
                    changed.push(format!("{} Rechte dazu", missing.len()));
                }
                let description = if c_desc.is_none() || description.is_empty() { e.3.clone() } else { description };
                let owner = if c_owner.is_none() { e.4 } else { owner.or(e.4) };
                let depts = if c_depts.is_none() { e.6.clone() } else { depts };
                let functions = if c_functions.is_none() { e.7.clone() } else { functions };
                let auto = if c_auto.is_none() && c_depts.is_none() && c_functions.is_none() { e.5 } else { auto };
                for (label, differs) in [
                    ("Beschreibung", description != e.3),
                    ("Owner", owner != e.4),
                    ("Regel", auto != e.5 || depts != e.6 || functions != e.7),
                ] {
                    if differs {
                        changed.push(label.to_string());
                    }
                }
                if changed.is_empty() {
                    out.push(row(line, &name, "unverändert", ""));
                    continue;
                }
                if apply {
                    sqlx::query("UPDATE roles SET description = $2, owner_id = $3, auto = $4, rule_depts = $5, rule_functions = $6 WHERE id = $1")
                        .bind(id)
                        .bind(&description)
                        .bind(owner)
                        .bind(auto)
                        .bind(&depts)
                        .bind(&functions)
                        .execute(&mut *tx)
                        .await?;
                    for item in &missing {
                        sqlx::query(
                            "INSERT INTO role_items (role_id, catalog_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                        )
                        .bind(id)
                        .bind(item)
                        .execute(&mut *tx)
                        .await?;
                    }
                    touched.push(id);
                }
                out.push(row(line, &name, "geändert", changed.join(", ")));
            }
            None => {
                if apply {
                    let id: i64 = sqlx::query_scalar(
                        "INSERT INTO roles (area_id, name, description, owner_id, auto, rule_depts, rule_functions) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
                    )
                    .bind(area_id)
                    .bind(&name)
                    .bind(&description)
                    .bind(owner)
                    .bind(auto)
                    .bind(&depts)
                    .bind(&functions)
                    .fetch_one(&mut *tx)
                    .await?;
                    for item in &items {
                        sqlx::query(
                            "INSERT INTO role_items (role_id, catalog_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                        )
                        .bind(id)
                        .bind(item)
                        .execute(&mut *tx)
                        .await?;
                    }
                    touched.push(id);
                }
                let rule = if auto { "mit Regel" } else { "von Hand" };
                out.push(row(line, &name, "neu", format!("{} Rechte, {rule}", items.len())));
            }
        }
    }
    // Rules take effect immediately: reconcile members and rights of the created or changed roles.
    for id in touched {
        rights::sync_roles(&mut *tx, None, Some(id)).await?;
    }
    Ok(finish(apply, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_reads_german_and_english() {
        assert_eq!(money("12,50 €"), Ok(Some(12.5)));
        assert_eq!(money("1.234,5"), Ok(Some(1234.5)));
        assert_eq!(money("7.99"), Ok(Some(7.99)));
        assert_eq!(money(""), Ok(None));
        assert!(money("viel").is_err());
    }

    #[test]
    fn kinds_and_systems_by_name() {
        assert_eq!(area_kind("Tochterfirma"), Some(AreaKind::Subsidiary));
        assert_eq!(area_kind("abteilung"), Some(AreaKind::Unit));
        assert_eq!(system("Entra ID"), Some(System::Entra));
        assert_eq!(system("Exchange Online"), Some(System::Exchange));
        assert_eq!(risk("Hoch"), Some(Risk::High));
        assert_eq!(yes_no("Ja"), Some(true));
    }
}
