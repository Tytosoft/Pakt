//! UI state: login status, account, page, loaded data, messages.

use std::time::Duration;

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{DriftAction, Me, NotificationsPage, Overview, PersonSummary, SessionInfo, SessionState};

use crate::api::{self, ApiError};
use crate::i18n::t;

/// Appearance: follows the system or is fixed light or dark. Stored in the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
    const KEY: &'static str = "pakt-theme";

    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "wie System",
            Theme::Light => "Hell",
            Theme::Dark => "Dunkel",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.slug() == value)
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    }

    fn load() -> Self {
        let saved = Self::storage().and_then(|storage| storage.get_item(Self::KEY).ok().flatten()).unwrap_or_default();
        Self::ALL.into_iter().find(|theme| theme.slug() == saved).unwrap_or(Theme::System)
    }

    fn save(self) {
        if let Some(storage) = Self::storage() {
            let _ = storage.set_item(Self::KEY, self.slug());
        }
    }
}

/// Does the operating system currently prefer light? Reports changes live to the signal.
fn watch_system_light() -> RwSignal<bool> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    let query = web_sys::window().and_then(|window| window.match_media("(prefers-color-scheme: light)").ok().flatten());
    let light = RwSignal::new(query.as_ref().is_some_and(|q| q.matches()));
    if let Some(query) = query {
        let watched = query.clone();
        let on_change = Closure::<dyn Fn()>::new(move || light.set(watched.matches()));
        let _ = query.add_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
        // Lives as long as the page.
        on_change.forget();
    }
    light
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminTab {
    Accounts,
    Groups,
    Areas,
    Catalog,
    Integrations,
    Adopt,
    Checklists,
    Import,
    Settings,
    Operations,
    Setup,
    Changes,
    Audit,
}

impl AdminTab {
    pub const ALL: [AdminTab; 13] = [
        AdminTab::Accounts,
        AdminTab::Groups,
        AdminTab::Areas,
        AdminTab::Catalog,
        AdminTab::Integrations,
        AdminTab::Adopt,
        AdminTab::Checklists,
        AdminTab::Import,
        AdminTab::Settings,
        AdminTab::Operations,
        AdminTab::Setup,
        AdminTab::Changes,
        AdminTab::Audit,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            AdminTab::Accounts => "konten",
            AdminTab::Groups => "gruppen",
            AdminTab::Areas => "bereiche",
            AdminTab::Catalog => "katalog",
            AdminTab::Integrations => "anbindungen",
            AdminTab::Adopt => "uebernahme",
            AdminTab::Settings => "einstellungen",
            AdminTab::Setup => "einrichtung",
            AdminTab::Checklists => "checklisten",
            AdminTab::Import => "import",
            AdminTab::Operations => "betrieb",
            AdminTab::Changes => "bestaetigungen",
            AdminTab::Audit => "protokoll",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AdminTab::Accounts => "Konten",
            AdminTab::Groups => "Kontogruppen",
            AdminTab::Areas => "Bereiche und Firmen",
            AdminTab::Catalog => "Rechtekatalog",
            AdminTab::Integrations => "Anbindungen",
            AdminTab::Adopt => "Bestand übernehmen",
            AdminTab::Settings => "Einstellungen",
            AdminTab::Setup => "Einrichtung",
            AdminTab::Checklists => "Checklisten",
            AdminTab::Import => "Import",
            AdminTab::Operations => "Betrieb",
            AdminTab::Changes => "Bestätigungen",
            AdminTab::Audit => "Protokoll",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Work,
    Equipment,
    People,
    Person(i64),
    Roles,
    Requests,
    /// One request with its effect, the place for critical decisions.
    Request(i64),
    Shop,
    Tasks,
    Sync,
    Reports,
    Review(i64),
    Privacy,
    Admin(AdminTab),
    Account,
    /// 'My team' for managers.
    Team,
    /// Exit file of a person (for IT).
    Offboarding(i64),
}

/// Areas under "My account".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountTab {
    Overview,
    Security,
    Sessions,
    Notifications,
    Delegation,
    Appearance,
}

impl AccountTab {
    pub const ALL: [AccountTab; 6] = [
        AccountTab::Overview,
        AccountTab::Security,
        AccountTab::Sessions,
        AccountTab::Notifications,
        AccountTab::Delegation,
        AccountTab::Appearance,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            AccountTab::Overview => "uebersicht",
            AccountTab::Security => "sicherheit",
            AccountTab::Sessions => "sitzungen",
            AccountTab::Notifications => "benachrichtigungen",
            AccountTab::Delegation => "vertretung",
            AccountTab::Appearance => "darstellung",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AccountTab::Overview => "Übersicht",
            AccountTab::Security => "Anmeldung und Sicherheit",
            AccountTab::Sessions => "Sitzungen",
            AccountTab::Notifications => "Benachrichtigungen",
            AccountTab::Delegation => "Vertretung",
            AccountTab::Appearance => "Darstellung",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            AccountTab::Overview => "user",
            AccountTab::Security => "lock",
            AccountTab::Sessions => "key",
            AccountTab::Notifications => "bell",
            AccountTab::Delegation => "users",
            AccountTab::Appearance => "sun",
        }
    }

    fn parse(query: &str) -> Self {
        let wanted = query.split('&').find_map(|pair| pair.strip_prefix("teil=")).unwrap_or("");
        Self::ALL.into_iter().find(|t| t.slug() == wanted).unwrap_or(AccountTab::Overview)
    }
}

/// Dashboard panel that is shown large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashPanel {
    Requests,
    Series,
}

impl DashPanel {
    fn slug(self) -> &'static str {
        match self {
            DashPanel::Requests => "antraege",
            DashPanel::Series => "verlauf",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "antraege" => Some(DashPanel::Requests),
            "verlauf" => Some(DashPanel::Series),
            _ => None,
        }
    }
}

/// Variables and view of the dashboard. Part of the address (`#uebersicht?zeitraum=7&system=ad`)
/// so that bookmarks and shared links show the same view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashVars {
    pub days: u32,
    /// Last day (YYYY-MM-DD), empty = today.
    pub end: String,
    pub area: Option<i64>,
    pub system: String,
    pub risk: String,
    pub view: Option<DashPanel>,
    /// Selected request (table and inspector).
    pub request: Option<i64>,
}

impl Default for DashVars {
    fn default() -> Self {
        Self {
            days: 30,
            end: String::new(),
            area: None,
            system: String::new(),
            risk: String::new(),
            view: None,
            request: None,
        }
    }
}

impl DashVars {
    /// For the address; default values are left out.
    pub fn to_hash(&self) -> String {
        let mut parts = Vec::new();
        if self.days != 30 {
            parts.push(format!("zeitraum={}", self.days));
        }
        if !self.end.is_empty() {
            parts.push(format!("ende={}", self.end));
        }
        if let Some(area) = self.area {
            parts.push(format!("bereich={area}"));
        }
        if !self.system.is_empty() {
            parts.push(format!("system={}", self.system));
        }
        if !self.risk.is_empty() {
            parts.push(format!("risiko={}", self.risk));
        }
        if let Some(view) = self.view {
            parts.push(format!("panel={}", view.slug()));
        }
        if let Some(id) = self.request {
            parts.push(format!("antrag={id}"));
        }
        parts.join("&")
    }

    /// Reads the address; unknown parts are skipped, the server checks anyway.
    pub fn from_hash(query: &str) -> Self {
        let mut vars = Self::default();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let safe = value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            match key {
                "zeitraum" => {
                    vars.days = value.parse().ok().filter(|d| model::dto::DASHBOARD_RANGES.contains(d)).unwrap_or(30)
                }
                "ende" if safe && value.len() == 10 => vars.end = value.into(),
                "bereich" => vars.area = value.parse().ok(),
                "system" if safe => vars.system = value.into(),
                "risiko" if safe => vars.risk = value.into(),
                "panel" => vars.view = DashPanel::parse(value),
                "antrag" => vars.request = value.parse().ok(),
                _ => {}
            }
        }
        vars
    }

    /// Query for `/api/dashboard` (without view and selection).
    pub fn api_query(&self) -> String {
        let mut parts = vec![format!("days={}", self.days)];
        if !self.end.is_empty() {
            parts.push(format!("end={}", self.end));
        }
        if let Some(area) = self.area {
            parts.push(format!("area={area}"));
        }
        if !self.system.is_empty() {
            parts.push(format!("system={}", self.system));
        }
        if !self.risk.is_empty() {
            parts.push(format!("risk={}", self.risk));
        }
        parts.join("&")
    }

    pub fn filtered(&self) -> bool {
        self.area.is_some() || !self.system.is_empty() || !self.risk.is_empty()
    }
}

/// Small settings in the browser (navigation collapsed, refresh, collapsed rows).
/// Small screen (phone, small tablet): Pakt is designed for computers and shows a notice then.
pub fn small_device() -> bool {
    web_sys::window().and_then(|w| w.screen().ok()).and_then(|s| s.width().ok()).is_some_and(|w| w > 0 && w < 1024)
}

pub fn stored(key: &str) -> Option<String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item(key).ok().flatten())
}

/// Storage location of the selected main company in the browser.
const FIRM_KEY: &str = "pakt-firma";

pub fn store(key: &str, value: &str) {
    if let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten()) {
        let _ = storage.set_item(key, value);
    }
}

/// Where a request's own page was opened from: the way back leads there, with filters, sorting and scroll position.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub page: Page,
    params: Vec<(String, String)>,
    scroll: f64,
}

/// Navigation: page, label, icon, keyboard shortcut.
pub type NavItem = (Page, &'static str, &'static str, &'static str);

/// In three groups: what is to be done, what is managed, what proves and fulfils (see `nav_group`).
/// The number keys belong to the page, not to the position in the list.
pub const NAV: [NavItem; 10] = [
    (Page::Overview, "Übersicht", "grid", "1"),
    (Page::Work, "Meine Aufgaben", "check", "2"),
    (Page::Requests, "Anträge", "inbox", "5"),
    (Page::Shop, "Neuer Antrag", "fileplus", ""),
    (Page::People, "Personen", "users", "3"),
    (Page::Roles, "Rollen", "layers", "4"),
    (Page::Equipment, "Geräte und Checklisten", "key", "7"),
    (Page::Tasks, "IT-Aufgaben", "clipboard", "6"),
    (Page::Sync, "Abgleich", "sync", "8"),
    (Page::Reports, "Berichte", "chart", "9"),
];

/// Group of the sidebar; a divider separates the groups, see [`nav_heading`].
pub fn nav_group(page: Page) -> u8 {
    match page {
        Page::Overview | Page::Work | Page::Requests | Page::Shop | Page::Team => 0,
        Page::People | Page::Roles | Page::Equipment => 1,
        Page::Admin(_) => 3,
        _ => 2,
    }
}

/// Attempts (every 50 ms) to restore the scroll position while the content is still loading.
const SCROLL_TRIES: u32 = 100;

/// Heading of a group; headings only help when there is something to tell apart: with few entries there are none.
pub fn nav_heading(items: &[NavItem], group: u8) -> Option<&'static str> {
    let size = |group: u8| items.iter().filter(|item| nav_group(item.0) == group).count();
    if (0..=2).filter(|group| size(*group) > 1).count() < 2 {
        return None;
    }
    match group {
        0 => Some("Arbeitsbereich"),
        1 => Some("Personen und Ausstattung"),
        2 => Some("IT und Berichte"),
        _ => None,
    }
}

pub const ADMIN_NAV: NavItem = (Page::Admin(AdminTab::Accounts), "Verwaltung", "sliders", "0");

pub const TEAM_NAV: NavItem = (Page::Team, "Mein Team", "users", "");

impl Page {
    pub fn slug(self) -> String {
        match self {
            Page::Overview => "uebersicht".into(),
            Page::Work => "aufgaben".into(),
            Page::Equipment => "ausstattung".into(),
            Page::People => "personen".into(),
            Page::Person(id) => format!("person{id}"),
            Page::Roles => "rollen".into(),
            Page::Requests => "antraege".into(),
            Page::Request(id) => format!("antrag{id}"),
            Page::Shop => "katalog".into(),
            Page::Tasks => "umsetzung".into(),
            Page::Sync => "abgleich".into(),
            Page::Reports => "berichte".into(),
            Page::Privacy => "datenschutz".into(),
            Page::Review(id) => format!("pruefung{id}"),
            Page::Admin(tab) => format!("verwaltung-{}", tab.slug()),
            Page::Account => "konto".into(),
            Page::Team => "team".into(),
            Page::Offboarding(id) => format!("austritt{id}"),
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        let page = match slug {
            "uebersicht" | "" => Page::Overview,
            "aufgaben" => Page::Work,
            "ausstattung" => Page::Equipment,
            "personen" => Page::People,
            "rollen" => Page::Roles,
            "antraege" => Page::Requests,
            "katalog" => Page::Shop,
            "umsetzung" => Page::Tasks,
            "abgleich" => Page::Sync,
            "berichte" => Page::Reports,
            "datenschutz" => Page::Privacy,
            "konto" => Page::Account,
            "team" => Page::Team,
            other => {
                if let Some(tab) = other.strip_prefix("verwaltung-") {
                    return AdminTab::ALL.into_iter().find(|t| t.slug() == tab).map(Page::Admin);
                }
                if let Some(id) = other.strip_prefix("pruefung") {
                    return id.parse().ok().map(Page::Review);
                }
                if let Some(id) = other.strip_prefix("antrag") {
                    return id.parse().ok().map(Page::Request);
                }
                if let Some(id) = other.strip_prefix("austritt") {
                    return id.parse().ok().map(Page::Offboarding);
                }
                Page::Person(other.strip_prefix("person")?.parse().ok()?)
            }
        };
        Some(page)
    }

    /// The navigation item the page belongs to.
    pub fn section(self) -> Page {
        match self {
            Page::Person(_) => Page::People,
            Page::Offboarding(_) => Page::Tasks,
            Page::Request(_) => Page::Requests,
            Page::Review(_) | Page::Privacy => Page::Reports,
            Page::Admin(_) => Page::Admin(AdminTab::Accounts),
            other => other,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Overview => "Übersicht",
            Page::Work => "Meine Aufgaben",
            Page::Equipment => "Geräte und Checklisten",
            Page::People | Page::Person(_) => "Personen",
            Page::Roles => "Rollen",
            Page::Requests | Page::Request(_) => "Anträge",
            Page::Shop => "Neuer Antrag",
            Page::Tasks => "IT-Aufgaben",
            Page::Sync => "Abgleich",
            Page::Reports | Page::Review(_) => "Berichte",
            Page::Team => "Mein Team",
            Page::Offboarding(_) => "Austrittsakte",
            Page::Privacy => "Datenschutz",
            Page::Admin(_) => "Verwaltung",
            Page::Account => "Mein Konto",
        }
    }

    pub fn icon(self) -> &'static str {
        match self.section() {
            Page::Admin(_) => "sliders",
            Page::Account => "user",
            section => NAV.iter().find(|(page, ..)| *page == section).map(|(_, _, icon, _)| *icon).unwrap_or("home"),
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Page::Roles => "Rechtepakete für Abteilungen und Funktionen, jeweils mit Regel, Owner und Mitgliedern.",
            Page::Sync => "Soll gegen Ist je Zielsystem: Pläne, Abweichungen und der Verlauf jedes Laufs.",
            Page::Reports => "Nachweise für ISO 27001, NIS2 und Rezertifizierungen auf Knopfdruck.",
            _ => "",
        }
    }
}

/// A message at the bottom right. Errors stay until they are closed or a new one arrives;
/// `undo` shows 'Undo' for approvals that are still waiting.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub error: bool,
    pub undo: bool,
}

/// Confirmation before a step that cannot be undone, or only with effort.
#[derive(Clone)]
pub struct Confirm {
    pub title: String,
    pub text: String,
    pub button: String,
    pub run: std::sync::Arc<dyn Fn() + Send + Sync>,
}

/// Time available to undo an approval before submission.
pub const UNDO_SECS: u64 = 6;
/// Warn the user when this many seconds remain in the session.
pub const SESSION_WARN_SECS: i64 = 180;
/// Idle time of the session in the server (`auth.rs`).
const SESSION_IDLE_SECS: f64 = 30.0 * 60.0;
/// Warn earlier before the absolute session deadline. Users need time to save
/// their changes because they cannot extend the session past this point.
pub const SESSION_FINAL_WARN_SECS: i64 = 600;

/// Page and query from the address, e.g. `#person1?reiter=verlauf`.
fn read_location() -> (Page, String) {
    let hash = web_sys::window().and_then(|window| window.location().hash().ok()).unwrap_or_default();
    let hash = hash.trim_start_matches('#');
    let (page, query) = hash.split_once('?').unwrap_or((hash, ""));
    (Page::from_slug(page).unwrap_or(Page::Overview), query.to_string())
}

/// Values of a page from the query (`reiter=verlauf&suche=m%C3%BCller`).
fn parse_params(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(|(key, value)| {
            let value = js_sys::decode_uri_component(value).ok().and_then(|v| v.as_string()).unwrap_or_default();
            (key.to_string(), value)
        })
        .collect()
}

/// Where the login currently stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    /// No account yet: setup wizard.
    Setup,
    Login,
    SigningOut,
    LogoutFailed,
    MfaVerify,
    MfaSetup,
    /// The user must replace the initial password.
    PasswordChange,
    Ready,
}

#[derive(Clone, Copy)]
pub struct AppState {
    pub theme: RwSignal<Theme>,
    system_light: RwSignal<bool>,
    pub page: RwSignal<Page>,
    pub phase: RwSignal<Phase>,
    pub me: RwSignal<Option<Me>>,
    pub csrf: RwSignal<String>,
    pub overview: RwSignal<Option<Overview>>,
    pub persons: RwSignal<Vec<PersonSummary>>,
    /// Increment this counter to reload pages after data changes.
    pub revision: RwSignal<u32>,
    pub palette: RwSignal<bool>,
    pub toast: RwSignal<Option<Note>>,
    toast_seq: RwSignal<u32>,
    /// Last failed call: running number and message, for places that are still loading.
    pub failure: RwSignal<(u32, String)>,
    /// Values of the current page in the address (tab, filters) so that reloading and links keep them.
    pub params: RwSignal<Vec<(String, String)>>,
    /// The view a request's own page was opened from.
    pub origin: RwSignal<Option<Origin>>,
    /// Approvals that can still be withdrawn: request and 'deliberately allow exception'.
    pub approvals: RwSignal<Vec<(i64, bool)>>,
    approval_seq: RwSignal<u32>,
    /// Open confirmation before a consequential step.
    pub confirm: RwSignal<Option<Confirm>>,
    /// Remaining session time in seconds as soon as it ends soon (then the warning appears).
    pub session_left: RwSignal<Option<i64>>,
    /// Time (ms) of the fixed end of the session after the maximum duration, 0 = not yet known.
    pub session_end: RwSignal<f64>,
    /// The warning refers to the fixed end (not the idle time); `session_final_seen`: already dismissed.
    pub session_final: RwSignal<bool>,
    pub session_final_seen: RwSignal<bool>,
    /// A form has unsaved changes: switching pages and tabs then asks for confirmation.
    pub unsaved: RwSignal<bool>,
    /// Request currently being rejected with a reason.
    pub reject: RwSignal<Option<i64>>,
    pub notes: RwSignal<Option<NotificationsPage>>,
    pub notes_open: RwSignal<bool>,
    /// Login with Microsoft set up, error message from the last attempt.
    pub sso: RwSignal<bool>,
    pub sso_error: RwSignal<String>,
    /// Available second-factor methods.
    pub mfa_totp: RwSignal<bool>,
    pub mfa_passkey: RwSignal<bool>,
    /// An account group requires a passkey (no codes).
    pub passkey_only: RwSignal<bool>,
    /// Help (current page, terms, keyboard) open.
    pub help: RwSignal<bool>,
    /// Open IT tasks this account may carry out.
    pub tasks_mine: RwSignal<u32>,
    /// Dashboard: variables and view, refresh automatically (seconds, 0 = off).
    pub dash: RwSignal<DashVars>,
    pub refresh: RwSignal<u32>,
    /// Navigation on the left expanded (otherwise icons only).
    pub nav_open: RwSignal<bool>,
    /// Selected area under 'My account'.
    pub account_tab: RwSignal<AccountTab>,
    /// Everything waiting for the account (for the number on 'My tasks').
    pub work_total: RwSignal<u32>,
    /// New request: for whom and what is chosen.
    pub cart: RwSignal<crate::shop::Cart>,
    /// The form belonging to it: only in memory, never in the browser's storage.
    pub draft: crate::shop::Draft,
    /// Expanded person blocks (My tasks, IT tasks), so that the way back leads to the same block.
    pub opened: RwSignal<Vec<String>>,
    /// Selected main company at the top left: identifier, 'all' (administrators only) or empty (first company).
    pub firm_choice: RwSignal<String>,
}

impl AppState {
    /// Reads the page from the address, e.g. `#person1`.
    pub fn from_location() -> Self {
        let (page, query) = read_location();
        let query = query.as_str();
        Self {
            theme: RwSignal::new(Theme::load()),
            system_light: watch_system_light(),
            page: RwSignal::new(page),
            phase: RwSignal::new(Phase::Loading),
            me: RwSignal::new(None),
            csrf: RwSignal::new(String::new()),
            overview: RwSignal::new(None),
            persons: RwSignal::new(Vec::new()),
            revision: RwSignal::new(0),
            palette: RwSignal::new(false),
            toast: RwSignal::new(None),
            toast_seq: RwSignal::new(0),
            failure: RwSignal::new((0, String::new())),
            params: RwSignal::new(if matches!(page, Page::Overview | Page::Account) {
                Vec::new()
            } else {
                parse_params(query)
            }),
            origin: RwSignal::new(None),
            approvals: RwSignal::new(Vec::new()),
            approval_seq: RwSignal::new(0),
            confirm: RwSignal::new(None),
            session_left: RwSignal::new(None),
            session_end: RwSignal::new(0.0),
            session_final: RwSignal::new(false),
            session_final_seen: RwSignal::new(false),
            unsaved: RwSignal::new(false),
            reject: RwSignal::new(None),
            notes: RwSignal::new(None),
            notes_open: RwSignal::new(false),
            sso: RwSignal::new(false),
            sso_error: RwSignal::new(String::new()),
            mfa_totp: RwSignal::new(true),
            mfa_passkey: RwSignal::new(false),
            passkey_only: RwSignal::new(false),
            help: RwSignal::new(false),
            tasks_mine: RwSignal::new(0),
            dash: RwSignal::new(DashVars::from_hash(query)),
            refresh: RwSignal::new(
                stored("pakt-refresh").and_then(|v| v.parse().ok()).filter(|v| [0, 60, 300].contains(v)).unwrap_or(0),
            ),
            nav_open: RwSignal::new(stored("pakt-nav").as_deref() != Some("zu")),
            account_tab: RwSignal::new(AccountTab::parse(query)),
            work_total: RwSignal::new(0),
            cart: RwSignal::new(crate::shop::stored_cart()),
            draft: crate::shop::Draft::new(),
            opened: RwSignal::new(Vec::new()),
            firm_choice: RwSignal::new(stored(FIRM_KEY).unwrap_or_default()),
        }
    }

    /// Address of the current view: page, with variables for the dashboard.
    pub fn hash(self) -> String {
        let page = self.page.get();
        let mut hash = format!("#{}", page.slug());
        if page == Page::Overview {
            let query = self.dash.with(|d| d.to_hash());
            if !query.is_empty() {
                hash.push('?');
                hash.push_str(&query);
            }
        }
        if page == Page::Account {
            let tab = self.account_tab.get();
            if tab != AccountTab::Overview {
                hash.push_str(&format!("?teil={}", tab.slug()));
            }
        }
        if !matches!(page, Page::Overview | Page::Account) {
            let query = self.params.with(|params| {
                params
                    .iter()
                    .map(|(key, value)| format!("{key}={}", String::from(js_sys::encode_uri_component(value))))
                    .collect::<Vec<_>>()
                    .join("&")
            });
            if !query.is_empty() {
                hash.push('?');
                hash.push_str(&query);
            }
        }
        hash
    }

    /// After 'Back' or 'Forward' in the browser (or a manually changed address): take over the view from the
    /// address without creating a new history entry.
    pub fn follow_location(self) {
        let (page, query) = read_location();
        // 'Back' with unsaved changes: the browser does not wait for a dialog of its own, hence
        // the simple confirmation; on 'Cancel' the address stays on the current page.
        let account_tab = AccountTab::parse(&query);
        let changes_tab = page == Page::Account && self.account_tab.get_untracked() != account_tab;
        if self.unsaved.get_untracked() && (self.page.get_untracked() != page || changes_tab) {
            let window = web_sys::window();
            let leave = window
                .as_ref()
                .and_then(|w| {
                    w.confirm_with_message(t("Es gibt nicht gespeicherte Änderungen. Trotzdem verlassen?")).ok()
                })
                .unwrap_or(true);
            if !leave {
                if let Some(history) = window.and_then(|w| w.history().ok()) {
                    let _ = history.push_state_with_url(
                        &wasm_bindgen::JsValue::NULL,
                        "",
                        Some(&format!("#{}", self.hash())),
                    );
                }
                return;
            }
            self.unsaved.set(false);
        }
        self.palette.set(false);
        self.notes_open.set(false);
        match page {
            Page::Overview => self.dash.set(DashVars::from_hash(&query)),
            Page::Account if changes_tab => self.account_tab.set(account_tab),
            _ => {}
        }
        let params = if matches!(page, Page::Overview | Page::Account) { Vec::new() } else { parse_params(&query) };
        let before = self.page.get_untracked();
        if before != page || self.params.get_untracked() != params {
            self.params.set(params);
            self.page.set(page);
            let origin = self.origin.get_untracked();
            match page {
                // Opened via the address or "Forward": an older origin only counts if it was the page just left.
                Page::Request(_) if origin.as_ref().is_some_and(|o| o.page != before) => self.origin.set(None),
                Page::Request(_) => {}
                _ if matches!(before, Page::Request(_)) => {
                    if let Some(origin) = origin.filter(|o| o.page == page) {
                        self.restore_scroll(page, origin.scroll, SCROLL_TRIES);
                    }
                }
                _ => {}
            }
        }
    }

    /// Value of the current page from the address.
    pub fn param(self, key: &str) -> Option<String> {
        self.params.with_untracked(|params| params.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
    }

    /// Write a value into the address; the default value is left out so that addresses stay short.
    pub fn set_param(self, key: &str, value: &str, default: &str) {
        let wanted = (value != default).then(|| value.to_string());
        if self.param(key) == wanted {
            return;
        }
        self.params.update(|params| {
            params.retain(|(k, _)| k != key);
            if let Some(value) = wanted {
                params.push((key.to_string(), value));
            }
        });
    }

    /// Connect a page's filters to the address: take over values from the address and record
    /// changes. Returns the initial values (for saved views).
    pub fn bind_params(self, fields: &[(&'static str, RwSignal<String>)]) -> Vec<String> {
        let defaults: Vec<String> = fields.iter().map(|(_, signal)| signal.get_untracked()).collect();
        for (key, signal) in fields {
            if let Some(value) = self.param(key) {
                signal.set(value);
            }
        }
        let pairs: Vec<(&'static str, RwSignal<String>, String)> =
            fields.iter().zip(&defaults).map(|((key, signal), default)| (*key, *signal, default.clone())).collect();
        let back = pairs.clone();
        Effect::new(move |_| {
            for (key, signal, default) in &pairs {
                let value = signal.get();
                self.set_param(key, &value, default);
            }
        });
        // Reverse direction: if the address changes on the same page (e.g. from the Ctrl+K search), the filters
        // follow. Only set on a differing value, otherwise every set would trigger a rebuild.
        Effect::new(move |_| {
            self.params.track();
            for (key, signal, default) in &back {
                let wanted = self.param(key).unwrap_or_else(|| default.clone());
                if signal.with_untracked(|v| *v != wanted) {
                    signal.set(wanted);
                }
            }
        });
        defaults
    }

    /// Is light mode currently active (chosen or from the system)?
    pub fn is_light(self) -> bool {
        match self.theme.get() {
            Theme::Light => true,
            Theme::Dark => false,
            Theme::System => self.system_light.get(),
        }
    }

    /// Choose appearance: applies immediately, is stored in the browser and (when logged in) on the account.
    pub fn set_theme(self, theme: Theme) {
        theme.save();
        self.theme.set(theme);
        if self.phase.get_untracked() == Phase::Ready {
            spawn_local(async move {
                let body = model::dto::ThemeInput { theme: theme.slug().into() };
                let _ = api::post_unit("/api/me/theme", &self.csrf(), &body).await;
            });
        }
    }

    /// Quick switch: toggles between light and dark (then fixed).
    pub fn toggle_theme(self) {
        self.set_theme(if self.is_light() { Theme::Dark } else { Theme::Light });
    }

    pub fn csrf(self) -> String {
        self.csrf.get_untracked()
    }

    pub fn is_admin(self) -> bool {
        self.me.with(|me| me.as_ref().is_some_and(|me| me.is_admin))
    }

    /// Administrators and whoever carries out IT tasks (IT operations): see the technical picture.
    pub fn is_technical(self) -> bool {
        self.me.with(|me| me.as_ref().is_some_and(|me| me.is_admin || me.fulfiller))
    }

    /// Pure manager: sees only 'My team' (the server refuses everything else).
    pub fn is_team_only(self) -> bool {
        self.me.with(|me| me.as_ref().is_some_and(|me| me.team_only))
    }

    /// Has own employees (field 'manager' on people).
    pub fn has_team(self) -> bool {
        self.me.with(|me| me.as_ref().is_some_and(|me| me.team_size > 0))
    }

    /// Pages a pure manager may open.
    pub fn team_allows(page: Page) -> bool {
        matches!(page, Page::Team | Page::Account)
    }

    pub fn nav_items(self) -> Vec<NavItem> {
        if self.is_team_only() {
            return vec![(Page::Team, "Mein Team", "users", "1")];
        }
        let mut items = NAV.to_vec();
        if self.has_team() {
            let at = items.iter().position(|item| item.0 == Page::Shop).map(|i| i + 1).unwrap_or(items.len());
            items.insert(at, TEAM_NAV);
        }
        // The catalogue only helps whoever may submit requests somewhere.
        if self.areas_with(model::access::Level::Request).is_empty() {
            items.retain(|item| item.0 != Page::Shop);
        }
        if self.is_admin() {
            items.push(ADMIN_NAV);
        }
        items
    }

    /// Name for headers: the selected main company.
    pub fn org_name(self) -> String {
        match self.firm() {
            Some(firm) => firm.name,
            None if self.firms().is_empty() => t("Keine Bereiche").into(),
            None => t("Alle Firmen").into(),
        }
    }

    /// Main companies the account sees: top-level visible areas, by name.
    pub fn firms(self) -> Vec<model::dto::AreaAccess> {
        self.me.with(|me| {
            let Some(me) = me.as_ref() else { return Vec::new() };
            let mut roots: Vec<model::dto::AreaAccess> = me
                .areas
                .iter()
                .filter(|area| area.parent.is_none_or(|parent| !me.areas.iter().any(|other| other.id == parent)))
                .cloned()
                .collect();
            roots.sort_by_key(|area| area.name.to_lowercase());
            roots
        })
    }

    /// Selected main company; `None` means 'All companies' (administrators only) or no company visible.
    pub fn firm(self) -> Option<model::dto::AreaAccess> {
        let choice = self.firm_choice.get();
        let firms = self.firms();
        if choice == "alle" && self.is_admin() {
            return None;
        }
        let wanted = choice.parse::<i64>().ok();
        firms.iter().find(|firm| Some(firm.id) == wanted).or(firms.first()).cloned()
    }

    pub fn firm_id(self) -> Option<i64> {
        self.firm().map(|firm| firm.id)
    }

    /// Switch main company (`None` = all companies); stays stored in the browser.
    pub fn set_firm(self, firm: Option<i64>) {
        let value = firm.map(|id| id.to_string()).unwrap_or_else(|| "alle".into());
        store(FIRM_KEY, &value);
        self.firm_choice.set(value);
    }

    /// Only ask when a form has unsaved changes; otherwise continue immediately.
    pub fn guard(self, then: impl Fn() + Send + Sync + 'static) {
        if !self.unsaved.get_untracked() {
            then();
            return;
        }
        self.ask(
            t("Änderungen verwerfen?"),
            t("Es gibt nicht gespeicherte Änderungen. Beim Weitergehen gehen sie verloren."),
            t("Verwerfen"),
            move || {
                self.unsaved.set(false);
                then();
            },
        );
    }

    pub fn go(self, page: Page) {
        self.open(page, None);
    }

    /// Back from a request to the view it was opened from; without one to the list of requests.
    pub fn leave_request(self) {
        match self.origin.get_untracked() {
            Some(origin) => self.open(origin.page, Some(origin)),
            None => self.go(Page::Requests),
        }
    }

    /// Scroll to `top` as soon as the content is there again (it is loaded only after the change of page).
    fn restore_scroll(self, page: Page, top: f64, tries: u32) {
        if top <= 0.0 || tries == 0 {
            return;
        }
        set_timeout(
            move || {
                let Some(window) = web_sys::window() else { return };
                // Meanwhile elsewhere, or already scrolled by hand.
                if self.page.get_untracked() != page || window.scroll_y().unwrap_or(0.0) > 0.0 {
                    return;
                }
                let loading = window
                    .document()
                    .and_then(|d| d.query_selector("#inhalt .loading, #inhalt:empty").ok().flatten())
                    .is_some();
                if loading {
                    self.restore_scroll(page, top, tries - 1);
                } else {
                    window.scroll_to_with_x_and_y(0.0, top);
                }
            },
            std::time::Duration::from_millis(50),
        );
    }

    fn open(self, page: Page, back: Option<Origin>) {
        let page = if self.is_team_only() && !Self::team_allows(page) { Page::Team } else { page };
        if self.unsaved.get_untracked() {
            if self.page.get_untracked() == page {
                return;
            }
            self.palette.set(false);
            self.guard(move || self.open(page, back.clone()));
            return;
        }
        self.palette.set(false);
        self.notes_open.set(false);
        let current = self.page.get_untracked();
        if matches!(page, Page::Request(_)) && !matches!(current, Page::Request(_)) {
            let scroll = web_sys::window().and_then(|w| w.scroll_y().ok()).unwrap_or(0.0);
            self.origin.set(Some(Origin { page: current, params: self.params.get_untracked(), scroll }));
        }
        // Tabs and filters belong to the page; the new one starts with its default values.
        if current != page {
            self.params.set(back.as_ref().map(|o| o.params.clone()).unwrap_or_default());
        }
        self.page.set(page);
        if let Some(window) = web_sys::window() {
            window.scroll_to_with_x_and_y(0.0, 0.0);
        }
        if let Some(origin) = back {
            self.restore_scroll(page, origin.scroll, SCROLL_TRIES);
        }
    }

    /// Show a message. Notices disappear after a reading time that grows with the length; errors and
    /// 'Undo' stay until they are closed or something new arrives.
    fn show(self, note: Note) {
        let seq = self.toast_seq.get_untracked() + 1;
        self.toast_seq.set(seq);
        let stays = note.error || note.undo;
        let millis = (2500 + note.text.chars().count() as u64 * 45).clamp(4000, 9000);
        self.toast.set(Some(note));
        if !stays {
            set_timeout(
                move || {
                    if self.toast_seq.get_untracked() == seq {
                        self.toast.set(None);
                    }
                },
                Duration::from_millis(millis),
            );
        }
    }

    pub fn notify(self, message: impl Into<String>) {
        self.show(Note { text: crate::i18n::tr(&message.into()), error: false, undo: false });
    }

    pub fn fail(self, message: impl Into<String>) {
        self.show(Note { text: crate::i18n::tr(&message.into()), error: true, undo: false });
    }

    pub fn close_toast(self) {
        self.toast.set(None);
    }

    /// Ask before a consequential step; `run` only runs after confirmation.
    pub fn ask(
        self,
        title: impl Into<String>,
        text: impl Into<String>,
        button: impl Into<String>,
        run: impl Fn() + Send + Sync + 'static,
    ) {
        self.confirm.set(Some(Confirm {
            title: title.into(),
            text: text.into(),
            button: button.into(),
            run: std::sync::Arc::new(run),
        }));
    }

    /// API errors: session problems lead to login, everything else is reported.
    pub fn handle(self, err: ApiError) {
        // A late response from the previous page must not dismiss the locked screen.
        if matches!(self.phase.get_untracked(), Phase::SigningOut | Phase::LogoutFailed) {
            return;
        }
        match err {
            ApiError::Unauthorized => {
                self.me.set(None);
                self.phase.set(Phase::Login);
            }
            ApiError::MfaPending => self.phase.set(Phase::MfaVerify),
            ApiError::MfaSetup => self.phase.set(Phase::MfaSetup),
            ApiError::PasswordChange => self.phase.set(Phase::PasswordChange),
            other => {
                self.failure.update(|f| *f = (f.0 + 1, crate::i18n::tr(&other.message())));
                self.fail(other.message());
            }
        }
    }

    /// Build the current page anew, so that everything on it loads again.
    pub fn retry_page(self) {
        self.close_toast();
        self.page.update(|_| ());
    }

    /// At start: check the session and jump to the matching place.
    pub fn boot(self) {
        spawn_local(async move {
            match api::get::<SessionInfo>("/api/session").await {
                Ok(info) => {
                    self.csrf.set(info.csrf);
                    self.sso.set(info.sso);
                    self.mfa_totp.set(info.mfa_totp);
                    self.mfa_passkey.set(info.mfa_passkey);
                    self.passkey_only.set(info.passkey_only);
                    if !info.sso_error.is_empty() {
                        self.sso_error.set(info.sso_error.clone());
                    }
                    match info.state {
                        SessionState::None if info.setup => self.phase.set(Phase::Setup),
                        SessionState::None => self.phase.set(Phase::Login),
                        SessionState::MfaVerify => self.phase.set(Phase::MfaVerify),
                        SessionState::MfaSetup => self.phase.set(Phase::MfaSetup),
                        SessionState::Full => self.load_me(),
                    }
                }
                Err(err) => {
                    self.phase.set(Phase::Login);
                    self.fail(err.message());
                }
            }
        });
    }

    /// Load account and basic data; then the UI is ready.
    pub fn load_me(self) {
        spawn_local(async move {
            match api::get::<Me>("/api/me").await {
                Ok(me) => {
                    self.csrf.set(me.csrf.clone());
                    let admin_page = matches!(self.page.get_untracked(), Page::Admin(_));
                    if admin_page && !me.is_admin {
                        self.page.set(Page::Overview);
                    }
                    // Take over appearance from the account: then applies on every machine.
                    if let Some(theme) = Theme::parse(&me.theme)
                        && theme != self.theme.get_untracked()
                    {
                        theme.save();
                        self.theme.set(theme);
                    }
                    // Take over language from the account; on a change the page reloads.
                    if crate::i18n::adopt(&me.language) {
                        return;
                    }
                    if me.password_change {
                        self.phase.set(Phase::PasswordChange);
                        return;
                    }
                    if me.team_only && !Self::team_allows(self.page.get_untracked()) {
                        self.page.set(Page::Team);
                    }
                    self.me.set(Some(me));
                    self.phase.set(Phase::Ready);
                    self.reload();
                    self.start_watching();
                }
                Err(err) => self.handle(err),
            }
        });
    }

    /// Once per page: fetch notifications in the background every minute (this does not extend the session)
    /// and keep an eye on the end of the session. After logging in again nothing runs twice.
    fn start_watching(self) {
        thread_local! {
            static STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        if STARTED.with(|started| started.replace(true)) {
            return;
        }
        set_interval(
            move || {
                if self.phase.get_untracked() == Phase::Ready {
                    spawn_local(async move {
                        if let Ok(page) = api::get_background::<NotificationsPage>("/api/notifications").await {
                            self.notes.set(Some(page));
                        }
                    });
                }
            },
            Duration::from_secs(60),
        );
        // Remaining time: estimated from the last own request, asked from the server shortly before the end
        // (another tab may have extended the session).
        let server_deadline = StoredValue::new(0.0f64);
        let checked_at = StoredValue::new(0.0f64);
        let checking = StoredValue::new(false);
        set_interval(
            move || {
                if self.phase.get_untracked() != Phase::Ready {
                    if self.session_left.get_untracked().is_some() {
                        self.session_left.set(None);
                    }
                    return;
                }
                let now = js_sys::Date::now();
                let check = move || {
                    checking.set_value(true);
                    checked_at.set_value(js_sys::Date::now());
                    spawn_local(async move {
                        let result = api::get_background::<SessionInfo>("/api/session").await;
                        if self.phase.get_untracked() != Phase::Ready {
                            checking.set_value(false);
                            return;
                        }
                        match result {
                            Ok(info) if info.state == SessionState::Full => {
                                let at = js_sys::Date::now();
                                server_deadline.set_value(at + info.idle_left as f64 * 1000.0);
                                if info.absolute_left > 0 {
                                    self.session_end.set(at + info.absolute_left as f64 * 1000.0);
                                }
                            }
                            Ok(_) | Err(ApiError::Unauthorized) => self.expire(),
                            Err(_) => {}
                        }
                        checking.set_value(false);
                    });
                };
                // Ask the server for the fixed end once per login.
                if self.session_end.get_untracked() == 0.0
                    && !checking.get_value()
                    && now - checked_at.get_value() > 15_000.0
                {
                    check();
                }
                // 30 seconds apart: the server only writes the time every 30 seconds.
                let local = api::last_active() + (SESSION_IDLE_SECS - 30.0) * 1000.0;
                let idle_deadline = local.max(server_deadline.get_value());
                let end = self.session_end.get_untracked();
                let is_final = end > 0.0 && end <= idle_deadline;
                let deadline = if is_final { end } else { idle_deadline };
                let left = ((deadline - now) / 1000.0).floor() as i64;
                let warn = if is_final { SESSION_FINAL_WARN_SECS } else { SESSION_WARN_SECS };
                if left > warn || (is_final && self.session_final_seen.get_untracked() && left > 0) {
                    if self.session_left.get_untracked().is_some() {
                        self.session_left.set(None);
                    }
                    return;
                }
                if self.session_final.get_untracked() != is_final {
                    self.session_final.set(is_final);
                }
                let since = now - checked_at.get_value();
                if !checking.get_value() && !is_final && (since > 15_000.0 || (left <= 0 && since > 3_000.0)) {
                    check();
                }
                if is_final && left <= 0 && !checking.get_value() && since > 3_000.0 {
                    check();
                }
                if self.phase.get_untracked() == Phase::Ready && self.session_left.get_untracked() != Some(left.max(0))
                {
                    self.session_left.set(Some(left.max(0)));
                }
            },
            Duration::from_secs(1),
        );
    }

    /// The session has expired: to login, the page stays remembered.
    fn expire(self) {
        let reached_end = self.session_final.get_untracked();
        self.reset_session_clock();
        self.confirm.set(None);
        self.approvals.set(Vec::new());
        self.me.set(None);
        self.phase.set(Phase::Login);
        if reached_end {
            self.fail(
                "Aus Sicherheitsgründen abgemeldet: Eine Sitzung dauert höchstens 10 Stunden. Bitte erneut anmelden.",
            );
        } else {
            self.fail("Aus Sicherheitsgründen abgemeldet: 30 Minuten ohne Aktivität. Bitte erneut anmelden.");
        }
    }

    /// Forget remaining time (logout, expiry): the next login has a new fixed end.
    fn reset_session_clock(self) {
        self.session_left.set(None);
        self.session_end.set(0.0);
        self.session_final.set(false);
        self.session_final_seen.set(false);
    }

    /// 'Stay signed in': an ordinary request extends the session.
    pub fn stay_signed_in(self) {
        self.session_left.set(None);
        spawn_local(async move {
            match api::get::<Me>("/api/me").await {
                Ok(me) => self.me.set(Some(me)),
                Err(err) => self.handle(err),
            }
        });
    }

    /// Reload only the account (after passkey, appearance etc.).
    pub fn refresh_me(self) {
        spawn_local(async move {
            if let Ok(me) = api::get::<Me>("/api/me").await {
                self.me.set(Some(me));
            }
        });
    }

    /// Reload overview and list of people and ask pages to reload.
    pub fn reload(self) {
        self.revision.update(|n| *n += 1);
        // Pure managers: overview, people and tasks do not exist for them.
        if self.is_team_only() {
            self.load_notes();
            return;
        }
        spawn_local(async move {
            match api::get::<Overview>("/api/overview").await {
                Ok(overview) => {
                    self.overview.set(Some(overview));
                }
                Err(err) => self.handle(err),
            }
            if let Ok(persons) = api::get::<Vec<PersonSummary>>("/api/persons").await {
                self.persons.set(persons);
            }
            if let Ok(tasks) = api::get::<model::dto::TasksPage>("/api/tasks").await {
                self.tasks_mine.set(tasks.mine);
            }
            if let Ok(work) = api::get::<model::dto::MyWork>("/api/my/work").await {
                self.work_total.set(work.total);
            }
        });
        self.load_notes();
    }

    pub fn load_notes(self) {
        spawn_local(async move {
            if let Ok(page) = api::get::<NotificationsPage>("/api/notifications").await {
                self.notes.set(Some(page));
            }
        });
    }

    pub fn unread(self) -> u32 {
        self.notes.with(|n| n.as_ref().map(|n| n.unread).unwrap_or(0))
    }

    /// Mark everything as read (on opening the list).
    pub fn read_notes(self) {
        if self.unread() == 0 {
            return;
        }
        spawn_local(async move {
            if api::post_unit("/api/notifications/read", &self.csrf(), &()).await.is_ok() {
                self.notes.update(|n| {
                    if let Some(n) = n {
                        n.unread = 0;
                        n.items.iter_mut().for_each(|item| item.read = true);
                    }
                });
            }
        });
    }

    pub fn logout(self) {
        if self.phase.get_untracked() == Phase::SigningOut {
            return;
        }
        self.phase.set(Phase::SigningOut);
        self.approvals.set(Vec::new());
        self.reset_session_clock();
        self.confirm.set(None);
        self.reject.set(None);
        self.palette.set(false);
        self.help.set(false);
        self.notes_open.set(false);
        self.notes.set(None);
        self.close_toast();
        self.me.set(None);
        self.overview.set(None);
        self.persons.set(Vec::new());
        self.cart.set(crate::shop::Cart::default());
        self.draft.clear();
        self.opened.set(Vec::new());
        self.tasks_mine.set(0);
        self.work_total.set(0);
        spawn_local(async move {
            if api::logout(&self.csrf()).await.is_err() {
                self.phase.set(Phase::LogoutFailed);
                return;
            }
            self.csrf.set(String::new());
            self.phase.set(Phase::Login);
            self.notify("Abgemeldet.");
        });
    }

    /// Approve with a short period for withdrawing; rejecting opens the dialog for the reason.
    pub fn decide(self, id: i64, approve: bool) {
        if approve {
            self.approve(vec![id], false);
        } else {
            self.reject.set(Some(id));
        }
    }

    /// Queue approvals. They are only sent after `UNDO_SECS` seconds without another approval,
    /// collected and with one message; until then 'Undo' withdraws all of them.
    pub fn approve(self, ids: Vec<i64>, accept_conflict: bool) {
        self.approvals.update(|list| {
            for id in ids {
                if !list.iter().any(|(other, _)| *other == id) {
                    list.push((id, accept_conflict));
                }
            }
        });
        let count = self.approvals.with_untracked(|list| list.len());
        if count == 0 {
            return;
        }
        let seq = self.approval_seq.get_untracked() + 1;
        self.approval_seq.set(seq);
        let text = if count == 1 {
            tf!("Wird in {} Sekunden genehmigt.", UNDO_SECS)
        } else {
            tf!("{} Anträge werden in {} Sekunden genehmigt.", count, UNDO_SECS)
        };
        self.show(Note { text, error: false, undo: true });
        set_timeout(
            move || {
                if self.approval_seq.get_untracked() == seq {
                    self.send_approvals();
                }
            },
            Duration::from_secs(UNDO_SECS),
        );
    }

    /// Is this request currently waiting for the approval to be sent?
    pub fn approving(self, id: i64) -> bool {
        self.approvals.with(|list| list.iter().any(|(other, _)| *other == id))
    }

    pub fn undo_approvals(self) {
        let count = self.approvals.with_untracked(|list| list.len());
        self.approval_seq.update(|seq| *seq += 1);
        self.approvals.set(Vec::new());
        if count > 0 {
            self.notify(if count == 1 {
                t("Genehmigung zurückgenommen.").to_string()
            } else {
                tf!("{} Genehmigungen zurückgenommen.", count)
            });
        } else {
            self.close_toast();
        }
    }

    /// Send queued approvals one after another, then a message and one reload.
    fn send_approvals(self) {
        let list = self.approvals.get_untracked();
        if list.is_empty() {
            return;
        }
        self.approvals.set(Vec::new());
        spawn_local(async move {
            let mut done: Vec<model::dto::RequestView> = Vec::new();
            let mut errors: Vec<ApiError> = Vec::new();
            for (id, accept_conflict) in list {
                let path = format!("/api/requests/{id}/decision");
                let body = model::dto::Decision { approve: true, accept_conflict, reason: String::new() };
                match api::post::<_, model::dto::RequestView>(&path, &self.csrf(), &body).await {
                    Ok(request) => done.push(request),
                    Err(
                        err @ (ApiError::Unauthorized
                        | ApiError::MfaPending
                        | ApiError::MfaSetup
                        | ApiError::PasswordChange),
                    ) => {
                        self.handle(err);
                        return;
                    }
                    Err(err) => errors.push(err),
                }
            }
            match (done.as_slice(), errors.first()) {
                ([request], None) => self.notify(match request.status {
                    model::dto::RequestStatus::Open => tf!("Freigabe gespeichert. Es fehlt: {}.", request.waiting_for),
                    _ => tf!("Genehmigt und umgesetzt: {} für {}.", request.what, request.person_name),
                }),
                (_, None) => {
                    let waiting = done.iter().filter(|r| r.status == model::dto::RequestStatus::Open).count();
                    self.notify(if waiting == 0 {
                        tf!("{} Anträge genehmigt.", done.len())
                    } else {
                        tf!("{} Anträge genehmigt, {} davon warten auf weitere Freigaben.", done.len(), waiting)
                    });
                }
                ([], Some(err)) if errors.len() == 1 => self.fail(err.message()),
                (_, Some(err)) => {
                    self.fail(tf!("{} genehmigt, {} nicht möglich: {}", done.len(), errors.len(), err.message()))
                }
            }
            self.reload();
        });
    }

    /// Decide; `accept_conflict` deliberately allows an exception to segregation of duties.
    pub fn withdraw(self, id: i64) {
        spawn_local(async move {
            let path = format!("/api/requests/{id}/withdraw");
            match api::post::<_, model::dto::RequestView>(&path, &self.csrf(), &()).await {
                Ok(_) => {
                    self.notify("Antrag zurückgezogen.");
                    self.reload();
                }
                Err(err) => self.handle(err),
            }
        });
    }

    /// Areas in which the account has at least this level (for selection lists).
    pub fn areas_with(self, level: model::access::Level) -> Vec<model::dto::AreaAccess> {
        self.me.with(|me| {
            me.as_ref().map(|me| me.areas.iter().filter(|a| a.level >= level).cloned().collect()).unwrap_or_default()
        })
    }

    pub fn resolve_drift(self, id: i64, action: &'static str, message: &'static str) {
        spawn_local(async move {
            let path = format!("/api/drifts/{id}");
            match api::post_unit(&path, &self.csrf(), &DriftAction { action: action.into() }).await {
                Ok(()) => {
                    self.notify(message);
                    self.reload();
                }
                Err(err) => self.handle(err),
            }
        });
    }

    /// Open requests this account may decide.
    pub fn decidable(self) -> usize {
        self.overview.with(|o| o.as_ref().map(|o| o.requests.iter().filter(|r| r.can_decide).count()).unwrap_or(0))
    }

    pub fn drift_total(self) -> u32 {
        self.overview.with(|o| o.as_ref().map(|o| o.drift_total).unwrap_or(0))
    }

    /// Number at the navigation item, if something is waiting there.
    pub fn badge(self, page: Page) -> Option<usize> {
        let count = match page {
            Page::Work => self.work_total.get() as usize,
            Page::Requests => self.decidable(),
            Page::Shop => self.cart.with(|c| c.keys.len()),
            Page::Tasks => self.tasks_mine.get() as usize,
            Page::Sync => self.drift_total() as usize,
            _ => 0,
        };
        (count > 0).then_some(count)
    }
}

pub fn use_app() -> AppState {
    expect_context::<AppState>()
}

#[cfg(test)]
mod tests {
    use super::{ADMIN_NAV, NAV, Page, TEAM_NAV, nav_heading};

    #[test]
    fn headings_only_with_several_groups() {
        assert_eq!(nav_heading(&NAV, 0), Some("Arbeitsbereich"));
        assert_eq!(nav_heading(&NAV, 1), Some("Personen und Ausstattung"));
        assert_eq!(nav_heading(&NAV, 2), Some("IT und Berichte"));
        assert_eq!(nav_heading(&[NAV.as_slice(), &[ADMIN_NAV]].concat(), 3), None);
        assert_eq!(nav_heading(&[TEAM_NAV], 0), None);
    }

    #[test]
    fn request_page_round_trips() {
        assert_eq!(Page::from_slug("antrag42"), Some(Page::Request(42)));
        assert_eq!(Page::Request(42).slug(), "antrag42");
        assert_eq!(Page::from_slug("antraege"), Some(Page::Requests));
        assert_eq!(Page::Request(42).section(), Page::Requests);
    }
}
