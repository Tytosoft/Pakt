//! Access rules.
//!
//! Areas form a tree: company → subsidiary → area. An account gets levels through its own
//! assignments and through its account groups. A level on an area also applies to all areas
//! below it. Per area, the highest level counts. Administrators have "Manage" everywhere.
//! Without an assignment, an account does not see the area.
//!
//! Two-factor sign-in is mandatory for all members of an account group that requires it.
//! Everyone else, administrators included, can set it up voluntarily under "My account".

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// An account's level in an area. The variant order is the ranking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    None,
    /// See people and rights.
    View,
    /// Additionally request rights and ask for removals.
    Request,
    /// Additionally change rights directly and approve requests.
    Manage,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::None => "kein Zugriff",
            Level::View => "Sehen",
            Level::Request => "Anfragen",
            Level::Manage => "Verwalten",
        }
    }

    pub fn as_i64(self) -> i64 {
        match self {
            Level::None => 0,
            Level::View => 1,
            Level::Request => 2,
            Level::Manage => 3,
        }
    }

    pub fn from_i64(value: i64) -> Level {
        match value {
            1 => Level::View,
            2 => Level::Request,
            3 => Level::Manage,
            _ => Level::None,
        }
    }

    pub fn can_view(self) -> bool {
        self >= Level::View
    }

    pub fn can_request(self) -> bool {
        self >= Level::Request
    }

    pub fn can_manage(self) -> bool {
        self == Level::Manage
    }
}

/// An area with its parent area.
#[derive(Clone, Copy, Debug)]
pub struct AreaNode {
    pub id: i64,
    pub parent: Option<i64>,
}

/// An assignment that applies to the account in question (directly or via a group).
#[derive(Clone, Copy, Debug)]
pub struct AreaGrant {
    pub area: i64,
    pub level: Level,
}

/// Effective level per area. Areas without access are missing from the result.
pub fn effective_levels(areas: &[AreaNode], grants: &[AreaGrant], is_admin: bool) -> HashMap<i64, Level> {
    if is_admin {
        return areas.iter().map(|area| (area.id, Level::Manage)).collect();
    }
    let parents: HashMap<i64, Option<i64>> = areas.iter().map(|area| (area.id, area.parent)).collect();
    let mut direct: HashMap<i64, Level> = HashMap::new();
    for grant in grants {
        let entry = direct.entry(grant.area).or_default();
        *entry = (*entry).max(grant.level);
    }
    let mut result = HashMap::new();
    for area in areas {
        let mut best = Level::None;
        let mut current = Some(area.id);
        // At most as many steps as there are areas: guards against faulty cycles in the data.
        for _ in 0..=areas.len() {
            let Some(id) = current else { break };
            if let Some(level) = direct.get(&id) {
                best = best.max(*level);
            }
            current = parents.get(&id).copied().flatten();
        }
        if best.can_view() {
            result.insert(area.id, best);
        }
    }
    result
}

/// Must the account use two-factor sign-in? Only via account groups that require it.
pub fn mfa_required(group_requires_mfa: &[bool]) -> bool {
    group_requires_mfa.iter().any(|required| *required)
}

/// Additional level: a single duty in an area without opening the other pages.
/// Like levels, it also applies to all areas below and can coexist with a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Duty {
    /// Reports, CSV and audit report for the area.
    Reports,
    /// Decide recertifications in the area.
    Review,
    /// Data protection: subject access for a person, status of retention periods.
    Privacy,
    /// Search and export the whole audit log (not restricted to areas).
    Audit,
}

impl Duty {
    pub const ALL: [Duty; 4] = [Duty::Reports, Duty::Review, Duty::Privacy, Duty::Audit];

    pub fn slug(self) -> &'static str {
        match self {
            Duty::Reports => "reports",
            Duty::Review => "review",
            Duty::Privacy => "privacy",
            Duty::Audit => "audit",
        }
    }

    pub fn parse(value: &str) -> Option<Duty> {
        Duty::ALL.into_iter().find(|duty| duty.slug() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            Duty::Reports => "Nur Berichte",
            Duty::Review => "Nur Rezertifizieren",
            Duty::Privacy => "Datenschutz",
            Duty::Audit => "Protokoll lesen",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Duty::Reports => "Berichte, CSV-Export und Prüfbericht des Bereichs, ohne Personenseiten und Anträge",
            Duty::Review => "Rezertifizierungen im Bereich sehen und entscheiden",
            Duty::Privacy => "Auskunft nach Art. 15 DSGVO und Stand der Löschfristen",
            Duty::Audit => "das ganze Protokoll durchsuchen und exportieren",
        }
    }
}

/// An additional level on an area that applies to the account.
#[derive(Clone, Copy, Debug)]
pub struct DutyGrant {
    pub area: i64,
    pub duty: Duty,
}

/// Effective additional levels per area (inherited downwards). Administrators have all of them everywhere.
pub fn effective_duties(areas: &[AreaNode], grants: &[DutyGrant], is_admin: bool) -> HashMap<i64, Vec<Duty>> {
    if is_admin {
        return areas.iter().map(|area| (area.id, Duty::ALL.to_vec())).collect();
    }
    let parents: HashMap<i64, Option<i64>> = areas.iter().map(|area| (area.id, area.parent)).collect();
    let mut result: HashMap<i64, Vec<Duty>> = HashMap::new();
    for area in areas {
        let mut found: Vec<Duty> = Vec::new();
        let mut current = Some(area.id);
        for _ in 0..=areas.len() {
            let Some(id) = current else { break };
            for grant in grants.iter().filter(|grant| grant.area == id) {
                if !found.contains(&grant.duty) {
                    found.push(grant.duty);
                }
            }
            current = parents.get(&id).copied().flatten();
        }
        if !found.is_empty() {
            found.sort();
            result.insert(area.id, found);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Vec<AreaNode> {
        // 1 Holding → 2 Subsidiary A → 4 Sales, 5 Marketing; 1 → 3 Subsidiary B → 6 Purchasing
        vec![
            AreaNode { id: 1, parent: None },
            AreaNode { id: 2, parent: Some(1) },
            AreaNode { id: 3, parent: Some(1) },
            AreaNode { id: 4, parent: Some(2) },
            AreaNode { id: 5, parent: Some(2) },
            AreaNode { id: 6, parent: Some(3) },
        ]
    }

    #[test]
    fn grant_applies_to_children_only() {
        let levels = effective_levels(&tree(), &[AreaGrant { area: 2, level: Level::Request }], false);
        assert_eq!(levels.get(&2), Some(&Level::Request));
        assert_eq!(levels.get(&4), Some(&Level::Request));
        assert_eq!(levels.get(&5), Some(&Level::Request));
        assert_eq!(levels.get(&1), None, "parent company stays invisible");
        assert_eq!(levels.get(&6), None, "other subsidiary stays invisible");
    }

    #[test]
    fn highest_level_wins() {
        let grants = [
            AreaGrant { area: 1, level: Level::View },
            AreaGrant { area: 4, level: Level::Manage },
            AreaGrant { area: 2, level: Level::Request },
        ];
        let levels = effective_levels(&tree(), &grants, false);
        assert_eq!(levels.get(&4), Some(&Level::Manage));
        assert_eq!(levels.get(&5), Some(&Level::Request));
        assert_eq!(levels.get(&6), Some(&Level::View));
    }

    #[test]
    fn no_grant_means_nothing_visible() {
        assert!(effective_levels(&tree(), &[], false).is_empty());
    }

    #[test]
    fn admin_manages_everything() {
        let levels = effective_levels(&tree(), &[], true);
        assert_eq!(levels.len(), 6);
        assert!(levels.values().all(|level| *level == Level::Manage));
    }

    #[test]
    fn cycles_do_not_hang() {
        let areas = [AreaNode { id: 1, parent: Some(2) }, AreaNode { id: 2, parent: Some(1) }];
        let levels = effective_levels(&areas, &[AreaGrant { area: 1, level: Level::View }], false);
        assert_eq!(levels.len(), 2);
    }

    #[test]
    fn duties_apply_downwards_and_stand_alone() {
        let duties = effective_duties(
            &tree(),
            &[DutyGrant { area: 2, duty: Duty::Reports }, DutyGrant { area: 4, duty: Duty::Review }],
            false,
        );
        assert_eq!(duties.get(&2), Some(&vec![Duty::Reports]));
        assert_eq!(duties.get(&4), Some(&vec![Duty::Reports, Duty::Review]));
        assert_eq!(duties.get(&1), None);
        assert_eq!(duties.get(&6), None);
        // An additional level does not grant a level.
        assert!(effective_levels(&tree(), &[], false).is_empty());
        assert_eq!(effective_duties(&tree(), &[], true).get(&6).map(Vec::len), Some(4));
    }

    #[test]
    fn mfa_rules() {
        assert!(mfa_required(&[false, true]));
        assert!(!mfa_required(&[false, false]));
        assert!(!mfa_required(&[]), "optional without a group that requires it, administrators included");
    }
}
