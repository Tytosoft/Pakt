//! Data formats for browsing and reviewing: catalogue with cart, folder tree with access paths,
//! saved views and export, recommendations and hand-over in recertification.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dto::{AclEntry, BatchItem, NamedId, PersonSummary, RightKind, Risk, SnapshotInfo, System};

// ---------------------------------------------------------------- Catalogue with cart

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShopState {
    /// Can be requested.
    Free,
    /// The person already has it.
    Held,
    /// Request pending.
    Open,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShopItem {
    /// "c12" for a right, "r5" for a role.
    pub key: String,
    #[serde(default)]
    pub catalog_id: Option<i64>,
    #[serde(default)]
    pub role_id: Option<i64>,
    pub title: String,
    pub section: String,
    pub system: System,
    pub level: String,
    pub risk: Risk,
    pub description: String,
    pub owner_name: String,
    pub privileged: bool,
    pub max_hours: Option<i32>,
    pub max_days: Option<i32>,
    pub monthly_cost: Option<f64>,
    /// Approval chain in words.
    pub steps: Vec<String>,
    /// Contents of a role.
    pub contents: Vec<String>,
    pub state: ShopState,
    /// Where the person has it from ("Role Sales", "direct").
    pub held_via: String,
    /// This many in the team (same area) have it.
    pub peers: u32,
    /// Kind of right; roles have none.
    #[serde(default)]
    pub kind: Option<RightKind>,
}

impl ShopItem {
    pub fn batch(&self) -> BatchItem {
        BatchItem { catalog_id: self.catalog_id, role_id: self.role_id }
    }
}

/// Someone from the same area, with their rights and roles as keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShopColleague {
    pub id: i64,
    pub name: String,
    pub function: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShopPage {
    pub person: PersonSummary,
    pub items: Vec<ShopItem>,
    pub colleagues: Vec<ShopColleague>,
}

/// Check the cart: wishes and what the person gives up for them (rights granted directly).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CartInput {
    pub person_id: i64,
    pub items: Vec<BatchItem>,
    #[serde(default)]
    pub give_up: Vec<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConflictSide {
    pub catalog_id: i64,
    pub title: String,
    /// Cart entry that brings the right; empty if the person already has it.
    pub key: String,
    pub held: bool,
    /// Granted directly: can be given up in the same request. Rights from roles cannot.
    pub removable: bool,
    pub via: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CartConflict {
    /// False when the batch would be rejected even with explicit consent.
    #[serde(default)]
    pub exception_allowed: bool,
    pub reason: String,
    pub a: ConflictSide,
    pub b: ConflictSide,
}

/// What the cart changes in cost per month. Every right counts once, no matter how many entries bring it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CartCost {
    /// Additional rights minus those given up, in euros; negative = saves money.
    pub monthly: f64,
    /// Additional rights without a recorded price: not contained in `monthly`.
    pub unpriced: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CartCheck {
    pub conflicts: Vec<CartConflict>,
    #[serde(default)]
    pub cost: CartCost,
}

// ---------------------------------------------------------------- Folder tree

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FolderNode {
    pub path: String,
    pub name: String,
    /// Path of the parent folder, empty for shares.
    pub parent: String,
    pub depth: u32,
    /// Reported by the agent (otherwise only an intermediate step in the path).
    pub listed: bool,
    /// Accounts with access (excluding built-in accounts).
    pub people: u32,
    /// "Everyone" or a similarly broad group has access.
    pub everyone: bool,
    /// Entries set directly (not inherited).
    pub direct: u32,
    pub findings: u32,
    pub catalog: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderTree {
    pub folders: Vec<FolderNode>,
    pub systems: Vec<SnapshotInfo>,
    /// People with an AD account, for "What does … have access to?".
    pub persons: Vec<NamedId>,
}

/// One path to the folder, e.g. DL_FS_Vertrieb_M → GG_Vertrieb → account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessPath {
    pub steps: Vec<String>,
    pub rights: String,
    pub inherited: bool,
    pub deny: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderAccess {
    pub person_id: Option<i64>,
    pub name: String,
    pub login: String,
    pub area_name: String,
    /// Effective level: full control, modify, write, read, special, denied.
    pub level: String,
    pub enabled: bool,
    /// Covered by a right in Pakt.
    pub covered: bool,
    pub paths: Vec<AccessPath>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderDetail {
    pub path: String,
    pub catalog: Vec<String>,
    pub entries: Vec<AclEntry>,
    pub people: Vec<FolderAccess>,
    /// Broad groups with access ("Everyone"), including level.
    pub everyone: Vec<String>,
}

// ---------------------------------------------------------------- Views and export

/// Pages with saved views.
pub const VIEW_PAGES: [&str; 6] = ["personen", "antraege", "umsetzung", "ausstattung", "katalog", "ordner"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedView {
    pub id: i64,
    pub page: String,
    pub name: String,
    pub filters: BTreeMap<String, String>,
    /// private, group or all
    pub shared: String,
    pub group_name: String,
    pub own: bool,
    pub by: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedViewInput {
    pub page: String,
    pub name: String,
    pub filters: BTreeMap<String, String>,
    pub shared: String,
    #[serde(default)]
    pub group_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedViewsPage {
    pub views: Vec<SavedView>,
    /// Own account groups a view can be shared with.
    pub groups: Vec<NamedId>,
}

/// Export of the displayed list: the UI sends exactly the filtered rows.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportInput {
    /// Display name of the list.
    pub list: String,
    /// csv or xlsx
    pub format: String,
    /// Active filters in words, for the audit log.
    #[serde(default)]
    pub filters: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

// ---------------------------------------------------------------- Recertification

/// Apply recommendations to the selected entries.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewBulk {
    pub items: Vec<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReviewBulkResult {
    pub kept: u32,
    pub revoked: u32,
    /// Without a recommendation or no longer decidable.
    pub skipped: u32,
}

/// "Don't know": hand over to the next suitable person or a chosen one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReviewForward {
    #[serde(default)]
    pub account_id: Option<i64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForwardOption {
    pub id: i64,
    pub name: String,
    /// Why this person: owner, manager, Manage in the area.
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForwardOptions {
    /// Who gets it if nobody is chosen.
    pub next: String,
    pub options: Vec<ForwardOption>,
}
