//! API data formats. Server and UI use the same types.

use serde::{Deserialize, Serialize};

use crate::access::{Duty, Level};
pub use crate::browse::*;
pub use crate::setup::*;

// ---------------------------------------------------------------- Enumerations

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Ok,
    Warn,
    Bad,
    Info,
    Neutral,
}

impl Tone {
    pub fn class(self) -> &'static str {
        match self {
            Tone::Ok => "ok",
            Tone::Warn => "warn",
            Tone::Bad => "bad",
            Tone::Info => "info",
            Tone::Neutral => "neutral",
        }
    }

    pub fn parse(value: &str) -> Tone {
        match value {
            "ok" => Tone::Ok,
            "warn" => Tone::Warn,
            "bad" => Tone::Bad,
            "info" => Tone::Info,
            _ => Tone::Neutral,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    Ad,
    Files,
    Entra,
    Exchange,
    Manual,
}

impl System {
    pub const ALL: [System; 5] = [System::Ad, System::Files, System::Entra, System::Exchange, System::Manual];

    pub fn slug(self) -> &'static str {
        match self {
            System::Ad => "ad",
            System::Files => "files",
            System::Entra => "entra",
            System::Exchange => "exchange",
            System::Manual => "manual",
        }
    }

    pub fn parse(value: &str) -> System {
        match value {
            "ad" => System::Ad,
            "files" => System::Files,
            "entra" => System::Entra,
            "exchange" => System::Exchange,
            _ => System::Manual,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            System::Ad => "shield",
            System::Files => "folder",
            System::Entra => "cloud",
            System::Exchange => "mail",
            System::Manual => "clipboard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            System::Ad => "Active Directory",
            System::Files => "Dateiserver",
            System::Entra => "Entra ID",
            System::Exchange => "Exchange Online",
            System::Manual => "Handarbeit",
        }
    }
}

/// Kind of right: fixed groups for managers and overviews (licences, folders, …).
/// The section (`section`) stays free-form and orders entries within a kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightKind {
    License,
    Group,
    Mailbox,
    Folder,
    App,
    Remote,
    #[default]
    Other,
}

impl RightKind {
    pub const ALL: [RightKind; 7] = [
        RightKind::License,
        RightKind::Group,
        RightKind::Mailbox,
        RightKind::Folder,
        RightKind::App,
        RightKind::Remote,
        RightKind::Other,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            RightKind::License => "license",
            RightKind::Group => "group",
            RightKind::Mailbox => "mailbox",
            RightKind::Folder => "folder",
            RightKind::App => "app",
            RightKind::Remote => "remote",
            RightKind::Other => "other",
        }
    }

    pub fn parse(value: &str) -> RightKind {
        RightKind::ALL.into_iter().find(|k| k.slug() == value).unwrap_or(RightKind::Other)
    }

    pub fn label(self) -> &'static str {
        match self {
            RightKind::License => "Microsoft-Lizenzen",
            RightKind::Group => "Teams und Gruppen",
            RightKind::Mailbox => "Postfächer und Verteiler",
            RightKind::Folder => "Ordnerberechtigungen",
            RightKind::App => "Anwendungen",
            RightKind::Remote => "Fernzugriff",
            RightKind::Other => "Sonstiges",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            RightKind::License => "key",
            RightKind::Group => "users",
            RightKind::Mailbox => "mail",
            RightKind::Folder => "folder",
            RightKind::App => "grid",
            RightKind::Remote => "lock",
            RightKind::Other => "clipboard",
        }
    }

    /// Suggestion from system, title and cost; the same rule is in `bt_suggest_kind` (migration 0013).
    pub fn suggest(system: System, title: &str, has_cost: bool) -> RightKind {
        let title = title.to_lowercase();
        let remote = ["vpn", "fernzugriff", "remote"].iter().any(|w| title.contains(w));
        match system {
            System::Files => RightKind::Folder,
            System::Exchange => RightKind::Mailbox,
            _ if remote => RightKind::Remote,
            System::Entra if has_cost || title.contains("lizenz") || title.contains("license") => RightKind::License,
            System::Entra => RightKind::Group,
            _ => RightKind::App,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Joining,
    Leaving,
    Moving,
    Left,
    Suspended,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Active => "aktiv",
            Status::Joining => "beginnt",
            Status::Leaving => "tritt aus",
            Status::Moving => "wechselt",
            Status::Left => "ausgetreten",
            Status::Suspended => "ruht",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Status::Active => Tone::Ok,
            Status::Joining => Tone::Info,
            Status::Leaving => Tone::Bad,
            Status::Moving => Tone::Warn,
            Status::Left => Tone::Neutral,
            Status::Suspended => Tone::Warn,
        }
    }

    pub fn parse(value: &str) -> Status {
        match value {
            "joining" => Status::Joining,
            "leaving" => Status::Leaving,
            "moving" => Status::Moving,
            "left" => Status::Left,
            "suspended" => Status::Suspended,
            _ => Status::Active,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Join,
    Leave,
    Move,
    Expiry,
}

impl EventKind {
    pub fn label(self) -> &'static str {
        match self {
            EventKind::Join => "Eintritt",
            EventKind::Leave => "Austritt",
            EventKind::Move => "Wechsel",
            EventKind::Expiry => "Ablauf",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            EventKind::Join => "join",
            EventKind::Leave => "leave",
            EventKind::Move => "move",
            EventKind::Expiry => "expiry",
        }
    }

    pub fn parse(value: &str) -> EventKind {
        match value {
            "leave" => EventKind::Leave,
            "move" => EventKind::Move,
            "expiry" => EventKind::Expiry,
            _ => EventKind::Join,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    pub const ALL: [Risk; 3] = [Risk::Low, Risk::Medium, Risk::High];

    pub fn slug(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Risk::Low => "gering",
            Risk::Medium => "mittel",
            Risk::High => "hoch",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            Risk::Low => Tone::Neutral,
            Risk::Medium => Tone::Warn,
            Risk::High => Tone::Bad,
        }
    }

    pub fn parse(value: &str) -> Risk {
        match value {
            "high" => Risk::High,
            "medium" => Risk::Medium,
            _ => Risk::Low,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaKind {
    Company,
    Subsidiary,
    Unit,
}

impl AreaKind {
    pub const ALL: [AreaKind; 3] = [AreaKind::Company, AreaKind::Subsidiary, AreaKind::Unit];

    pub fn label(self) -> &'static str {
        match self {
            AreaKind::Company => "Firma",
            AreaKind::Subsidiary => "Tochterfirma",
            AreaKind::Unit => "Bereich",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            AreaKind::Company => "company",
            AreaKind::Subsidiary => "subsidiary",
            AreaKind::Unit => "unit",
        }
    }

    pub fn parse(value: &str) -> AreaKind {
        match value {
            "company" => AreaKind::Company,
            "subsidiary" => AreaKind::Subsidiary,
            _ => AreaKind::Unit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Grant,
    Revoke,
}

impl Change {
    pub fn label(self) -> &'static str {
        match self {
            Change::Grant => "Erteilen",
            Change::Revoke => "Entziehen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Open,
    Approved,
    Rejected,
    Withdrawn,
}

impl RequestStatus {
    pub fn label(self) -> &'static str {
        match self {
            RequestStatus::Open => "offen",
            RequestStatus::Approved => "umgesetzt",
            RequestStatus::Rejected => "abgelehnt",
            RequestStatus::Withdrawn => "zurückgezogen",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            RequestStatus::Open => Tone::Info,
            RequestStatus::Approved => Tone::Ok,
            RequestStatus::Rejected | RequestStatus::Withdrawn => Tone::Neutral,
        }
    }
}

/// Kind of person: employees, externals (with sponsor and end date), technical accounts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonKind {
    #[default]
    Employee,
    External,
    Technical,
}

impl PersonKind {
    pub const ALL: [PersonKind; 3] = [PersonKind::Employee, PersonKind::External, PersonKind::Technical];

    pub fn slug(self) -> &'static str {
        match self {
            PersonKind::Employee => "employee",
            PersonKind::External => "external",
            PersonKind::Technical => "technical",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PersonKind::Employee => "Mitarbeitende",
            PersonKind::External => "Extern",
            PersonKind::Technical => "Technisches Konto",
        }
    }

    pub fn parse(value: &str) -> PersonKind {
        match value {
            "external" => PersonKind::External,
            "technical" => PersonKind::Technical,
            _ => PersonKind::Employee,
        }
    }
}

/// Step of an approval chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Someone with "Manage" in the person's area.
    Area,
    /// The person's manager (linked account).
    Manager,
    /// The owner of the right or role.
    Owner,
    /// Another, different person with "Manage" (four-eyes principle for high risk).
    Second,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Manager, Step::Area, Step::Owner, Step::Second];

    pub fn slug(self) -> &'static str {
        match self {
            Step::Area => "area",
            Step::Manager => "manager",
            Step::Owner => "owner",
            Step::Second => "second",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Step::Area => "Verwalten im Bereich",
            Step::Manager => "Vorgesetzte",
            Step::Owner => "Owner",
            Step::Second => "zweite Person",
        }
    }

    pub fn parse(value: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|step| step.slug() == value)
    }
}

// ---------------------------------------------------------------- Errors and sign-in

/// Error response. `code` is machine-readable, `message` is for humans.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiProblem {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// What is still missing after the password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginNext {
    Done,
    MfaVerify,
    MfaSetup,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoginResponse {
    pub next: LoginNext,
    /// Protection against foreign forms; already needed for the second factor.
    pub csrf: String,
}

/// Session state when the UI loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    None,
    MfaVerify,
    MfaSetup,
    Full,
}

/// Response to "Link with Microsoft": the address the browser goes to next.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SsoLinkStart {
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionInfo {
    pub state: SessionState,
    pub csrf: String,
    /// Sign-in with Microsoft is set up: button on the sign-in page.
    #[serde(default)]
    pub sso: bool,
    /// Message after a failed sign-in with Microsoft, otherwise empty.
    #[serde(default)]
    pub sso_error: String,
    /// For the second factor: which methods the account has set up.
    #[serde(default)]
    pub mfa_totp: bool,
    /// An account group requires a passkey: no code from the app, no recovery codes.
    #[serde(default)]
    pub passkey_only: bool,
    #[serde(default)]
    pub mfa_passkey: bool,
    /// No account yet: setup wizard instead of sign-in.
    #[serde(default)]
    pub setup: bool,
    /// Seconds until the session ends without activity (warning in the UI).
    #[serde(default)]
    pub idle_left: i64,
    /// Seconds until the fixed end of the session (maximum duration, 10 hours); 0 = no session.
    #[serde(default)]
    pub absolute_left: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeInput {
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MfaSetupStart {
    /// Secret in Base32, in groups of four, for typing in.
    pub secret: String,
    pub uri: String,
    /// QR code as rows of '1' (dark) and '0' (light).
    pub qr: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryCodes {
    pub codes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasswordChange {
    pub current: String,
    pub new: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AreaAccess {
    pub id: i64,
    pub parent: Option<i64>,
    pub kind: AreaKind,
    pub name: String,
    pub level: Level,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Me {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub initials: String,
    pub is_admin: bool,
    pub mfa_enabled: bool,
    pub mfa_required: bool,
    pub recovery_left: u32,
    pub groups: Vec<String>,
    pub csrf: String,
    pub areas: Vec<AreaAccess>,
    /// Linked person: someone else decides about their own rights.
    pub person_id: Option<i64>,
    pub email: String,
    pub notify_email: bool,
    /// Additional levels per area.
    pub duties: Vec<AreaDuty>,
    /// Appearance: system, light or dark.
    pub theme: String,
    /// Authenticator app set up (a second factor besides `passkeys`).
    pub totp: bool,
    pub passkeys: u32,
    /// Linked with a Microsoft account; `sso_only`: without an own password.
    pub sso_linked: bool,
    pub sso_only: bool,
    /// Member of a group that fulfils tasks (or administrator).
    pub fulfiller: bool,
    /// UI language: de or en.
    #[serde(default = "default_language")]
    pub language: String,
    /// The account still has its initial password: the service requires a new one first, nothing else.
    #[serde(default)]
    pub password_change: bool,
    /// Manager only: sees only "My team".
    #[serde(default)]
    pub team_only: bool,
    /// Number of own direct reports (field "Manager"), 0 = no "My team".
    #[serde(default)]
    pub team_size: u32,
}

fn default_language() -> String {
    "de".into()
}

impl Me {
    /// Does the account have the additional level anywhere?
    pub fn has_duty(&self, duty: Duty) -> bool {
        self.is_admin || self.duties.iter().any(|d| d.duty == duty)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AreaDuty {
    pub area_id: i64,
    pub area_name: String,
    pub duty: Duty,
}

// ---------------------------------------------------------------- People and rights

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonSummary {
    pub id: i64,
    pub name: String,
    pub initials: String,
    pub email: String,
    pub dept: String,
    pub function: String,
    /// Start date formatted for display.
    pub since: String,
    pub manager: String,
    pub status: Status,
    pub grants: u32,
    pub area_id: i64,
    pub area_name: String,
    pub my_level: Level,
    /// Joining date as `YYYY-MM-DD`, for forms.
    pub entry_date: String,
    /// Planned or completed exit as `YYYY-MM-DD`, otherwise empty.
    pub exit_date: String,
    pub kind: PersonKind,
    pub personnel_no: String,
    pub cost_center: String,
    pub location: String,
    pub contract: String,
    pub manager_id: Option<i64>,
    /// Sponsor (externals) or responsible person (technical accounts).
    pub sponsor_id: Option<i64>,
    pub sponsor_name: String,
    /// Suspended from/until (`YYYY-MM-DD`), otherwise empty.
    pub suspended_from: String,
    pub suspended_until: String,
    pub suspend_reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantView {
    pub id: i64,
    pub catalog_id: i64,
    pub section: String,
    pub system: System,
    pub name: String,
    pub tech: String,
    pub level: String,
    pub risk: Risk,
    pub source: String,
    pub exception: bool,
    pub chain: Vec<(String, String)>,
    /// Does the right come from a role? Then it is removed via the role.
    pub role_id: Option<i64>,
    /// Time-limited until (DD.MM.YYYY), otherwise empty.
    pub valid_until: String,
    /// Not yet fulfilled in the target system (task open).
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub kind: RightKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonRoleView {
    pub role_id: i64,
    pub name: String,
    /// Assigned by a rule (otherwise by hand).
    pub via_rule: bool,
    pub assigned_by: String,
    pub valid_until: String,
    pub items: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub date: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonDetail {
    pub person: PersonSummary,
    pub grants: Vec<GrantView>,
    pub roles: Vec<PersonRoleView>,
    pub drift: Option<DriftView>,
    pub history: Vec<HistoryEntry>,
    pub open_requests: Vec<RequestView>,
    /// Open fulfilment tasks (including removals not yet fulfilled).
    pub tasks: Vec<TaskView>,
    /// Directory accounts belonging to the person.
    pub accounts: Vec<DirAccountView>,
}

/// New person or changed master data. If area, department or job title change,
/// roles are reassigned according to their rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonInput {
    pub name: String,
    pub email: String,
    pub dept: String,
    pub function: String,
    pub manager: String,
    pub area_id: i64,
    /// `YYYY-MM-DD`
    pub entry_date: String,
    #[serde(default)]
    pub kind: PersonKind,
    #[serde(default)]
    pub personnel_no: String,
    #[serde(default)]
    pub cost_center: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub contract: String,
    #[serde(default)]
    pub manager_id: Option<i64>,
    #[serde(default)]
    pub sponsor_id: Option<i64>,
    /// End date, mandatory when creating externals (`YYYY-MM-DD`).
    #[serde(default)]
    pub exit_date: String,
}

/// Suspend rights (parental leave, long-term illness). Without an end, until manually resumed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuspendInput {
    pub from: String,
    #[serde(default)]
    pub until: String,
    pub reason: String,
}

/// Exit: planned with a date, immediate without one (then only with "Manage").
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExitInput {
    pub date: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: i64,
    pub title: String,
    pub section: String,
    pub system: System,
    pub name: String,
    pub tech: String,
    pub level: String,
    pub risk: Risk,
    pub description: String,
    pub owner_id: Option<i64>,
    pub owner_name: String,
    /// Maximum duration in days; every grant is then time-limited.
    pub max_days: Option<i32>,
    /// Retired entries are no longer granted.
    pub active: bool,
    /// Privileged: hours only, at most `max_hours`.
    pub privileged: bool,
    pub max_hours: Option<i32>,
    /// Custom approval chain; empty means default (area, owner if set, second person for high risk).
    pub chain: Vec<Step>,
    /// Technical target for the connector (group, mailbox:right); empty means by hand.
    #[serde(default)]
    pub target: String,
    /// Different fulfillers for this right (account group).
    #[serde(default)]
    pub fulfil_group_id: Option<i64>,
    #[serde(default)]
    pub fulfil_group_name: String,
    /// Cost per month in euros (e.g. licence), empty = none recorded.
    #[serde(default)]
    pub monthly_cost: Option<f64>,
    /// Fixed kind (licence, folder, …) for grouping.
    #[serde(default)]
    pub kind: RightKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogInput {
    pub title: String,
    pub section: String,
    pub system: System,
    pub name: String,
    pub tech: String,
    pub level: String,
    pub risk: Risk,
    pub description: String,
    pub owner_id: Option<i64>,
    pub max_days: Option<i32>,
    pub active: bool,
    #[serde(default)]
    pub privileged: bool,
    #[serde(default)]
    pub max_hours: Option<i32>,
    #[serde(default)]
    pub chain: Vec<Step>,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub fulfil_group_id: Option<i64>,
    #[serde(default)]
    pub monthly_cost: Option<f64>,
    /// Kind; suggested when creating if not given, unchanged when editing.
    #[serde(default)]
    pub kind: Option<RightKind>,
}

/// Segregation of duties: nobody should have both of these rights at once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConflictView {
    pub id: i64,
    pub a_id: i64,
    pub a_title: String,
    pub b_id: i64,
    pub b_title: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConflictInput {
    pub a_id: i64,
    pub b_id: i64,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EventView {
    pub weekday: String,
    pub day: String,
    pub date: String,
    pub time: String,
    pub kind: EventKind,
    pub person_id: i64,
    pub person_name: String,
    pub detail: String,
    pub state: String,
    pub tone: Tone,
}

/// High risk or a segregation-of-duties conflict: decided only on the request's own page, never with a quick button.
pub fn review_needed(risk: Risk, conflict: &str) -> bool {
    risk == Risk::High || !conflict.is_empty()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequestView {
    pub id: i64,
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub change: Change,
    /// Title of the right or "Role …".
    pub what: String,
    pub catalog_id: Option<i64>,
    pub role_id: Option<i64>,
    pub system: System,
    pub risk: Risk,
    pub reason: String,
    pub requested_by: String,
    pub status: RequestStatus,
    pub decided_by: String,
    pub created: String,
    pub valid_until: String,
    /// Who has already approved.
    pub approvals: Vec<String>,
    /// Segregation-of-duties violation if the request were fulfilled.
    pub conflict: String,
    pub can_decide: bool,
    pub can_withdraw: bool,
    pub own: bool,
    /// Approval chain with status per step.
    pub steps: Vec<StepView>,
    /// Whose turn it is, as a sentence.
    pub waiting_for: String,
    pub decision_reason: String,
    pub batch_id: Option<i64>,
    /// Privileged: duration in hours.
    pub hours: Option<i32>,
    pub comments: u32,
    pub waiting_days: u32,
    pub escalated: bool,
    /// Approved and fulfilled: no task from this decision is still open (not even a failed one).
    #[serde(default)]
    pub effective: bool,
}

impl RequestView {
    pub fn needs_review(&self) -> bool {
        review_needed(self.risk, &self.conflict)
    }
}

/// How a right changes if a request is approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpactState {
    Kept,
    Added,
    Removed,
}

/// One right on the request's page: only rights that matter for the decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImpactItem {
    pub catalog_id: i64,
    pub title: String,
    pub system: System,
    pub state: ImpactState,
    /// "direkt" or the roles the right comes from; empty for new rights.
    pub via: String,
    /// Reason of a segregation-of-duties conflict with the request, if any.
    pub conflict: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RequestImpact {
    pub items: Vec<ImpactItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepView {
    pub step: Step,
    /// e.g. "Owner: Claudia Graf".
    pub label: String,
    /// Who completed the step, otherwise empty.
    pub done_by: String,
    /// The account asking would complete this step by approving now.
    #[serde(default)]
    pub mine: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriftView {
    pub id: i64,
    pub object: String,
    pub who: String,
    pub since: String,
    pub finding: String,
    pub tone: Tone,
    pub can_resolve: bool,
    pub area_name: String,
    pub person_id: Option<i64>,
    pub resolved: bool,
    pub resolution: String,
    pub resolved_by: String,
    /// From reconciliation: extra (actual without target), missing (target without actual), acl_user, acl_everyone,
    /// acl_orphan, acl_missing; empty for manual entries.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub catalog_id: Option<i64>,
    #[serde(default)]
    pub found: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Overview {
    pub events: Vec<EventView>,
    pub requests: Vec<RequestView>,
    pub drifts: Vec<DriftView>,
    pub drift_total: u32,
    pub joins: u32,
    pub leaves: u32,
    pub persons: u32,
    /// The next five working days: weekday and day of the month.
    pub week: Vec<(String, String)>,
    pub week_label: String,
}

// ---------------------------------------------------------------- Dashboard

/// Periods offered by the dashboard (days).
pub const DASHBOARD_RANGES: [u32; 3] = [7, 30, 90];

/// Dashboard query: period in days up to and including `end` (YYYY-MM-DD, empty = today)
/// and the variables area, system and risk (empty = all).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DashboardQuery {
    #[serde(default)]
    pub days: Option<u32>,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub area: Option<i64>,
    #[serde(default)]
    pub system: String,
    #[serde(default)]
    pub risk: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dashboard {
    pub days: u32,
    /// Last day of the period (YYYY-MM-DD) and whether it is today.
    pub end: String,
    pub is_today: bool,
    /// e.g. "23.10.–21.11.2026"
    pub range_label: String,
    /// Time of the query, e.g. "10:40:12".
    pub updated: String,
    /// Per day of the period: "23.10.", weekday, weekend.
    pub labels: Vec<String>,
    pub weekdays: Vec<String>,
    pub weekend: Vec<bool>,
    /// Per day: requests submitted and decided, requests open at end of day, open tasks, open deviations.
    pub requested: Vec<u32>,
    pub decided: Vec<u32>,
    pub open_series: Vec<u32>,
    pub task_series: Vec<u32>,
    pub drift_series: Vec<u32>,
    /// Open requests by the variables, newest first.
    pub requests: Vec<RequestView>,
    pub open_mine: u32,
    /// Open requests waiting longer than three days, and the oldest of them.
    pub overdue: u32,
    pub overdue_first: Option<i64>,
    pub tasks_open: u32,
    /// e.g. "3 Tickets · 2 Agent · 1 Hand"
    pub tasks_detail: String,
    pub drifts: u32,
    /// Newly found since the previous day.
    pub drifts_new: u32,
    /// Active directory accounts without a person; empty if the account may not see them.
    pub orphans: Option<u32>,
    pub orphans_detail: String,
    pub review: Option<ReviewProgress>,
    pub drift_systems: Vec<SystemCount>,
    /// Status timeline of the last 24 hours (48 half hours) and the axis labels.
    pub lanes: Vec<RunLane>,
    pub lane_axis: Vec<String>,
    /// Events: audit log (if permitted) and warnings from runs, newest first.
    pub log: Vec<LogLine>,
    pub log_audit: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewProgress {
    pub title: String,
    /// Running recertifications in total.
    pub count: u32,
    pub done: u32,
    pub total: u32,
    /// Next deadline, e.g. "15.12."
    pub due: String,
    pub review_id: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemCount {
    pub system: System,
    pub count: u32,
}

/// Status of a run or of a timeline segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// No run (never, or silent for longer than expected).
    None,
    Ok,
    Warn,
    Error,
}

impl RunState {
    pub fn parse(value: &str) -> RunState {
        match value {
            "ok" => RunState::Ok,
            "warn" => RunState::Warn,
            "error" => RunState::Error,
            _ => RunState::None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            RunState::None => "none",
            RunState::Ok => "ok",
            RunState::Warn => "warn",
            RunState::Error => "error",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RunState::None => "kein Lauf",
            RunState::Ok => "ok",
            RunState::Warn => "Warnung",
            RunState::Error => "Fehler",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunLane {
    /// ad, entra, files, exchange, ticket
    pub system: String,
    pub label: String,
    /// Who delivers: agent or ticket system.
    pub source: String,
    pub segments: Vec<RunSegment>,
    pub state: RunState,
    /// Status and time of the last report.
    pub last: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunSegment {
    pub state: RunState,
    /// Number of half hours.
    pub size: u32,
    /// e.g. "ok · 08:00–14:30", with the message for warnings.
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogLine {
    /// "10:38:12" today, otherwise "20.11. 10:38".
    pub at: String,
    /// audit, warn, error
    pub level: String,
    pub actor: String,
    pub text: String,
}

/// Request for a right (`catalog_id`) or a role (`role_id`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewRequest {
    pub person_id: i64,
    #[serde(default)]
    pub catalog_id: Option<i64>,
    #[serde(default)]
    pub role_id: Option<i64>,
    pub change: Change,
    pub reason: String,
    /// Time limit `YYYY-MM-DD`, empty for unlimited.
    #[serde(default)]
    pub valid_until: String,
    /// For privileged rights: duration in hours.
    #[serde(default)]
    pub hours: Option<i32>,
}

/// Bulk request: several rights or roles for one person with one justification.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewBatch {
    pub person_id: i64,
    pub items: Vec<BatchItem>,
    pub reason: String,
    #[serde(default)]
    pub valid_until: String,
    #[serde(default)]
    pub hours: Option<i32>,
    /// Rights (granted directly) given up in the same bulk request.
    #[serde(default)]
    pub give_up: Vec<i64>,
    /// From the cart: open segregation-of-duties conflicts are not silently accepted.
    #[serde(default)]
    pub strict: bool,
    /// Send conflicts deliberately; the approval decides on the exception.
    #[serde(default)]
    pub accept_conflicts: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchItem {
    #[serde(default)]
    pub catalog_id: Option<i64>,
    #[serde(default)]
    pub role_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentView {
    pub id: i64,
    pub name: String,
    pub text: String,
    pub at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentInput {
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantDirect {
    pub catalog_id: i64,
    pub reason: String,
    #[serde(default)]
    pub valid_until: String,
    /// Deliberately despite a segregation-of-duties conflict.
    #[serde(default)]
    pub accept_conflict: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleAssign {
    pub role_id: i64,
    pub reason: String,
    #[serde(default)]
    pub valid_until: String,
    #[serde(default)]
    pub accept_conflict: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReasonInput {
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Decision {
    pub approve: bool,
    #[serde(default)]
    pub accept_conflict: bool,
    /// Mandatory when rejecting.
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriftAction {
    pub action: String,
}

// ---------------------------------------------------------------- Roles

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedId {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleItemView {
    pub catalog_id: i64,
    pub title: String,
    pub system: System,
    pub risk: Risk,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleMember {
    pub person_id: i64,
    pub name: String,
    pub via_rule: bool,
    pub valid_until: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleView {
    pub id: i64,
    pub area_id: i64,
    pub area_name: String,
    pub name: String,
    pub description: String,
    pub owner_id: Option<i64>,
    pub owner_name: String,
    pub auto: bool,
    pub rule: RoleRule,
    /// One-sentence summary of the assignment rule.
    pub rule_text: String,
    pub chain: Vec<Step>,
    pub items: Vec<RoleItemView>,
    /// Members this account may see.
    pub members: Vec<RoleMember>,
    pub member_count: u32,
    /// Highest risk of the contained rights.
    pub risk: Risk,
    pub recertified: String,
    pub recert_due: bool,
    pub can_manage: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleInput {
    pub area_id: i64,
    pub name: String,
    pub description: String,
    pub owner_id: Option<i64>,
    pub auto: bool,
    #[serde(default)]
    pub rule: RoleRule,
    #[serde(default)]
    pub chain: Vec<Step>,
}

/// Criteria of a rule. Within a criterion "or", between criteria "and"; empty means any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleRule {
    #[serde(default)]
    pub depts: Vec<String>,
    #[serde(default)]
    pub functions: Vec<String>,
    #[serde(default)]
    pub locations: Vec<String>,
    #[serde(default)]
    pub cost_centers: Vec<String>,
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default = "RoleRule::default_kinds")]
    pub kinds: Vec<PersonKind>,
}

impl RoleRule {
    fn default_kinds() -> Vec<PersonKind> {
        vec![PersonKind::Employee]
    }
}

impl Default for RoleRule {
    fn default() -> Self {
        Self {
            depts: Vec::new(),
            functions: Vec::new(),
            locations: Vec::new(),
            cost_centers: Vec::new(),
            contracts: Vec::new(),
            kinds: Self::default_kinds(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuggestionItem {
    pub catalog_id: i64,
    pub title: String,
    /// Share of the group in percent.
    pub share: u32,
}

/// Suggestion: rights that almost everyone in a department has directly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleSuggestion {
    pub area_id: i64,
    pub area_name: String,
    pub dept: String,
    pub persons: u32,
    pub items: Vec<SuggestionItem>,
    /// Matching existing role the rights could belong to.
    pub role: Option<NamedId>,
}

// ---------------------------------------------------------------- Comparison, import, deputies, notifications

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareRow {
    pub catalog_id: i64,
    pub title: String,
    pub system: System,
    pub risk: Risk,
    /// Origin for person A or B, empty if not present.
    pub a_source: String,
    pub b_source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareView {
    pub a: NamedId,
    pub b: NamedId,
    pub rows: Vec<CompareRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportRequest {
    pub csv: String,
    /// `false`: only check and show what would happen.
    pub apply: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportRow {
    pub line: u32,
    pub personnel_no: String,
    pub name: String,
    /// new, changed, unchanged, error
    pub action: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportResult {
    pub applied: bool,
    pub created: u32,
    pub updated: u32,
    pub unchanged: u32,
    pub errors: u32,
    pub rows: Vec<ImportRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DelegationView {
    pub id: i64,
    pub account_name: String,
    pub delegate_name: String,
    pub starts: String,
    pub ends: String,
    pub reason: String,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DelegationInput {
    pub delegate_id: i64,
    pub starts: String,
    pub ends: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DelegationsPage {
    /// My deputies (I hand over).
    pub mine: Vec<DelegationView>,
    /// Whom I stand in for.
    pub to_me: Vec<DelegationView>,
    pub accounts: Vec<NamedId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MySettings {
    pub email: String,
    pub notify_email: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationView {
    pub id: i64,
    pub subject: String,
    pub body: String,
    pub link: String,
    pub at: String,
    pub read: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationsPage {
    pub unread: u32,
    pub items: Vec<NotificationView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoleItemInput {
    pub catalog_id: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RolesPage {
    pub roles: Vec<RoleView>,
    /// Accounts eligible as owner (only for accounts that manage somewhere).
    pub accounts: Vec<NamedId>,
    /// Departments and job titles of visible people, as suggestions for rules.
    pub depts: Vec<String>,
    pub functions: Vec<String>,
}

// ---------------------------------------------------------------- Recertification

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewSummary {
    pub id: i64,
    pub area_id: i64,
    pub area_name: String,
    pub title: String,
    pub due: String,
    pub created_by: String,
    pub created: String,
    pub closed: bool,
    pub overdue: bool,
    /// Counts over the entries this account may see.
    pub total: u32,
    pub decided: u32,
    pub revoked: u32,
    pub can_manage: bool,
    /// Who reviews: Manage in the area, manager or owner.
    #[serde(default)]
    pub reviewer: ReviewerMode,
    /// Schedule that started the review, such as a six-month interval.
    #[serde(default)]
    pub schedule: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerMode {
    #[default]
    Area,
    Manager,
    Owner,
}

impl ReviewerMode {
    pub const ALL: [ReviewerMode; 3] = [ReviewerMode::Area, ReviewerMode::Manager, ReviewerMode::Owner];

    pub fn slug(self) -> &'static str {
        match self {
            ReviewerMode::Area => "area",
            ReviewerMode::Manager => "manager",
            ReviewerMode::Owner => "owner",
        }
    }

    pub fn parse(value: &str) -> ReviewerMode {
        match value {
            "manager" => ReviewerMode::Manager,
            "owner" => ReviewerMode::Owner,
            _ => ReviewerMode::Area,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReviewerMode::Area => "Verwalten im Bereich",
            ReviewerMode::Manager => "Vorgesetzte",
            ReviewerMode::Owner => "Owner",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewItemView {
    pub id: i64,
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub what: String,
    pub is_role: bool,
    pub risk: Risk,
    pub source: String,
    /// `Some(true)` kept, `Some(false)` removed, `None` open.
    pub keep: Option<bool>,
    pub note: String,
    pub decided_by: String,
    pub can_decide: bool,
    /// Assigned reviewer; empty means Manage in the area.
    #[serde(default)]
    pub reviewer_name: String,
    /// Recommendation from reconciliation: `Some(true)` keep, `Some(false)` remove, `None` unknown.
    #[serde(default)]
    pub advice: Option<bool>,
    #[serde(default)]
    pub advice_text: String,
    /// "Don't know" is still possible (at most three times).
    #[serde(default)]
    pub can_forward: bool,
    #[serde(default)]
    pub forwarded_by: String,
    #[serde(default)]
    pub forward_note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewDetail {
    pub review: ReviewSummary,
    pub items: Vec<ReviewItemView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewReview {
    pub area_id: i64,
    pub title: String,
    /// `YYYY-MM-DD`
    pub due_date: String,
    #[serde(default)]
    pub reviewer: ReviewerMode,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewDecision {
    pub keep: bool,
    #[serde(default)]
    pub note: String,
}

// ---------------------------------------------------------------- Reports

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportGrant {
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub title: String,
    pub risk: Risk,
    pub source: String,
    pub valid_until: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SodFinding {
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub a: String,
    pub b: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StaleRole {
    pub id: i64,
    pub name: String,
    pub owner_name: String,
    pub recertified: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportData {
    pub persons: u32,
    pub grants: u32,
    pub roles: u32,
    pub direct_unlimited: u32,
    pub high_risk: Vec<ReportGrant>,
    pub expiring: Vec<ReportGrant>,
    pub sod: Vec<SodFinding>,
    pub stale_roles: Vec<StaleRole>,
    pub reviews: Vec<ReviewSummary>,
    /// Cost of the rights per month (only if costs are recorded in the catalogue).
    #[serde(default)]
    pub costs: Option<CostReport>,
}

// ---------------------------------------------------------------- Administration

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountView {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
    pub active: bool,
    pub mfa_enabled: bool,
    pub mfa_required: bool,
    pub groups: Vec<i64>,
    pub last_login: String,
    pub person_id: Option<i64>,
    pub person_name: String,
    pub email: String,
    #[serde(default)]
    pub sso_linked: bool,
    #[serde(default)]
    pub sso_only: bool,
    #[serde(default)]
    pub passkeys: u32,
}

/// Link an account to a person and set the email address for notifications.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountProfile {
    pub person_id: Option<i64>,
    pub email: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewAccount {
    pub username: String,
    pub display_name: String,
    pub is_admin: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OneTimePassword {
    pub username: String,
    pub password: String,
    /// Note, e.g. that the administrator role still has to be confirmed.
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountUpdate {
    pub active: Option<bool>,
    pub is_admin: Option<bool>,
    /// Sign-in with Microsoft only (without an own password).
    #[serde(default)]
    pub sso_only: Option<bool>,
    /// Unlink from the Microsoft account.
    #[serde(default)]
    pub sso_unlink: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub mfa_required: bool,
    /// Passkey only as second factor (phishing-resistant).
    #[serde(default)]
    pub passkey_required: bool,
    pub members: Vec<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupInput {
    pub name: String,
    pub description: String,
    pub mfa_required: bool,
    #[serde(default)]
    pub passkey_required: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemberInput {
    pub account_id: i64,
}

/// Who a level in an area applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "id")]
pub enum Subject {
    Account(i64),
    Group(i64),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantRow {
    pub id: i64,
    pub area_id: i64,
    pub subject: Subject,
    pub subject_name: String,
    pub level: Level,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantInput {
    pub area_id: i64,
    pub subject: Subject,
    pub level: Level,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AreaView {
    pub id: i64,
    pub parent: Option<i64>,
    pub kind: AreaKind,
    pub name: String,
    pub persons: u32,
    pub grants: Vec<GrantRow>,
    #[serde(default)]
    pub duties: Vec<DutyRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DutyRow {
    pub id: i64,
    pub area_id: i64,
    pub subject: Subject,
    pub subject_name: String,
    pub duty: Duty,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DutyInput {
    pub area_id: i64,
    pub subject: Subject,
    pub duty: Duty,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AreaInput {
    pub name: String,
    pub kind: AreaKind,
    pub parent: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditView {
    pub id: i64,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditPage {
    pub chain_ok: bool,
    pub entries: Vec<AuditView>,
    /// Total hits with these filters.
    #[serde(default)]
    pub total: u32,
    /// More, older hits available.
    #[serde(default)]
    pub more: bool,
    /// All occurring actions, for the selection.
    #[serde(default)]
    pub actions: Vec<String>,
    /// Since when the chain is verified (after deleted months), otherwise empty.
    #[serde(default)]
    pub anchor: String,
}

/// Filter for the audit log; all fields optional.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub action: String,
    /// `YYYY-MM-DD`
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    /// Only entries with a lower number (for paging).
    #[serde(default)]
    pub before: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminData {
    pub accounts: Vec<AccountView>,
    pub groups: Vec<GroupView>,
    pub areas: Vec<AreaView>,
    /// All people, for linking with accounts.
    pub persons: Vec<NamedId>,
}

/// What a change to rights caused, for feedback to the UI.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncSummary {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl SyncSummary {
    /// Summary of added and removed rights.
    pub fn sentence(&self) -> String {
        match (self.added.len(), self.removed.len()) {
            (0, 0) => "Rechte unverändert".into(),
            (a, 0) => format!("{a} {} dazu", if a == 1 { "Recht" } else { "Rechte" }),
            (0, r) => format!("{r} {} entfernt", if r == 1 { "Recht" } else { "Rechte" }),
            (a, r) => format!("{a} dazu, {r} entfernt"),
        }
    }
}

// ---------------------------------------------------------------- Account: sessions, appearance, passkeys

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionView {
    pub id: i64,
    pub created: String,
    pub last_seen: String,
    pub ip: String,
    /// Browser and operating system, roughly from the user agent.
    pub device: String,
    pub method: String,
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeInput {
    pub theme: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasskeyView {
    pub id: i64,
    pub name: String,
    pub created: String,
    pub last_used: String,
}

/// Values for `navigator.credentials.create` or `.get`. Binary values in Base64url.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasskeyOptions {
    pub challenge: String,
    pub rp_id: String,
    pub rp_name: String,
    /// Registration only.
    pub user_id: String,
    pub user_name: String,
    pub display_name: String,
    /// Registration: existing keys; sign-in: allowed keys (empty = any passkey).
    pub credentials: Vec<String>,
    pub timeout_ms: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasskeyRegistration {
    pub name: String,
    pub challenge: String,
    pub id: String,
    pub client_data: String,
    pub attestation: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasskeyAssertion {
    pub challenge: String,
    pub id: String,
    pub client_data: String,
    pub authenticator_data: String,
    pub signature: String,
    #[serde(default)]
    pub user_handle: String,
}

// ---------------------------------------------------------------- Fulfilment

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskChange {
    Add,
    Remove,
    Disable,
}

impl TaskChange {
    pub fn parse(value: &str) -> TaskChange {
        match value {
            "remove" => TaskChange::Remove,
            "disable" => TaskChange::Disable,
            _ => TaskChange::Add,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskChange::Add => "Hinzufügen",
            TaskChange::Remove => "Entfernen",
            TaskChange::Disable => "Sperren",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Open,
    Sent,
    Done,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub fn parse(value: &str) -> TaskStatus {
        match value {
            "sent" => TaskStatus::Sent,
            "done" => TaskStatus::Done,
            "failed" => TaskStatus::Failed,
            "cancelled" => TaskStatus::Cancelled,
            _ => TaskStatus::Open,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Open => "offen",
            TaskStatus::Sent => "in Arbeit",
            TaskStatus::Done => "erledigt",
            TaskStatus::Failed => "fehlgeschlagen",
            TaskStatus::Cancelled => "abgebrochen",
        }
    }

    pub fn tone(self) -> Tone {
        match self {
            TaskStatus::Open => Tone::Info,
            TaskStatus::Sent => Tone::Warn,
            TaskStatus::Done => Tone::Ok,
            TaskStatus::Failed => Tone::Bad,
            TaskStatus::Cancelled => Tone::Neutral,
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, TaskStatus::Open | TaskStatus::Sent | TaskStatus::Failed)
    }
}

/// How a target system is fulfilled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FulfilMode {
    /// Task in Pakt for the fulfillers.
    Task,
    /// Ticket in the ticket system, status comes back.
    Ticket,
    /// The agent fulfils it itself.
    Agent,
}

impl FulfilMode {
    pub const ALL: [FulfilMode; 3] = [FulfilMode::Task, FulfilMode::Ticket, FulfilMode::Agent];

    pub fn slug(self) -> &'static str {
        match self {
            FulfilMode::Task => "task",
            FulfilMode::Ticket => "ticket",
            FulfilMode::Agent => "agent",
        }
    }

    pub fn parse(value: &str) -> FulfilMode {
        match value {
            "ticket" => FulfilMode::Ticket,
            "agent" => FulfilMode::Agent,
            _ => FulfilMode::Task,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FulfilMode::Task => "Aufgabe in Pakt",
            FulfilMode::Ticket => "Ticket",
            FulfilMode::Agent => "automatisch (Agent)",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskView {
    pub id: i64,
    /// Empty for accounts without a person (from reconciliation).
    pub person_id: Option<i64>,
    pub person_name: String,
    pub person_info: String,
    pub title: String,
    pub system: System,
    pub tech: String,
    pub target: String,
    pub change: TaskChange,
    pub mode: FulfilMode,
    pub group_name: String,
    pub status: TaskStatus,
    pub ticket_ref: String,
    pub ticket_url: String,
    pub note: String,
    pub created: String,
    pub updated: String,
    pub done_by: String,
    pub waiting_days: u32,
    /// The person's accounts in the target system (from reconciliation), e.g. "abecker".
    pub logins: Vec<String>,
    /// May this account complete the task or report it as failed?
    pub can_act: bool,
    /// Created by reconciliation (e.g. "Remove" for actual without target).
    pub from_drift: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TasksPage {
    pub tasks: Vec<TaskView>,
    /// Open tasks this account may complete.
    pub mine: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskAction {
    /// done, otherwise failed
    pub done: bool,
    #[serde(default)]
    pub note: String,
}

// ---------------------------------------------------------------- Connectors (administration)

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteView {
    pub system: System,
    pub mode: FulfilMode,
    pub group_id: Option<i64>,
    pub group_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteInput {
    pub mode: FulfilMode,
    pub group_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectorView {
    pub id: i64,
    pub name: String,
    pub writes: bool,
    pub active: bool,
    pub systems: Vec<String>,
    pub created: String,
    pub last_seen: String,
    pub last_snapshot: String,
    pub host: String,
    pub version: String,
    pub last_error: String,
    /// Reported within the last hour.
    pub healthy: bool,
    /// Allowed networks (CIDR), empty = from anywhere.
    #[serde(default)]
    pub networks: Vec<String>,
    /// Older than the version Pakt offers for self-update.
    #[serde(default)]
    pub outdated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectorInput {
    pub name: String,
    pub writes: bool,
    #[serde(default = "yes")]
    pub active: bool,
    /// Allowed networks as text ("10.0.0.0/8, 192.168.1.5"), empty = from anywhere; missing = unchanged.
    #[serde(default)]
    pub networks: Option<String>,
    /// Issue a one-time code instead of a key (valid for 24 hours).
    #[serde(default)]
    pub enroll: bool,
}

fn yes() -> bool {
    true
}

/// New key for an agent; shown only this once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnectorToken {
    pub id: i64,
    pub name: String,
    /// Key; empty if a one-time code was issued instead.
    pub token: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub expires: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub system: String,
    pub connector: String,
    pub at: String,
    pub counts: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntegrationsPage {
    pub connectors: Vec<ConnectorView>,
    pub routes: Vec<RouteView>,
    pub groups: Vec<NamedId>,
    /// Ticket system from setup (e.g. "Jira · https://…"), empty if none.
    pub ticket: String,
    /// Sign-in with Microsoft: issuer, empty if not set up.
    pub sso: String,
    /// Agent version Pakt offers for self-update (empty = no package).
    #[serde(default)]
    pub agent_version: String,
    /// State of the agent package: empty if signed and valid, otherwise the reason.
    #[serde(default)]
    pub agent_problem: String,
}

// ---------------------------------------------------------------- Reconciliation

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirAccountView {
    pub id: i64,
    pub system: String,
    pub login: String,
    pub display_name: String,
    pub mail: String,
    pub employee_id: String,
    pub enabled: bool,
    pub last_logon: String,
    pub created: String,
    pub person_id: Option<i64>,
    pub person_name: String,
    /// How it was matched: employee number, email, by hand, without person.
    pub matched: String,
    pub groups: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonWithoutAccount {
    pub person_id: i64,
    pub name: String,
    pub area_name: String,
    pub personnel_no: String,
    pub email: String,
    pub kind: PersonKind,
    /// Systems in which an account is missing.
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrphansPage {
    /// Active directory accounts without a person in Pakt.
    pub unmatched: Vec<DirAccountView>,
    /// People without an account in a reported directory.
    pub without_account: Vec<PersonWithoutAccount>,
    /// People who have left or are suspended but still have an active account.
    pub still_enabled: Vec<DirAccountView>,
    /// Deliberately marked as without person.
    pub ignored: Vec<DirAccountView>,
    /// For matching (only filled for administrators).
    pub persons: Vec<NamedId>,
    pub systems: Vec<SnapshotInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkInput {
    pub system: String,
    pub login: String,
    /// Person; empty means deliberately without person.
    pub person_id: Option<i64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnusedRow {
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub catalog_id: i64,
    pub title: String,
    pub system: System,
    pub source: String,
    /// From a role: then review via the role.
    pub role_id: Option<i64>,
    /// Last use or sign-in date, or a label if unknown.
    pub last_used: String,
    pub days: Option<u32>,
    /// Source of the date: group activity or last sign-in.
    pub basis: String,
    pub can_request: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnusedPage {
    pub days: u32,
    pub rows: Vec<UnusedRow>,
    pub systems: Vec<SnapshotInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AclEntry {
    pub identity: String,
    pub kind: String,
    pub rights: String,
    pub inherited: bool,
    pub deny: bool,
    /// Matching right in the catalogue, otherwise empty.
    pub catalog: String,
    /// Suspicious: user directly, "Everyone", orphaned SID.
    pub finding: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AclPath {
    pub path: String,
    pub entries: Vec<AclEntry>,
    pub findings: u32,
    /// Rights in the catalogue that refer to this folder.
    pub catalog: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MailboxRow {
    pub mailbox: String,
    pub login: String,
    pub right: String,
    pub person_id: Option<i64>,
    pub person_name: String,
    pub catalog: String,
    /// Covered by a right in Pakt.
    pub covered: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResourcesPage {
    pub folders: Vec<AclPath>,
    pub mailboxes: Vec<MailboxRow>,
    pub systems: Vec<SnapshotInfo>,
}

// ---------------------------------------------------------------- Scheduled recertification

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduleView {
    pub id: i64,
    pub area_id: i64,
    pub area_name: String,
    pub title: String,
    pub every_months: u32,
    /// `YYYY-MM-DD`
    pub next_start: String,
    pub days: u32,
    pub reviewer: ReviewerMode,
    pub active: bool,
    pub created_by: String,
    pub can_manage: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScheduleInput {
    pub area_id: i64,
    pub title: String,
    pub every_months: u32,
    pub next_start: String,
    pub days: u32,
    pub reviewer: ReviewerMode,
    #[serde(default = "yes")]
    pub active: bool,
}

// ---------------------------------------------------------------- Data protection

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RetentionCandidate {
    pub person_id: i64,
    pub name: String,
    pub area_name: String,
    pub left: String,
    /// When it gets anonymised.
    pub due: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RetentionSettings {
    pub retention_months: u32,
    pub audit_retention_months: u32,
    pub notification_retention_months: u32,
    pub unused_days: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrivacyPage {
    pub settings: RetentionSettings,
    /// Due within the next 90 days.
    pub upcoming: Vec<RetentionCandidate>,
    pub anonymized: u32,
    /// Oldest audit log entry.
    pub audit_oldest: String,
    pub audit_anchor: String,
    pub can_edit: bool,
    /// People this account may create a subject access report for.
    pub persons: Vec<NamedId>,
}

// ---------------------------------------------------------------- My tasks

/// Everything waiting for the account, on one page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MyWork {
    /// Requests this account may decide.
    pub decide: Vec<RequestView>,
    /// Running recertifications with open entries for this account.
    pub reviews: Vec<MyReview>,
    /// Fulfilment tasks this account may complete.
    pub tasks: Vec<TaskView>,
    /// Open items from joiner and leaver checklists.
    pub checklist: Vec<ChecklistItemView>,
    /// Time-limited rights ending within the next 14 days (own people or managed areas).
    pub expiring: Vec<ExpiringGrant>,
    /// Issued items that should be back soon or already.
    pub returns: Vec<AssetIssueView>,
    /// Changes in administration that a second administrator should confirm.
    #[serde(default)]
    pub admin_changes: Vec<AdminChangeView>,
    pub total: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MyReview {
    pub id: i64,
    pub title: String,
    pub area_name: String,
    pub due: String,
    pub overdue: bool,
    pub open_for_me: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExpiringGrant {
    pub person_id: i64,
    pub person_name: String,
    pub area_name: String,
    pub title: String,
    pub valid_until: String,
    pub days_left: i32,
    /// Untranslated identifier for the manager, sponsor or area administrator.
    pub why: String,
    /// Directly granted right (not via a role): can be extended with a request.
    #[serde(default)]
    pub catalog_id: Option<i64>,
    /// ISO date of the current end, for the extension dialog.
    #[serde(default)]
    pub valid_until_iso: String,
    /// Maximum duration of the right in days from today (from the catalogue), otherwise empty.
    #[serde(default)]
    pub max_days: Option<i32>,
}

// ---------------------------------------------------------------- Bulk actions

/// Give a role to several people at once (`assign`) or remove it, with one justification.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BulkRoles {
    pub person_ids: Vec<i64>,
    pub role_id: i64,
    pub assign: bool,
    pub reason: String,
    #[serde(default)]
    pub valid_until: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BulkResult {
    pub done: u32,
    pub failed: u32,
    pub rows: Vec<BulkRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BulkRow {
    pub person_id: i64,
    pub person_name: String,
    pub ok: bool,
    pub detail: String,
}

// ---------------------------------------------------------------- Equipment

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Key,
    Card,
    Device,
    Other,
}

impl AssetKind {
    pub const ALL: [AssetKind; 4] = [AssetKind::Key, AssetKind::Card, AssetKind::Device, AssetKind::Other];

    pub fn slug(self) -> &'static str {
        match self {
            AssetKind::Key => "key",
            AssetKind::Card => "card",
            AssetKind::Device => "device",
            AssetKind::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetKind::Key => "Schlüssel",
            AssetKind::Card => "Zutrittskarte",
            AssetKind::Device => "Gerät",
            AssetKind::Other => "Sonstiges",
        }
    }

    pub fn parse(value: &str) -> AssetKind {
        match value {
            "key" => AssetKind::Key,
            "card" => AssetKind::Card,
            "device" => AssetKind::Device,
            _ => AssetKind::Other,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetView {
    pub id: i64,
    pub area_id: i64,
    pub area_name: String,
    pub kind: AssetKind,
    pub label: String,
    pub description: String,
    pub group_id: Option<i64>,
    pub group_name: String,
    /// available, issued, lost, retired
    pub status: String,
    /// Who currently has the item.
    pub holder: Option<AssetIssueView>,
    /// May issue, take back and edit.
    pub can_manage: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetIssueView {
    pub id: i64,
    pub asset_id: i64,
    pub asset_label: String,
    pub asset_kind: AssetKind,
    pub person_id: i64,
    pub person_name: String,
    pub issued: String,
    pub issued_by: String,
    pub due_back: String,
    pub overdue: bool,
    pub returned: String,
    /// empty (still issued), returned or lost
    pub outcome: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetInput {
    pub area_id: i64,
    pub kind: AssetKind,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub group_id: Option<i64>,
    /// When editing: retired (no longer issued).
    #[serde(default)]
    pub retired: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetIssueInput {
    pub person_id: i64,
    /// Return by YYYY-MM-DD, empty = until further notice.
    #[serde(default)]
    pub due_back: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AssetReturnInput {
    /// Did not come back: report as lost.
    #[serde(default)]
    pub lost: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssetsPage {
    pub assets: Vec<AssetView>,
    pub groups: Vec<NamedId>,
    /// Areas in which this account may create equipment.
    pub areas: Vec<NamedId>,
}

// ---------------------------------------------------------------- Checklists

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChecklistItemView {
    pub id: i64,
    /// Empty if the account may not see the person (e.g. facilities).
    pub person_id: Option<i64>,
    pub person_name: String,
    pub person_info: String,
    /// join or leave
    pub kind: String,
    pub title: String,
    pub hint: String,
    pub group_name: String,
    pub due: String,
    pub overdue: bool,
    pub done: bool,
    pub done_by: String,
    pub done_at: String,
    pub note: String,
    pub can_act: bool,
    /// Return of an issued item (can also be reported as lost).
    pub is_return: bool,
    /// Leaver items: person whose leaver file the item belongs to (for the link to the file).
    #[serde(default)]
    pub leave_person: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChecklistAction {
    /// done; false reopens the item.
    pub done: bool,
    /// Returns only: did not come back.
    #[serde(default)]
    pub lost: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChecklistsPage {
    pub items: Vec<ChecklistItemView>,
    /// Open items this account may tick off.
    pub mine: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChecklistTemplateView {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub hint: String,
    pub group_id: Option<i64>,
    pub group_name: String,
    pub area_id: Option<i64>,
    pub area_name: String,
    pub days: i32,
    pub position: i32,
    pub active: bool,
    /// Question to the manager on joining: only created if ticked.
    #[serde(default)]
    pub ask_manager: bool,
}

/// Standard package (administration): groups with entries to adopt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandardPackage {
    pub groups: Vec<StandardGroup>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandardGroup {
    pub key: String,
    pub title: String,
    pub hint: String,
    /// The group produces checklist templates (then with a "responsible" selection).
    pub templates: bool,
    pub items: Vec<StandardItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandardItem {
    pub key: String,
    pub title: String,
    /// Identifier for rights, hint for templates.
    pub detail: String,
    pub description: String,
    /// Already exists (same title or same identifier).
    pub present: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandardApply {
    pub keys: Vec<String>,
    #[serde(default)]
    pub device_group_id: Option<i64>,
    #[serde(default)]
    pub checklist_group_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StandardResult {
    pub created: u32,
    pub skipped: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChecklistTemplateInput {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub group_id: Option<i64>,
    #[serde(default)]
    pub area_id: Option<i64>,
    #[serde(default)]
    pub days: i32,
    #[serde(default)]
    pub position: i32,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default)]
    pub ask_manager: bool,
}

// ---------------------------------------------------------------- Costs

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CostReport {
    /// Total per month in euros.
    pub total: f64,
    pub by_area: Vec<CostLine>,
    pub by_item: Vec<CostLine>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CostLine {
    pub name: String,
    pub count: u32,
    pub monthly: f64,
}

// ---------------------------------------------------------------- API access

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTokenView {
    pub id: i64,
    pub account_id: i64,
    pub account_name: String,
    pub name: String,
    /// read or write
    pub scope: String,
    pub created: String,
    pub created_by: String,
    pub expires: String,
    pub last_used: String,
    pub revoked: bool,
    pub expired: bool,
    #[serde(default)]
    pub networks: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTokenInput {
    pub account_id: i64,
    pub name: String,
    pub scope: String,
    /// Valid for this many days, empty = unlimited.
    #[serde(default)]
    pub days: Option<u32>,
    /// Allowed networks as text, empty = from anywhere.
    #[serde(default)]
    pub networks: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTokenCreated {
    /// Visible only now; only the hash is stored.
    pub token: String,
    pub view: ApiTokenView,
}

// ---------------------------------------------------------------- Operations

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HealthCheck {
    pub name: String,
    /// ok, warn or fail
    pub state: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HealthReport {
    /// ok, warn or fail (the worst of all results)
    pub status: String,
    pub version: String,
    pub checks: Vec<HealthCheck>,
    #[serde(default)]
    pub backups: Vec<BackupFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile {
    pub name: String,
    pub size: String,
    pub at: String,
}

// ---------------------------------------------------------------- Import for initial population

/// Areas, rights catalogue or roles from CSV (saved from Excel). kind: areas, catalog, roles.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminImportRequest {
    pub kind: String,
    pub csv: String,
    pub apply: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdminImportResult {
    pub applied: bool,
    pub created: u32,
    pub updated: u32,
    pub unchanged: u32,
    pub errors: u32,
    pub rows: Vec<AdminImportRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminImportRow {
    pub line: u32,
    pub key: String,
    /// new, changed, unchanged, error
    pub action: String,
    pub detail: String,
}

// ---------------------------------------------------------------- Language

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LanguageInput {
    pub language: String,
}

// ---------------------------------------------------------------- Security

/// Re-confirmation before critical steps: code from the app or password (only without a second factor).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReauthInput {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub password: String,
}

/// Which methods the re-confirmation offers.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReauthOptions {
    pub totp: bool,
    pub passkey: bool,
    pub password: bool,
}

/// Response to a change that may first need confirmation by a second administrator.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChangeOutcome {
    /// true: awaiting confirmation, not yet in effect.
    pub pending: bool,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminChangeView {
    pub id: i64,
    /// make_admin, revoke_admin, mfa_off, passkey_off, retention
    pub kind: String,
    pub summary: String,
    pub requested_by: String,
    pub requested: String,
    /// open, approved, rejected, withdrawn, expired
    pub status: String,
    pub decided_by: String,
    pub decided: String,
    pub note: String,
    /// Requested by the own account: can only be withdrawn, not confirmed.
    pub mine: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdminChangesPage {
    pub open: Vec<AdminChangeView>,
    pub recent: Vec<AdminChangeView>,
    /// Active administrators; with only one, changes take effect immediately.
    pub admins: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DecisionNote {
    #[serde(default)]
    pub note: String,
}

/// Networks from which administration is reachable.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SecuritySettings {
    pub admin_networks: Vec<String>,
    /// Address of this request, so nobody locks themselves out.
    #[serde(default)]
    pub client_ip: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SecuritySettingsInput {
    /// Networks as text ("10.0.0.0/8, 192.168.10.0/24"), empty = from anywhere.
    pub admin_networks: String,
}

/// Verification of the audit log chain against an anchor stored elsewhere.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AnchorCheckInput {
    pub id: i64,
    pub hash: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AnchorCheckResult {
    pub ok: bool,
    pub message: String,
}

// ---------------------------------------------------------------- Updates

/// For the agent: new version with checksum and signature (ECDSA P-256 over the file, DER in Base64).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentUpdate {
    pub available: bool,
    pub version: String,
    pub sha256: String,
    pub signature: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReleaseNotes {
    pub version: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub security: bool,
    #[serde(default)]
    pub notes: Vec<String>,
    /// stable or preview (empty = stable, older feeds)
    #[serde(default)]
    pub channel: String,
    /// Until when the version receives bug fixes (YYYY-MM-DD), empty = unknown.
    #[serde(default)]
    pub supported_until: String,
}

/// Installed and latest version (Administration → Operations).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VersionInfo {
    pub installed: String,
    /// Changes in the installed version (from CHANGELOG.md).
    pub installed_notes: Vec<String>,
    /// Update feed configured (PAKT_UPDATE_FEED) and not disabled.
    pub feed: bool,
    pub latest: String,
    pub newer: bool,
    /// The newer version fixes security vulnerabilities.
    pub security: bool,
    pub url: String,
    pub checked: String,
    pub error: String,
    /// Changes in all versions after the installed one.
    pub pending: Vec<ReleaseNotes>,
    /// Chosen channel: stable or preview.
    #[serde(default)]
    pub channel: String,
    /// The installed version is a preview.
    #[serde(default)]
    pub preview: bool,
    /// Support for the installed version: until when (YYYY-MM-DD) and ok, soon, ended, unknown.
    #[serde(default)]
    pub supported_until: String,
    #[serde(default)]
    pub support: String,
    /// Days until end of support (negative: over).
    #[serde(default)]
    pub support_days: i64,
    /// Security update for the own series (e.g. 0.2.1 when 0.2.0 is installed), empty = none.
    #[serde(default)]
    pub branch_fix: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_review_for_high_risk_or_conflict() {
        assert!(!review_needed(Risk::Low, ""));
        assert!(review_needed(Risk::High, ""));
        assert!(review_needed(Risk::Medium, "x"));
    }

    #[test]
    fn right_kind_suggest() {
        assert_eq!(RightKind::suggest(System::Files, "Ordner Vertrieb, ändern", false), RightKind::Folder);
        assert_eq!(RightKind::suggest(System::Files, "Remote-Ordner", false), RightKind::Folder);
        assert_eq!(RightKind::suggest(System::Exchange, "Postfach angebote@, senden als", false), RightKind::Mailbox);
        assert_eq!(RightKind::suggest(System::Entra, "Lizenz Microsoft 365 E3", false), RightKind::License);
        assert_eq!(RightKind::suggest(System::Entra, "Microsoft 365 E5 License", false), RightKind::License);
        assert_eq!(RightKind::suggest(System::Entra, "Visio", true), RightKind::License);
        assert_eq!(RightKind::suggest(System::Entra, "Team IT", false), RightKind::Group);
        assert_eq!(RightKind::suggest(System::Ad, "VPN-Zugang", false), RightKind::Remote);
        assert_eq!(RightKind::suggest(System::Entra, "Fernzugriff Büro", false), RightKind::Remote);
        assert_eq!(RightKind::suggest(System::Manual, "ERP · Lesezugriff", false), RightKind::App);
        assert_eq!(RightKind::suggest(System::Ad, "CRM, Benutzer", false), RightKind::App);
        assert_eq!(RightKind::parse("quatsch"), RightKind::Other);
        let slugs: Vec<&str> = RightKind::ALL.iter().map(|k| k.slug()).collect();
        assert_eq!(slugs, ["license", "group", "mailbox", "folder", "app", "remote", "other"]);
        for kind in RightKind::ALL {
            assert_eq!(RightKind::parse(kind.slug()), kind);
        }
    }
}
