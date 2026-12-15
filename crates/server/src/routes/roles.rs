//! Roles: bundles of rights with an optional rule. A rule assigns the role to all people in the
//! role's area (and below), optionally only with a certain department or function.
//!
//! Whoever sees the role's area or an area below it may see a role. Whoever has 'manage' in the role's area
//! may change it. The owner may additionally confirm (recertify).

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::{
    NamedId, PersonKind, Risk, RoleInput, RoleItemInput, RoleItemView, RoleMember, RoleRule, RoleSuggestion, RoleView,
    RolesPage, SuggestionItem, SyncSummary, System,
};
use sqlx::PgConnection;

use super::clean_text;
use crate::audit;
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{approvals, rights};

/// Areas whose roles the account sees: visible areas and all above them.
async fn role_scope(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<HashSet<i64>> {
    let areas: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT id, parent_id FROM areas").fetch_all(conn).await?;
    let parents: HashMap<i64, Option<i64>> = areas.iter().copied().collect();
    let mut scope = HashSet::new();
    for (id, _) in &areas {
        if !viewer.level(*id).can_view() {
            continue;
        }
        let mut current = Some(*id);
        for _ in 0..=areas.len() {
            let Some(step) = current else { break };
            if !scope.insert(step) {
                break;
            }
            current = parents.get(&step).copied().flatten();
        }
    }
    Ok(scope)
}

#[derive(sqlx::FromRow)]
struct RoleRow {
    id: i64,
    area_id: i64,
    area_name: String,
    name: String,
    description: String,
    owner_id: Option<i64>,
    owner_name: String,
    auto: bool,
    rule_depts: Vec<String>,
    rule_functions: Vec<String>,
    rule_locations: Vec<String>,
    rule_cost_centers: Vec<String>,
    rule_contracts: Vec<String>,
    rule_kinds: Vec<String>,
    chain: Vec<String>,
    recertified: String,
    recert_due: bool,
    risk: String,
}

pub async fn list(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<RolesPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let scope = role_scope(&mut tx, &viewer).await?;
    let rows: Vec<RoleRow> = sqlx::query_as(
        "SELECT r.id, r.area_id, a.name AS area_name, r.name, r.description, r.owner_id,
                COALESCE(o.display_name, '') AS owner_name, r.auto, r.rule_depts, r.rule_functions,
                r.rule_locations, r.rule_cost_centers, r.rule_contracts, r.rule_kinds, r.chain,
                COALESCE(to_char(r.recertified_at, 'DD.MM.YYYY'), '') AS recertified,
                (r.recertified_at IS NULL OR r.recertified_at < now() - interval '365 days') AS recert_due,
                COALESCE(bt_role_risk(r.id), 'low') AS risk
         FROM roles r JOIN areas a ON a.id = r.area_id LEFT JOIN accounts o ON o.id = r.owner_id
         ORDER BY a.name, r.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let items: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT ri.role_id, c.id, c.title, c.system, c.risk FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id ORDER BY c.title",
    )
    .fetch_all(&mut *tx)
    .await?;
    // Members: only visible people (row-level security and level).
    let members: Vec<(i64, i64, String, i64, String, String)> = sqlx::query_as(
        "SELECT pr.role_id, p.id, p.name, p.area_id, pr.via, COALESCE(to_char(pr.valid_until, 'DD.MM.YYYY'), '')
         FROM person_roles pr JOIN persons p ON p.id = pr.person_id ORDER BY p.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let roles = rows
        .into_iter()
        .filter(|row| scope.contains(&row.area_id))
        .map(|row| {
            let members: Vec<RoleMember> = members
                .iter()
                .filter(|m| m.0 == row.id && viewer.level(m.3).can_view())
                .map(|(_, person_id, name, _, via, valid_until)| RoleMember {
                    person_id: *person_id,
                    name: name.clone(),
                    via_rule: via == "rule",
                    valid_until: valid_until.clone(),
                })
                .collect();
            let rule = rights::role_rule(
                row.rule_depts.clone(),
                row.rule_functions.clone(),
                row.rule_locations.clone(),
                row.rule_cost_centers.clone(),
                row.rule_contracts.clone(),
                row.rule_kinds.clone(),
            );
            RoleView {
                id: row.id,
                area_id: row.area_id,
                rule_text: rights::rule_text(row.auto, &row.area_name, &rule),
                rule,
                chain: approvals::parse(&row.chain),
                area_name: row.area_name,
                name: row.name,
                description: row.description,
                owner_id: row.owner_id,
                owner_name: row.owner_name,
                auto: row.auto,
                items: items
                    .iter()
                    .filter(|i| i.0 == row.id)
                    .map(|(_, catalog_id, title, system, risk)| RoleItemView {
                        catalog_id: *catalog_id,
                        title: title.clone(),
                        system: System::parse(system),
                        risk: Risk::parse(risk),
                    })
                    .collect(),
                member_count: members.len() as u32,
                members,
                risk: Risk::parse(&row.risk),
                recertified: row.recertified,
                recert_due: row.recert_due,
                can_manage: viewer.level(row.area_id).can_manage(),
            }
        })
        .collect();
    let manages_anything = viewer.levels.values().any(|level| level.can_manage());
    let accounts = if manages_anything {
        sqlx::query_as::<_, (i64, String)>("SELECT id, display_name FROM accounts WHERE active ORDER BY display_name")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|(id, name)| NamedId { id, name })
            .collect()
    } else {
        Vec::new()
    };
    let people: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT area_id, dept, function FROM persons WHERE left_at IS NULL").fetch_all(&mut *tx).await?;
    let mut depts: Vec<String> = people.iter().filter(|p| viewer.level(p.0).can_view()).map(|p| p.1.clone()).collect();
    let mut functions: Vec<String> =
        people.iter().filter(|p| viewer.level(p.0).can_view()).map(|p| p.2.clone()).collect();
    depts.sort();
    depts.dedup();
    functions.sort();
    functions.dedup();
    Ok(Json(RolesPage { roles, accounts, depts, functions }))
}

// ---------------------------------------------------------------- Changing

struct Current {
    name: String,
    area_id: i64,
    owner_id: Option<i64>,
    auto: bool,
}

async fn current(conn: &mut PgConnection, id: i64) -> ApiResult<Current> {
    let row: Option<(String, i64, Option<i64>, bool)> =
        sqlx::query_as("SELECT name, area_id, owner_id, auto FROM roles WHERE id = $1")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    let (name, area_id, owner_id, auto) = row.ok_or_else(ApiError::not_found)?;
    Ok(Current { name, area_id, owner_id, auto })
}

/// A role with a rule grants its rights immediately to everyone the rule matches, without a request and without approval.
/// High-risk and privileged rights therefore only go via request: never into a role with a rule.
fn no_unchecked_rights() -> ApiError {
    ApiError::conflict(
        "Rechte mit hohem Risiko und privilegierte Rechte gehören nicht in eine Rolle mit Regel: Sie gingen sofort an alle, auf die die Regel passt. \
         Beantrage sie einzeln mit Freigabe oder nimm sie in eine Rolle ohne Regel.",
    )
}

fn require_manage(viewer: &Viewer, area_id: i64) -> ApiResult<()> {
    if !viewer.level(area_id).can_view() {
        return Err(ApiError::not_found());
    }
    if !viewer.level(area_id).can_manage() {
        return Err(ApiError::forbidden("Rollen ändert, wer im Bereich der Rolle „Verwalten“ hat."));
    }
    Ok(())
}

struct CleanRole {
    name: String,
    description: String,
    rule: RoleRule,
    chain: Vec<String>,
}

/// Values of a rule: without empty and duplicate ones, at most 20 per attribute.
fn clean_values(values: &[String], label: &str) -> ApiResult<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        let value = clean_text(value, label, 0, 80)?;
        if !value.is_empty() && !out.iter().any(|v| v.eq_ignore_ascii_case(&value)) {
            out.push(value);
        }
    }
    if out.len() > 20 {
        return Err(ApiError::invalid(format!("{label}: höchstens 20 Werte.")));
    }
    Ok(out)
}

fn kinds_slugs(kinds: &[PersonKind]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for kind in kinds {
        if !out.iter().any(|k| k == kind.slug()) {
            out.push(kind.slug().to_string());
        }
    }
    out
}

async fn clean_role(conn: &mut PgConnection, input: &RoleInput, id: Option<i64>) -> ApiResult<CleanRole> {
    let name = clean_text(&input.name, "Der Name", 2, 80)?;
    let description = clean_text(&input.description, "Die Beschreibung", 0, 300)?;
    let rule = RoleRule {
        depts: clean_values(&input.rule.depts, "Abteilung")?,
        functions: clean_values(&input.rule.functions, "Funktion")?,
        locations: clean_values(&input.rule.locations, "Standort")?,
        cost_centers: clean_values(&input.rule.cost_centers, "Kostenstelle")?,
        contracts: clean_values(&input.rule.contracts, "Vertragsart")?,
        kinds: input.rule.kinds.clone(),
    };
    if input.auto && rule.kinds.is_empty() {
        return Err(ApiError::invalid("Bitte mindestens eine Personenart für die Regel wählen."));
    }
    let chain = approvals::check(&input.chain).map_err(ApiError::invalid)?;
    let taken: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM roles WHERE lower(name) = lower($1) AND id IS DISTINCT FROM $2")
            .bind(&name)
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Eine Rolle mit diesem Namen gibt es schon."));
    }
    let area: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM areas WHERE id = $1")
        .bind(input.area_id)
        .fetch_one(&mut *conn)
        .await?;
    if area == 0 {
        return Err(ApiError::invalid("Den Bereich gibt es nicht."));
    }
    if let Some(owner) = input.owner_id {
        let ok: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE id = $1 AND active")
            .bind(owner)
            .fetch_one(&mut *conn)
            .await?;
        if ok == 0 {
            return Err(ApiError::invalid("Den Owner gibt es nicht oder das Konto ist gesperrt."));
        }
    }
    Ok(CleanRole { name, description, rule, chain: approvals::slugs(&chain) })
}

pub async fn create(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<RoleInput>,
) -> ApiResult<(StatusCode, Json<NamedId>)> {
    require_manage(&viewer, input.area_id)?;
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let role = clean_role(&mut tx, &input, None).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO roles (area_id, name, description, owner_id, auto, rule_depts, rule_functions, rule_locations,
                            rule_cost_centers, rule_contracts, rule_kinds, chain)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind(input.area_id)
    .bind(&role.name)
    .bind(&role.description)
    .bind(input.owner_id)
    .bind(input.auto)
    .bind(&role.rule.depts)
    .bind(&role.rule.functions)
    .bind(&role.rule.locations)
    .bind(&role.rule.cost_centers)
    .bind(&role.rule.contracts)
    .bind(kinds_slugs(&role.rule.kinds))
    .bind(&role.chain)
    .fetch_one(&mut *tx)
    .await?;
    let sync = rights::sync_roles(&mut tx, None, Some(id)).await?;
    let area: String =
        sqlx::query_scalar("SELECT name FROM areas WHERE id = $1").bind(input.area_id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    let rule = rights::rule_text(input.auto, &area, &role.rule);
    audit::record(
        &st,
        viewer.name(),
        "rolle_angelegt",
        &format!("„{}“ · Regel: {rule} · {}", role.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(NamedId { id, name: role.name })))
}

pub async fn update(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<RoleInput>,
) -> ApiResult<Json<SyncSummary>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let before = current(&mut tx, id).await?;
    require_manage(&viewer, before.area_id)?;
    require_manage(&viewer, input.area_id)?;
    let role = clean_role(&mut tx, &input, Some(id)).await?;
    if input.auto && !before.auto {
        let unchecked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id WHERE ri.role_id = $1 AND (c.risk = 'high' OR c.privileged)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if unchecked > 0 {
            return Err(no_unchecked_rights());
        }
    }
    sqlx::query(
        "UPDATE roles SET area_id = $1, name = $2, description = $3, owner_id = $4, auto = $5, rule_depts = $6,
                rule_functions = $7, rule_locations = $8, rule_cost_centers = $9, rule_contracts = $10, rule_kinds = $11,
                chain = $12
         WHERE id = $13",
    )
    .bind(input.area_id)
    .bind(&role.name)
    .bind(&role.description)
    .bind(input.owner_id)
    .bind(input.auto)
    .bind(&role.rule.depts)
    .bind(&role.rule.functions)
    .bind(&role.rule.locations)
    .bind(&role.rule.cost_centers)
    .bind(&role.rule.contracts)
    .bind(kinds_slugs(&role.rule.kinds))
    .bind(&role.chain)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let sync = rights::sync_roles(&mut tx, None, Some(id)).await?;
    let area: String =
        sqlx::query_scalar("SELECT name FROM areas WHERE id = $1").bind(input.area_id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    let rule = rights::rule_text(input.auto, &area, &role.rule);
    let owner = if before.owner_id != input.owner_id { " · Owner geändert" } else { "" };
    audit::record(
        &st,
        viewer.name(),
        "rolle_geaendert",
        &format!("„{}“ → „{}“ · Regel: {rule}{owner} · {}", before.name, role.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(Json(sync))
}

pub async fn delete(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<SyncSummary>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let role = current(&mut tx, id).await?;
    require_manage(&viewer, role.area_id)?;
    // Clear memberships and rights first so that every change appears in the log.
    // Members always lie in the role's area or below, so visible for 'manage'.
    sqlx::query("UPDATE roles SET auto = false WHERE id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM person_roles WHERE role_id = $1").bind(id).execute(&mut *tx).await?;
    let sync = rights::sync_roles(&mut tx, None, Some(id)).await?;
    sqlx::query("DELETE FROM roles WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "rolle_geloescht",
        &format!("„{}“ · {}", role.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(Json(sync))
}

pub async fn add_item(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<RoleItemInput>,
) -> ApiResult<Json<SyncSummary>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let role = current(&mut tx, id).await?;
    require_manage(&viewer, role.area_id)?;
    let item: Option<(String, bool, bool)> =
        sqlx::query_as("SELECT title, active, risk = 'high' OR privileged FROM catalog WHERE id = $1")
            .bind(input.catalog_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (title, active, unchecked) = item.ok_or_else(|| ApiError::invalid("Dieses Recht gibt es im Katalog nicht."))?;
    if !active {
        return Err(ApiError::conflict("Dieses Recht ist stillgelegt."));
    }
    if role.auto && unchecked {
        return Err(no_unchecked_rights());
    }
    let mut items: Vec<i64> =
        sqlx::query_scalar("SELECT catalog_id FROM role_items WHERE role_id = $1").bind(id).fetch_all(&mut *tx).await?;
    if items.contains(&input.catalog_id) {
        return Err(ApiError::conflict("Das Recht gehört schon zur Rolle."));
    }
    items.push(input.catalog_id);
    let found = rights::conflicts_within(&mut tx, &items).await?;
    if !found.is_empty() {
        return Err(ApiError::conflict(format!(
            "Funktionstrennung: {}. Diese Rechte gehören nicht in eine Rolle.",
            found.join("; ")
        )));
    }
    sqlx::query("INSERT INTO role_items (role_id, catalog_id) VALUES ($1, $2)")
        .bind(id)
        .bind(input.catalog_id)
        .execute(&mut *tx)
        .await?;
    let sync = rights::sync_roles(&mut tx, None, Some(id)).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "rolle_recht_dazu",
        &format!("„{title}“ in Rolle „{}“ · {}", role.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(Json(sync))
}

pub async fn remove_item(
    State(st): State<AppState>,
    viewer: Viewer,
    Path((id, catalog_id)): Path<(i64, i64)>,
) -> ApiResult<Json<SyncSummary>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let role = current(&mut tx, id).await?;
    require_manage(&viewer, role.area_id)?;
    let title: Option<String> = sqlx::query_scalar(
        "SELECT c.title FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id WHERE ri.role_id = $1 AND ri.catalog_id = $2",
    )
    .bind(id)
    .bind(catalog_id)
    .fetch_optional(&mut *tx)
    .await?;
    let title = title.ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM role_items WHERE role_id = $1 AND catalog_id = $2")
        .bind(id)
        .bind(catalog_id)
        .execute(&mut *tx)
        .await?;
    let sync = rights::sync_roles(&mut tx, None, Some(id)).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "rolle_recht_weg",
        &format!("„{title}“ aus Rolle „{}“ · {}", role.name, rights::summary_detail(&sync)),
    )
    .await?;
    Ok(Json(sync))
}

/// Confirm the role's content and rule: by the owner or with 'manage'.
pub async fn recertify(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let role = current(&mut tx, id).await?;
    let owner = role.owner_id == Some(viewer.account.id);
    if !owner {
        require_manage(&viewer, role.area_id)?;
    }
    sqlx::query("UPDATE roles SET recertified_at = now(), recertified_by = $1 WHERE id = $2")
        .bind(viewer.name())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let items: Vec<String> = sqlx::query_scalar(
        "SELECT c.title FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id WHERE ri.role_id = $1 ORDER BY c.title",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let who = if owner { "als Owner" } else { "mit „Verwalten“" };
    audit::record(
        &st,
        viewer.name(),
        "rolle_rezertifiziert",
        &format!(
            "„{}“ {who} bestätigt · Inhalt: {}",
            role.name,
            if items.is_empty() { "leer".into() } else { items.join(", ") }
        ),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Suggestions

/// Rights that at least 60 % of the people in a department have directly (not via a role).
/// Only for areas where the account has 'manage'; groups of three or more people.
pub async fn suggestions(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<RoleSuggestion>>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let persons: Vec<(i64, i64, String, String)> = sqlx::query_as(
        "SELECT p.id, p.area_id, a.name, p.dept FROM persons p JOIN areas a ON a.id = p.area_id
         WHERE p.left_at IS NULL AND p.kind = 'employee'",
    )
    .fetch_all(&mut *tx)
    .await?;
    let grants: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT g.person_id, g.catalog_id, c.title FROM person_grants g JOIN catalog c ON c.id = g.catalog_id
         WHERE g.role_id IS NULL AND c.active",
    )
    .fetch_all(&mut *tx)
    .await?;
    let roles: Vec<(i64, String, i64, Vec<String>)> =
        sqlx::query_as("SELECT id, name, area_id, rule_depts FROM roles WHERE auto").fetch_all(&mut *tx).await?;
    let mut groups: Vec<((i64, String, String), Vec<i64>)> = Vec::new();
    for (person_id, area_id, area_name, dept) in persons {
        if !viewer.level(area_id).can_manage() {
            continue;
        }
        let key = (area_id, area_name, dept);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(person_id),
            None => groups.push((key, vec![person_id])),
        }
    }
    let mut out = Vec::new();
    for ((area_id, area_name, dept), members) in groups {
        if members.len() < 3 {
            continue;
        }
        let mut counts: Vec<(i64, String, u32)> = Vec::new();
        for (person_id, catalog_id, title) in &grants {
            if !members.contains(person_id) {
                continue;
            }
            match counts.iter_mut().find(|c| c.0 == *catalog_id) {
                Some(entry) => entry.2 += 1,
                None => counts.push((*catalog_id, title.clone(), 1)),
            }
        }
        let total = members.len() as u32;
        let mut items: Vec<SuggestionItem> = counts
            .into_iter()
            .filter(|(_, _, holders)| holders * 100 >= total * 60)
            .map(|(catalog_id, title, holders)| SuggestionItem { catalog_id, title, share: holders * 100 / total })
            .collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by(|a, b| b.share.cmp(&a.share).then_with(|| a.title.cmp(&b.title)));
        let role = roles
            .iter()
            .find(|(_, _, role_area, depts)| {
                *role_area == area_id && depts.iter().any(|d| d.eq_ignore_ascii_case(&dept))
            })
            .map(|(id, name, _, _)| NamedId { id: *id, name: name.clone() });
        out.push(RoleSuggestion { area_id, area_name, dept, persons: total, items, role });
    }
    out.sort_by(|a, b| a.area_name.cmp(&b.area_name).then_with(|| a.dept.cmp(&b.dept)));
    Ok(Json(out))
}
