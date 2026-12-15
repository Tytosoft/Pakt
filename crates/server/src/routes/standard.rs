//! Adopt the standard package (administration): shows the bundled entries marked "present" and creates the
//! selected ones as ordinary catalog entries or checklist templates. Existing ones (same title or same
//! identifier) are never created twice and never overwritten.

use std::collections::HashSet;

use axum::Json;
use axum::extract::State;
use model::dto::{StandardApply, StandardGroup, StandardItem, StandardPackage, StandardResult};
use sqlx::PgConnection;

use crate::auth::Admin;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::standard::{Entry, GROUPS, Items, find};
use crate::state::AppState;
use crate::{audit, checklists};

/// What already exists: catalog by title and by system + identifier, templates by kind + title (all lowercase).
struct Present {
    titles: HashSet<String>,
    techs: HashSet<(String, String)>,
    templates: HashSet<(String, String)>,
}

impl Present {
    async fn load(conn: &mut PgConnection) -> Result<Self, sqlx::Error> {
        let catalog: Vec<(String, String, String)> =
            sqlx::query_as("SELECT lower(title), system, lower(tech) FROM catalog").fetch_all(&mut *conn).await?;
        let templates: Vec<(String, String)> =
            sqlx::query_as("SELECT kind, lower(title) FROM checklist_templates").fetch_all(&mut *conn).await?;
        Ok(Present {
            titles: catalog.iter().map(|(t, _, _)| t.clone()).collect(),
            techs: catalog.into_iter().filter(|(_, _, tech)| !tech.is_empty()).map(|(_, s, tech)| (s, tech)).collect(),
            templates: templates.into_iter().collect(),
        })
    }

    fn has(&self, group: &crate::standard::Group, entry: &Entry) -> bool {
        match (entry, &group.items) {
            (Entry::Right(r), Items::Rights { system, .. }) => {
                self.titles.contains(&r.title.to_lowercase())
                    || self.techs.contains(&(system.slug().to_string(), r.tech.to_lowercase()))
            }
            (Entry::Template(t), _) => self.templates.contains(&(t.kind.to_string(), t.title.to_lowercase())),
            _ => false,
        }
    }
}

pub async fn page(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<StandardPackage>> {
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let present = Present::load(&mut tx).await?;
    drop(tx);
    let groups = GROUPS
        .iter()
        .map(|g| {
            let items = match &g.items {
                Items::Rights { items, .. } => items
                    .iter()
                    .map(|r| StandardItem {
                        key: r.key.into(),
                        title: r.title.into(),
                        detail: r.tech.into(),
                        description: r.description.into(),
                        present: present.has(g, &Entry::Right(r)),
                    })
                    .collect(),
                Items::Templates(items) => items
                    .iter()
                    .map(|t| StandardItem {
                        key: t.key.into(),
                        title: t.title.into(),
                        detail: t.hint.into(),
                        description: String::new(),
                        present: present.has(g, &Entry::Template(t)),
                    })
                    .collect(),
            };
            StandardGroup {
                key: g.key.into(),
                title: g.title.into(),
                hint: g.hint.into(),
                templates: matches!(g.items, Items::Templates(_)),
                items,
            }
        })
        .collect();
    Ok(Json(StandardPackage { groups }))
}

pub async fn apply(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<StandardApply>,
) -> ApiResult<Json<StandardResult>> {
    if input.keys.is_empty() {
        return Err(ApiError::invalid("Nichts ausgewählt."));
    }
    let mut seen = HashSet::new();
    let mut chosen = Vec::new();
    for key in &input.keys {
        let found = find(key).ok_or_else(|| ApiError::invalid("Unbekannter Eintrag im Standardpaket."))?;
        if seen.insert(key.as_str()) {
            chosen.push(found);
        }
    }
    for group in [input.device_group_id, input.checklist_group_id].into_iter().flatten() {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM groups WHERE id = $1)")
            .bind(group)
            .fetch_one(&st.pool)
            .await?;
        if !exists {
            return Err(ApiError::invalid("Die zuständige Gruppe gibt es nicht."));
        }
    }

    let mut tx = scoped(&st.pool, admin.account.id).await?;
    // Adopt one after another (two admins or two tabs): templates have no unique index, and duplicate
    // templates would create duplicate items. After the lock, `Present::load` sees the other's rows.
    sqlx::query("SELECT pg_advisory_xact_lock(7274804)").execute(&mut *tx).await?;
    let present = Present::load(&mut tx).await?;
    let (mut created, mut skipped, mut templates) = (Vec::new(), 0u32, false);
    for (group, entry) in chosen {
        if present.has(group, &entry) {
            skipped += 1;
            continue;
        }
        match (entry, &group.items) {
            (Entry::Right(r), Items::Rights { section, system, kind, .. }) => {
                let done = sqlx::query(
                    "INSERT INTO catalog (title, section, system, name, tech, level, risk, description, active, kind)
                     VALUES ($1, $2, $3, $1, $4, $5, $6, $7, true, $8)
                     ON CONFLICT ((lower(title))) DO NOTHING",
                )
                .bind(r.title)
                .bind(section)
                .bind(system.slug())
                .bind(r.tech)
                .bind(r.level)
                .bind(r.risk.slug())
                .bind(r.description)
                .bind(kind.slug())
                .execute(&mut *tx)
                .await?;
                if done.rows_affected() == 0 {
                    skipped += 1;
                } else {
                    created.push((
                        "katalog_angelegt",
                        format!("„{}“ ({}, Risiko {}) aus dem Standardpaket", r.title, system.label(), r.risk.label()),
                    ));
                }
            }
            (Entry::Template(t), _) => {
                let group_id = if group.key == "equipment" { input.device_group_id } else { input.checklist_group_id };
                sqlx::query(
                    "INSERT INTO checklist_templates (kind, title, hint, group_id, area_id, days, position, active, ask_manager)
                     VALUES ($1, $2, $3, $4, NULL, $5, 0, true, $6)",
                )
                .bind(t.kind)
                .bind(t.title)
                .bind(t.hint)
                .bind(group_id)
                .bind(t.days)
                .bind(t.ask_manager && t.kind == "join")
                .execute(&mut *tx)
                .await?;
                templates = true;
                let when = if t.kind == "join" { "Eintritt" } else { "Austritt" };
                created.push(("checklistenvorlage_angelegt", format!("{} ({when}) aus dem Standardpaket", t.title)));
            }
            _ => skipped += 1,
        }
    }
    // New items apply immediately to upcoming onboardings and exits too (questions to the manager do not).
    if templates {
        checklists::sync(&mut tx, None).await?;
    }
    tx.commit().await?;
    for (action, detail) in &created {
        audit::record(&st, admin.name(), action, detail).await?;
    }
    Ok(Json(StandardResult { created: created.len() as u32, skipped }))
}
