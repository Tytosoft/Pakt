//! Data formats for commissioning: settings in the app, setup on first start,
//! self-check, sample data, structure from the directory, and agents with a one-time code.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dto::{AreaKind, NamedId, Risk, SnapshotInfo, System};

// ---------------------------------------------------------------- Settings

/// Sections of the settings.
pub const SETTINGS: [&str; 5] = ["mail", "teams", "ticket", "microsoft", "fristen"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SettingsSection {
    pub key: String,
    /// none = not set up, env = environment variables, db = maintained in the app.
    pub source: String,
    pub values: BTreeMap<String, String>,
    /// Which secrets are stored (never the value itself).
    pub secrets: BTreeMap<String, bool>,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SettingsPage {
    /// Can only be maintained via environment variables (PAKT_SETTINGS_LOCKED=1).
    pub locked: bool,
    pub sections: Vec<SettingsSection>,
    /// Own address for the test mail.
    pub test_to: String,
    /// Redirect address for the app registration at Microsoft.
    pub redirect_uri: String,
}

/// Empty secret = leave unchanged.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SettingsInput {
    pub values: BTreeMap<String, String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    /// Only for the connection check: recipient of the test mail.
    #[serde(default)]
    pub to: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TestResult {
    pub ok: bool,
    pub message: String,
}

// ---------------------------------------------------------------- Setup

/// First step of the wizard: company and first administrator account.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SetupInput {
    /// One-time code from the log or from the file `setup-code.txt`.
    pub code: String,
    pub company: String,
    pub username: String,
    pub display_name: String,
    pub email: String,
    pub password: String,
    /// Interface language of the first administrator ("de" or "en"); anything else becomes "en".
    #[serde(default)]
    pub language: String,
}

/// Before login: does the address the browser is currently using match?
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SetupInfo {
    pub open: bool,
    pub base_url: String,
    pub address_ok: bool,
    pub https: bool,
    pub version: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SetupStep {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub done: bool,
    /// Does not count towards progress.
    pub optional: bool,
    /// Page in the UI, e.g. `verwaltung-einstellungen`.
    pub link: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SetupProgress {
    pub percent: u32,
    pub steps: Vec<SetupStep>,
    pub dismissed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DismissInput {
    pub dismissed: bool,
}

// ---------------------------------------------------------------- Self-check

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SelfCheck {
    pub group: String,
    pub name: String,
    /// ok, warn, fail
    pub state: String,
    pub detail: String,
    /// What to do (empty if ok).
    pub hint: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SelfCheckReport {
    pub status: String,
    pub at: String,
    pub checks: Vec<SelfCheck>,
}

// ---------------------------------------------------------------- Sample data

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CountLine {
    pub label: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DemoInfo {
    pub present: bool,
    pub counts: Vec<CountLine>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DemoRemoveInput {
    /// Exact confirmation text required to remove sample data.
    pub confirm: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DemoResult {
    pub removed: Vec<CountLine>,
    /// What is attached to real data and therefore stays.
    pub kept: Vec<String>,
}

pub const DEMO_CONFIRM: &str = "Beispieldaten entfernen";

// ---------------------------------------------------------------- Structure from the directory

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdoptOu {
    /// "Firma/Vertrieb/Innendienst"
    pub path: String,
    pub name: String,
    pub parent: String,
    pub depth: u32,
    /// Active accounts in this OU (without sub-OUs).
    pub accounts: u32,
    /// Area of the same name, if it already exists.
    pub area_id: Option<i64>,
    pub area_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdoptAccount {
    pub system: String,
    pub login: String,
    pub name: String,
    pub mail: String,
    pub employee_id: String,
    pub department: String,
    pub job_title: String,
    pub ou: String,
    /// Suggestion: looks like a service account (not preselected).
    pub service: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdoptGroup {
    pub system: String,
    pub name: String,
    pub description: String,
    pub members: u32,
    /// Suggestion for the catalogue.
    pub title: String,
    pub section: String,
    pub level: String,
    pub target_system: String,
    pub tech: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdoptPage {
    pub ous: Vec<AdoptOu>,
    pub accounts: Vec<AdoptAccount>,
    pub groups: Vec<AdoptGroup>,
    pub areas: Vec<NamedId>,
    pub systems: Vec<SnapshotInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdoptAreaInput {
    pub ou: String,
    pub name: String,
    pub kind: AreaKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdoptPersonInput {
    pub system: String,
    pub login: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdoptGroupInput {
    pub system: String,
    pub name: String,
    pub title: String,
    pub section: String,
    pub level: String,
    pub risk: Risk,
    pub target_system: System,
    pub tech: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdoptInput {
    /// Area under which new areas are created and where people without a matching OU end up.
    pub root_area: i64,
    pub areas: Vec<AdoptAreaInput>,
    pub persons: Vec<AdoptPersonInput>,
    pub groups: Vec<AdoptGroupInput>,
    /// Adopt existing memberships as rights (treated as fulfilled).
    pub memberships: bool,
    /// false = check only.
    pub apply: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdoptResult {
    pub applied: bool,
    pub areas: u32,
    pub persons: u32,
    pub catalog: u32,
    pub grants: u32,
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------- Agent with one-time code

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnrollInput {
    pub code: String,
    #[serde(default)]
    pub host: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnrollResult {
    pub token: String,
    pub name: String,
}

// ---------------------------------------------------------------- Release channels

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelInput {
    /// stable or preview
    pub channel: String,
}
