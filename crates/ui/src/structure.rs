//! Structure of a main company in administration: key figures, areas as tiles, subsidiaries to
//! expand. Plus the access windows: for an area (who has which level here) and for an
//! account or account group (which level in which area of the company). The server checks every
//! change again; the windows only recompute for display what is inherited.

use leptos::prelude::*;
use model::access::{Duty, Level};
use model::dto::{AdminData, AreaInput, AreaKind, AreaView, DutyInput, GrantInput, GrantRow, Subject};

use crate::admin::run;
use crate::api;
use crate::i18n::t;
use crate::pages::level_tag;
use crate::state::AppState;
use crate::widgets::{Avatar, Icon};

/// Open side window in administration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawer {
    Area(i64),
    Subject(Subject),
}

/// Administration state that survives a reload of the data (open windows, expanded
/// units, filters). Lives as long as the administration page.
#[derive(Clone, Copy)]
pub struct AdminUi {
    pub drawer: RwSignal<Option<Drawer>>,
    /// Units whose expanded state differs from the default.
    toggled: RwSignal<Vec<i64>>,
    /// 'Create new' form: type and parent unit.
    pub create: RwSignal<Option<(AreaKind, Option<i64>)>>,
    /// Accounts: 'firma' (with access here), 'ohne' (without access here) or 'alle'.
    pub accounts_filter: RwSignal<&'static str>,
    pub accounts_area: RwSignal<Option<i64>>,
    /// Company selected in an account's access window.
    drawer_firm: RwSignal<Option<i64>>,
}

impl AdminUi {
    pub fn new() -> Self {
        Self {
            drawer: RwSignal::new(None),
            toggled: RwSignal::new(Vec::new()),
            create: RwSignal::new(None),
            accounts_filter: RwSignal::new("firma"),
            accounts_area: RwSignal::new(None),
            drawer_firm: RwSignal::new(None),
        }
    }

    pub fn open(self, drawer: Drawer) {
        self.drawer_firm.set(None);
        self.drawer.set(Some(drawer));
    }

    fn is_open(self, id: i64, default_open: bool) -> bool {
        default_open != self.toggled.with(|list| list.contains(&id))
    }

    fn toggle(self, id: i64) {
        self.toggled.update(|list| match list.iter().position(|x| *x == id) {
            Some(at) => {
                list.remove(at);
            }
            None => list.push(id),
        });
    }
}

// ---------------------------------------------------------------- Tree

pub fn area(data: &AdminData, id: i64) -> Option<&AreaView> {
    data.areas.iter().find(|a| a.id == id)
}

/// Direct children, by name.
pub fn children(areas: &[AreaView], parent: Option<i64>) -> Vec<AreaView> {
    let mut list: Vec<AreaView> = areas.iter().filter(|a| a.parent == parent).cloned().collect();
    list.sort_by_key(|a| a.name.to_lowercase());
    list
}

fn has_children(areas: &[AreaView], id: i64) -> bool {
    areas.iter().any(|a| a.parent == Some(id))
}

/// Parent units, from the direct parent up to the main company.
pub fn ancestors(areas: &[AreaView], id: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let mut current = areas.iter().find(|a| a.id == id).and_then(|a| a.parent);
    while let Some(step) = current {
        if out.contains(&step) {
            break;
        }
        out.push(step);
        current = areas.iter().find(|a| a.id == step).and_then(|a| a.parent);
    }
    out
}

pub fn root_of(areas: &[AreaView], id: i64) -> i64 {
    ancestors(areas, id).last().copied().unwrap_or(id)
}

/// Does the unit belong to the main company? Without a selected company everything belongs.
pub fn in_firm(areas: &[AreaView], id: i64, firm: Option<i64>) -> bool {
    firm.is_none_or(|firm| root_of(areas, id) == firm)
}

/// Unit and everything below it in tree order, with depth (the unit itself has 0).
pub fn subtree(areas: &[AreaView], root: i64) -> Vec<(AreaView, usize)> {
    fn walk(areas: &[AreaView], parent: i64, depth: usize, out: &mut Vec<(AreaView, usize)>) {
        for child in children(areas, Some(parent)) {
            if out.iter().any(|(seen, _)| seen.id == child.id) {
                continue;
            }
            let id = child.id;
            out.push((child, depth));
            walk(areas, id, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    if let Some(top) = areas.iter().find(|a| a.id == root) {
        out.push((top.clone(), 0));
        walk(areas, root, 1, &mut out);
    }
    out
}

fn persons_text(n: u32) -> String {
    if n == 1 { t("1 Person").to_string() } else { tf!("{} Personen", n) }
}

fn mark(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

// ---------------------------------------------------------------- Effective levels

/// Level of an account or group in an area: own assignment exactly here and what comes in via
/// higher areas or account groups.
pub struct Access {
    pub direct: Option<GrantRow>,
    pub inherited: Level,
    pub why: Vec<String>,
}

impl Access {
    pub fn level(&self) -> Level {
        self.direct.as_ref().map(|g| g.level).unwrap_or(Level::None).max(self.inherited)
    }
}

fn member_groups(data: &AdminData, subject: Subject) -> Vec<i64> {
    match subject {
        Subject::Account(id) => data.accounts.iter().find(|a| a.id == id).map(|a| a.groups.clone()).unwrap_or_default(),
        Subject::Group(_) => Vec::new(),
    }
}

pub fn access(data: &AdminData, subject: Subject, area_id: i64) -> Access {
    let groups = member_groups(data, subject);
    let mut chain = vec![area_id];
    chain.extend(ancestors(&data.areas, area_id));
    let mut result = Access { direct: None, inherited: Level::None, why: Vec::new() };
    for (step, id) in chain.iter().enumerate() {
        let Some(unit) = area(data, *id) else { continue };
        for grant in &unit.grants {
            let mine = grant.subject == subject;
            let via_group = matches!(grant.subject, Subject::Group(g) if groups.contains(&g));
            if mine && step == 0 {
                result.direct = Some(grant.clone());
            } else if mine {
                result.inherited = result.inherited.max(grant.level);
                result.why.push(tf!("geerbt von {}: {}", unit.name, t(grant.level.label())));
            } else if via_group {
                result.inherited = result.inherited.max(grant.level);
                result.why.push(if step == 0 {
                    tf!("über Gruppe „{}“: {}", grant.subject_name, t(grant.level.label()))
                } else {
                    tf!("über Gruppe „{}“ in {}: {}", grant.subject_name, unit.name, t(grant.level.label()))
                });
            }
        }
    }
    result
}

/// Area, level and, if applicable, the group through which it applies.
pub type Scope = Vec<(String, Level, Option<String>)>;

/// Assignments of an account (also via its groups) or of a group in the company:
/// (area, level, via which group).
pub fn grants_of(data: &AdminData, subject: Subject, firm: Option<i64>) -> Scope {
    let groups = member_groups(data, subject);
    let mut out = Vec::new();
    for unit in data.areas.iter().filter(|a| in_firm(&data.areas, a.id, firm)) {
        for grant in &unit.grants {
            if grant.subject == subject {
                out.push((unit.name.clone(), grant.level, None));
            } else if matches!(grant.subject, Subject::Group(g) if groups.contains(&g)) {
                out.push((unit.name.clone(), grant.level, Some(grant.subject_name.clone())));
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

/// Short: area and level as a label, via a group with a group icon.
pub fn scope_chip(area: String, level: Level, via: Option<String>) -> AnyView {
    let title = via.as_ref().map(|g| tf!("über Gruppe „{}“", g)).unwrap_or_else(|| t("direkt zugewiesen").into());
    view! {
        <span class="chip scope" title=title>
            {via.is_some().then(|| view! { <Icon name="users"/> })}
            {area}{level_tag(level)}
        </span>
    }
    .into_any()
}

fn subject_name(data: &AdminData, subject: Subject) -> String {
    match subject {
        Subject::Account(id) => {
            data.accounts.iter().find(|a| a.id == id).map(|a| a.display_name.clone()).unwrap_or_default()
        }
        Subject::Group(id) => data.groups.iter().find(|g| g.id == id).map(|g| g.name.clone()).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------- Areas and companies

pub fn areas_view(
    st: AppState,
    ui: AdminUi,
    data: AdminData,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    // 'Create main company' in the company switch leads here.
    if st.param("neu").as_deref() == Some("firma") {
        ui.create.set(Some((AreaKind::Company, None)));
        st.set_param("neu", "", "");
    }
    let form_data = data.clone();
    let body_data = data.clone();
    let fold_data = StoredValue::new(data);
    let fold = move |open: bool| {
        let all_view = st.firm_id().is_none();
        let mut flip = Vec::new();
        fold_data.with_value(|data| {
            for unit in &data.areas {
                let areas = &data.areas;
                let accordion =
                    unit.parent.is_some() && (unit.kind == AreaKind::Subsidiary || has_children(areas, unit.id));
                // Default: units open, main companies closed in the overall view.
                if accordion && !open {
                    flip.push(unit.id);
                }
                if unit.parent.is_none() && all_view && open {
                    flip.push(unit.id);
                }
            }
        });
        ui.toggled.set(flip);
    };
    view! {
        <div class="adm-pane-h">
            <div>
                <h2>{t("Bereiche und Firmen")}</h2>
                <p class="muted">{move || match st.firm() {
                    Some(firm) => tf!("Aufbau von {}. Eine Stufe gilt für die Einheit und alles darunter; ohne Zuweisung ist eine Einheit unsichtbar.", firm.name),
                    None => t("Alle Hauptfirmen. Eine Stufe gilt für die Einheit und alles darunter; ohne Zuweisung ist eine Einheit unsichtbar.").to_string(),
                }}</p>
            </div>
            <div class="btns">
                <button class="btn sm" on:click=move |_| fold(true)>{t("Alle aufklappen")}</button>
                <button class="btn sm" on:click=move |_| fold(false)>{t("Alle zuklappen")}</button>
                {move || match st.firm_id() {
                    Some(firm) => view! {
                        <button id="new-subsidiary" class="btn" on:click=move |_| ui.create.set(Some((AreaKind::Subsidiary, Some(firm))))><Icon name="plus"/>{t("Tochterfirma")}</button>
                        <button id="new-unit" class="btn pri" on:click=move |_| ui.create.set(Some((AreaKind::Unit, Some(firm))))><Icon name="plus"/>{t("Bereich")}</button>
                    }.into_any(),
                    None => view! {
                        <button id="new-company" class="btn pri" on:click=move |_| ui.create.set(Some((AreaKind::Company, None)))><Icon name="plus"/>{t("Hauptfirma")}</button>
                    }.into_any(),
                }}
            </div>
        </div>
        {move || ui.create.get().map(|(kind, parent)| create_form(st, ui, &form_data, kind, parent, refresh))}
        {move || {
            let data = &body_data;
            match st.firm_id().and_then(|id| area(data, id).cloned()) {
                Some(root) => view! {
                    {firm_hero(ui, data, &root)}
                    {node_body(st, ui, data, root.id)}
                }.into_any(),
                None => {
                    let roots = children(&data.areas, None);
                    if roots.is_empty() {
                        view! {
                            <div class="empty-box">
                                <Icon name="building"/>
                                <p>{t("Noch keine Firma angelegt.")}</p>
                                <button class="btn pri" on:click=move |_| ui.create.set(Some((AreaKind::Company, None)))><Icon name="plus"/>{t("Hauptfirma anlegen")}</button>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="acc-list">
                                {roots.iter().map(|root| accordion(st, ui, data, root, false)).collect_view()}
                                <button class="acc-add" on:click=move |_| ui.create.set(Some((AreaKind::Company, None)))><Icon name="plus"/>{t("Hauptfirma anlegen")}</button>
                            </div>
                        }.into_any()
                    }
                }
            }
        }}
    }
    .into_any()
}

/// Key figures of a unit with everything below it.
struct Figures {
    units: usize,
    subsidiaries: usize,
    persons: u32,
    assignments: usize,
}

fn figures(data: &AdminData, id: i64) -> Figures {
    let tree = subtree(&data.areas, id);
    Figures {
        units: tree.iter().filter(|(a, d)| *d > 0 && a.kind == AreaKind::Unit).count(),
        subsidiaries: tree.iter().filter(|(a, d)| *d > 0 && a.kind == AreaKind::Subsidiary).count(),
        persons: tree.iter().map(|(a, _)| a.persons).sum(),
        assignments: tree.iter().map(|(a, _)| a.grants.len() + a.duties.len()).sum(),
    }
}

/// Who has direct access, compact: up to three names, then '+n'.
fn grant_summary(unit: &AreaView) -> AnyView {
    if unit.grants.is_empty() && unit.duties.is_empty() {
        return view! { <span class="muted small-text">{t("nur geerbt")}</span> }.into_any();
    }
    let total = unit.grants.len() + unit.duties.len();
    let shown: Vec<GrantRow> = unit.grants.iter().take(3).cloned().collect();
    let more = total - shown.len();
    view! {
        <span class="grant-sum">
            {shown.into_iter().map(|g| {
                let icon = if matches!(g.subject, Subject::Group(_)) { "users" } else { "user" };
                view! { <span class="chip scope"><Icon name={icon}/>{g.subject_name.clone()}{level_tag(g.level)}</span> }
            }).collect_view()}
            {(more > 0).then(|| view! { <span class="muted small-text">{tf!("+{} weitere", more)}</span> })}
        </span>
    }
    .into_any()
}

fn firm_hero(ui: AdminUi, data: &AdminData, root: &AreaView) -> AnyView {
    let id = root.id;
    let f = figures(data, id);
    view! {
        <section class="firm-hero">
            <span class={format!("firm-sq big c{}", id.rem_euclid(6))}>{mark(&root.name)}</span>
            <div class="firm-hero-t">
                <h3>{root.name.clone()}</h3>
                <small>{t(root.kind.label())}</small>
            </div>
            <div class="fkpis">
                <div class="fkpi"><b>{f.units}</b><span>{t("Bereiche")}</span></div>
                <div class="fkpi"><b>{f.subsidiaries}</b><span>{t("Tochterfirmen")}</span></div>
                <div class="fkpi"><b>{f.persons}</b><span>{t("Personen")}</span></div>
                <div class="fkpi"><b>{f.assignments}</b><span>{t("Zuweisungen")}</span></div>
            </div>
            <div class="firm-hero-r">
                {grant_summary(root)}
                <button class="btn sm open-area" on:click=move |_| ui.open(Drawer::Area(id))><Icon name="key"/>{t("Zugriff")}</button>
            </div>
        </section>
    }
    .into_any()
}

/// Content of a unit: areas as tiles (with subareas to expand), below them the
/// subsidiaries to expand.
fn node_body(st: AppState, ui: AdminUi, data: &AdminData, id: i64) -> AnyView {
    let Some(node) = area(data, id) else { return ().into_any() };
    let kids = children(&data.areas, Some(id));
    let (units, subsidiaries): (Vec<AreaView>, Vec<AreaView>) =
        kids.into_iter().partition(|a| a.kind == AreaKind::Unit);
    let (groups, leaves): (Vec<AreaView>, Vec<AreaView>) =
        units.into_iter().partition(|a| has_children(&data.areas, a.id));
    // Subsidiaries section: always for the main company, below only if there are any.
    let hosts_firms = node.kind != AreaKind::Unit && (node.parent.is_none() || !subsidiaries.is_empty());
    let unit_label =
        if node.parent.is_none() { tf!("Bereiche von {}", node.name) } else { tf!("Bereiche in {}", node.name) };
    view! {
        <div class="firm-sec">
            <div class="sec-lab">{unit_label}</div>
            <div class="u-tiles">
                {leaves.iter().map(|unit| unit_tile(ui, unit)).collect_view()}
                <button class="u-tile add" on:click=move |_| ui.create.set(Some((AreaKind::Unit, Some(id))))>
                    <Icon name="plus"/><span>{t("Bereich anlegen")}</span>
                </button>
            </div>
            {(!groups.is_empty()).then(|| view! {
                <div class="acc-list">{groups.iter().map(|unit| accordion(st, ui, data, unit, true)).collect_view()}</div>
            })}
        </div>
        {hosts_firms.then(|| view! {
            <div class="firm-sec">
                <div class="sec-lab">{t("Tochterfirmen")}</div>
                <div class="acc-list">
                    {subsidiaries.iter().map(|unit| accordion(st, ui, data, unit, true)).collect_view()}
                    <button class="acc-add" on:click=move |_| ui.create.set(Some((AreaKind::Subsidiary, Some(id))))>
                        <Icon name="plus"/>{t("Tochterfirma anlegen")}
                    </button>
                </div>
            </div>
        })}
    }
    .into_any()
}

fn unit_tile(ui: AdminUi, unit: &AreaView) -> AnyView {
    let id = unit.id;
    let assignments = unit.grants.len() + unit.duties.len();
    let best = unit.grants.iter().map(|g| g.level).max();
    view! {
        <button class="u-tile" on:click=move |_| ui.open(Drawer::Area(id)) title={t("Öffnen: Zugriff, Name, Löschen")}>
            <span class="u-tile-h"><span class="tree-kind k-unit">{t("Bereich")}</span><Icon name="arrow"/></span>
            <b class="u-tile-n">{unit.name.clone()}</b>
            <span class="u-tile-m">
                <span>{persons_text(unit.persons)}</span>
                <span class="u-tile-a">{match (assignments, best) {
                    (0, _) => view! { <span class="muted">{t("nur geerbt")}</span> }.into_any(),
                    (n, Some(level)) => view! {
                        <span class="muted">{if n == 1 { t("1 Zuweisung").to_string() } else { tf!("{} Zuweisungen", n) }}</span>{level_tag(level)}
                    }.into_any(),
                    (n, None) => view! { <span class="muted">{if n == 1 { t("1 Zusatzstufe").to_string() } else { tf!("{} Zusatzstufen", n) }}</span> }.into_any(),
                }}</span>
            </span>
        </button>
    }
    .into_any()
}

/// Unit to expand (subsidiary, area with subareas, main company in the overall view).
fn accordion(st: AppState, ui: AdminUi, data: &AdminData, unit: &AreaView, default_open: bool) -> AnyView {
    let id = unit.id;
    let f = figures(data, id);
    let body_data = data.clone();
    let kind_class = format!("tree-kind k-{}", unit.kind.slug());
    let mut stats = Vec::new();
    if f.subsidiaries > 0 {
        stats.push(if f.subsidiaries == 1 {
            t("1 Tochterfirma").to_string()
        } else {
            tf!("{} Tochterfirmen", f.subsidiaries)
        });
    }
    stats.push(if f.units == 1 { t("1 Bereich").to_string() } else { tf!("{} Bereiche", f.units) });
    stats.push(persons_text(f.persons));
    let label = unit.name.clone();
    view! {
        <section class=move || if ui.is_open(id, default_open) { "acc open" } else { "acc" }>
            <div class="acc-h">
                <button class="acc-toggle" aria-expanded=move || ui.is_open(id, default_open).to_string()
                    aria-label=move || if ui.is_open(id, default_open) { tf!("{} zuklappen", label) } else { tf!("{} aufklappen", label) }
                    on:click=move |_| ui.toggle(id)>
                    <span class="acc-chev"><Icon name="chevron"/></span>
                    <span class=kind_class.clone()>{t(unit.kind.label())}</span>
                    <b>{unit.name.clone()}</b>
                    <span class="acc-stats">{stats.join(", ")}</span>
                </button>
                <span class="acc-r">
                    {grant_summary(unit)}
                    <button class="btn sm open-area" on:click=move |_| ui.open(Drawer::Area(id))><Icon name="key"/>{t("Zugriff")}</button>
                </span>
            </div>
            {move || ui.is_open(id, default_open).then(|| view! { <div class="acc-b">{node_body(st, ui, &body_data, id)}</div> })}
        </section>
    }
    .into_any()
}

fn create_form(
    st: AppState,
    ui: AdminUi,
    data: &AdminData,
    kind: AreaKind,
    parent: Option<i64>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    let name = RwSignal::new(String::new());
    let chosen = RwSignal::new(parent.map(|p| p.to_string()).unwrap_or_default());
    // Possible parents: within the selected company; subsidiaries not below an area.
    let firm = st.firm_id();
    let options: Vec<(i64, String)> = match firm {
        Some(root) => subtree(&data.areas, root),
        None => children(&data.areas, None).iter().flat_map(|r| subtree(&data.areas, r.id)).collect(),
    }
    .into_iter()
    .filter(|(a, _)| kind != AreaKind::Subsidiary || a.kind != AreaKind::Unit)
    .map(|(a, depth)| (a.id, format!("{}{}", "· ".repeat(depth), a.name)))
    .collect();
    let title = match kind {
        AreaKind::Company => t("Neue Hauptfirma"),
        AreaKind::Subsidiary => t("Neue Tochterfirma"),
        AreaKind::Unit => t("Neuer Bereich"),
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let parent = if kind == AreaKind::Company { None } else { chosen.get_untracked().parse::<i64>().ok() };
        let body = AreaInput { name: name.get_untracked(), kind, parent };
        run(st, refresh, "Angelegt.", async move {
            let result = api::post_unit("/api/admin/areas", &st.csrf(), &body).await;
            if result.is_ok() {
                ui.create.set(None);
                if let Some(parent) = parent {
                    ui.toggled.update(|list| list.retain(|x| *x != parent));
                }
                st.refresh_me();
            }
            result
        });
    };
    view! {
        <form class="card-box form inline-form create-form" on:submit=submit>
            <h3>{title}</h3>
            <label class="field"><span>{t("Name")}</span>
                <input id="area-name" required maxlength="120" autofocus prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
            </label>
            {(kind != AreaKind::Company).then(|| view! {
                <label class="field"><span>{t("Gehört zu")}</span>
                    <select id="area-parent" on:change=move |ev| chosen.set(event_target_value(&ev)) prop:value=move || chosen.get()>
                        {options.into_iter().map(|(id, label)| view! { <option value={id.to_string()}>{label}</option> }).collect_view()}
                    </select>
                </label>
            })}
            <span class="btns">
                <button class="btn pri" type="submit"><Icon name="plus"/>{t("Anlegen")}</button>
                <button class="btn" type="button" on:click=move |_| ui.create.set(None)>{t("Abbrechen")}</button>
            </span>
        </form>
    }
    .into_any()
}

// ---------------------------------------------------------------- Side panel

/// The open side window, if there is one.
pub fn drawer_view(
    st: AppState,
    ui: AdminUi,
    data: AdminData,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    view! {
        {move || match ui.drawer.get() {
            Some(Drawer::Area(id)) if area(&data, id).is_some() => area_drawer(st, ui, &data, id, refresh),
            Some(Drawer::Subject(subject)) => subject_drawer(st, ui, &data, subject, refresh),
            _ => ().into_any(),
        }}
    }
    .into_any()
}

fn frame(ui: AdminUi, label: String, head: AnyView, body: AnyView, foot: AnyView) -> AnyView {
    let close = move || ui.drawer.set(None);
    view! {
        <div class="drawer-back" on:click=move |_| close()>
            <aside class="drawer" role="dialog" aria-modal="true" aria-label=label
                on:click=|ev| ev.stop_propagation()
                on:keydown=move |ev| if ev.key() == "Escape" { close(); }>
                <header class="drawer-h">
                    {head}
                    <button class="icon-btn drawer-x" aria-label={t("Schließen")} on:click=move |_| close()><Icon name="x"/></button>
                </header>
                <div class="drawer-b">{body}</div>
                <footer class="drawer-f">{foot}</footer>
            </aside>
        </div>
    }
    .into_any()
}

fn area_drawer(
    st: AppState,
    ui: AdminUi,
    data: &AdminData,
    id: i64,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    let Some(unit) = area(data, id).cloned() else { return ().into_any() };
    let crumbs = ancestors(&data.areas, id)
        .into_iter()
        .rev()
        .filter_map(|a| area(data, a).map(|x| x.name.clone()))
        .collect::<Vec<_>>()
        .join(" › ");
    let inherited: Vec<(i64, String, GrantRow)> = ancestors(&data.areas, id)
        .into_iter()
        .filter_map(|a| area(data, a))
        .flat_map(|a| a.grants.iter().map(move |g| (a.id, a.name.clone(), g.clone())))
        .collect();
    let kids = children(&data.areas, Some(id));
    let subjects: Vec<(String, String)> = data
        .groups
        .iter()
        .map(|g| (format!("g{}", g.id), tf!("Gruppe: {}", g.name)))
        .chain(
            data.accounts.iter().filter(|a| a.active).map(|a| (format!("a{}", a.id), tf!("Konto: {}", a.display_name))),
        )
        .collect();
    let who = RwSignal::new(String::new());
    let level = RwSignal::new("view".to_string());
    let name = RwSignal::new(unit.name.clone());
    let (kind, parent) = (unit.kind, unit.parent);
    let blocked = if !kids.is_empty() {
        Some(t("Löschen geht nur ohne Einheiten darunter."))
    } else if unit.persons > 0 {
        Some(t("Löschen geht nur ohne Personen."))
    } else {
        None
    };
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let raw = who.get_untracked();
        let subject = match raw.split_at_checked(1) {
            Some(("g", n)) => n.parse().ok().map(Subject::Group),
            Some(("a", n)) => n.parse().ok().map(Subject::Account),
            _ => None,
        };
        let Some(subject) = subject else {
            st.fail("Bitte ein Konto oder eine Gruppe wählen.");
            return;
        };
        if let Some(duty) = level.get_untracked().strip_prefix("duty:").and_then(Duty::parse) {
            run(st, refresh, "Zusatzstufe vergeben.", async move {
                api::post_unit("/api/admin/duties", &st.csrf(), &DutyInput { area_id: id, subject, duty }).await
            });
            return;
        }
        let level = match level.get_untracked().as_str() {
            "manage" => Level::Manage,
            "request" => Level::Request,
            _ => Level::View,
        };
        run(st, refresh, "Zugriff vergeben.", async move {
            api::post_unit("/api/admin/grants", &st.csrf(), &GrantInput { area_id: id, subject, level }).await
        });
    };
    let rename = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = AreaInput { name: name.get_untracked(), kind, parent };
        run(st, refresh, "Gespeichert.", async move {
            let result = api::patch_unit(&format!("/api/admin/areas/{id}"), &st.csrf(), &body).await;
            if result.is_ok() {
                st.refresh_me();
            }
            result
        });
    };
    let remove = move |_| {
        run(st, refresh, "Gelöscht.", async move {
            let result = api::delete_unit(&format!("/api/admin/areas/{id}"), &st.csrf()).await;
            if result.is_ok() {
                ui.drawer.set(None);
                st.refresh_me();
            }
            result
        })
    };
    let head = view! {
        <div class="drawer-ht">
            <small class="muted">{if crumbs.is_empty() { t("Hauptfirma").to_string() } else { crumbs }}</small>
            <h3><span class={format!("tree-kind k-{}", unit.kind.slug())}>{t(unit.kind.label())}</span>{unit.name.clone()}</h3>
            <small class="muted">{persons_text(unit.persons)}</small>
        </div>
    }
    .into_any();
    let body = view! {
        <section class="dr-sec">
            <h4>{t("Wer hat hier Zugriff?")}</h4>
            <p class="muted small-text">{t("Die Stufe gilt für diese Einheit und alles darunter.")}</p>
            {if unit.grants.is_empty() && unit.duties.is_empty() {
                view! { <p class="muted">{t("Keine eigene Zuweisung.")}</p> }.into_any()
            } else {
                view! {
                    <div class="dr-rows">
                        {unit.grants.iter().map(|g| {
                            let grant_id = g.id;
                            let subject = g.subject;
                            let (icon, what) = if matches!(g.subject, Subject::Group(_)) { ("users", t("Kontogruppe")) } else { ("user", t("Konto")) };
                            view! {
                                <div class="dr-row">
                                    <span class="dr-ico"><Icon name={icon}/></span>
                                    <button class="dr-who" title={t("Zugriff dieses Kontos bzw. dieser Gruppe öffnen")} on:click=move |_| ui.open(Drawer::Subject(subject))>
                                        <b>{g.subject_name.clone()}</b><small>{what}</small>
                                    </button>
                                    {level_tag(g.level)}
                                    <button class="chip-x" aria-label={t("Zuweisung entfernen")} on:click=move |_| run(st, refresh, "Zuweisung entfernt.", async move {
                                        api::delete_unit(&format!("/api/admin/grants/{grant_id}"), &st.csrf()).await
                                    })><Icon name="x"/></button>
                                </div>
                            }
                        }).collect_view()}
                        {unit.duties.iter().map(|d| {
                            let duty_id = d.id;
                            let icon = if matches!(d.subject, Subject::Group(_)) { "users" } else { "user" };
                            view! {
                                <div class="dr-row">
                                    <span class="dr-ico"><Icon name={icon}/></span>
                                    <span class="dr-who"><b>{d.subject_name.clone()}</b><small>{t("Zusatzstufe")}</small></span>
                                    <span class="tag warn" title={t(d.duty.hint())}>{t(d.duty.label())}</span>
                                    <button class="chip-x" aria-label={t("Zusatzstufe entfernen")} on:click=move |_| run(st, refresh, "Zusatzstufe entfernt.", async move {
                                        api::delete_unit(&format!("/api/admin/duties/{duty_id}"), &st.csrf()).await
                                    })><Icon name="x"/></button>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }.into_any()
            }}
            <form class="grant-form" on:submit=add>
                <select id="grant-subject" aria-label={t("Wer")} on:change=move |ev| who.set(event_target_value(&ev)) prop:value=move || who.get()>
                    <option value="">{t("Konto oder Gruppe …")}</option>
                    {subjects.into_iter().map(|(value, label)| view! { <option value={value}>{label}</option> }).collect_view()}
                </select>
                <select id="grant-level" aria-label={t("Stufe")} on:change=move |ev| level.set(event_target_value(&ev)) prop:value=move || level.get()>
                    <option value="view">{t("Sehen")}</option>
                    <option value="request">{t("Anfragen")}</option>
                    <option value="manage">{t("Verwalten")}</option>
                    <optgroup label={t("Zusatzstufen (ohne Personenseiten)")}>
                        {Duty::ALL.into_iter().map(|d| view! { <option value={format!("duty:{}", d.slug())} title={t(d.hint())}>{t(d.label())}</option> }).collect_view()}
                    </optgroup>
                </select>
                <button id="grant-add" class="btn sm pri" type="submit">{t("Vergeben")}</button>
            </form>
        </section>
        {(!inherited.is_empty()).then(|| view! {
            <section class="dr-sec">
                <h4>{t("Geerbt von oben")}<span class="muted">{t(", hier nicht änderbar")}</span></h4>
                <div class="dr-rows">
                    {inherited.into_iter().map(|(from, from_name, g)| {
                        let icon = if matches!(g.subject, Subject::Group(_)) { "users" } else { "user" };
                        view! {
                            <div class="dr-row inh">
                                <span class="dr-ico"><Icon name={icon}/></span>
                                <span class="dr-who"><b>{g.subject_name.clone()}</b><small>{tf!("aus {}", from_name)}</small></span>
                                {level_tag(g.level)}
                                <button class="btn sm" on:click=move |_| ui.open(Drawer::Area(from))>{t("Dorthin")}</button>
                            </div>
                        }
                    }).collect_view()}
                </div>
            </section>
        })}
        {(!kids.is_empty()).then(|| view! {
            <section class="dr-sec">
                <h4>{t("Darunter")}</h4>
                <div class="dr-kids">
                    {kids.into_iter().map(|k| {
                        let kid = k.id;
                        view! {
                            <button class="chip" on:click=move |_| ui.open(Drawer::Area(kid))>
                                <span class={format!("tree-kind k-{}", k.kind.slug())}>{t(k.kind.label())}</span>{k.name.clone()}
                            </button>
                        }
                    }).collect_view()}
                </div>
            </section>
        })}
        <section class="dr-sec">
            <h4>{t("Name und Löschen")}</h4>
            <form class="grant-form" on:submit=rename>
                <input id="area-rename" class="note-input wide" required maxlength="120" aria-label={t("Name")}
                    prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                <button class="btn sm" type="submit">{t("Umbenennen")}</button>
            </form>
            <div class="dr-del">
                <button id="area-delete" class="btn sm danger" disabled=blocked.is_some() on:click=remove><Icon name="trash"/>{t("Löschen")}</button>
                <span class="muted small-text">{blocked.unwrap_or("")}</span>
            </div>
        </section>
    }
    .into_any();
    let foot = view! {
        <span class="muted small-text">{t("Jede Änderung gilt sofort und steht im Protokoll.")}</span>
        <button class="btn" on:click=move |_| ui.drawer.set(None)>{t("Schließen")}</button>
    }
    .into_any();
    frame(ui, tf!("Zugriff in {}", unit.name), head, body, foot)
}

fn subject_drawer(
    st: AppState,
    ui: AdminUi,
    data: &AdminData,
    subject: Subject,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    let name = subject_name(data, subject);
    let roots = children(&data.areas, None);
    let firm = ui
        .drawer_firm
        .get()
        .filter(|f| roots.iter().any(|r| r.id == *f))
        .or_else(|| st.firm_id())
        .or_else(|| roots.first().map(|r| r.id));
    let (icon_initials, sub, is_admin) = match subject {
        Subject::Account(id) => {
            let account = data.accounts.iter().find(|a| a.id == id);
            let groups: Vec<String> = account
                .map(|a| {
                    a.groups
                        .iter()
                        .filter_map(|g| data.groups.iter().find(|x| x.id == *g).map(|x| x.name.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let sub = if groups.is_empty() {
                t("Konto, in keiner Kontogruppe").to_string()
            } else {
                tf!("Konto, Mitglied in {}", groups.join(", "))
            };
            (
                name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase(),
                sub,
                account.is_some_and(|a| a.is_admin),
            )
        }
        Subject::Group(id) => {
            let members = data.groups.iter().find(|g| g.id == id).map(|g| g.members.len()).unwrap_or(0);
            (
                String::new(),
                if members == 1 {
                    t("Kontogruppe, 1 Mitglied").to_string()
                } else {
                    tf!("Kontogruppe, {} Mitglieder", members)
                },
                false,
            )
        }
    };
    let head = view! {
        {if icon_initials.is_empty() {
            view! { <span class="dr-big-ico"><Icon name="users"/></span> }.into_any()
        } else {
            view! { <Avatar initials={icon_initials.clone()} id={match subject { Subject::Account(id) | Subject::Group(id) => id }} big=true/> }.into_any()
        }}
        <div class="drawer-ht">
            <h3>{tf!("Zugriff von {}", name)}</h3>
            <small class="muted">{sub}</small>
            <div class="dr-firms">
                {roots.iter().map(|r| {
                    let rid = r.id;
                    let has = subtree(&data.areas, rid).iter().any(|(a, _)| access(data, subject, a.id).level() > Level::None);
                    view! {
                        <button class={if firm == Some(rid) { "chip firm-chip on" } else { "chip firm-chip" }}
                            title={if has { t("Hat hier Zugriff") } else { t("Noch kein Zugriff") }}
                            on:click=move |_| ui.drawer_firm.set(Some(rid))>
                            <span class={format!("firm-sq tiny c{}", rid.rem_euclid(6))}>{mark(&r.name)}</span>{r.name.clone()}
                            {has.then(|| view! { <span class="firm-has" role="img" aria-label={t("Hat hier Zugriff")}><Icon name="check"/></span> })}
                        </button>
                    }
                }).collect_view()}
            </div>
        </div>
    }
    .into_any();
    let rows = firm.map(|f| subtree(&data.areas, f)).unwrap_or_default();
    let duties_here: Vec<model::dto::DutyRow> =
        rows.iter().flat_map(|(a, _)| a.duties.iter().filter(|d| d.subject == subject).cloned()).collect();
    let root_duties: Vec<(Duty, Option<i64>)> = Duty::ALL
        .into_iter()
        .map(|duty| {
            (duty, firm.and_then(|f| duties_here.iter().find(|d| d.area_id == f && d.duty == duty).map(|d| d.id)))
        })
        .collect();
    let other_duties: Vec<model::dto::DutyRow> =
        duties_here.iter().filter(|d| Some(d.area_id) != firm).cloned().collect();
    let firm_name = firm.and_then(|f| area(data, f)).map(|a| a.name.clone()).unwrap_or_default();
    let body = view! {
        {is_admin.then(|| view! {
            <p class="banner info"><Icon name="shield"/>{t("Administrator: hat überall „Verwalten“. Zuweisungen hier wirken erst, wenn die Rolle entfällt.")}</p>
        })}
        <div class="lv-legend">
            <div><b>{t("Sehen")}</b>{t("lesen: Personen und Rechte ansehen")}</div>
            <div><b>{t("Anfragen")}</b>{t("+ erstellen: Rechte beantragen, Entzug anfragen")}</div>
            <div><b>{t("Verwalten")}</b>{t("+ bearbeiten: Rechte direkt ändern, Anträge genehmigen")}</div>
        </div>
        {if rows.is_empty() {
            view! { <p class="muted">{t("Noch keine Firma angelegt.")}</p> }.into_any()
        } else {
            view! {
                <div class="lv-table" role="table" aria-label={tf!("Stufen in {}", firm_name)}>
                    <div class="lv-row lv-head" role="row">
                        <span role="columnheader">{t("Einheit")}</span><span role="columnheader">{t("Stufe")}</span><span role="columnheader">{t("Woher")}</span>
                    </div>
                    {rows.iter().map(|(unit, depth)| level_row(st, data, subject, unit, *depth, refresh)).collect_view()}
                </div>
            }.into_any()
        }}
        <p class="lv-key muted small-text">
            <span class="seg-demo on">{t("Verwalten")}</span>{t("eigene Zuweisung")}
            <span class="seg-demo inh">{t("Sehen")}</span>{t("geerbt (von oben oder über eine Gruppe); hier nur höher setzbar")}
        </p>
        {firm.map(|f| view! {
            <section class="dr-sec">
                <h4>{tf!("Zusatzstufen in {}", firm_name)}</h4>
                <div class="dr-checks">
                    {root_duties.into_iter().map(|(duty, existing)| view! {
                        <label class="check" title={t(duty.hint())}>
                            <input type="checkbox" prop:checked=existing.is_some() on:change=move |_| match existing {
                                Some(duty_id) => run(st, refresh, "Zusatzstufe entfernt.", async move { api::delete_unit(&format!("/api/admin/duties/{duty_id}"), &st.csrf()).await }),
                                None => run(st, refresh, "Zusatzstufe vergeben.", async move {
                                    api::post_unit("/api/admin/duties", &st.csrf(), &DutyInput { area_id: f, subject, duty }).await
                                }),
                            }/>
                            {t(duty.label())}
                        </label>
                    }).collect_view()}
                </div>
                {(!other_duties.is_empty()).then(|| view! {
                    <div class="chips">
                        {other_duties.into_iter().map(|d| {
                            let duty_id = d.id;
                            let place = area(data, d.area_id).map(|a| a.name.clone()).unwrap_or_default();
                            view! {
                                <span class="chip grant duty">{place}<span class="tag warn">{t(d.duty.label())}</span>
                                    <button class="chip-x" aria-label={t("Zusatzstufe entfernen")} on:click=move |_| run(st, refresh, "Zusatzstufe entfernt.", async move {
                                        api::delete_unit(&format!("/api/admin/duties/{duty_id}"), &st.csrf()).await
                                    })><Icon name="x"/></button>
                                </span>
                            }
                        }).collect_view()}
                    </div>
                })}
            </section>
        })}
    }
    .into_any();
    let foot = view! {
        <span class="muted small-text">{t("Jede Änderung gilt sofort und steht im Protokoll.")}</span>
        <button class="btn" on:click=move |_| ui.drawer.set(None)>{t("Schließen")}</button>
    }
    .into_any();
    frame(ui, tf!("Zugriff von {}", name), head, body, foot)
}

/// A row in the access window: unit, level switch, origin.
fn level_row(
    st: AppState,
    data: &AdminData,
    subject: Subject,
    unit: &AreaView,
    depth: usize,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    let id = unit.id;
    let acc = access(data, subject, id);
    let direct = acc.direct.as_ref().map(|g| g.level);
    let direct_id = acc.direct.as_ref().map(|g| g.id);
    let inherited = acc.inherited;
    let origin = match (&acc.direct, acc.why.is_empty()) {
        (Some(_), true) => {
            if has_children(&data.areas, id) {
                t("direkt, gilt für alles darunter").to_string()
            } else {
                t("direkt").to_string()
            }
        }
        (Some(_), false) => tf!("direkt, außerdem {}", acc.why.join("; ")),
        (None, false) => acc.why.join("; "),
        (None, true) => t("kein Zugriff").to_string(),
    };
    let unit_name = unit.name.clone();
    let segment = move |level: Level| {
        let on = direct == Some(level);
        let inh = inherited == level && direct.is_none_or(|d| d < inherited);
        let covered = !on && level <= inherited;
        let class = if on {
            "seg-b on"
        } else if inh {
            "seg-b inh"
        } else {
            "seg-b"
        };
        let title = if covered {
            tf!("Schon geerbt: {}", t(inherited.label()))
        } else {
            tf!("{}: {}", unit_name, t(level.label()))
        };
        view! {
            <button class=class aria-pressed=on.to_string() disabled=covered title=title on:click=move |_| {
                if on {
                    return;
                }
                run(st, refresh, "Zugriff vergeben.", async move { api::post_unit("/api/admin/grants", &st.csrf(), &GrantInput { area_id: id, subject, level }).await })
            }>{t(level.label())}</button>
        }
    };
    view! {
        <div class={format!("lv-row d{}", depth.min(4))} role="row">
            <span class="lv-unit" role="cell"><span class={format!("tree-kind k-{}", unit.kind.slug())}>{t(unit.kind.label())}</span><b>{unit.name.clone()}</b></span>
            <span class="seg" role="cell">
                <button class={if direct.is_none() && inherited == Level::None { "seg-b on" } else { "seg-b" }} disabled=direct_id.is_none()
                    title={if direct_id.is_some() { t("Eigene Zuweisung entfernen") } else { t("Keine eigene Zuweisung") }}
                    on:click=move |_| if let Some(grant_id) = direct_id {
                        run(st, refresh, "Zuweisung entfernt.", async move { api::delete_unit(&format!("/api/admin/grants/{grant_id}"), &st.csrf()).await })
                    }>"–"</button>
                {segment(Level::View)}
                {segment(Level::Request)}
                {segment(Level::Manage)}
            </span>
            <span class="lv-why muted" role="cell">{origin}</span>
        </div>
    }
    .into_any()
}
