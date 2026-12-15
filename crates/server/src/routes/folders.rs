//! Folder tree with access paths: who reaches which folder, with which level and via which
//! groups. Based on the ACLs and groups from the agent's latest snapshot. Administrators
//! and whoever sees the top-level company may view this.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::Json;
use axum::extract::{Query, State};
use model::dto::{AccessPath, AclEntry, FolderAccess, FolderDetail, FolderNode, FolderTree, NamedId};
use serde::Deserialize;
use sqlx::PgConnection;

use super::sync::{sees_unassigned, snapshot_infos};
use crate::auth::Viewer;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

// ---------------------------------------------------------------- Levels

/// Level from the file permissions, with rank (higher = more).
pub fn rights_level(rights: &str, deny: bool) -> (&'static str, u8) {
    if deny {
        return ("Verweigert", 0);
    }
    let has = |needle: &str| rights.split(',').any(|r| r.trim().eq_ignore_ascii_case(needle));
    if has("FullControl") {
        ("Vollzugriff", 5)
    } else if has("Modify") {
        ("Ändern", 4)
    } else if has("Write") || has("CreateFiles") || has("AppendData") || has("WriteData") {
        ("Schreiben", 3)
    } else if has("ReadAndExecute") || has("Read") || has("ListDirectory") {
        ("Lesen", 2)
    } else {
        ("Spezial", 1)
    }
}

/// "BEISPIEL\\\\GG_Vertrieb" → "gg_vertrieb"
fn short(identity: &str) -> String {
    identity.rsplit('\\').next().unwrap_or(identity).to_lowercase()
}

// ---------------------------------------------------------------- Paths

/// Return the parent folder, or an empty path for the share itself.
fn parent_of(path: &str) -> String {
    let unc = path.starts_with("\\\\");
    let body = path.trim_start_matches('\\');
    let parts: Vec<&str> = body.split('\\').filter(|p| !p.is_empty()).collect();
    let root = if unc { 2 } else { 1 };
    if parts.len() <= root {
        return String::new();
    }
    let joined = parts[..parts.len() - 1].join("\\");
    if unc { format!("\\\\{joined}") } else { joined }
}

fn name_of(path: &str) -> String {
    if parent_of(path).is_empty() { path.to_string() } else { path.rsplit('\\').next().unwrap_or(path).to_string() }
}

// ---------------------------------------------------------------- Directory

struct Ace {
    identity: String,
    kind: String,
    rights: String,
    inherited: bool,
    deny: bool,
}

/// Groups from AD: members (resolved, as reported by the agent) and groups within groups.
struct Groups {
    members: HashMap<String, BTreeSet<String>>,
    nested: HashMap<String, Vec<String>>,
    names: HashMap<String, String>,
}

async fn load_groups(conn: &mut PgConnection) -> ApiResult<Groups> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT group_name, lower(login) FROM directory_members WHERE system = 'ad'")
            .fetch_all(&mut *conn)
            .await?;
    let mut groups = Groups { members: HashMap::new(), nested: HashMap::new(), names: HashMap::new() };
    for (group, login) in rows {
        let key = group.to_lowercase();
        groups.names.entry(key.clone()).or_insert(group);
        groups.members.entry(key).or_default().insert(login);
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT group_name, member_group FROM directory_nesting WHERE system = 'ad' ORDER BY member_group",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (group, member) in rows {
        groups.names.entry(group.to_lowercase()).or_insert_with(|| group.clone());
        groups.names.entry(member.to_lowercase()).or_insert_with(|| member.clone());
        groups.nested.entry(group.to_lowercase()).or_default().push(member.to_lowercase());
    }
    Ok(groups)
}

impl Groups {
    fn label(&self, key: &str) -> String {
        self.names.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    /// All paths from a group to the account: via subgroups it is in, otherwise directly.
    /// Depth is limited and each group appears only once per path (cycles in AD).
    fn chains(&self, group: &str, login: &str, seen: &mut Vec<String>) -> Vec<Vec<String>> {
        if seen.len() > 8 || seen.iter().any(|s| s == group) {
            return Vec::new();
        }
        seen.push(group.to_string());
        let mut out = Vec::new();
        for child in self.nested.get(group).into_iter().flatten() {
            for chain in self.chains(child, login, seen) {
                let mut full = vec![group.to_string()];
                full.extend(chain);
                out.push(full);
            }
        }
        seen.pop();
        if out.is_empty() && self.members.get(group).is_some_and(|m| m.contains(login)) {
            out.push(vec![group.to_string()]);
        }
        out
    }

    /// All accounts in the group, including via subgroups.
    fn all_members(&self, group: &str) -> BTreeSet<String> {
        let (mut todo, mut seen, mut out) = (vec![group.to_string()], HashSet::new(), BTreeSet::new());
        while let Some(next) = todo.pop() {
            if seen.len() > 5000 || !seen.insert(next.clone()) {
                continue;
            }
            out.extend(self.members.get(&next).into_iter().flatten().cloned());
            todo.extend(self.nested.get(&next).into_iter().flatten().cloned());
        }
        out
    }
}

type AclRow = (String, String, String, String, bool, bool);

async fn load_acls(conn: &mut PgConnection) -> ApiResult<BTreeMap<String, (String, Vec<Ace>)>> {
    let rows: Vec<AclRow> =
        sqlx::query_as("SELECT path, identity, kind, rights, inherited, deny FROM file_acls ORDER BY lower(path)")
            .fetch_all(conn)
            .await?;
    let mut folders: BTreeMap<String, (String, Vec<Ace>)> = BTreeMap::new();
    for (path, identity, kind, rights, inherited, deny) in rows {
        folders.entry(path.to_lowercase()).or_insert_with(|| (path, Vec::new())).1.push(Ace {
            identity,
            kind,
            rights,
            inherited,
            deny,
        });
    }
    Ok(folders)
}

/// Accounts with access to a folder (without built-in accounts and wide groups).
fn logins_of(aces: &[Ace], groups: &Groups, cache: &mut HashMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for ace in aces.iter().filter(|a| !a.deny) {
        match ace.kind.as_str() {
            "user" => {
                out.insert(short(&ace.identity));
            }
            "group" => {
                let key = short(&ace.identity);
                let members = cache.entry(key.clone()).or_insert_with(|| groups.all_members(&key));
                out.extend(members.iter().cloned());
            }
            _ => {}
        }
    }
    out
}

fn is_finding(ace: &Ace) -> bool {
    !ace.inherited && !ace.deny && matches!(ace.kind.as_str(), "user" | "everyone" | "orphan")
}

async fn allowed(conn: &mut PgConnection, viewer: &Viewer) -> ApiResult<()> {
    if sees_unassigned(conn, viewer).await? {
        Ok(())
    } else {
        Err(ApiError::forbidden("Ordner- und Postfachrechte sehen Administratoren und wer die oberste Firma sieht."))
    }
}

async fn catalog_titles(conn: &mut PgConnection) -> ApiResult<HashMap<String, Vec<String>>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT lower(tech), title FROM catalog WHERE system = 'files' ORDER BY title")
            .fetch_all(conn)
            .await?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for (path, title) in rows {
        map.entry(path).or_default().push(title);
    }
    Ok(map)
}

// ---------------------------------------------------------------- Tree

#[derive(Deserialize)]
pub struct TreeQuery {
    /// Only folders this person has access to.
    #[serde(default)]
    person: Option<i64>,
}

pub async fn tree(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<TreeQuery>,
) -> ApiResult<Json<FolderTree>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    allowed(&mut tx, &viewer).await?;
    let groups = load_groups(&mut tx).await?;
    let acls = load_acls(&mut tx).await?;
    let titles = catalog_titles(&mut tx).await?;
    let logins: Option<Vec<String>> = match query.person {
        None => None,
        Some(id) => Some(
            sqlx::query_scalar("SELECT lower(login) FROM directory_accounts WHERE system = 'ad' AND person_id = $1")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?,
        ),
    };
    let mut cache = HashMap::new();
    let mut nodes: BTreeMap<String, FolderNode> = BTreeMap::new();
    for (key, (path, aces)) in &acls {
        let with = logins_of(aces, &groups, &mut cache);
        let everyone = aces.iter().any(|a| a.kind == "everyone" && !a.deny);
        if let Some(mine) = &logins
            && !everyone
            && !mine.iter().any(|login| with.contains(login))
        {
            continue;
        }
        nodes.insert(
            key.clone(),
            FolderNode {
                path: path.clone(),
                name: name_of(path),
                parent: String::new(),
                depth: 0,
                listed: true,
                people: with.len() as u32,
                everyone,
                direct: aces.iter().filter(|a| !a.inherited).count() as u32,
                findings: aces.iter().filter(|a| is_finding(a)).count() as u32,
                catalog: titles.get(key).cloned().unwrap_or_default(),
            },
        );
    }
    // Add intermediate levels so that the tree stays connected.
    let paths: Vec<String> = nodes.values().map(|n| n.path.clone()).collect();
    for path in paths {
        let mut parent = parent_of(&path);
        while !parent.is_empty() && !nodes.contains_key(&parent.to_lowercase()) {
            let catalog = titles.get(&parent.to_lowercase()).cloned().unwrap_or_default();
            nodes.insert(
                parent.to_lowercase(),
                FolderNode { path: parent.clone(), name: name_of(&parent), catalog, ..Default::default() },
            );
            parent = parent_of(&parent);
        }
    }
    // Order as in Explorer: children directly below their folder.
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, node) in &nodes {
        children.entry(parent_of(&node.path).to_lowercase()).or_default().push(key.clone());
    }
    let mut ordered = Vec::new();
    let mut stack: Vec<(String, u32)> = children.get("").into_iter().flatten().rev().map(|k| (k.clone(), 0)).collect();
    while let Some((key, depth)) = stack.pop() {
        if let Some(mut node) = nodes.remove(&key) {
            node.depth = depth;
            node.parent = parent_of(&node.path);
            ordered.push(node);
        }
        for child in children.get(&key).into_iter().flatten().rev() {
            stack.push((child.clone(), depth + 1));
        }
    }
    let persons: Vec<(i64, String)> = sqlx::query_as(
        "SELECT DISTINCT p.id, p.name FROM persons p JOIN directory_accounts d ON d.person_id = p.id AND d.system = 'ad' ORDER BY p.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let systems = snapshot_infos(&mut tx).await?;
    Ok(Json(FolderTree {
        folders: ordered,
        systems,
        persons: persons.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
    }))
}

// ---------------------------------------------------------------- One folder

#[derive(Deserialize)]
pub struct FolderQuery {
    path: String,
}

pub async fn folder(
    State(st): State<AppState>,
    viewer: Viewer,
    Query(query): Query<FolderQuery>,
) -> ApiResult<Json<FolderDetail>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    allowed(&mut tx, &viewer).await?;
    let rows: Vec<(String, String, String, String, bool, bool, String)> = sqlx::query_as(
        "SELECT f.path, f.identity, f.kind, f.rights, f.inherited, f.deny,
                COALESCE((SELECT string_agg(c.title, ', ' ORDER BY c.title) FROM catalog c
                          WHERE c.system = 'files' AND c.target <> ''
                            AND (lower(f.identity) = lower(c.target)
                                 OR right(lower(f.identity), length(c.target) + 1) = '\\' || lower(c.target))), '')
         FROM file_acls f WHERE lower(f.path) = lower($1) ORDER BY f.inherited, f.kind, f.identity",
    )
    .bind(&query.path)
    .fetch_all(&mut *tx)
    .await?;
    let path = rows.first().map(|r| r.0.clone()).ok_or_else(ApiError::not_found)?;
    let groups = load_groups(&mut tx).await?;
    let aces: Vec<Ace> = rows
        .iter()
        .map(|r| Ace { identity: r.1.clone(), kind: r.2.clone(), rights: r.3.clone(), inherited: r.4, deny: r.5 })
        .collect();
    let mut cache = HashMap::new();
    let mut logins = logins_of(&aces, &groups, &mut cache);
    // Whoever is denied access belongs in the list too.
    for ace in aces.iter().filter(|a| a.deny) {
        match ace.kind.as_str() {
            "user" => {
                logins.insert(short(&ace.identity));
            }
            "group" => logins.extend(groups.all_members(&short(&ace.identity))),
            _ => {}
        }
    }
    let list: Vec<String> = logins.iter().cloned().collect();
    let known: HashMap<String, (String, String, bool, Option<i64>, String, String)> = sqlx::query_as::<
        _,
        (String, String, String, bool, Option<i64>, String, String),
    >(
        "SELECT lower(d.login), d.login, d.display_name, d.enabled, p.id, COALESCE(p.name, ''), COALESCE(a.name, '')
             FROM directory_accounts d LEFT JOIN persons p ON p.id = d.person_id LEFT JOIN areas a ON a.id = p.area_id
             WHERE d.system = 'ad' AND lower(d.login) = ANY ($1)",
    )
    .bind(&list)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(key, login, display, enabled, pid, pname, area)| (key, (login, display, enabled, pid, pname, area)))
    .collect();
    // Covered: the person has a right whose group is one of the paths.
    let covered: HashSet<(i64, String)> = sqlx::query_as::<_, (i64, String)>(
        "SELECT g.person_id, lower(c.target) FROM person_grants g JOIN catalog c ON c.id = g.catalog_id WHERE c.target <> '' AND c.system IN ('files', 'ad')",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();

    let mut people = Vec::new();
    for login in &list {
        let mut paths = Vec::new();
        let mut best = ("Spezial", 0u8);
        let mut denied = false;
        let mut backed = false;
        let info = known.get(login);
        let person = info.and_then(|i| i.3);
        for ace in &aces {
            let (level, rank) = rights_level(&ace.rights, ace.deny);
            let key = short(&ace.identity);
            let chains: Vec<Vec<String>> = match ace.kind.as_str() {
                "user" if key == *login => vec![vec![]],
                "group" => groups.chains(&key, login, &mut Vec::new()),
                _ => continue,
            };
            if chains.is_empty() {
                continue;
            }
            if ace.deny {
                denied = true;
            } else if rank > best.1 {
                best = (level, rank);
            }
            for chain in chains {
                if let Some(pid) = person
                    && chain.iter().any(|g| covered.contains(&(pid, g.clone())))
                {
                    backed = true;
                }
                let steps = if chain.is_empty() {
                    vec!["direkt in der ACL".to_string()]
                } else {
                    chain.iter().map(|g| groups.label(g)).collect()
                };
                paths.push(AccessPath { steps, rights: level.to_string(), inherited: ace.inherited, deny: ace.deny });
            }
        }
        if paths.is_empty() {
            continue;
        }
        paths.dedup();
        people.push((
            if denied { 0 } else { best.1 },
            FolderAccess {
                person_id: person,
                name: info
                    .map(|i| {
                        if !i.4.is_empty() {
                            i.4.clone()
                        } else if !i.1.is_empty() {
                            i.1.clone()
                        } else {
                            i.0.clone()
                        }
                    })
                    .unwrap_or_else(|| login.clone()),
                login: info.map(|i| i.0.clone()).unwrap_or_else(|| login.clone()),
                area_name: info.map(|i| i.5.clone()).unwrap_or_default(),
                level: if denied { "Verweigert".into() } else { best.0.into() },
                enabled: info.is_none_or(|i| i.2),
                covered: backed,
                paths,
            },
        ));
    }
    people.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
    let everyone = aces
        .iter()
        .filter(|a| a.kind == "everyone" && !a.deny)
        .map(|a| format!("{} · {}", a.identity, rights_level(&a.rights, false).0))
        .collect();
    let catalog = catalog_titles(&mut tx).await?.remove(&path.to_lowercase()).unwrap_or_default();
    let entries = rows
        .into_iter()
        .map(|(_, identity, kind, rights, inherited, deny, catalog)| {
            let finding = match kind.as_str() {
                _ if inherited || deny => String::new(),
                "user" => "Benutzer direkt in der ACL".to_string(),
                "everyone" => format!("„{identity}“ hat Zugriff"),
                "orphan" => "verwaiste SID".to_string(),
                _ => String::new(),
            };
            AclEntry { identity, kind, rights, inherited, deny, catalog, finding }
        })
        .collect();
    Ok(Json(FolderDetail { path, catalog, entries, people: people.into_iter().map(|p| p.1).collect(), everyone }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_from_rights() {
        assert_eq!(rights_level("Modify, Synchronize", false).0, "Ändern");
        assert_eq!(rights_level("ReadAndExecute, Synchronize", false).0, "Lesen");
        assert_eq!(rights_level("FullControl", false).0, "Vollzugriff");
        assert_eq!(rights_level("FullControl", true).0, "Verweigert");
        assert_eq!(rights_level("-1610612736", false).0, "Spezial");
    }

    #[test]
    fn unc_parents() {
        assert_eq!(parent_of("\\\\fs01\\Daten\\Vertrieb"), "\\\\fs01\\Daten");
        assert_eq!(parent_of("\\\\fs01\\Daten"), "");
        assert_eq!(parent_of("D:\\Daten\\X"), "D:\\Daten");
        assert_eq!(parent_of("D:"), "");
        assert_eq!(name_of("\\\\fs01\\Daten\\Vertrieb"), "Vertrieb");
    }

    #[test]
    fn chains_prefer_nested_groups_and_survive_circles() {
        let mut g = Groups { members: HashMap::new(), nested: HashMap::new(), names: HashMap::new() };
        g.members.insert("dl".into(), BTreeSet::from(["anna".to_string(), "ben".to_string()]));
        g.members.insert("gg".into(), BTreeSet::from(["anna".to_string()]));
        g.nested.insert("dl".into(), vec!["gg".into()]);
        g.nested.insert("gg".into(), vec!["dl".into()]);
        assert_eq!(g.chains("dl", "anna", &mut Vec::new()), vec![vec!["dl".to_string(), "gg".to_string()]]);
        assert_eq!(g.chains("dl", "ben", &mut Vec::new()), vec![vec!["dl".to_string()]]);
        assert!(g.chains("dl", "carla", &mut Vec::new()).is_empty());
        assert_eq!(g.all_members("gg").len(), 2);
    }
}
