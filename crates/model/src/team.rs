//! 'My team': slim view for managers (without technical details such as group identifiers).

use serde::{Deserialize, Serialize};

use crate::dto::{Change, PersonKind, RightKind, Status};

/// Where a person stands from the manager's point of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamPhase {
    Active,
    Joining,
    Leaving,
    Left,
}

impl TeamPhase {
    /// External staff always have a contract end; it only counts as an exit once one has been reported (with a reason).
    pub fn from_status(status: Status, exit_date: &str, kind: PersonKind, exit_reported: bool) -> TeamPhase {
        let leaving = !exit_date.is_empty() && (kind != PersonKind::External || exit_reported);
        match status {
            Status::Left => TeamPhase::Left,
            _ if leaving => TeamPhase::Leaving,
            Status::Joining => TeamPhase::Joining,
            _ => TeamPhase::Active,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamPage {
    /// The manager's area (new people are placed there).
    pub area_name: String,
    pub members: Vec<TeamMember>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamMember {
    pub id: i64,
    pub name: String,
    pub function: String,
    /// Date in YYYY-MM-DD format.
    pub entry_date: String,
    /// `YYYY-MM-DD`, empty without an exit.
    pub exit_date: String,
    pub status: Status,
    pub grants: u32,
    pub phase: TeamPhase,
    #[serde(default)]
    pub kind: PersonKind,
    /// This manager reported the exit themselves and it has not been carried out yet.
    #[serde(default)]
    pub can_cancel: bool,
    /// Exit: completed items and all IT items (checklist, returns, revocations).
    pub progress_done: u32,
    pub progress_total: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamPersonView {
    pub member: TeamMember,
    pub email: String,
    pub grants: Vec<TeamGrant>,
    pub requests: Vec<TeamRequest>,
    pub exit_reason: String,
    pub exit_urgent: bool,
    /// Entry: open items and all items of the entry checklist.
    pub onboarding_open: u32,
    pub onboarding_total: u32,
    /// Equipment: issued devices, cards and keys, then the ticked questions with status.
    #[serde(default)]
    pub equipment: Vec<TeamEquipment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EquipmentState {
    /// Ticked, IT has not completed the item yet.
    Requested,
    /// Ticked and completed.
    Ready,
    /// Actually issued (devices and checklists).
    Issued,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamEquipment {
    /// Device or question without 'needed?', e.g. 'Laptop' or 'Laptop NB-0042'.
    pub title: String,
    pub state: EquipmentState,
    /// `DD.MM.YYYY`: issued on, completed on or due on.
    pub date: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamGrant {
    pub catalog_id: i64,
    pub title: String,
    pub section: String,
    /// Date in DD.MM.YYYY format.
    pub since: String,
    /// `DD.MM.YYYY`, empty without a fixed term.
    pub valid_until: String,
    /// Comes via a role (so it cannot be revoked individually).
    pub role_id: Option<i64>,
    pub role_name: String,
    #[serde(default)]
    pub kind: RightKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamRequest {
    pub id: i64,
    pub title: String,
    pub change: Change,
    /// Name and role of the next approver.
    pub waiting_for: String,
}

/// Request rights for a team member: from the catalogue and/or free text for a missing right.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TeamRightsInput {
    #[serde(default)]
    pub catalog_ids: Vec<i64>,
    #[serde(default)]
    pub missing: String,
    pub reason: String,
}

/// A directly granted right is no longer needed (revocation request).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamRevokeInput {
    pub catalog_id: i64,
    pub reason: String,
}

/// A role no longer fits: notice to the area's administrators.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamRoleHintInput {
    pub role_id: i64,
    pub reason: String,
}

/// What the entry form needs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamForm {
    pub area_name: String,
    pub questions: Vec<TeamQuestion>,
    pub catalog: Vec<TeamCatalogItem>,
    pub colleagues: Vec<TeamColleague>,
}

/// Question to the manager (template with `ask_manager`), e.g. 'Laptop needed?'.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamQuestion {
    pub template_id: i64,
    pub title: String,
    pub hint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamCatalogItem {
    pub id: i64,
    pub title: String,
    pub section: String,
    pub description: String,
    pub risk: crate::dto::Risk,
    #[serde(default)]
    pub kind: RightKind,
}

/// A team member as a template: 'Rights like ...' (directly granted only; roles come via the rules).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TeamColleague {
    pub id: i64,
    pub name: String,
    pub function: String,
    pub catalog_ids: Vec<i64>,
}

/// Report an entry.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewTeamPerson {
    pub name: String,
    #[serde(default)]
    pub email: String,
    /// Date in YYYY-MM-DD format.
    pub entry_date: String,
    pub function: String,
    pub kind: crate::dto::PersonKind,
    /// Contractors must have a contract end date (`YYYY-MM-DD`).
    #[serde(default)]
    pub exit_date: String,
    /// Ticked questions (template IDs).
    #[serde(default)]
    pub answers: Vec<i64>,
    #[serde(default)]
    pub catalog_ids: Vec<i64>,
    #[serde(default)]
    pub missing: String,
}

/// Report an exit: last working day, reason, immediate dismissal (notify IT with priority).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TeamExitInput {
    pub date: String,
    pub reason: String,
    #[serde(default)]
    pub urgent: bool,
}

/// Exit file for IT.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OffboardingView {
    pub person_id: i64,
    pub name: String,
    pub manager: String,
    /// Date in DD.MM.YYYY format.
    pub exit_date: String,
    pub exit_reason: String,
    pub urgent: bool,
    pub left: bool,
    pub done: u32,
    pub total: u32,
    /// Exit items from the templates and returns.
    pub checklist: Vec<crate::dto::ChecklistItemView>,
    /// Revocation and blocking tasks since the exit.
    pub tasks: Vec<crate::dto::TaskView>,
    /// Before the exit: rights that will be revoked the next day.
    pub preview: Vec<OffboardingPreview>,
    /// May 'carry out now' (admin, fulfiller or manager; not for themselves).
    pub can_execute: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OffboardingPreview {
    pub title: String,
    pub system: crate::dto::System,
    /// Date in DD.MM.YYYY format.
    pub revoke_on: String,
}
