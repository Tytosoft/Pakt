//! Adopt structure from the directory: organisational units as areas, accounts as people,
//! groups as rights in the catalogue, optionally with the existing memberships. Based on the
//! agent's latest snapshot (OU, department and title as of agent 1.2). Check first, then adopt.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::Json;
use axum::extract::State;
use model::dto::{AdoptAccount, AdoptGroup, AdoptInput, AdoptOu, AdoptPage, AdoptResult, AreaKind, NamedId, System};

use super::sync::snapshot_infos;
use super::{clean_text, initials};
use crate::auth::{self, Admin};
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, rights};

/// Looks like a service or admin account; not preselected.
fn is_service(login: &str, name: &str) -> bool {
    let l = login.to_lowercase();
    ["svc", "srv", "adm", "admin", "test", "gmsa", "sql", "backup", "krbtgt", "guest", "gast"].iter().any(|p| {
        l == *p || l.starts_with(&format!("{p}-")) || l.starts_with(&format!("{p}_")) || l.starts_with(&format!("{p}."))
    }) || l.ends_with('$')
        || !name.trim().contains(' ')
}

/// Suggestion for the catalogue from the group name (GG_App_CRM, DL_FS_Vertrieb_M, LIC_M365_E3 ...).
fn suggest(system: &str, name: &str, description: &str) -> (String, String, String, String) {
    let words = |s: &str| s.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let upper = name.to_uppercase();
    for prefix in ["DL_FS_", "DL-FS-", "FS_", "DL_"] {
        if upper.starts_with(prefix) {
            let Some(rest) = name.get(prefix.len()..) else { continue };
            for (suffix, level, verb) in [
                ("_M", "Ändern", "ändern"),
                ("_RW", "Ändern", "ändern"),
                ("_W", "Ändern", "ändern"),
                ("_L", "Lesen", "lesen"),
                ("_R", "Lesen", "lesen"),
                ("_RO", "Lesen", "lesen"),
            ] {
                if rest.to_uppercase().ends_with(suffix)
                    && let Some(folder) = rest.get(..rest.len() - suffix.len())
                {
                    let folder = words(folder);
                    return (format!("Ordner {folder}, {verb}"), "Ordner".into(), level.into(), "files".into());
                }
            }
            return (format!("Ordner {}", words(rest)), "Ordner".into(), "Zugriff".into(), "files".into());
        }
    }
    if upper.starts_with("LIC_") {
        return (
            format!("Lizenz {}", words(name.get(4..).unwrap_or(name))),
            "Microsoft 365".into(),
            "Lizenz".into(),
            system.to_string(),
        );
    }
    for prefix in ["GG_APP_", "APP_", "GG_"] {
        if upper.starts_with(prefix) {
            return (
                words(name.get(prefix.len()..).unwrap_or(name)),
                "Anwendungen".into(),
                "Mitglied".into(),
                system.to_string(),
            );
        }
    }
    let section = if system == "entra" { "Microsoft 365" } else { "Anwendungen" };
    let title = if description.trim().is_empty() || description.chars().count() > 60 {
        words(name)
    } else {
        description.trim().to_string()
    };
    (title, section.into(), "Mitglied".into(), system.to_string())
}

fn ou_parent(path: &str) -> String {
    path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default()
}

pub async fn page(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<AdoptPage>> {
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let accounts: Vec<(String, String, String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT d.system, d.login, d.display_name, d.mail, d.employee_id, d.department, d.job_title, d.ou
         FROM directory_accounts d
         WHERE d.enabled AND d.person_id IS NULL AND d.match = ''
           -- Prefer the AD entry when a person appears in both directories.
           AND NOT (d.system = 'entra' AND EXISTS (SELECT 1 FROM directory_accounts a WHERE a.system = 'ad' AND a.enabled
                    AND ((a.mail <> '' AND a.mail = d.mail) OR (a.employee_id <> '' AND a.employee_id = d.employee_id))))
         ORDER BY d.ou, d.display_name, d.login LIMIT 5000",
    )
    .fetch_all(&mut *tx)
    .await?;
    // OUs with active accounts, including intermediate levels.
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT ou, COUNT(*) FROM directory_accounts WHERE system = 'ad' AND enabled AND ou <> '' GROUP BY ou",
    )
    .fetch_all(&mut *tx)
    .await?;
    let areas: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM areas ORDER BY name").fetch_all(&mut *tx).await?;
    let mut ous: BTreeMap<String, u32> = BTreeMap::new();
    for (ou, n) in counts {
        let mut parent = ou_parent(&ou);
        while !parent.is_empty() {
            ous.entry(parent.clone()).or_insert(0);
            parent = ou_parent(&parent);
        }
        *ous.entry(ou).or_insert(0) += n as u32;
    }
    let ous = ous
        .into_iter()
        .take(2000)
        .map(|(path, accounts)| {
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let area = areas.iter().find(|(_, a)| a.eq_ignore_ascii_case(&name));
            AdoptOu {
                parent: ou_parent(&path),
                depth: path.matches('/').count() as u32,
                area_id: area.map(|a| a.0),
                area_name: area.map(|a| a.1.clone()).unwrap_or_default(),
                name,
                accounts,
                path,
            }
        })
        .collect();
    let groups: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT g.system, g.name, g.description,
                (SELECT COUNT(*) FROM directory_members m WHERE m.system = g.system AND lower(m.group_name) = lower(g.name))
         FROM directory_groups g
         WHERE NOT EXISTS (SELECT 1 FROM catalog c WHERE lower(c.target) = lower(g.name)
                           AND CASE c.system WHEN 'files' THEN 'ad' ELSE c.system END = g.system)
           -- Exclude groups nested in folder permission groups (GG in DL).
         ORDER BY g.system, g.name LIMIT 3000",
    )
    .fetch_all(&mut *tx)
    .await?;
    let groups = groups
        .into_iter()
        .map(|(system, name, description, members)| {
            let (title, section, level, target_system) = suggest(&system, &name, &description);
            AdoptGroup {
                tech: name.clone(),
                system,
                name,
                description,
                members: members as u32,
                title,
                section,
                level,
                target_system,
            }
        })
        .collect();
    let accounts = accounts
        .into_iter()
        .map(|(system, login, name, mail, employee_id, department, job_title, ou)| AdoptAccount {
            service: is_service(&login, &name),
            system,
            login,
            name,
            mail,
            employee_id,
            department,
            job_title,
            ou,
        })
        .collect();
    let systems = snapshot_infos(&mut tx).await?;
    Ok(Json(AdoptPage {
        ous,
        accounts,
        groups,
        areas: areas.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
        systems,
    }))
}

#[derive(sqlx::FromRow)]
struct Account {
    system: String,
    login: String,
    display_name: String,
    mail: String,
    employee_id: String,
    department: String,
    job_title: String,
    manager_login: String,
    ou: String,
}

pub async fn apply(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<AdoptInput>,
) -> ApiResult<Json<AdoptResult>> {
    if input.apply {
        auth::require_recent(&st, &admin)?;
    }
    if input.areas.len() > 2000 || input.persons.len() > 5000 || input.groups.len() > 3000 {
        return Err(ApiError::invalid("Bitte in kleineren Schritten übernehmen."));
    }
    if input.areas.is_empty() && input.persons.is_empty() && input.groups.is_empty() {
        return Err(ApiError::invalid("Bitte mindestens eine OU, ein Konto oder eine Gruppe auswählen."));
    }
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let root: Option<String> = sqlx::query_scalar("SELECT name FROM areas WHERE id = $1")
        .bind(input.root_area)
        .fetch_optional(&mut *tx)
        .await?;
    if root.is_none() {
        return Err(ApiError::invalid("Bitte wählen, unter welchem Bereich übernommen wird."));
    }
    let mut result = AdoptResult { applied: input.apply, ..Default::default() };

    // ---------------- Areas: top to bottom so that children find their new area.
    let mut area_of: HashMap<String, i64> = HashMap::new();
    let mut wanted = input.areas.clone();
    wanted.sort_by_key(|a| a.ou.matches('/').count());
    // Existing areas of the same name under the chosen area count as the target of the OU.
    for a in &wanted {
        let name = clean_text(&a.name, "Der Name des Bereichs", 2, 80)?;
        if a.kind == AreaKind::Company {
            return Err(ApiError::invalid("Aus einer OU wird eine Tochterfirma oder ein Bereich."));
        }
        let mut parent = input.root_area;
        let mut up = ou_parent(&a.ou);
        while !up.is_empty() {
            if let Some(id) = area_of.get(&up) {
                parent = *id;
                break;
            }
            up = ou_parent(&up);
        }
        let existing: Option<i64> =
            sqlx::query_scalar("SELECT id FROM areas WHERE parent_id = $1 AND lower(name) = lower($2)")
                .bind(parent)
                .bind(&name)
                .fetch_optional(&mut *tx)
                .await?;
        let id = match existing {
            Some(id) => {
                result.notes.push(format!("Bereich „{name}“ gibt es schon, wird weiterverwendet."));
                id
            }
            None => {
                result.areas += 1;
                sqlx::query_scalar("INSERT INTO areas (parent_id, kind, name) VALUES ($1, $2, $3) RETURNING id")
                    .bind(parent)
                    .bind(a.kind.slug())
                    .bind(&name)
                    .fetch_one(&mut *tx)
                    .await?
            }
        };
        area_of.insert(a.ou.clone(), id);
    }
    // For people: existing areas whose name matches the OU, if the OU itself is not adopted.
    let existing: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, lower(name) FROM areas WHERE $1 = ANY (bt_area_path(id)) ORDER BY id")
            .bind(input.root_area)
            .fetch_all(&mut *tx)
            .await?;
    let area_for = |ou: &str| -> i64 {
        let mut path = ou.to_string();
        while !path.is_empty() {
            if let Some(id) = area_of.get(&path) {
                return *id;
            }
            let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
            if let Some((id, _)) = existing.iter().find(|(_, n)| *n == name) {
                return *id;
            }
            path = ou_parent(&path);
        }
        input.root_area
    };

    // ---------------- People
    let mut created: HashMap<String, i64> = HashMap::new();
    let mut managers: Vec<(i64, String)> = Vec::new();
    for p in &input.persons {
        let account: Option<Account> = sqlx::query_as(
            "SELECT system, login, display_name, mail, employee_id, department, job_title, manager_login, ou FROM directory_accounts
             WHERE system = $1 AND lower(login) = lower($2) AND enabled AND person_id IS NULL",
        )
        .bind(&p.system)
        .bind(&p.login)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(a) = account else {
            result.notes.push(format!("{}: kein freies, aktives Konto (mehr).", p.login));
            continue;
        };
        let name: String = if a.display_name.trim().is_empty() {
            a.login.clone()
        } else {
            a.display_name.trim().chars().take(120).collect()
        };
        // Do not create a second time: the same personnel number or email already exists.
        let known: Option<String> = sqlx::query_scalar(
            "SELECT name FROM persons WHERE ($1 <> '' AND personnel_no = $1) OR ($2 <> '' AND lower(email) = lower($2)) LIMIT 1",
        )
        .bind(&a.employee_id)
        .bind(&a.mail)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(known) = known {
            result.notes.push(format!("{name}: gleiche Personalnummer oder E-Mail wie {known}, nicht angelegt."));
            continue;
        }
        let dept = if a.department.trim().is_empty() {
            a.ou.rsplit('/').next().unwrap_or("").to_string()
        } else {
            a.department.trim().to_string()
        };
        let dept = if dept.is_empty() { "ohne Abteilung".to_string() } else { dept };
        let function =
            if a.job_title.trim().is_empty() { "ohne Angabe".to_string() } else { a.job_title.trim().to_string() };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, kind, personnel_no)
             VALUES ($1, $2, $3, $4, $5, $6, '', 'active',
                     LEAST(current_date, COALESCE((SELECT created::date FROM directory_accounts WHERE system = $8 AND lower(login) = lower($9)), current_date)),
                     'employee', $7) RETURNING id",
        )
        .bind(area_for(&a.ou))
        .bind(&name)
        .bind(initials(&name))
        .bind(&a.mail)
        .bind(&dept)
        .bind(&function)
        .bind(&a.employee_id)
        .bind(&a.system)
        .bind(&a.login)
        .fetch_one(&mut *tx)
        .await?;
        // Without personnel number and email the sync would not find the account again: assign by hand.
        if a.employee_id.is_empty() && a.mail.is_empty() {
            sqlx::query(
                "INSERT INTO directory_links (system, login, person_id, note, by_name) VALUES ($1, $2, $3, 'bei der Übernahme zugeordnet', $4)
                 ON CONFLICT (system, login) DO UPDATE SET person_id = EXCLUDED.person_id, by_name = EXCLUDED.by_name, at = now()",
            )
            .bind(&a.system)
            .bind(&a.login)
            .bind(id)
            .bind(admin.name())
            .execute(&mut *tx)
            .await?;
        }
        created.insert(a.login.to_lowercase(), id);
        if !a.manager_login.is_empty() {
            managers.push((id, a.manager_login.to_lowercase()));
        }
        result.persons += 1;
    }
    for (person, login) in managers {
        // Managers: just created or already assigned via their account.
        let manager: Option<i64> = match created.get(&login) {
            Some(id) => Some(*id),
            None => {
                sqlx::query_scalar("SELECT person_id FROM directory_accounts WHERE system = 'ad' AND lower(login) = $1 AND person_id IS NOT NULL")
                    .bind(&login)
                    .fetch_optional(&mut *tx)
                    .await?
            }
        };
        if let Some(manager) = manager.filter(|m| *m != person) {
            sqlx::query(
                "UPDATE persons SET manager_id = $2, manager = (SELECT name FROM persons WHERE id = $2) WHERE id = $1",
            )
            .bind(person)
            .bind(manager)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query("SELECT bt_match_directory()").execute(&mut *tx).await?;

    // ---------------- Groups as rights
    let mut adopted: Vec<(i64, String, String)> = Vec::new();
    let mut titles: HashSet<String> = HashSet::new();
    for g in &input.groups {
        let known: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM directory_groups WHERE system = $1 AND name = $2)")
                .bind(&g.system)
                .bind(&g.name)
                .fetch_one(&mut *tx)
                .await?;
        if !known {
            result.notes.push(format!("{}: Gruppe nicht in der letzten Momentaufnahme.", g.name));
            continue;
        }
        let ok = match g.system.as_str() {
            "ad" => matches!(g.target_system, System::Ad | System::Files),
            _ => g.target_system == System::Entra,
        };
        if !ok {
            return Err(ApiError::invalid(format!("{}: das Zielsystem passt nicht zur Gruppe.", g.name)));
        }
        let title = clean_text(&g.title, "Der Titel", 2, 120)?;
        let section = clean_text(&g.section, "Der Abschnitt", 2, 60)?;
        let level = clean_text(&g.level, "Die Stufe", 1, 40)?;
        let tech = clean_text(&g.tech, "Die technische Bezeichnung", 1, 200)?;
        let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM catalog WHERE lower(title) = lower($1))")
            .bind(&title)
            .fetch_one(&mut *tx)
            .await?;
        if taken || !titles.insert(title.to_lowercase()) {
            result.notes.push(format!("„{title}“ gibt es im Katalog schon, {} nicht übernommen.", g.name));
            continue;
        }
        let name: String = title.chars().take(120).collect();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO catalog (title, section, system, name, tech, level, risk, target) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        )
        .bind(&title)
        .bind(&section)
        .bind(g.target_system.slug())
        .bind(&name)
        .bind(&tech)
        .bind(&level)
        .bind(g.risk.slug())
        .bind(&g.name)
        .fetch_one(&mut *tx)
        .await?;
        adopted.push((id, g.system.clone(), g.name.clone()));
        result.catalog += 1;
    }

    // ---------------- Existing memberships: target as actual, count as fulfilled immediately.
    if input.memberships {
        let today = crate::db::today(&mut tx, &st.config.timezone).await?;
        let chain =
            serde_json::json!([["Bestand", format!("am {today} aus dem Verzeichnis übernommen von {}", admin.name())]]);
        for (catalog_id, system, group) in &adopted {
            let persons: Vec<i64> = sqlx::query_scalar(
                "SELECT DISTINCT d.person_id FROM directory_members m JOIN directory_accounts d ON d.system = m.system AND lower(d.login) = lower(m.login)
                 JOIN persons p ON p.id = d.person_id AND p.left_at IS NULL
                 WHERE m.system = $1 AND lower(m.group_name) = lower($2) AND d.person_id IS NOT NULL",
            )
            .bind(system)
            .bind(group)
            .fetch_all(&mut *tx)
            .await?;
            for person in persons {
                sqlx::query(
                    "INSERT INTO grant_effective (person_id, catalog_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                )
                .bind(person)
                .bind(catalog_id)
                .execute(&mut *tx)
                .await?;
                let inserted = sqlx::query(
                    "INSERT INTO person_grants (person_id, catalog_id, source, chain, granted_by) VALUES ($1, $2, 'Bestand aus dem Verzeichnis', $3, $4) ON CONFLICT DO NOTHING",
                )
                .bind(person)
                .bind(catalog_id)
                .bind(&chain)
                .bind(admin.name())
                .execute(&mut *tx)
                .await?;
                result.grants += inserted.rows_affected() as u32;
            }
        }
    }
    let sync = rights::sync_roles(&mut tx, None, None).await?;
    sqlx::query("SELECT bt_refresh_drifts()").execute(&mut *tx).await?;
    if !input.apply {
        // Check only: discard everything.
        tx.rollback().await?;
        return Ok(Json(result));
    }
    tx.commit().await?;
    audit::record(
        &st,
        admin.name(),
        "verzeichnis_uebernommen",
        &format!(
            "{} Bereiche, {} Personen, {} Rechte, {} Mitgliedschaften{} · {}",
            result.areas,
            result.persons,
            result.catalog,
            result.grants,
            if result.notes.is_empty() { String::new() } else { format!(", {} Hinweise", result.notes.len()) },
            rights::summary_detail(&sync)
        ),
    )
    .await?;
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_follow_naming_schemes() {
        assert_eq!(suggest("ad", "DL_FS_Vertrieb_M", "").0, "Ordner Vertrieb, ändern");
        assert_eq!(
            suggest("ad", "DL_FS_Bau_Lager_L", ""),
            ("Ordner Bau Lager, lesen".into(), "Ordner".into(), "Lesen".into(), "files".into())
        );
        assert_eq!(suggest("ad", "GG_App_CRM", "").0, "CRM");
        assert_eq!(suggest("entra", "LIC_M365_E3", "").0, "Lizenz M365 E3");
        assert_eq!(suggest("ad", "Kasse-Benutzer", "Kassensystem, Benutzer").0, "Kassensystem, Benutzer");
        // Umlauts in the name must not trip it up.
        assert_eq!(suggest("ad", "Größe_Ä", "").0, "Größe Ä");
    }

    #[test]
    fn service_accounts() {
        assert!(is_service("svc_backup", "Dienst Datensicherung"));
        assert!(is_service("adm-meier", "Meier Admin"));
        assert!(is_service("gmsa-pakt$", "gmsa pakt"));
        assert!(!is_service("ameier", "Anna Meier"));
        assert!(is_service("scanner", "Scanner"));
    }
}
