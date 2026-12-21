//! What changes for a person if a request is approved: only the rights that matter for the decision
//! (same resource or application as the request, or in conflict with it), never all rights of the person.

use model::dto::{Change, ImpactItem, ImpactState, System};

/// A right the request asks for (for a role: each right of the role).
pub struct Wanted {
    pub catalog_id: i64,
    pub title: String,
    pub system: String,
    /// Resource or application, see [`group_key`].
    pub group: String,
}

/// A right the person holds today, with where it comes from.
pub struct Held {
    pub catalog_id: i64,
    pub title: String,
    pub system: String,
    pub group: String,
    pub direct: bool,
    /// Role titles ("Rolle …").
    pub roles: Vec<String>,
}

/// What the request is about: a single right or a role (by title, "Rolle …").
pub enum Target<'a> {
    Right,
    Role(&'a str),
}

/// Rights of the same resource or application belong together: "ERP · …" by the part before the dot,
/// everything else by the catalog's resource name (folder, team, mailbox).
pub fn group_key(title: &str, name: &str) -> String {
    match title.split_once(" · ") {
        Some((app, _)) => app.trim().to_string(),
        None => name.trim().to_string(),
    }
}

pub fn build(
    change: Change,
    target: Target,
    wanted: &[Wanted],
    held: &[Held],
    conflicts: &[(i64, i64, String)],
) -> Vec<ImpactItem> {
    let wanted_ids: Vec<i64> = wanted.iter().map(|w| w.catalog_id).collect();
    let held_ids: Vec<i64> = held.iter().map(|h| h.catalog_id).collect();
    // Conflict reason of a right with one of `partners` (only when something is added).
    let conflict_with = |id: i64, partners: &[i64]| -> String {
        if change == Change::Revoke {
            return String::new();
        }
        conflicts
            .iter()
            .find(|(a, b, _)| (*a == id && partners.contains(b)) || (*b == id && partners.contains(a)))
            .map(|(_, _, reason)| reason.clone())
            .unwrap_or_default()
    };
    let all_ids: Vec<i64> = wanted_ids.iter().chain(&held_ids).copied().collect();
    let mut items = Vec::new();
    for h in held.iter().filter(|h| !wanted_ids.contains(&h.catalog_id)) {
        let conflict = conflict_with(h.catalog_id, &wanted_ids);
        if conflict.is_empty() && !wanted.iter().any(|w| w.group == h.group) {
            continue;
        }
        items.push(item(h.catalog_id, &h.title, &h.system, ImpactState::Kept, via(h.direct, &h.roles), conflict));
    }
    for w in wanted {
        let today = held.iter().find(|h| h.catalog_id == w.catalog_id);
        let (state, via_text) = match (change, today) {
            (Change::Grant, Some(h)) => (ImpactState::Kept, via(h.direct, &h.roles)),
            (Change::Grant, None) => (ImpactState::Added, String::new()),
            (Change::Revoke, None) => continue,
            (Change::Revoke, Some(h)) => {
                // What remains once the revoked source is gone.
                let (direct, roles): (bool, Vec<String>) = match target {
                    Target::Right => (false, h.roles.clone()),
                    Target::Role(role) => (h.direct, h.roles.iter().filter(|r| r.as_str() != role).cloned().collect()),
                };
                if direct || !roles.is_empty() {
                    (ImpactState::Kept, via(direct, &roles))
                } else {
                    (ImpactState::Removed, via(h.direct, &h.roles))
                }
            }
        };
        items.push(item(w.catalog_id, &w.title, &w.system, state, via_text, conflict_with(w.catalog_id, &all_ids)));
    }
    items.sort_by(|a, b| (a.state != ImpactState::Kept, &a.title).cmp(&(b.state != ImpactState::Kept, &b.title)));
    items
}

fn item(catalog_id: i64, title: &str, system: &str, state: ImpactState, via: String, conflict: String) -> ImpactItem {
    ImpactItem { catalog_id, title: title.to_string(), system: System::parse(system), state, via, conflict }
}

fn via(direct: bool, roles: &[String]) -> String {
    let mut sources: Vec<String> = Vec::new();
    if direct {
        sources.push("direkt".into());
    }
    sources.extend(roles.iter().cloned());
    sources.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(id: i64, title: &str, system: &str) -> Wanted {
        Wanted { catalog_id: id, title: title.into(), system: system.into(), group: group_key(title, title) }
    }

    fn held(id: i64, title: &str, system: &str, direct: bool, roles: &[&str]) -> Held {
        Held {
            catalog_id: id,
            title: title.into(),
            system: system.into(),
            group: group_key(title, title),
            direct,
            roles: roles.iter().map(|r| r.to_string()).collect(),
        }
    }

    fn states(items: &[ImpactItem]) -> Vec<(i64, ImpactState)> {
        items.iter().map(|i| (i.catalog_id, i.state)).collect()
    }

    #[test]
    fn role_items_already_held_are_kept() {
        let items = build(
            Change::Grant,
            Target::Role("Rolle Messeteam"),
            &[wanted(1, "CRM, Benutzer", "ad"), wanted(2, "Team Messe", "entra")],
            &[held(1, "CRM, Benutzer", "ad", true, &[])],
            &[],
        );
        assert_eq!(states(&items), vec![(1, ImpactState::Kept), (2, ImpactState::Added)]);
        assert_eq!(items[0].via, "direkt");
    }

    #[test]
    fn grant_adds_and_keeps_same_application() {
        let items = build(
            Change::Grant,
            Target::Right,
            &[wanted(3, "ERP · Zahlungen freigeben", "manual")],
            &[held(4, "ERP · Buchungen erfassen", "manual", false, &["Rolle Buchhaltung"])],
            &[],
        );
        assert_eq!(states(&items), vec![(4, ImpactState::Kept), (3, ImpactState::Added)]);
        assert_eq!(items[0].via, "Rolle Buchhaltung");
        assert_eq!(items[1].system, System::Manual);
    }

    #[test]
    fn group_key_by_application_or_resource() {
        assert_eq!(group_key("ERP · Zahlungen freigeben", "ERP · Zahlungen freigeben"), "ERP");
        assert_eq!(group_key("Ordner Marketing, lesen", "Marketing"), "Marketing");
    }

    #[test]
    fn other_resource_of_the_same_system_is_hidden() {
        let mut other = held(7, "Ordner Vertrieb, ändern", "files", true, &[]);
        other.group = "Vertrieb".into();
        let mut same = held(8, "Ordner Marketing, ändern", "files", true, &[]);
        same.group = "Marketing".into();
        let mut asked = wanted(9, "Ordner Marketing, lesen", "files");
        asked.group = "Marketing".into();
        let items = build(Change::Grant, Target::Right, &[asked], &[other, same], &[]);
        assert_eq!(states(&items), vec![(8, ImpactState::Kept), (9, ImpactState::Added)]);
    }

    #[test]
    fn unrelated_system_is_hidden() {
        let items = build(
            Change::Grant,
            Target::Right,
            &[wanted(3, "ERP · Zahlungen freigeben", "manual")],
            &[held(5, "Postfach Vertrieb", "exchange", true, &[])],
            &[],
        );
        assert_eq!(states(&items), vec![(3, ImpactState::Added)]);
    }

    #[test]
    fn conflict_partner_is_shown_with_reason() {
        let items = build(
            Change::Grant,
            Target::Right,
            &[wanted(3, "ERP · Zahlungen freigeben", "manual")],
            &[held(6, "Ordner Finanzen, ändern", "files", true, &[])],
            &[(6, 3, "Vier Augen".into())],
        );
        assert_eq!(states(&items), vec![(6, ImpactState::Kept), (3, ImpactState::Added)]);
        assert!(items.iter().all(|i| i.conflict == "Vier Augen"));
    }

    #[test]
    fn revoke_via_role_stays() {
        let items = build(
            Change::Revoke,
            Target::Right,
            &[wanted(1, "CRM, Benutzer", "ad")],
            &[held(1, "CRM, Benutzer", "ad", true, &["Rolle Vertrieb"])],
            &[],
        );
        assert_eq!(states(&items), vec![(1, ImpactState::Kept)]);
        assert_eq!(items[0].via, "Rolle Vertrieb");
    }

    #[test]
    fn revoke_direct_is_removed() {
        let items = build(
            Change::Revoke,
            Target::Right,
            &[wanted(1, "CRM, Benutzer", "ad")],
            &[held(1, "CRM, Benutzer", "ad", true, &[])],
            &[],
        );
        assert_eq!(states(&items), vec![(1, ImpactState::Removed)]);
    }

    #[test]
    fn revoke_role_keeps_rights_from_other_sources() {
        let items = build(
            Change::Revoke,
            Target::Role("Rolle Messeteam"),
            &[wanted(1, "CRM, Benutzer", "ad"), wanted(2, "Team Messe", "entra")],
            &[
                held(1, "CRM, Benutzer", "ad", true, &["Rolle Messeteam"]),
                held(2, "Team Messe", "entra", false, &["Rolle Messeteam"]),
            ],
            &[],
        );
        assert_eq!(states(&items), vec![(1, ImpactState::Kept), (2, ImpactState::Removed)]);
    }

    #[test]
    fn manual_request_is_empty() {
        let items = build(Change::Grant, Target::Right, &[], &[held(5, "Postfach", "exchange", true, &[])], &[]);
        assert!(items.is_empty());
    }
}
