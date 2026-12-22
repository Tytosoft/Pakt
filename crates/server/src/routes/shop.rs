//! Catalog with cart: requesters browse the catalog (rights and roles) for a person, see what the person
//! already has, what is requested and what the team has, and check the cart for segregation of duties
//! before submitting. A batch request is submitted (`/api/requests/batch`).

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::Json;
use axum::extract::{Path, State};
use model::dto::{
    BatchItem, CartCheck, CartConflict, CartCost, CartInput, ConflictSide, RightKind, Risk, ShopColleague, ShopItem,
    ShopPage, ShopState, System,
};
use sqlx::PgConnection;

use super::data::{ensure_active, visible_person};
use crate::approvals;
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub async fn page(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Json<ShopPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, id).await?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Du darfst in diesem Bereich keine Anträge stellen."));
    }
    ensure_active(&person)?;

    let catalog: Vec<CatalogLine> = sqlx::query_as(
        "SELECT c.id, c.title, c.section, c.system, c.level, c.risk, c.description, COALESCE(a.display_name, '') AS owner_name,
                COALESCE(a.active, false) AS has_owner, c.privileged, c.max_hours, c.max_days, c.monthly_cost::float8 AS monthly_cost, c.chain, c.kind
         FROM catalog c LEFT JOIN accounts a ON a.id = c.owner_id WHERE c.active ORDER BY c.section, c.title",
    )
    .fetch_all(&mut *tx)
    .await?;
    let roles: Vec<(i64, String, String, String, String, bool, Vec<String>, Vec<String>)> = sqlx::query_as(
        "SELECT r.id, r.name, r.description, COALESCE(bt_role_risk(r.id), 'low'), COALESCE(a.display_name, ''), COALESCE(a.active, false), r.chain,
                ARRAY(SELECT c.title FROM role_items i JOIN catalog c ON c.id = i.catalog_id WHERE i.role_id = r.id ORDER BY c.title)
         FROM roles r LEFT JOIN accounts a ON a.id = r.owner_id
         WHERE r.area_id = ANY (bt_area_path($1)) ORDER BY r.name",
    )
    .bind(person.area_id)
    .fetch_all(&mut *tx)
    .await?;

    // What the person has (with origin) and what is already requested.
    let held: HashMap<i64, String> = sqlx::query_as::<_, (i64, String)>(
        "SELECT g.catalog_id, string_agg(DISTINCT COALESCE(regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), 'direkt'), ', ')
         FROM person_grants g LEFT JOIN roles r ON r.id = g.role_id WHERE g.person_id = $1 GROUP BY g.catalog_id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let member: HashMap<i64, String> = sqlx::query_as::<_, (i64, String)>(
        "SELECT role_id, CASE via WHEN 'rule' THEN 'über Regel' ELSE 'zugeordnet' END FROM person_roles WHERE person_id = $1",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let open: Vec<(Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT catalog_id, role_id FROM requests WHERE person_id = $1 AND status = 'open' AND change = 'grant'",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;

    // The team: others in the same area (row-level security filters anyway).
    let team: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, name, function FROM persons WHERE area_id = $1 AND id <> $2 AND left_at IS NULL AND kind = 'employee' AND entry_date <= current_date ORDER BY name LIMIT 60",
    )
    .bind(person.area_id)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let ids: Vec<i64> = team.iter().map(|t| t.0).collect();
    let grants: Vec<(i64, i64)> =
        sqlx::query_as("SELECT DISTINCT person_id, catalog_id FROM person_grants WHERE person_id = ANY ($1)")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    let roles_of: Vec<(i64, i64)> =
        sqlx::query_as("SELECT person_id, role_id FROM person_roles WHERE person_id = ANY ($1)")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    let mut keys: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (p, c) in grants {
        keys.entry(p).or_default().push(format!("c{c}"));
    }
    for (p, r) in roles_of {
        keys.entry(p).or_default().push(format!("r{r}"));
    }
    let mut peers: HashMap<&str, u32> = HashMap::new();
    for key in keys.values().flatten() {
        *peers.entry(key.as_str()).or_default() += 1;
    }

    let state = |has: bool, waiting: bool| match (has, waiting) {
        (true, _) => ShopState::Held,
        (_, true) => ShopState::Open,
        _ => ShopState::Free,
    };
    let labels = |chain: &[String], risk: Risk, owner: bool| -> Vec<String> {
        approvals::chain_for(chain, risk, owner).iter().map(|s| s.label().to_string()).collect()
    };
    let mut items: Vec<ShopItem> = roles
        .into_iter()
        .map(|(rid, name, description, risk, owner_name, has_owner, chain, contents)| {
            let key = format!("r{rid}");
            let risk = Risk::parse(&risk);
            ShopItem {
                catalog_id: None,
                role_id: Some(rid),
                title: crate::rights::role_title(&name),
                section: "Rollen".into(),
                system: System::Manual,
                level: String::new(),
                risk,
                description,
                owner_name,
                privileged: false,
                max_hours: None,
                max_days: None,
                monthly_cost: None,
                steps: labels(&chain, risk, has_owner),
                contents,
                state: state(member.contains_key(&rid), open.iter().any(|o| o.1 == Some(rid))),
                held_via: member.get(&rid).cloned().unwrap_or_default(),
                peers: peers.get(key.as_str()).copied().unwrap_or(0),
                key,
                kind: None,
            }
        })
        .collect();
    items.extend(catalog.into_iter().map(|c| {
        let key = format!("c{}", c.id);
        let risk = Risk::parse(&c.risk);
        ShopItem {
            catalog_id: Some(c.id),
            role_id: None,
            steps: labels(&c.chain, risk, c.has_owner),
            title: c.title,
            section: c.section,
            system: System::parse(&c.system),
            level: c.level,
            risk,
            description: c.description,
            owner_name: c.owner_name,
            privileged: c.privileged,
            max_hours: c.max_hours,
            max_days: c.max_days,
            monthly_cost: c.monthly_cost,
            contents: Vec::new(),
            state: state(held.contains_key(&c.id), open.iter().any(|o| o.0 == Some(c.id))),
            held_via: held.get(&c.id).cloned().unwrap_or_default(),
            peers: peers.get(key.as_str()).copied().unwrap_or(0),
            key,
            kind: Some(RightKind::parse(&c.kind)),
        }
    }));
    let colleagues = team
        .into_iter()
        .map(|(pid, name, function)| ShopColleague {
            id: pid,
            name,
            function,
            keys: keys.remove(&pid).unwrap_or_default(),
        })
        .filter(|c| !c.keys.is_empty())
        .collect();
    Ok(Json(ShopPage { person, items, colleagues }))
}

#[derive(sqlx::FromRow)]
struct CatalogLine {
    id: i64,
    title: String,
    section: String,
    system: String,
    level: String,
    risk: String,
    description: String,
    owner_name: String,
    has_owner: bool,
    privileged: bool,
    max_hours: Option<i32>,
    max_days: Option<i32>,
    monthly_cost: Option<f64>,
    chain: Vec<String>,
    kind: String,
}

/// What the cart changes for the person, with roles resolved into their rights.
struct CartChange {
    /// Right → cart entries that grant it.
    wanted: HashMap<i64, Vec<String>>,
    /// Rights the person has today.
    before: HashSet<i64>,
    /// Rights the person keeps: granted directly, and the roles they come from.
    held: HashMap<i64, (bool, Vec<String>)>,
}

/// `give_up`: directly assigned rights that are given up in the same request.
async fn cart_change(
    conn: &mut PgConnection,
    person_id: i64,
    items: &[BatchItem],
    give_up: &[i64],
) -> ApiResult<CartChange> {
    let mut wanted: HashMap<i64, Vec<String>> = HashMap::new();
    for item in items {
        match (item.catalog_id, item.role_id) {
            (Some(c), None) => wanted.entry(c).or_default().push(format!("c{c}")),
            (None, Some(r)) => {
                let contents: Vec<i64> = sqlx::query_scalar("SELECT catalog_id FROM role_items WHERE role_id = $1")
                    .bind(r)
                    .fetch_all(&mut *conn)
                    .await?;
                for c in contents {
                    wanted.entry(c).or_default().push(format!("r{r}"));
                }
            }
            _ => return Err(ApiError::invalid("Bitte genau ein Recht oder eine Rolle wählen.")),
        }
    }
    let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
        "SELECT g.catalog_id, r.name FROM person_grants g LEFT JOIN roles r ON r.id = g.role_id WHERE g.person_id = $1",
    )
    .bind(person_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut held: HashMap<i64, (bool, Vec<String>)> = HashMap::new();
    for (c, role) in rows {
        let entry = held.entry(c).or_default();
        match role {
            Some(name) => entry.1.push(crate::rights::role_title(&name)),
            None => entry.0 = true,
        }
    }
    let before = held.keys().copied().collect();
    // Given up: dropped unless it also comes from a role.
    for c in give_up {
        if held.get(c).is_some_and(|(_, roles)| roles.is_empty()) {
            held.remove(c);
        }
    }
    Ok(CartChange { wanted, before, held })
}

impl CartChange {
    /// Rights the person has once the request is fulfilled.
    fn after(&self) -> HashSet<i64> {
        self.wanted.keys().chain(self.held.keys()).copied().collect()
    }
}

/// Conflicts between what the person keeps and the cart (also within the cart).
pub async fn cart_conflicts(
    conn: &mut PgConnection,
    person_id: i64,
    items: &[BatchItem],
    give_up: &[i64],
) -> ApiResult<Vec<CartConflict>> {
    let change = cart_change(&mut *conn, person_id, items, give_up).await?;
    conflicts_of(conn, &change, items).await
}

async fn conflicts_of(
    conn: &mut PgConnection,
    change: &CartChange,
    items: &[BatchItem],
) -> ApiResult<Vec<CartConflict>> {
    let CartChange { wanted, held, .. } = change;
    let ids: Vec<i64> = change.after().into_iter().collect();
    let pairs: Vec<(i64, String, i64, String, String)> = sqlx::query_as(
        "SELECT x.a_id, ca.title, x.b_id, cb.title, x.reason FROM catalog_conflicts x
         JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         WHERE x.a_id = ANY ($1) AND x.b_id = ANY ($1) ORDER BY ca.title, cb.title",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let side = |id: i64, title: String| {
        let has = held.get(&id);
        ConflictSide {
            catalog_id: id,
            title,
            // What the person already has does not come from the cart.
            key: if has.is_some() {
                String::new()
            } else {
                wanted.get(&id).and_then(|k| k.first()).cloned().unwrap_or_default()
            },
            held: has.is_some(),
            removable: has.is_some_and(|(direct, roles)| *direct && roles.is_empty()),
            via: has
                .map(
                    |(direct, roles)| if *direct && roles.is_empty() { "direkt".to_string() } else { roles.join(", ") },
                )
                .unwrap_or_default(),
        }
    };
    // Match the unconditional conflicts_within check in requests::create_batch.
    let direct: HashSet<_> = items.iter().filter_map(|item| item.catalog_id).collect();
    Ok(pairs
        .into_iter()
        .map(|(a_id, a, b_id, b, reason)| CartConflict {
            exception_allowed: !(direct.contains(&a_id) && direct.contains(&b_id)),
            reason,
            a: side(a_id, a),
            b: side(b_id, b),
        })
        // The cart does not cause existing violations unrelated to it.
        .filter(|c| !(c.a.held && c.b.held))
        .collect())
}

pub async fn check(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<CartInput>,
) -> ApiResult<Json<CartCheck>> {
    if input.items.len() > 25 || input.give_up.len() > 25 {
        return Err(ApiError::invalid("Ein Sammelantrag enthält 1 bis 25 Rechte oder Rollen."));
    }
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let person = visible_person(&mut tx, &viewer, input.person_id).await?;
    if !person.my_level.can_request() {
        return Err(ApiError::forbidden("Du darfst in diesem Bereich keine Anträge stellen."));
    }
    let change = cart_change(&mut tx, person.id, &input.items, &input.give_up).await?;
    let conflicts = conflicts_of(&mut tx, &change, &input.items).await?;
    let after = change.after();
    let changed: Vec<i64> = change.before.symmetric_difference(&after).copied().collect();
    let prices = sqlx::query_as::<_, (i64, f64)>(
        "SELECT id, monthly_cost::float8 FROM catalog WHERE id = ANY ($1) AND monthly_cost IS NOT NULL",
    )
    .bind(&changed)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    Ok(Json(CartCheck { conflicts, cost: cost_of_change(&change.before, &after, &prices) }))
}

/// Cost per month of the change from `before` to `after` (rights of the person).
fn cost_of_change(before: &HashSet<i64>, after: &HashSet<i64>, prices: &HashMap<i64, f64>) -> CartCost {
    let mut cost = CartCost::default();
    for right in after.difference(before) {
        match prices.get(right) {
            Some(price) => cost.monthly += price,
            None => cost.unpriced += 1,
        }
    }
    cost.monthly -= before.difference(after).filter_map(|right| prices.get(right)).sum::<f64>();
    cost.monthly = (cost.monthly * 100.0).round() / 100.0;
    cost
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(before: &[i64], after: &[i64]) -> CartCost {
        let prices = HashMap::from([(1, 33.7), (2, 25.0), (3, 0.1), (4, 0.2)]);
        cost_of_change(&before.iter().copied().collect(), &after.iter().copied().collect(), &prices)
    }

    #[test]
    fn only_additional_rights_cost_extra() {
        assert_eq!(cost(&[1], &[1, 2]), CartCost { monthly: 25.0, unpriced: 0 });
    }

    #[test]
    fn rights_given_up_are_deducted() {
        assert_eq!(cost(&[1], &[2]), CartCost { monthly: -8.7, unpriced: 0 });
    }

    #[test]
    fn rights_without_a_price_are_counted_not_taken_as_free() {
        assert_eq!(cost(&[8], &[2, 8, 9]), CartCost { monthly: 25.0, unpriced: 1 });
    }

    #[test]
    fn sums_are_rounded_to_cents() {
        assert_eq!(cost(&[], &[3, 4]).monthly, 0.3);
    }
}
