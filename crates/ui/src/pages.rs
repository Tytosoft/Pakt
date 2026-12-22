//! Shared pages. The look comes from the stylesheets.
//! What someone may do is decided by the server; the UI only shows matching buttons.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::access::Level;
use model::dto::{
    AreaAccess, BatchItem, BulkResult, BulkRoles, CatalogItem, Change, CommentInput, CommentView, CompareView,
    DelegationInput, DelegationsPage, ExitInput, GrantDirect, GrantView, ImportRequest, ImportResult, MySettings,
    NewBatch, NewRequest, PasswordChange, PersonDetail, PersonInput, PersonKind, PersonRoleView, PersonSummary,
    ReasonInput, RequestStatus, RequestView, RightKind, Risk, RoleAssign, RoleView, RolesPage as RolesData, Status,
    SuspendInput, SyncSummary,
};

use crate::admin::AdminPage;
use crate::api;
use crate::connect::{PrivacyPage, SyncPage, TasksPage};
use crate::filters::{Filter, FilterBar, Search, all_and, opts};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views, filter_text};
use crate::manage::{ReportsPage, ReviewPage, RolesPage};
use crate::state::{AccountTab, AppState, Page, Phase, Theme, use_app};
use crate::widgets::{Avatar, Icon, tag_class};

/// Shows the page the state points to. The frame brings the overview along.
pub fn routed(overview: fn() -> AnyView) -> impl IntoView {
    let st = use_app();
    move || match st.page.get() {
        page if st.is_team_only() && !AppState::team_allows(page) => view! { <crate::team::TeamPage/> }.into_any(),
        Page::Overview => overview(),
        Page::Work => view! { <crate::work::WorkPage/> }.into_any(),
        Page::Equipment => view! { <crate::equipment::EquipmentPage/> }.into_any(),
        Page::People => view! { <PeoplePage/> }.into_any(),
        Page::Person(id) => view! { <PersonPage id=id/> }.into_any(),
        Page::Requests => view! { <RequestsPage/> }.into_any(),
        Page::Request(id) => view! { <crate::request_page::RequestPage id=id/> }.into_any(),
        Page::Roles => view! { <RolesPage/> }.into_any(),
        Page::Shop => view! { <crate::shop::ShopPage/> }.into_any(),
        Page::Tasks => view! { <TasksPage/> }.into_any(),
        Page::Sync => view! { <SyncPage/> }.into_any(),
        Page::Privacy => view! { <PrivacyPage/> }.into_any(),
        Page::Reports => view! { <ReportsPage/> }.into_any(),
        Page::Review(id) => view! { <ReviewPage id=id/> }.into_any(),
        Page::Admin(tab) if st.is_admin() => view! { <AdminPage tab=tab/> }.into_any(),
        Page::Account => view! { <AccountPage/> }.into_any(),
        Page::Team => view! { <crate::team::TeamPage/> }.into_any(),
        Page::Offboarding(id) => view! { <crate::offboarding::OffboardingPage id=id/> }.into_any(),
        other => view! { <Placeholder page=other/> }.into_any(),
    }
}

pub fn level_tag(level: Level) -> AnyView {
    let tone = match level {
        Level::Manage => "tag ok",
        Level::Request => "tag info",
        _ => "tag neutral",
    };
    view! { <span class=tone>{t(level.label())}</span> }.into_any()
}

/// Placeholder until the data is there. If a call fails in the meantime, it says so and offers to try again.
pub fn loading() -> AnyView {
    let st = use_app();
    let since = st.failure.with_untracked(|f| f.0);
    (move || {
        let (count, message) = st.failure.get();
        if count == since {
            return view! { <p class="loading">{t("Lädt …")}</p> }.into_any();
        }
        // The message is also announced as a toast, hence no role="alert" here.
        view! {
            <div class="banner warn load-fail">
                <Icon name="alert"/>{message}
                <button type="button" class="btn sm load-retry" on:click=move |_| st.retry_page()>{t("Erneut versuchen")}</button>
            </div>
        }
        .into_any()
    })
    .into_any()
}

// ---------------------------------------------------------------- People

/// Input fields for master data, the same for creating and changing.
#[derive(Clone, Copy)]
struct PersonFields {
    id: Option<i64>,
    name: RwSignal<String>,
    email: RwSignal<String>,
    dept: RwSignal<String>,
    function: RwSignal<String>,
    manager: RwSignal<String>,
    manager_id: RwSignal<String>,
    sponsor_id: RwSignal<String>,
    area: RwSignal<String>,
    entry: RwSignal<String>,
    exit: RwSignal<String>,
    kind: RwSignal<String>,
    personnel_no: RwSignal<String>,
    cost_center: RwSignal<String>,
    location: RwSignal<String>,
    contract: RwSignal<String>,
}

impl PersonFields {
    fn new(person: Option<&PersonSummary>, default_area: Option<i64>) -> Self {
        let text = |f: fn(&PersonSummary) -> String| RwSignal::new(person.map(f).unwrap_or_default());
        let id_text = |value: Option<i64>| RwSignal::new(value.map(|v| v.to_string()).unwrap_or_default());
        Self {
            id: person.map(|p| p.id),
            name: text(|p| p.name.clone()),
            email: text(|p| p.email.clone()),
            dept: text(|p| p.dept.clone()),
            function: text(|p| p.function.clone()),
            manager: text(|p| p.manager.clone()),
            manager_id: id_text(person.and_then(|p| p.manager_id)),
            sponsor_id: id_text(person.and_then(|p| p.sponsor_id)),
            area: RwSignal::new(
                person.map(|p| p.area_id).or(default_area).map(|id| id.to_string()).unwrap_or_default(),
            ),
            entry: text(|p| p.entry_date.clone()),
            exit: text(|p| p.exit_date.clone()),
            kind: RwSignal::new(person.map(|p| p.kind.slug()).unwrap_or("employee").to_string()),
            personnel_no: text(|p| p.personnel_no.clone()),
            cost_center: text(|p| p.cost_center.clone()),
            location: text(|p| p.location.clone()),
            contract: text(|p| p.contract.clone()),
        }
    }

    fn kind(self) -> PersonKind {
        PersonKind::parse(&self.kind.get())
    }

    fn input(self) -> Option<PersonInput> {
        let kind = PersonKind::parse(&self.kind.get_untracked());
        Some(PersonInput {
            name: self.name.get_untracked(),
            email: self.email.get_untracked(),
            dept: self.dept.get_untracked(),
            function: self.function.get_untracked(),
            manager: self.manager.get_untracked(),
            area_id: self.area.get_untracked().parse().ok()?,
            entry_date: self.entry.get_untracked(),
            kind,
            personnel_no: self.personnel_no.get_untracked(),
            cost_center: self.cost_center.get_untracked(),
            location: self.location.get_untracked(),
            contract: self.contract.get_untracked(),
            manager_id: self.manager_id.get_untracked().parse().ok(),
            sponsor_id: if kind == PersonKind::Employee { None } else { self.sponsor_id.get_untracked().parse().ok() },
            exit_date: self.exit.get_untracked(),
        })
    }
}

fn text_field(
    label: &'static str,
    id: &'static str,
    value: RwSignal<String>,
    max: &'static str,
    kind: &'static str,
) -> impl IntoView {
    view! {
        <label class="field"><span>{t(label)}</span>
            <input id=id type=kind maxlength=max prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
        </label>
    }
}

/// Errors of a form: business errors appear in the form (until the next submit), instead of only briefly
/// as a message; session problems are handled by the state as everywhere.
pub(crate) fn form_fail(st: AppState, error: RwSignal<Option<String>>, err: api::ApiError) {
    match err {
        api::ApiError::Problem { .. } | api::ApiError::Network => error.set(Some(err.message())),
        other => st.handle(other),
    }
}

pub(crate) fn form_error(error: RwSignal<Option<String>>) -> impl IntoView {
    move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })
}

#[allow(clippy::too_many_arguments)]
fn person_select(
    st: AppState,
    label: &'static str,
    id: &'static str,
    value: RwSignal<String>,
    empty: &'static str,
    exclude: Option<i64>,
    employees_only: bool,
    required: bool,
) -> impl IntoView {
    view! {
        <label class="field"><span>{t(label)}</span>
            <select id=id required=required on:change=move |ev| value.set(event_target_value(&ev)) prop:value=move || value.get()>
                <option value="">{t(empty)}</option>
                {move || st.persons.get().into_iter()
                    .filter(|p| Some(p.id) != exclude && p.status != Status::Left && (!employees_only || p.kind == PersonKind::Employee))
                    .map(|p| view! { <option value={p.id.to_string()}>{format!("{} · {}", p.name, p.area_name)}</option> })
                    .collect_view()}
            </select>
        </label>
    }
}

/// `creating`: when creating, external staff get an end date.
fn person_fields(
    st: AppState,
    f: PersonFields,
    areas: Vec<AreaAccess>,
    disabled: bool,
    creating: bool,
) -> impl IntoView {
    view! {
        <fieldset class="form-grid plain" disabled=disabled>
            <label class="field"><span>{t("Art")}</span>
                <select id="p-kind" on:change=move |ev| f.kind.set(event_target_value(&ev)) prop:value=move || f.kind.get()>
                    {PersonKind::ALL.into_iter().map(|k| view! { <option value={k.slug()}>{t(k.label())}</option> }).collect_view()}
                </select>
            </label>
            {text_field("Personalnummer", "p-no", f.personnel_no, "40", "text")}
            <label class="field"><span>{t("Name")}</span>
                <input id="p-name" required maxlength="120" prop:value=move || f.name.get() on:input=move |ev| f.name.set(event_target_value(&ev))/>
            </label>
            {move || {
                let technical = f.kind() == PersonKind::Technical;
                view! {
                    <label class="field"><span>{if technical { t("E-Mail (optional)") } else { t("E-Mail") }}</span>
                        <input id="p-email" type="email" required=!technical maxlength="200" prop:value=move || f.email.get() on:input=move |ev| f.email.set(event_target_value(&ev))/>
                    </label>
                }
            }}
            {text_field("Abteilung", "p-dept", f.dept, "80", "text")}
            {move || text_field(if f.kind() == PersonKind::Technical { t("Zweck") } else { t("Funktion") }, "p-function", f.function, "80", "text")}
            {text_field("Standort", "p-location", f.location, "80", "text")}
            {text_field("Kostenstelle", "p-cost", f.cost_center, "80", "text")}
            {text_field("Vertragsart", "p-contract", f.contract, "80", "text")}
            <label class="field"><span>{t("Eintritt")}</span>
                <input id="p-entry" type="date" required prop:value=move || f.entry.get() on:input=move |ev| f.entry.set(event_target_value(&ev))/>
            </label>
            {person_select(st, "Führungskraft", "p-manager-id", f.manager_id, "– keine Person verknüpft –", f.id, false, false)}
            {move || f.manager_id.get().is_empty().then(|| text_field("Führungskraft als Text (ohne Person)", "p-manager", f.manager, "120", "text"))}
            {move || (f.kind() != PersonKind::Employee).then(|| {
                let label = if f.kind() == PersonKind::External { t("Sponsor (verantwortet den Zugang)") } else { t("Verantwortliche Person") };
                person_select(st, label, "p-sponsor", f.sponsor_id, "Bitte wählen", f.id, true, true)
            })}
            {move || (creating && f.kind() == PersonKind::External).then(|| view! {
                <label class="field"><span>{t("Vertragsende (höchstens ein Jahr)")}</span>
                    <input id="p-exit" type="date" prop:value=move || f.exit.get() on:input=move |ev| f.exit.set(event_target_value(&ev))/>
                </label>
            })}
            <label class="field full"><span>{t("Bereich")}</span>
                <select id="p-area" required on:change=move |ev| f.area.set(event_target_value(&ev)) prop:value=move || f.area.get()>
                    <option value="">{t("Bitte wählen")}</option>
                    {areas.into_iter().map(|a| view! {
                        <option value={a.id.to_string()}>{format!("{} · {}", a.name, t(a.kind.label()))}</option>
                    }).collect_view()}
                </select>
            </label>
            {(!disabled).then(|| view! { <p class="field full muted small-text req-note">{t("Mit * markierte Felder sind Pflicht.")}</p> })}
        </fieldset>
    }
}

#[component]
pub fn PeoplePage() -> impl IntoView {
    let st = use_app();
    let query = RwSignal::new(String::new());
    let status = RwSignal::new("present".to_string());
    let area = RwSignal::new(String::new());
    let kind = RwSignal::new(String::new());
    let role = RwSignal::new(String::new());
    let sort = RwSignal::new("name".to_string());
    let creating = RwSignal::new(false);
    // 'Create person' from the search (Ctrl+K): open the form and remove the parameter again.
    Effect::new(move |_| {
        if st.param("neu").as_deref() == Some("person") {
            creating.set(true);
            st.set_param("neu", "", "");
        }
    });
    let importing = RwSignal::new(false);
    let selected = RwSignal::new(Vec::<i64>::new());
    let bulk = RwSignal::new(None::<bool>);
    // Roles with members: for the 'Role' filter and the bulk action.
    let roles = RwSignal::new(Vec::<RoleView>::new());
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            if let Ok(page) = api::get::<RolesData>("/api/roles").await {
                roles.try_set(page.roles);
            }
        });
    });
    let rows = move || {
        let q = query.get().to_lowercase();
        let members: Option<Vec<i64>> = role.get().parse::<i64>().ok().map(|id| {
            roles.with(|list| {
                list.iter()
                    .find(|r| r.id == id)
                    .map(|r| r.members.iter().map(|m| m.person_id).collect())
                    .unwrap_or_default()
            })
        });
        let mut list: Vec<PersonSummary> = st
            .persons
            .get()
            .into_iter()
            .filter(|p| match status.get().as_str() {
                "present" => p.status != Status::Left,
                "" => true,
                "active" => p.status == Status::Active,
                "joining" => p.status == Status::Joining,
                "leaving" => p.status == Status::Leaving,
                "suspended" => p.status == Status::Suspended,
                "left" => p.status == Status::Left,
                _ => true,
            })
            .filter(|p| area.with(|a| a.is_empty() || *a == p.area_name))
            .filter(|p| kind.with(|k| k.is_empty() || *k == p.kind.slug()))
            .filter(|p| members.as_ref().is_none_or(|m| m.contains(&p.id)))
            .filter(|p| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || p.dept.to_lowercase().contains(&q)
                    || p.function.to_lowercase().contains(&q)
                    || p.area_name.to_lowercase().contains(&q)
                    || p.personnel_no.to_lowercase().contains(&q)
            })
            .collect();
        match sort.get().as_str() {
            "area" => list.sort_by(|a, b| a.area_name.cmp(&b.area_name).then(a.name.cmp(&b.name))),
            "entry" => list.sort_by(|a, b| b.entry_date.cmp(&a.entry_date)),
            "exit" => {
                list.sort_by(|a, b| (a.exit_date.is_empty(), &a.exit_date).cmp(&(b.exit_date.is_empty(), &b.exit_date)))
            }
            _ => list.sort_by_key(|a| a.name.to_lowercase()),
        }
        list
    };
    let area_names = move || {
        let mut names: Vec<String> = st.persons.get().into_iter().map(|p| p.area_name).collect();
        names.sort();
        names.dedup();
        names
    };
    let fields = vec![
        ("suche", query),
        ("status", status),
        ("bereich", area),
        ("art", kind),
        ("rolle", role),
        ("sortierung", sort),
    ];
    // Filters are in the address: reload, back and shared links show the same list.
    let defaults = st.bind_params(&fields);
    let filters_of = fields.clone();
    let table = move || {
        let mut out = Table::new(&[
            t("Name"),
            t("Personalnummer"),
            t("E-Mail"),
            t("Art"),
            t("Bereich"),
            t("Abteilung"),
            t("Funktion"),
            t("Führungskraft"),
            t("Eintritt"),
            t("Austritt"),
            t("Status"),
            t("Rechte"),
        ]);
        for p in rows() {
            let date = |iso: &str| if iso.is_empty() { String::new() } else { german_date(iso) };
            out.row(vec![
                p.name.clone(),
                p.personnel_no.clone(),
                p.email.clone(),
                t(p.kind.label()).into(),
                p.area_name.clone(),
                p.dept.clone(),
                p.function.clone(),
                p.manager.clone(),
                date(&p.entry_date),
                date(&p.exit_date),
                t(p.status.label()).into(),
                p.grants.to_string(),
            ]);
        }
        out
    };
    let can_create = move || !st.areas_with(Level::Request).is_empty();
    let can_bulk = move || !st.areas_with(Level::Manage).is_empty();
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Personen")}</h1>
                    <p class="pg-sub">{move || tf!("{} Personen in {} Bereichen, die du sehen darfst", st.persons.get().iter().filter(|p| p.status != Status::Left).count(), area_names().len())}</p>
                </div>
                <div class="btns">
                    {move || can_create().then(|| view! {
                        <button class="btn" on:click=move |_| importing.update(|c| *c = !*c)><Icon name="arrow"/>{t("Import")}</button>
                        <button id="person-create" class="btn pri" on:click=move |_| creating.update(|c| *c = !*c)><Icon name="userplus"/>{t("Person anlegen")}</button>
                    })}
                </div>
            </header>
            {move || importing.get().then(|| import_panel(st, importing))}
            {move || creating.get().then(|| create_person_form(st, creating))}
            <FilterBar
                search=Search { signal: query, id: "flt-search", placeholder: "Name, Bereich, Funktion, Personalnummer", label: "Personen durchsuchen" }
                filters=vec![
                    Filter::select("Status", "flt-status", status, || opts(&[
                        ("present", "alle außer Ausgetretene"), ("active", "aktiv"), ("joining", "beginnt"), ("leaving", "Austritt geplant"), ("suspended", "ruht"), ("left", "ausgetreten"), ("", "alle"),
                    ])).neutral("present"),
                    Filter::select("Bereich", "flt-area", area, move || all_and(area_names().into_iter().map(|n| (n.clone(), n)))),
                    Filter::select("Art", "flt-kind", kind, || all_and(PersonKind::ALL.into_iter().map(|k| (k.slug().to_string(), t(k.label()).to_string())))),
                    Filter::select("Rolle", "flt-role", role, move || all_and(roles.get().into_iter().map(|r| (r.id.to_string(), r.name)))),
                    Filter::select("Sortieren", "flt-sort", sort, || opts(&[
                        ("name", "Name"), ("area", "Bereich"), ("entry", "Eintritt, neueste zuerst"), ("exit", "Austritt, nächster zuerst"),
                    ])).neutral("name").sort(),
                ]
                views=Views::new("personen", fields, Some(defaults))
                tail=move || {
                    let filters_of = filters_of.clone();
                    view! {
                        <span class="fbar-count">{move || tf!("{} Treffer", rows().len())}</span>
                        <ExportMenu list="Personen" table=move |_| table() filters=move |_| filter_text(&filters_of)/>
                    }
                }
            />
            <Show when=move || !selected.with(|s| s.is_empty())>
                <div class="bulk-bar" role="region" aria-label={t("Auswahl")}>
                    <b>{move || tf!("{} ausgewählt", selected.with(|s| s.len()))}</b>
                    <button id="bulk-assign" class="btn sm" on:click=move |_| bulk.set(Some(true))><Icon name="layers"/>{t("Rolle zuordnen")}</button>
                    <button id="bulk-remove" class="btn sm" on:click=move |_| bulk.set(Some(false))>{t("Rolle entziehen")}</button>
                    <button class="linkbtn small" on:click=move |_| { selected.set(Vec::new()); bulk.set(None); }>{t("Auswahl aufheben")}</button>
                </div>
            </Show>
            {move || bulk.get().map(|assign| bulk_panel(st, assign, selected, bulk, roles))}
            <div class="pg-table">
                <div class=move || if can_bulk() { "pg-row pg-row-h sel" } else { "pg-row pg-row-h" }>
                    {move || can_bulk().then(|| view! {
                        <label class="pg-check">
                            <span class="sr">{t("Alle gefilterten auswählen")}</span>
                            <input id="select-all" type="checkbox"
                                prop:checked=move || { let ids: Vec<i64> = rows().iter().map(|p| p.id).collect(); !ids.is_empty() && selected.with(|s| ids.iter().all(|id| s.contains(id))) }
                                on:change=move |ev| {
                                    let ids: Vec<i64> = rows().iter().filter(|p| p.my_level.can_manage() && p.status != Status::Left).map(|p| p.id).collect();
                                    if event_target_checked(&ev) { selected.set(ids) } else { selected.set(Vec::new()) }
                                }/>
                        </label>
                    })}
                    <span>{t("Name")}</span>
                    <span>{t("Bereich")}</span>
                    <span>{t("Funktion")}</span>
                    <span>{t("Status")}</span>
                    <span>{t("Deine Stufe")}</span>
                </div>
                {move || {
                    let list = rows();
                    if list.is_empty() {
                        return view! { <p class="pg-empty">{t("Niemand gefunden.")}</p> }.into_any();
                    }
                    let bulk_column = can_bulk();
                    list.into_iter()
                        .map(|p| {
                            let id = p.id;
                            let selectable = p.my_level.can_manage() && p.status != Status::Left;
                            let name = p.name.clone();
                            view! {
                                <div class=move || {
                                    let mut c = String::from("pg-row");
                                    if bulk_column { c.push_str(" sel"); }
                                    if p.status == Status::Left { c.push_str(" off"); }
                                    if selected.with(|s| s.contains(&id)) { c.push_str(" picked"); }
                                    c
                                }>
                                    {bulk_column.then(|| view! {
                                        <label class="pg-check">
                                            <span class="sr">{tf!("{} auswählen", name)}</span>
                                            <input type="checkbox" disabled=!selectable
                                                prop:checked=move || selected.with(|s| s.contains(&id))
                                                on:change=move |ev| {
                                                    let on = event_target_checked(&ev);
                                                    selected.update(|s| if on { if !s.contains(&id) { s.push(id) } } else { s.retain(|x| *x != id) });
                                                }/>
                                        </label>
                                    })}
                                    <button class="pg-name" on:click=move |_| st.go(Page::Person(id))>
                                        <Avatar initials={p.initials.clone()} id={p.id}/>
                                        <span>
                                            <b>{p.name.clone()}{(p.kind != PersonKind::Employee).then(|| view! { <span class="tag info kind-tag">{t(p.kind.label())}</span> })}</b>
                                            <small>{if p.personnel_no.is_empty() { p.email.clone() } else { format!("{}, {}", p.personnel_no, p.email) }}</small>
                                        </span>
                                    </button>
                                    <span>{p.area_name.clone()}</span>
                                    <span>{p.function.clone()}</span>
                                    <span><span class={tag_class(p.status.tone())}>{t(p.status.label())}</span></span>
                                    <span>{level_tag(p.my_level)}</span>
                                </div>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </div>
        </div>
    }
}

/// Bulk action: one role for all selected people, with one reason.
fn bulk_panel(
    st: AppState,
    assign: bool,
    selected: RwSignal<Vec<i64>>,
    bulk: RwSignal<Option<bool>>,
    roles: RwSignal<Vec<RoleView>>,
) -> impl IntoView {
    let role = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let until = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let result = RwSignal::new(None::<BulkResult>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(role_id) = role.get_untracked().parse::<i64>() else {
            st.fail("Bitte eine Rolle wählen.");
            return;
        };
        let body = BulkRoles {
            person_ids: selected.get_untracked(),
            role_id,
            assign,
            reason: reason.get_untracked(),
            valid_until: until.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, BulkResult>("/api/persons/bulk/roles", &st.csrf(), &body).await {
                Ok(r) => {
                    st.notify(tf!(
                        "{} {}, {} nicht möglich.",
                        r.done,
                        if assign { t("zugeordnet") } else { t("entzogen") },
                        r.failed
                    ));
                    selected.set(r.rows.iter().filter(|row| !row.ok).map(|row| row.person_id).collect());
                    result.set(Some(r));
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
            busy.set(false);
        });
    };
    view! {
        <form class="panel-form bulk-form" on:submit=submit>
            <h3>{if assign { t("Rolle zuordnen") } else { t("Rolle entziehen") }}</h3>
            <p class="muted">{move || tf!(
                "Gilt für {} ausgewählte Personen. Jede wird einzeln geprüft wie sonst auch; was nicht geht (z. B. hohes Risiko oder Rolle über eine Regel), steht danach mit Grund in der Liste.",
                selected.with(|s| s.len())
            )}</p>
            <div class="form-grid three">
                <label class="field"><span>{t("Rolle")}</span>
                    <select id="bulk-role" required on:change=move |ev| role.set(event_target_value(&ev))>
                        <option value="">{t("Rolle wählen …")}</option>
                        {move || roles.get().into_iter().filter(|r| r.can_manage || !assign).map(|r| view! { <option value=r.id.to_string()>{format!("{} · {}", r.name, r.area_name)}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Begründung")}</span>
                    <input id="bulk-reason" required minlength="3" maxlength="500" prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))/>
                </label>
                {assign.then(|| view! {
                    <label class="field"><span>{t("Befristet bis (optional)")}</span>
                        <input id="bulk-until" type="date" prop:value=move || until.get() on:input=move |ev| until.set(event_target_value(&ev))/>
                    </label>
                })}
            </div>
            <div class="btns">
                <button id="bulk-submit" class="btn pri" type="submit" disabled=move || busy.get()>{if assign { t("Allen zuordnen") } else { t("Allen entziehen") }}</button>
                <button class="btn" type="button" on:click=move |_| bulk.set(None)>{t("Schließen")}</button>
            </div>
            {move || result.get().map(|r| view! {
                <div class="list bulk-result">
                    {r.rows.into_iter().map(|row| view! {
                        <div class="list-row">
                            <span><b>{row.person_name}</b></span>
                            <span class="muted">{row.detail}</span>
                            <span></span>
                            <span class={if row.ok { "tag ok" } else { "tag bad" }}>{if row.ok { t("erledigt") } else { t("nicht möglich") }}</span>
                        </div>
                    }).collect_view()}
                </div>
            })}
        </form>
    }
}

/// CSV from the HR department: check first, then adopt.
fn import_panel(st: AppState, importing: RwSignal<bool>) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let result = RwSignal::new(None::<ImportResult>);
    let busy = RwSignal::new(false);
    let file_input: NodeRef<leptos::html::Input> = NodeRef::new();
    let load_file = move |_| {
        let Some(input) = file_input.get_untracked() else { return };
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        spawn_local(async move {
            if let Ok(value) = wasm_bindgen_futures::JsFuture::from(file.text()).await {
                text.set(value.as_string().unwrap_or_default());
                result.set(None);
            }
        });
    };
    let send = move |apply: bool| {
        busy.set(true);
        let body = ImportRequest { csv: text.get_untracked(), apply };
        spawn_local(async move {
            match api::post::<_, ImportResult>("/api/persons/import", &st.csrf(), &body).await {
                Ok(value) => {
                    if value.applied {
                        st.notify(tf!("Übernommen: {} neu, {} geändert.", value.created, value.updated));
                        st.reload();
                    }
                    result.set(Some(value));
                }
                Err(err) => st.handle(err),
            }
            busy.set(false);
        });
    };
    view! {
        <section class="card-box form">
            <div class="group-head">
                <div>
                    <h3>{t("Import aus der Personalabteilung")}</h3>
                    <p class="muted">{t("CSV mit Semikolon oder Komma. Spalten: Personalnummer, Name, E-Mail, Bereich, Abteilung, Funktion, Führungskraft, Eintritt, Austritt, Standort, Kostenstelle, Vertragsart, Art, Sponsor. Abgleich über die Personalnummer; Rollen folgen ihren Regeln.")}</p>
                </div>
                <button class="icon-btn" aria-label={t("Schließen")} on:click=move |_| importing.set(false)><Icon name="x"/></button>
            </div>
            <input id="import-file" type="file" aria-label={t("CSV-Datei wählen")} accept=".csv,text/csv" node_ref=file_input on:change=load_file/>
            <label class="field"><span>{t("Inhalt (oder hier einfügen)")}</span>
                <textarea id="import-text" rows="5" class="mono-area" prop:value=move || text.get() on:input=move |ev| { text.set(event_target_value(&ev)); result.set(None); }></textarea>
            </label>
            <div class="btns">
                <button id="import-check" class="btn" disabled=move || busy.get() || text.get().trim().is_empty() on:click=move |_| send(false)>{t("Prüfen")}</button>
                {move || result.get().filter(|r| !r.applied && r.created + r.updated > 0).map(|_| view! {
                    <button id="import-apply" class="btn pri" disabled=move || busy.get() on:click=move |_| send(true)>{t("Übernehmen")}</button>
                })}
            </div>
            {move || result.get().map(|r| view! {
                <p class={if r.errors > 0 { "banner warn" } else { "banner ok" }}>
                    {tf!("{}{} neu, {} geändert, {} unverändert, {} Fehler", if r.applied { t("Übernommen: ") } else { t("Vorschau: ") }, r.created, r.updated, r.unchanged, r.errors)}
                </p>
                <div class="list">
                    {r.rows.into_iter().filter(|row| row.action != "unverändert").map(|row| {
                        let tone = match row.action.as_str() { "neu" => "tag ok", "geändert" => "tag info", "Fehler" => "tag bad", _ => "tag neutral" };
                        view! {
                            <div class="list-row">
                                <span><b>{row.name.clone()}</b><small>{if row.line > 0 { tf!("Zeile {}, {}", row.line, row.personnel_no) } else { row.personnel_no.clone() }}</small></span>
                                <span class="muted">{row.detail.clone()}</span>
                                <span></span>
                                <span class=tone>{row.action.clone()}</span>
                            </div>
                        }
                    }).collect_view()}
                </div>
            })}
        </section>
    }
}

fn create_person_form(st: AppState, creating: RwSignal<bool>) -> impl IntoView {
    let areas = st.areas_with(Level::Request);
    let fields = PersonFields::new(None, areas.first().map(|a| a.id));
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        error.set(None);
        let Some(body) = fields.input() else {
            error.set(Some(t("Bitte einen Bereich wählen.").into()));
            return;
        };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, PersonSummary>("/api/persons", &st.csrf(), &body).await {
                Ok(person) => {
                    creating.set(false);
                    st.notify(tf!("{} angelegt · {} Rechte aus Rollen.", person.name, person.grants));
                    st.reload();
                    st.go(Page::Person(person.id));
                }
                Err(err) => form_fail(st, error, err),
            }
            busy.try_set(false);
        });
    };
    view! {
        <form class="card-box form" on:submit=submit>
            <h3>{t("Neue Person")}</h3>
            <p class="muted">{t("Rollen mit passender Regel werden sofort zugeordnet; die Rechte stehen zum Eintritt bereit.")}</p>
            {person_fields(st, fields, areas, false, true)}
            {form_error(error)}
            <div class="btns">
                <button class="btn pri" type="submit" disabled=move || busy.get()>{t("Anlegen")}</button>
                <button class="btn" type="button" on:click=move |_| creating.set(false)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

/// What is currently open in the person's action area.
#[derive(Clone, PartialEq)]
enum Action {
    Add,
    Revoke { grant_id: i64, catalog_id: i64, name: String },
    AddRole,
    RevokeRole { role_id: i64, name: String },
}

/// Tabs of a person: name in the address and label.
const PERSON_TABS: [(&str, &str); 4] =
    [("zugriff", "Rechte"), ("stammdaten", "Stammdaten"), ("konten", "Konten und Geräte"), ("verlauf", "Verlauf")];

/// Tab for a name from the address; old addresses (`rollen`, `vergleich`, `ausstattung`) land in the matching new tab.
fn person_tab_index(slug: &str) -> usize {
    match slug {
        "stammdaten" => 1,
        "konten" | "ausstattung" => 2,
        "verlauf" => 3,
        _ => 0, // Default to the access tab for legacy or unknown identifiers.
    }
}

#[component]
pub fn PersonPage(id: i64) -> impl IntoView {
    let st = use_app();
    let detail = RwSignal::new(None::<PersonDetail>);
    let catalog = RwSignal::new(Vec::<CatalogItem>::new());
    let roles = RwSignal::new(Vec::<RoleView>::new());
    let missing = RwSignal::new(false);
    // Survives reloading after a change and is part of the address (`?reiter=stammdaten`).
    let param = st.param("reiter").unwrap_or_default();
    let tab = RwSignal::new(person_tab_index(&param) as u8);
    // The comparison unfolds below the rights; the old address `?reiter=vergleich` opens it right away.
    let compare_open = RwSignal::new(param == "vergleich");
    Effect::new(move |_| {
        let slug = PERSON_TABS.get(tab.get() as usize).map(|(slug, _)| *slug).unwrap_or("zugriff");
        st.set_param("reiter", slug, PERSON_TABS[0].0);
    });

    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<PersonDetail>(&format!("/api/persons/{id}")).await {
                Ok(data) => {
                    detail.try_set(Some(data));
                }
                Err(api::ApiError::Problem { .. }) => {
                    missing.try_set(true);
                }
                Err(err) => st.handle(err),
            }
        });
    });
    spawn_local(async move {
        if let Ok(items) = api::get::<Vec<CatalogItem>>("/api/catalog").await {
            catalog.try_set(items);
        }
        if let Ok(page) = api::get::<RolesData>("/api/roles").await {
            roles.try_set(page.roles);
        }
    });

    view! {
        {move || {
            if missing.get() {
                return view! {
                    <div class="ph">
                        <div class="ph-ico"><Icon name="lock"/></div>
                        <h1>{t("Nicht gefunden")}</h1>
                        <p>{t("Diese Person gibt es nicht, oder sie liegt in einem Bereich, den du nicht sehen darfst.")}</p>
                        <button class="btn" on:click=move |_| st.go(Page::People)>{t("Zu den Personen")}</button>
                    </div>
                }
                .into_any();
            }
            match detail.get() {
                None => loading(),
                Some(data) => person_view(st, data, catalog, roles, tab, compare_open).into_any(),
            }
        }}
    }
}

fn person_view(
    st: AppState,
    data: PersonDetail,
    catalog: RwSignal<Vec<CatalogItem>>,
    roles: RwSignal<Vec<RoleView>>,
    tab: RwSignal<u8>,
    compare_open: RwSignal<bool>,
) -> impl IntoView {
    let p = data.person.clone();
    let left = p.status == Status::Left;
    let level = if left || p.status == Status::Suspended { Level::View } else { p.my_level };
    let person_id = p.id;
    let action = RwSignal::new(None::<Action>);
    let selected = RwSignal::new(0usize);
    let grants = StoredValue::new(data.grants.clone());
    let held: Vec<i64> = data.grants.iter().map(|g| g.catalog_id).collect();
    let held_roles: Vec<i64> = data.roles.iter().map(|r| r.role_id).collect();
    let history = data.history.clone();
    let open_requests = data.open_requests.clone();
    let drift = data.drift.clone();
    let person_roles = data.roles.clone();
    let tasks = data.tasks.clone();
    let accounts = data.accounts.clone();
    let can_disclose = p.my_level.can_manage()
        || st.me.with(|me| me.as_ref().is_some_and(|me| me.has_duty(model::access::Duty::Privacy)));
    let suspended = p.status == Status::Suspended;
    let access_text = match (left, level) {
        (true, _) => t("Ausgetreten: alle Rechte und Rollen sind entzogen."),
        _ if suspended => {
            t("Die Rechte ruhen gerade. Sie bleiben gespeichert, gelten aber nicht, und es gibt keine neuen.")
        }
        (_, Level::Manage) => t("Du darfst hier Rechte und Rollen direkt ändern und Anträge genehmigen."),
        (_, Level::Request) => {
            t("Du darfst hier Rechte und Rollen beantragen, Stammdaten pflegen und Austritte planen.")
        }
        _ => t("Du kannst hier nur lesen."),
    };
    let exit_text =
        (!p.exit_date.is_empty() && !left).then(|| tf!("Austritt geplant zum {}", german_date(&p.exit_date)));
    // Form for rights at the top, for roles with the roles at the bottom of the tab, so that it opens next to the button.
    let panel = move |for_roles: bool| {
        let (held, held_roles) = (held.clone(), held_roles.clone());
        move || {
            action
                .get()
                .filter(|current| matches!(current, Action::AddRole | Action::RevokeRole { .. }) == for_roles)
                .map(|current| {
                    action_panel(
                        st,
                        person_id,
                        level,
                        current,
                        catalog,
                        roles,
                        held.clone(),
                        held_roles.clone(),
                        action,
                    )
                    .into_any()
                })
        }
    };

    view! {
        <div class="pp">
            <button class="pp-back" on:click=move |_| st.go(Page::People)>
                <Icon name="arrowleft"/>
                {t("Personen")}
            </button>
            <header class="pp-head">
                <Avatar initials={p.initials.clone()} id={p.id} big=true/>
                <div class="pp-id">
                    <div class="pp-name">
                        <h1>{p.name.clone()}</h1>
                        <span class={tag_class(p.status.tone())}>{t(p.status.label())}</span>
                        {exit_text.map(|text| view! { <span class="tag warn">{text}</span> })}
                    </div>
                    <p class="pp-meta">
                        {if p.area_name == p.dept {
                            tf!("{}, {}, {}, Führungskraft {}", p.dept, p.function, p.since, p.manager)
                        } else {
                            tf!("{}, {}, {}, {}, Führungskraft {}", p.area_name, p.dept, p.function, p.since, p.manager)
                        }}
                    </p>
                    <div class="pp-chips">
                        <span class="chip"><Icon name="building"/>{p.area_name.clone()}</span>
                        <span class="chip">{t("Deine Stufe: ")}{t(p.my_level.label())}</span>
                        {(p.kind != PersonKind::Employee).then(|| view! {
                            <span class="chip">{format!("{}, {}: {}", t(p.kind.label()), if p.kind == PersonKind::External { t("Sponsor") } else { t("verantwortlich") }, p.sponsor_name)}</span>
                        })}
                        {(!p.personnel_no.is_empty()).then(|| view! { <span class="chip mono">{p.personnel_no.clone()}</span> })}
                        <span class="chip mono">{p.email.clone()}</span>
                    </div>
                </div>
                <div class="pp-actions">
                    {can_disclose.then(|| view! {
                        <a class="btn" href={format!("/api/persons/{person_id}/disclosure")} download title={t("Alles zu dieser Person als JSON (Art. 15 DSGVO)")}>
                            <Icon name="arrow"/>{t("Auskunft")}
                        </a>
                    })}
                    {level.can_request().then(|| view! {
                        <button class="btn" on:click=move |_| crate::shop::open_for(st, person_id)><Icon name="fileplus"/>{t("Beantragen")}</button>
                        <button class="btn pri" on:click=move |_| { tab.set(0); action.set(Some(Action::Add)); }>
                            <Icon name="plus"/>{if level.can_manage() { t("Recht hinzufügen") } else { t("Recht beantragen") }}
                        </button>
                    })}
                </div>
            </header>
            <p class={if left { "banner" } else if level.can_request() { "banner info" } else { "banner" }}>
                <Icon name={if level.can_request() { "key" } else { "lock" }}/>
                {access_text}
            </p>
            <div class="pp-tabs" role="tablist">
                {PERSON_TABS
                    .into_iter()
                    .enumerate()
                    .map(|(index, (slug, label))| {
                        let index = index as u8;
                        view! {
                            <button
                                role="tab"
                                id=format!("reiter-{slug}")
                                class=move || if tab.get() == index { "pp-tab on" } else { "pp-tab" }
                                aria-selected=move || (tab.get() == index).to_string()
                                on:click=move |_| st.guard(move || tab.set(index))
                            >
                                {t(label)}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            {panel(false)}
            {move || match tab.get() {
                2 => view! {
                    {crate::connect::person_accounts(accounts.clone())}
                    <crate::equipment::PersonEquipment person_id=person_id/>
                }
                .into_any(),
                3 => view! {
                    <ol class="hist">
                        {history
                            .clone()
                            .into_iter()
                            .map(|entry| view! { <li><time>{entry.date}</time><span>{entry.text}</span></li> })
                            .collect_view()}
                    </ol>
                }
                .into_any(),
                1 => master_data(st, p.clone(), left).into_any(),
                _ => {
                    let open_requests = open_requests.clone();
                    let drift = drift.clone();
                    let tasks = tasks.clone();
                    view! {
                        <div class="pp-compare-bar">
                            <button id="compare-open" class="btn sm" aria-expanded=move || compare_open.get().to_string()
                                on:click=move |_| compare_open.update(|open| *open = !*open)>
                                <Icon name="users"/>{t("Mit Person vergleichen")}
                            </button>
                        </div>
                        {move || compare_open.get().then(|| compare_tab(st, person_id, level))}
                        <div class="pp-body">
                            <div class="gr-list">
                                {(!tasks.is_empty()).then(|| view! {
                                    <div class="pending">
                                        <h3>{t("Offene IT-Aufgaben")}</h3>
                                        {crate::connect::task_list(st, tasks.clone())}
                                    </div>
                                })}
                                {(!open_requests.is_empty()).then(|| view! {
                                    <div class="pending">
                                        <h3>{t("Offene Anträge")}</h3>
                                        <div class="req-table">
                                            {open_requests.clone().into_iter().map(|r| request_row(st, r, None)).collect_view()}
                                        </div>
                                    </div>
                                })}
                                {grant_groups(grants, selected, level, action)}
                                {drift.clone().map(|d| {
                                    let drift_id = d.id;
                                    view! {
                                        <div class="drift">
                                            <p><b>{t("Abweichung: ")}</b><span class="mono">{d.object.clone()}</span>", "{crate::i18n::tr(&d.finding)}</p>
                                            {if d.can_resolve {
                                                view! {
                                                    <div class="drift-actions">
                                                        <button class="btn sm" on:click=move |_| st.resolve_drift(drift_id, "adopt", "Vorschlag an den Rollen-Owner geschickt.")>{t("In Rolle aufnehmen")}</button>
                                                        <button class="btn sm" on:click=move |_| st.resolve_drift(drift_id, "exception", "Als Ausnahme behalten.")>{t("Als Ausnahme behalten")}</button>
                                                        <button class="btn sm pri" on:click=move |_| st.resolve_drift(drift_id, "remove", "Entfernen ist geplant.")>{t("Entfernen planen")}</button>
                                                    </div>
                                                }
                                                .into_any()
                                            } else {
                                                view! { <p class="muted">{t("Klären kann, wer hier „Verwalten“ hat.")}</p> }.into_any()
                                            }}
                                        </div>
                                    }
                                })}
                            </div>
                            {why_panel(grants, selected)}
                        </div>
                        <section class="pp-roles">
                            {panel(true)}
                            {roles_tab(person_roles.clone(), level, action)}
                        </section>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

/// Format `YYYY-MM-DD` as `DD.MM.YYYY`.
pub fn german_date(iso: &str) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    if parts.len() == 3 { format!("{}.{}.{}", parts[2], parts[1], parts[0]) } else { iso.to_string() }
}

fn roles_tab(roles: Vec<PersonRoleView>, level: Level, action: RwSignal<Option<Action>>) -> impl IntoView {
    view! {
        <section class="card-box">
            <div class="group-head">
                <div>
                    <h3>{t("Rollen")}</h3>
                    <p class="muted">{t("Rollen bündeln Rechte. Über Regeln zugeordnete Rollen folgen Bereich, Abteilung und Funktion.")}</p>
                </div>
                {level.can_request().then(|| view! {
                    <button class="btn sm pri" on:click=move |_| action.set(Some(Action::AddRole))>
                        <Icon name="plus"/>{if level.can_manage() { t("Rolle zuordnen") } else { t("Rolle beantragen") }}
                    </button>
                })}
            </div>
            {if roles.is_empty() {
                view! { <p class="muted">{t("Keine Rollen.")}</p> }.into_any()
            } else {
                view! {
                    <div class="list">
                        {roles.into_iter().map(|r| {
                            let revoke = Action::RevokeRole { role_id: r.role_id, name: r.name.clone() };
                            let how = if r.via_rule { t("über Regel").to_string() } else { tf!("von Hand, {}", r.assigned_by) };
                            view! {
                                <div class="list-row">
                                    <span><b>{r.name.clone()}</b><small>{crate::manage::rights(r.items as usize)}</small></span>
                                    <span class="muted">{how}</span>
                                    <span>{(!r.valid_until.is_empty()).then(|| view! { <span class="tag info">{tf!("bis {}", r.valid_until)}</span> })}</span>
                                    <span class="btns">
                                        {(!r.via_rule && level.can_request()).then(|| view! {
                                            <button class="btn sm" on:click=move |_| action.set(Some(revoke.clone()))>
                                                {if level.can_manage() { t("Entziehen") } else { t("Entzug anfragen") }}
                                            </button>
                                        })}
                                    </span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
                .into_any()
            }}
        </section>
    }
}

fn master_data(st: AppState, p: PersonSummary, left: bool) -> impl IntoView {
    // If the form disappears (tab, page, reloaded), there is nothing left to lose.
    on_cleanup(move || {
        let _ = st.unsaved.try_set(false);
    });
    let can_edit = p.my_level.can_request() && !left;
    let manage = p.my_level.can_manage() && !left;
    let mut areas = st.areas_with(Level::Request);
    if !areas.iter().any(|a| a.id == p.area_id) {
        areas.push(AreaAccess {
            id: p.area_id,
            parent: None,
            kind: model::dto::AreaKind::Unit,
            name: p.area_name.clone(),
            level: p.my_level,
        });
    }
    let fields = PersonFields::new(Some(&p), None);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let person_id = p.id;
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        error.set(None);
        let Some(body) = fields.input() else {
            error.set(Some(t("Bitte einen Bereich wählen.").into()));
            return;
        };
        busy.set(true);
        spawn_local(async move {
            match api::patch::<_, SyncSummary>(&format!("/api/persons/{person_id}"), &st.csrf(), &body).await {
                Ok(sync) => {
                    st.unsaved.set(false);
                    st.notify(tf!("Gespeichert · {}.", sync.sentence()));
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
            busy.try_set(false);
        });
    };
    let exit_date = RwSignal::new(String::new());
    let exit_reason = RwSignal::new(String::new());
    let planned = p.exit_date.clone();
    let exit_name = StoredValue::new(p.name.clone());
    let external = p.kind == PersonKind::External;
    let suspended_from = p.suspended_from.clone();
    let suspended_until = p.suspended_until.clone();
    let suspend_reason_text = p.suspend_reason.clone();
    let suspend_from = RwSignal::new(String::new());
    let suspend_until = RwSignal::new(String::new());
    let suspend_reason = RwSignal::new(String::new());
    let suspend = move |_| {
        let body = SuspendInput {
            from: suspend_from.get_untracked(),
            until: suspend_until.get_untracked(),
            reason: suspend_reason.get_untracked(),
        };
        spawn_local(async move {
            match api::post_unit(&format!("/api/persons/{person_id}/suspend"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Gespeichert. In dieser Zeit ruhen die Rechte.");
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let resume = move |_| {
        spawn_local(async move {
            match api::post_unit(&format!("/api/persons/{person_id}/resume"), &st.csrf(), &()).await {
                Ok(()) => {
                    st.notify("Die Rechte gelten wieder.");
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let send_exit = move |immediate: bool| {
        let body = ExitInput {
            date: if immediate { String::new() } else { exit_date.get_untracked() },
            reason: exit_reason.get_untracked(),
        };
        if !immediate && body.date.is_empty() {
            st.fail("Bitte das Austrittsdatum angeben.");
            return;
        }
        spawn_local(async move {
            match api::post_unit(&format!("/api/persons/{person_id}/exit"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify(if immediate {
                        t("Ausgetragen: alle Rechte entzogen.")
                    } else {
                        t("Austritt geplant. Am Folgetag werden die Rechte entzogen.")
                    });
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let cancel_exit = move |_| {
        spawn_local(async move {
            match api::post_unit(&format!("/api/persons/{person_id}/exit/cancel"), &st.csrf(), &()).await {
                Ok(()) => {
                    st.notify("Austritt aufgehoben.");
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <div class="cards-2">
            <form class="card-box form" on:submit=save on:input=move |_| if can_edit { st.unsaved.set(true) } on:change=move |_| if can_edit { st.unsaved.set(true) }>
                <h3>{t("Stammdaten")}</h3>
                <p class="muted">{t("Ändern sich Bereich, Abteilung oder Funktion, werden die Rollen nach ihren Regeln neu zugeordnet. Direkt vergebene Rechte bleiben.")}</p>
                {person_fields(st, fields, areas, !can_edit, false)}
                {form_error(error)}
                {can_edit.then(|| view! { <div class="btns"><button class="btn pri" type="submit" disabled=move || busy.get()>{t("Speichern")}</button></div> })}
            </form>
            <section class="card-box form">
                <h3>{t("Austritt")}</h3>
                {(left || !planned.is_empty()).then(|| view! {
                    <div class="btns"><button id="person-offboarding" class="btn sm" on:click=move |_| st.go(Page::Offboarding(person_id))>
                        <Icon name="clipboard"/>{t("Austrittsakte öffnen")}
                    </button></div>
                })}
                {if left {
                    view! { <p class="muted">{tf!("Ausgetreten zum {}. Alle Rechte und Rollen sind entzogen.", german_date(&planned))}</p> }.into_any()
                } else if !planned.is_empty() {
                    view! {
                        <p>{tf!("{} zum {}. Am Tag danach entzieht das System alle Rechte und Rollen und zieht offene Anträge zurück.", if external { t("Vertragsende") } else { t("Geplant") }, german_date(&planned))}</p>
                        {(can_edit && !external).then(|| view! { <div class="btns"><button class="btn" on:click=cancel_exit>{t("Austritt aufheben")}</button></div> })}
                        {(can_edit && external).then(|| view! {
                            <label class="field"><span>{t("Verlängern bis (höchstens ein Jahr ab heute)")}</span>
                                <input id="exit-date" type="date" prop:value=move || exit_date.get() on:input=move |ev| exit_date.set(event_target_value(&ev))/>
                            </label>
                            <label class="field"><span>{t("Begründung")}</span>
                                <input id="exit-reason" maxlength="500" prop:value=move || exit_reason.get() on:input=move |ev| exit_reason.set(event_target_value(&ev))/>
                            </label>
                            <div class="btns"><button class="btn pri" on:click=move |_| send_exit(false)>{t("Enddatum ändern")}</button></div>
                        })}
                    }
                    .into_any()
                } else if can_edit {
                    view! {
                        <p class="muted">{t("Mit Datum geplant entzieht das System am Folgetag alle Rechte. Sofort austragen darf nur, wer hier „Verwalten“ hat.")}</p>
                        <label class="field"><span>{t("Letzter Arbeitstag")}</span>
                            <input id="exit-date" type="date" prop:value=move || exit_date.get() on:input=move |ev| exit_date.set(event_target_value(&ev))/>
                        </label>
                        <label class="field"><span>{t("Begründung")}</span>
                            <input id="exit-reason" maxlength="500" placeholder={t("z. B. Kündigung zum Monatsende")} prop:value=move || exit_reason.get() on:input=move |ev| exit_reason.set(event_target_value(&ev))/>
                        </label>
                        <div class="btns">
                            <button class="btn pri" on:click=move |_| send_exit(false)>{t("Austritt planen")}</button>
                            {manage.then(|| view! { <button id="exit-now" class="btn danger" on:click=move |_| {
                                st.ask(
                                    tf!("{} sofort austragen?", exit_name.get_value()),
                                    t("Alle Rechte und Rollen werden sofort entzogen und offene Anträge zurückgezogen. Rückgängig machen geht nur, indem alles neu beantragt wird."),
                                    t("Sofort austragen"),
                                    move || send_exit(true),
                                );
                            }>{t("Sofort austragen")}</button> })}
                        </div>
                    }
                    .into_any()
                } else {
                    view! { <p class="muted">{t("Kein Austritt geplant.")}</p> }.into_any()
                }}
                <h3 class="sub-h">{t("Ruhen")}</h3>
                {if left {
                    view! { <p class="muted">"–"</p> }.into_any()
                } else if !suspended_from.is_empty() {
                    let end = if suspended_until.is_empty() { t("bis auf Weiteres").to_string() } else { tf!("bis {}", german_date(&suspended_until)) };
                    view! {
                        <p>{tf!("Ruht ab {} {}: {}", german_date(&suspended_from), end, suspend_reason_text)}</p>
                        {can_edit.then(|| view! { <div class="btns"><button id="resume" class="btn" on:click=resume>{t("Ruhen beenden")}</button></div> })}
                    }
                    .into_any()
                } else if can_edit {
                    view! {
                        <p class="muted">{t("Bei Elternzeit oder langer Krankheit: Rechte bleiben gespeichert, gelten aber nicht. Mit Enddatum gelten sie danach automatisch wieder.")}</p>
                        <div class="form-grid">
                            <label class="field"><span>{t("Ab")}</span><input id="suspend-from" type="date" prop:value=move || suspend_from.get() on:input=move |ev| suspend_from.set(event_target_value(&ev))/></label>
                            <label class="field"><span>{t("Bis (optional)")}</span><input id="suspend-until" type="date" prop:value=move || suspend_until.get() on:input=move |ev| suspend_until.set(event_target_value(&ev))/></label>
                            <label class="field full"><span>{t("Grund")}</span><input id="suspend-reason" maxlength="300" placeholder={t("z. B. Elternzeit")} prop:value=move || suspend_reason.get() on:input=move |ev| suspend_reason.set(event_target_value(&ev))/></label>
                        </div>
                        <div class="btns"><button id="suspend" class="btn" on:click=suspend>{t("Rechte ruhen lassen")}</button></div>
                    }
                    .into_any()
                } else {
                    view! { <p class="muted">{t("Die Rechte ruhen nicht.")}</p> }.into_any()
                }}
            </section>
        </div>
    }
}

/// Rights next to another person; what is missing can be requested in one go.
fn compare_tab(st: AppState, person_id: i64, level: Level) -> impl IntoView {
    let other = RwSignal::new(String::new());
    let data = RwSignal::new(None::<CompareView>);
    let picked = RwSignal::new(Vec::<i64>::new());
    let reason = RwSignal::new(String::new());
    Effect::new(move |_| {
        let Ok(other_id) = other.get().parse::<i64>() else {
            data.set(None);
            return;
        };
        spawn_local(async move {
            match api::get::<CompareView>(&format!("/api/persons/{person_id}/compare/{other_id}")).await {
                Ok(value) => {
                    picked.set(Vec::new());
                    data.try_set(Some(value));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let request = move |_| {
        let items: Vec<BatchItem> =
            picked.get_untracked().into_iter().map(|id| BatchItem { catalog_id: Some(id), role_id: None }).collect();
        let body = NewBatch { person_id, items, reason: reason.get_untracked(), ..Default::default() };
        spawn_local(async move {
            match api::post::<_, Vec<RequestView>>("/api/requests/batch", &st.csrf(), &body).await {
                Ok(list) => {
                    st.notify(tf!("{} Anträge gestellt.", list.len()));
                    picked.set(Vec::new());
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box">
            <h3>{t("Vergleich mit einer anderen Person")}</h3>
            <p class="muted">{t("Zeigt, was hier fehlt und was nur hier vorhanden ist. Statt „bitte wie Kollegin X“ werden nur die gewählten Rechte beantragt.")}</p>
            {person_select(st, "Vergleichen mit", "compare-with", other, "Person wählen", Some(person_id), false, false)}
            {move || data.get().map(|d| {
                let a = d.a.name.clone();
                let b = d.b.name.clone();
                view! {
                    <div class="list compare">
                        <div class="list-row head"><span>{t("Recht")}</span><span>{a.clone()}</span><span>{b.clone()}</span><span></span></div>
                        {d.rows.into_iter().map(|row| {
                            let id = row.catalog_id;
                            let missing = row.a_source.is_empty();
                            view! {
                                <div class={if missing { "list-row warn-row" } else { "list-row" }}>
                                    <span><b>{row.title.clone()}</b><small>{tf!("{}, Risiko {}", t(row.system.label()), t(row.risk.label()))}</small></span>
                                    <span>{if missing { t("fehlt").to_string() } else { row.a_source.clone() }}</span>
                                    <span class="muted">{if row.b_source.is_empty() { "–".to_string() } else { row.b_source.clone() }}</span>
                                    <span>{(missing && level.can_request()).then(|| view! {
                                        <label class="check small"><input type="checkbox" prop:checked=move || picked.get().contains(&id)
                                            on:change=move |ev| picked.update(|list| if event_target_checked(&ev) { list.push(id) } else { list.retain(|x| *x != id) })/>{t("beantragen")}</label>
                                    })}</span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
            })}
            {move || (!picked.get().is_empty()).then(|| view! {
                <div class="add-row">
                    <input class="note-input wide" placeholder={t("Begründung")} aria-label={t("Begründung")} prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))/>
                    <button id="compare-request" class="btn sm pri" on:click=request>{move || tf!("{} Rechte beantragen", picked.get().len())}</button>
                </div>
            })}
        </section>
    }
}

fn grant_groups(
    grants: StoredValue<Vec<GrantView>>,
    selected: RwSignal<usize>,
    level: Level,
    action: RwSignal<Option<Action>>,
) -> impl IntoView {
    let rows: Vec<(usize, GrantView)> = grants.with_value(|list| list.iter().cloned().enumerate().collect());
    if rows.is_empty() {
        return view! { <p class="muted">{t("Keine Rechte eingetragen.")}</p> }.into_any();
    }
    // By type in a fixed order (licences, teams, mailboxes, folders, ...).
    RightKind::ALL
        .into_iter()
        .filter(|kind| rows.iter().any(|(_, g)| g.kind == *kind))
        .map(|kind| {
            let items: Vec<(usize, GrantView)> = rows.iter().filter(|(_, g)| g.kind == kind).cloned().collect();
            view! {
                <div class="gr-group">
                    <h3><Icon name={kind.icon()}/>{t(kind.label())}</h3>
                    {items
                        .into_iter()
                        .map(|(index, g)| {
                            let revoke = Action::Revoke { grant_id: g.id, catalog_id: g.catalog_id, name: g.name.clone() };
                            let source = if g.valid_until.is_empty() { g.source.clone() } else { tf!("{}, bis {}", g.source, g.valid_until) };
                            let tag = if g.exception { "tag warn" } else if g.risk == Risk::High { "tag bad" } else { "tag neutral" };
                            view! {
                                <div class=move || if selected.get() == index { "gr-row on" } else { "gr-row" }>
                                    <button class="gr-main" on:click=move |_| selected.set(index)>
                                        <span class={format!("gr-ico s-{}", g.system.slug())}><Icon name={g.system.icon()}/></span>
                                        <span class="gr-name">
                                            <b>{g.name.clone()}</b>
                                            <small>{[g.section.clone(), g.tech.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")}</small>
                                        </span>
                                        <span class=tag>{g.level.clone()}</span>
                                        <span class="gr-src">
                                            {g.pending.then(|| view! { <span class="tag info" title={t("Erst wirksam, wenn die IT-Aufgabe erledigt ist")}>{t("IT-Aufgabe offen")}</span>" " })}
                                            {source}
                                        </span>
                                    </button>
                                    {(level.can_request() && g.role_id.is_none()).then(|| {
                                        let revoke = revoke.clone();
                                        view! {
                                            <button class="gr-act" title={if level.can_manage() { t("Entziehen") } else { t("Entzug anfragen") }}
                                                on:click=move |_| action.set(Some(revoke.clone()))>
                                                <Icon name="x"/>
                                            </button>
                                        }
                                    })}
                                </div>
                            }
                        })
                        .collect_view()}
                </div>
            }
        })
        .collect_view()
        .into_any()
}

fn why_panel(grants: StoredValue<Vec<GrantView>>, selected: RwSignal<usize>) -> impl IntoView {
    view! {
        <aside class="why" aria-live="polite">
            {move || grants.with_value(|list| {
                if list.is_empty() {
                    return view! { <p class="muted">{t("Keine Rechte, keine Kette.")}</p> }.into_any();
                }
                let g = &list[selected.get().min(list.len() - 1)];
                let exception = g.exception;
                let from_role = g.role_id.is_some();
                view! {
                    <p class="why-k">{t("Warum?")}</p>
                    <h3>{format!("{} · {}", g.name, g.level)}</h3>
                    <ol class="why-chain">
                        {g.chain.clone().into_iter().map(|(title, detail)| view! { <li><b>{crate::i18n::tr(&title)}</b><small>{crate::i18n::tr(&detail)}</small></li> }).collect_view()}
                    </ol>
                    {if exception {
                        view! { <span class="tag warn">{t("Ausnahme, wird rezertifiziert")}</span> }.into_any()
                    } else if from_role {
                        view! { <span class="tag ok">{t("aus Rolle, Kette vollständig")}</span> }.into_any()
                    } else {
                        view! { <span class="tag info">{t("direkt vergeben")}</span> }.into_any()
                    }}
                }
                .into_any()
            })}
        </aside>
    }
}

/// Form for granting, requesting or revoking rights and roles. With 'manage'
/// it takes effect immediately (except for high risk), with 'requests' a request is created.
#[allow(clippy::too_many_arguments)]
fn action_panel(
    st: AppState,
    person_id: i64,
    level: Level,
    current: Action,
    catalog: RwSignal<Vec<CatalogItem>>,
    roles: RwSignal<Vec<RoleView>>,
    held: Vec<i64>,
    held_roles: Vec<i64>,
    action: RwSignal<Option<Action>>,
) -> impl IntoView {
    let reason = RwSignal::new(String::new());
    let choice = RwSignal::new(String::new());
    let multi = RwSignal::new(Vec::<i64>::new());
    let hours = RwSignal::new(String::new());
    let until = RwSignal::new(String::new());
    let accept = RwSignal::new(false);
    let conflict = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let manage = level.can_manage();
    let is_add = matches!(current, Action::Add | Action::AddRole);
    let is_role = matches!(current, Action::AddRole | Action::RevokeRole { .. });
    let chosen = move || choice.get().parse::<i64>().ok();
    let risk = move || -> Risk {
        let Some(id) = chosen() else { return Risk::Low };
        if is_role {
            roles.with(|list| list.iter().find(|r| r.id == id).map(|r| r.risk).unwrap_or(Risk::Low))
        } else {
            catalog.with(|list| list.iter().find(|c| c.id == id).map(|c| c.risk).unwrap_or(Risk::Low))
        }
    };
    let max_days =
        move || chosen().and_then(|id| catalog.with(|list| list.iter().find(|c| c.id == id).and_then(|c| c.max_days)));
    // Multiple selection when a request is created anyway ('requests' level).
    let multiple = is_add && !is_role && !manage;
    let selected_items = move || -> Vec<CatalogItem> {
        let ids: Vec<i64> = if multiple { multi.get() } else { chosen().into_iter().collect() };
        if is_role {
            return Vec::new();
        }
        catalog.with(|list| list.iter().filter(|c| ids.contains(&c.id)).cloned().collect())
    };
    let max_hours = move || selected_items().iter().filter(|c| c.privileged).filter_map(|c| c.max_hours).min();
    let direct = move || manage && !(is_add && (risk() == Risk::High || max_hours().is_some()));
    let title = match &current {
        Action::Add => {
            if manage {
                t("Recht hinzufügen").to_string()
            } else {
                t("Recht beantragen").to_string()
            }
        }
        Action::Revoke { name, .. } => {
            if manage {
                tf!("„{}“ entziehen", name)
            } else {
                tf!("Entzug von „{}“ anfragen", name)
            }
        }
        Action::AddRole => {
            if manage {
                t("Rolle zuordnen").to_string()
            } else {
                t("Rolle beantragen").to_string()
            }
        }
        Action::RevokeRole { name, .. } => {
            if manage {
                tf!("Rolle „{}“ entziehen", name)
            } else {
                tf!("Entzug der Rolle „{}“ anfragen", name)
            }
        }
    };
    let button = move || {
        if !direct() {
            return if is_add && manage {
                t("Antrag stellen (hohes Risiko, zwei Freigaben)")
            } else {
                t("Antrag stellen")
            };
        }
        match (is_add, is_role) {
            (true, false) => t("Sofort erteilen"),
            (true, true) => t("Sofort zuordnen"),
            (false, _) => t("Sofort entziehen"),
        }
    };
    let submit_action = current.clone();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        let text = reason.get_untracked();
        let valid_until = until.get_untracked();
        let accept_conflict = accept.get_untracked();
        let hours_value = hours.get_untracked().parse::<i32>().ok();
        let current = submit_action.clone();
        if multiple {
            let ids = multi.get_untracked();
            if ids.is_empty() {
                error.set(Some(t("Bitte mindestens ein Recht auswählen.").into()));
                return;
            }
            if ids.len() > 1 {
                busy.set(true);
                let body = NewBatch {
                    person_id,
                    items: ids.into_iter().map(|id| BatchItem { catalog_id: Some(id), role_id: None }).collect(),
                    reason: text,
                    valid_until,
                    hours: hours_value,
                    ..Default::default()
                };
                spawn_local(async move {
                    let result = api::post::<_, Vec<RequestView>>("/api/requests/batch", &st.csrf(), &body).await;
                    busy.set(false);
                    match result {
                        Ok(list) => {
                            action.set(None);
                            st.notify(tf!("Sammelantrag mit {} Rechten gestellt.", list.len()));
                            st.reload();
                        }
                        Err(err) => form_fail(st, error, err),
                    }
                });
                return;
            }
            choice.set(ids[0].to_string());
        }
        let target = match &current {
            Action::Add | Action::AddRole => match choice.get_untracked().parse::<i64>() {
                Ok(id) => id,
                Err(_) => {
                    error.set(Some(
                        if is_role { t("Bitte eine Rolle auswählen.") } else { t("Bitte ein Recht auswählen.") }.into(),
                    ));
                    return;
                }
            },
            Action::Revoke { catalog_id, .. } => *catalog_id,
            Action::RevokeRole { role_id, .. } => *role_id,
        };
        let is_direct = direct();
        busy.set(true);
        spawn_local(async move {
            let csrf = st.csrf();
            let result = match (&current, is_direct) {
                (Action::Add, true) => {
                    let body = GrantDirect { catalog_id: target, reason: text, valid_until, accept_conflict };
                    api::post_unit(&format!("/api/persons/{person_id}/grants"), &csrf, &body).await
                }
                (Action::Revoke { grant_id, .. }, true) => {
                    api::post_unit(
                        &format!("/api/persons/{person_id}/grants/{grant_id}/revoke"),
                        &csrf,
                        &ReasonInput { reason: text },
                    )
                    .await
                }
                (Action::AddRole, true) => {
                    let body = RoleAssign { role_id: target, reason: text, valid_until, accept_conflict };
                    api::post::<_, SyncSummary>(&format!("/api/persons/{person_id}/roles"), &csrf, &body)
                        .await
                        .map(|_| ())
                }
                (Action::RevokeRole { role_id, .. }, true) => api::post::<_, SyncSummary>(
                    &format!("/api/persons/{person_id}/roles/{role_id}/remove"),
                    &csrf,
                    &ReasonInput { reason: text },
                )
                .await
                .map(|_| ()),
                (_, false) => {
                    let change = if is_add { Change::Grant } else { Change::Revoke };
                    let (catalog_id, role_id) = if is_role { (None, Some(target)) } else { (Some(target), None) };
                    let body = NewRequest {
                        person_id,
                        catalog_id,
                        role_id,
                        change,
                        reason: text,
                        valid_until,
                        hours: hours_value,
                    };
                    api::post::<_, RequestView>("/api/requests", &csrf, &body).await.map(|_| ())
                }
            };
            busy.set(false);
            match result {
                Ok(()) => {
                    action.set(None);
                    st.notify(if is_direct {
                        t("Gespeichert und protokolliert.")
                    } else {
                        t("Antrag gestellt. Jemand mit „Verwalten“ entscheidet.")
                    });
                    st.reload();
                }
                Err(err) if err.code() == "sod_conflict" => conflict.set(Some(err.message())),
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    // If the form is outside the visible area (button further down), scroll there.
    let form: NodeRef<leptos::html::Form> = NodeRef::new();
    request_animation_frame(move || {
        if let Some(el) = form.get_untracked() {
            reveal(&el);
        }
    });
    view! {
        <form class="panel-form" node_ref=form on:submit=submit>
            <div class="panel-head">
                <h3>{title}</h3>
                <button type="button" class="icon-btn" aria-label={t("Schließen")} on:click=move |_| action.set(None)><Icon name="x"/></button>
            </div>
            {multiple.then(|| {
                let held = held.clone();
                let filter = RwSignal::new(String::new());
                view! {
                    <div class="field">
                        <span class="field-label">{move || tf!("Rechte ({} gewählt)", multi.get().len())}</span>
                        <input id="action-filter" class="note-input wide" placeholder={t("Rechte filtern")} prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev))/>
                        <div class="pick-list">
                            {move || {
                                let q = filter.get().to_lowercase();
                                catalog.get().into_iter()
                                    .filter(|item| item.active && !held.contains(&item.id) && (q.is_empty() || item.title.to_lowercase().contains(&q)))
                                    .map(|item| {
                                        let id = item.id;
                                        view! {
                                            <label class="check small">
                                                <input type="checkbox" prop:checked=move || multi.get().contains(&id)
                                                    on:change=move |ev| multi.update(|list| if event_target_checked(&ev) { list.push(id) } else { list.retain(|x| *x != id) })/>
                                                {tf!("{}, {}, Risiko {}{}", item.section, item.title, t(item.risk.label()), if item.privileged { t(", stundenweise") } else { "" })}
                                            </label>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </div>
                    </div>
                }
            })}
            {(is_add && !is_role && !multiple).then(|| view! {
                <label class="field">
                    <span>{t("Recht")}</span>
                    <select id="action-catalog" required on:change=move |ev| choice.set(event_target_value(&ev)) prop:value=move || choice.get()>
                        <option value="">{t("Bitte wählen")}</option>
                        {move || catalog
                            .get()
                            .into_iter()
                            .filter(|item| item.active && !held.contains(&item.id))
                            .map(|item| view! {
                                <option value={item.id.to_string()}>{tf!("{} · {} · Risiko {}", item.section, item.title, t(item.risk.label()))}</option>
                            })
                            .collect_view()}
                    </select>
                </label>
            })}
            {(is_add && is_role).then(|| view! {
                <label class="field">
                    <span>{t("Rolle")}</span>
                    <select id="action-role" required on:change=move |ev| choice.set(event_target_value(&ev)) prop:value=move || choice.get()>
                        <option value="">{t("Bitte wählen")}</option>
                        {move || roles
                            .get()
                            .into_iter()
                            .filter(|role| !held_roles.contains(&role.id))
                            .map(|role| view! {
                                <option value={role.id.to_string()}>{tf!("{} · {} · {} · Risiko {}", role.name, role.area_name, crate::manage::rights(role.items.len()), t(role.risk.label()))}</option>
                            })
                            .collect_view()}
                    </select>
                </label>
            })}
            {move || max_hours().map(|max| view! {
                <label class="field">
                    <span>{tf!("Dauer in Stunden (privilegiert, höchstens {})", max)}</span>
                    <select id="action-hours" on:change=move |ev| hours.set(event_target_value(&ev)) prop:value=move || hours.get()>
                        <option value="">{t("Bitte wählen")}</option>
                        {(1..=max).map(|h| view! { <option value={h.to_string()}>{tf!("{} Stunden", h)}</option> }).collect_view()}
                    </select>
                </label>
            })}
            {is_add.then(|| view! {
                <label class="field">
                    <span>{move || match max_days() {
                        Some(days) => tf!("Befristet bis (Pflicht, höchstens {} Tage)", days),
                        None => t("Befristet bis (leer = unbefristet)").to_string(),
                    }}</span>
                    <input id="action-until" type="date" prop:value=move || until.get() on:input=move |ev| until.set(event_target_value(&ev))/>
                </label>
            })}
            <label class="field">
                <span>{t("Begründung")}</span>
                <textarea id="action-reason" rows="2" required minlength="3" maxlength="500"
                    placeholder={t("Wofür wird das gebraucht?")}
                    prop:value=move || reason.get()
                    on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
            </label>
            {move || conflict.get().map(|text| view! {
                <div class="banner warn">
                    <Icon name="alert"/>
                    <span>
                        {text}
                        <label class="check"><input id="action-accept" type="checkbox" prop:checked=move || accept.get() on:change=move |ev| accept.set(event_target_checked(&ev))/>{t("Ausnahme bewusst zulassen (wird protokolliert und rezertifiziert)")}</label>
                    </span>
                </div>
            })}
            {form_error(error)}
            <div class="btns">
                <button class="btn pri" type="submit" disabled=move || busy.get()>{button}</button>
                <button class="btn" type="button" on:click=move |_| action.set(None)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

/// Days since a date 'DD.MM.YYYY' (for period filters), by the browser's clock.
pub fn days_since(date: &str) -> Option<i64> {
    let mut parts = date.split('.').filter_map(|p| p.trim().parse::<i32>().ok());
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    let then = js_sys::Date::utc(y as f64, (m - 1) as f64) + (d - 1) as f64 * 86_400_000.0;
    let now = js_sys::Date::new_0();
    let today = js_sys::Date::utc(now.get_full_year() as f64, now.get_month() as f64)
        + (now.get_date() as f64 - 1.0) * 86_400_000.0;
    Some(((today - then) / 86_400_000.0).round() as i64)
}

/// Approval chain as small steps: done with name, open with responsibility.
/// Also for decided requests: the green station 'Effective' confirms that it applies.
pub fn steps_view(r: &RequestView) -> AnyView {
    crate::chain::approval_chain(r)
}

/// Instead of the buttons, as long as an approval can still be withdrawn.
pub fn pending_approval(st: AppState) -> impl IntoView {
    view! {
        <span class="btns">
            <span class="tag info">{t("wird genehmigt …")}</span>
            <button class="linkbtn small" on:click=move |_| st.undo_approvals()>{t("Rückgängig")}</button>
        </span>
    }
}

/// Buttons or state of a request.
pub fn request_actions(st: AppState, r: &RequestView) -> AnyView {
    let id = r.id;
    let withdraw = r
        .can_withdraw
        .then(|| view! { <button class="btn sm" on:click=move |_| st.withdraw(id)>{t("Zurückziehen")}</button> });
    if r.can_decide && r.needs_review() {
        let conflict = !r.conflict.is_empty();
        return view! {
            <span class="btns">
                <button class="btn sm pri rq-review" on:click=move |_| st.go(Page::Request(id))>{if conflict { t("Konflikt prüfen") } else { t("Antrag prüfen") }}</button>
            </span>
        }
        .into_any();
    }
    if r.can_decide {
        return (move || {
            if st.approving(id) {
                return pending_approval(st).into_any();
            }
            let approve =
                view! { <button class="btn sm pri" on:click=move |_| st.decide(id, true)>{t("Genehmigen")}</button> };
            view! {
                <span class="btns">
                    <button class="btn sm" on:click=move |_| st.decide(id, false)>{t("Ablehnen")}</button>
                    {approve}
                </span>
            }
            .into_any()
        })
        .into_any();
    }
    if r.status == RequestStatus::Open {
        let label = if r.own {
            t("dein Antrag")
        } else if r.escalated {
            t("eskaliert")
        } else {
            t("wartet")
        };
        return view! { <span class="btns"><span class="tag info">{label}</span>{withdraw}</span> }.into_any();
    }
    // Short word in the box, who it was as second line: this keeps the columns calm.
    let who = (!r.decided_by.is_empty()).then(|| view! { <small class="dim">{tf!("von {}", r.decided_by)}</small> });
    view! { <span class="state-cell"><span class={tag_class(r.status.tone())}>{t(r.status.label())}</span>{who}</span> }
        .into_any()
}

/// What a request is about, as a sentence: „CRM, Benutzer“ erteilen.
pub fn request_title(r: &RequestView) -> String {
    match r.change {
        model::dto::Change::Grant => tf!("„{}“ erteilen", r.what),
        model::dto::Change::Revoke => tf!("„{}“ entziehen", r.what),
    }
}

/// A request row, the same everywhere (requests, My tasks, person).
/// On the left who and what, in the middle risk and chain, on the right the decision; a conflict below, full width.
/// Long reasons and warnings are cut to two lines; the full text is in the tooltip.
/// With `comments` there are 'Ask a question' and the expandable queries.
pub fn request_row(st: AppState, r: RequestView, comments: Option<RwSignal<Option<i64>>>) -> impl IntoView {
    let person = r.person_id;
    let id = r.id;
    let icon = if r.role_id.is_some() { "layers" } else { r.system.icon() };
    let count = r.comments;
    let wait = (r.waiting_days > 0).then(|| {
        let days = if r.waiting_days == 1 { t("1 Tag").to_string() } else { tf!("{} Tagen", r.waiting_days) };
        let text = tf!("wartet seit {}{}", days, if r.escalated { t(", eskaliert") } else { "" });
        view! { <small class={if r.escalated { "warn-text" } else { "muted" }}>{text}</small> }
    });
    let decision = tf!("Grund: {}", r.decision_reason);
    view! {
        <div class={if r.escalated { "req-row escalated" } else { "req-row" }}>
            <span class={format!("gr-ico s-{}", r.system.slug())}><Icon name=icon/></span>
            <div class="req-what">
                <p class="req-who">
                    <span class="mono">{format!("#{id}")}</span>
                    <button class="req-person" on:click=move |_| st.go(Page::Person(person))>{r.person_name.clone()}</button>
                    <span>{r.area_name.clone()}</span>
                </p>
                <b class="req-title">{request_title(&r)}{r.hours.map(|h| tf!(", {} Std.", h))}</b>
                <p class="req-sub">
                    <span>{tf!("beantragt von {} am {}", r.requested_by, r.created)}</span>
                    {(!r.valid_until.is_empty()).then(|| view! { <span>{tf!("gilt bis {}", r.valid_until)}</span> })}
                </p>
                {(!r.reason.is_empty()).then(|| view! { <p class="req-reason" title=r.reason.clone()>{format!("„{}“", r.reason)}</p> })}
                {(!r.decision_reason.is_empty()).then(|| view! { <p class="req-reason" title=decision.clone()>{decision.clone()}</p> })}
            </div>
            <div class="req-chain">
                <span class="req-facts">
                    <span class={tag_class(r.risk.tone())}>{tf!("Risiko {}", t(r.risk.label()))}</span>
                    {wait}
                </span>
                {steps_view(&r)}
            </div>
            <div class="req-side">
                {request_actions(st, &r)}
                {comments.map(|open| view! {
                    <button class="linkbtn small" on:click=move |_| open.update(|o| *o = if *o == Some(id) { None } else { Some(id) })>
                        {match count { 0 => t("Rückfrage stellen").to_string(), 1 => t("1 Rückfrage").to_string(), n => tf!("{} Rückfragen", n) }}
                    </button>
                })}
            </div>
            {(!r.conflict.is_empty()).then(|| view! {
                <p class="req-warn"><Icon name="alert"/><span><b>{t("Konflikt bei der Funktionstrennung")}</b>": "{r.conflict.clone()}</span></p>
            })}
            {comments.map(|open| move || (open.get() == Some(id)).then(|| view! { <div class="req-comments">{comments_view(st, id)}</div> }))}
        </div>
    }
}

thread_local! {
    /// Queries in progress per request: they survive redrawing (automatic refresh,
    /// switching in the inspector) until they are sent.
    static DRAFTS: std::cell::RefCell<std::collections::HashMap<i64, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Queries about a request, expandable.
pub fn comments_view(st: AppState, id: i64) -> impl IntoView {
    let list = RwSignal::new(None::<Vec<CommentView>>);
    let text = RwSignal::new(DRAFTS.with(|drafts| drafts.borrow().get(&id).cloned().unwrap_or_default()));
    Effect::new(move |_| {
        let value = text.get();
        DRAFTS.with(|drafts| {
            let mut drafts = drafts.borrow_mut();
            if value.is_empty() {
                drafts.remove(&id);
            } else {
                drafts.insert(id, value);
            }
        });
    });
    let load = move || {
        spawn_local(async move {
            if let Ok(items) = api::get::<Vec<CommentView>>(&format!("/api/requests/{id}/comments")).await {
                list.try_set(Some(items));
            }
        });
    };
    load();
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = CommentInput { text: text.get_untracked() };
        spawn_local(async move {
            match api::post::<_, CommentView>(&format!("/api/requests/{id}/comments"), &st.csrf(), &body).await {
                Ok(_) => {
                    text.set(String::new());
                    load();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <div class="comments">
            {move || match list.get() {
                None => loading(),
                Some(items) if items.is_empty() => view! { <p class="muted">{t("Noch keine Rückfragen.")}</p> }.into_any(),
                Some(items) => items.into_iter().map(|c| view! {
                    <p class="comment"><b>{c.name}</b><small>{c.at}</small><span>{c.text}</span></p>
                }).collect_view().into_any(),
            }}
            <form class="add-row" on:submit=send>
                <input class="note-input wide" required maxlength="1000" placeholder={t("Rückfrage oder Antwort")} aria-label={t("Rückfrage")}
                    prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))/>
                <button class="btn sm" type="submit">{t("Senden")}</button>
            </form>
        </div>
    }
}

/// List of notifications under the bell.
#[component]
pub fn NotesPanel() -> impl IntoView {
    let st = use_app();
    // Only what was visible at closing counts as read: this keeps new items highlighted as long as the
    // box is open.
    let was_open = StoredValue::new(false);
    Effect::new(move |_| {
        let open = st.notes_open.get();
        if was_open.get_value() && !open {
            st.read_notes();
        }
        was_open.set_value(open);
    });
    view! {
        <Show when=move || st.notes_open.get()>
            // A click outside closes it.
            <div class="amenu-scrim" on:click=move |_| st.notes_open.set(false)></div>
            <div class="notes-panel" role="dialog" aria-label={t("Benachrichtigungen")}>
                <div class="notes-head"><b>{t("Benachrichtigungen")}</b>
                    <button class="icon-btn" aria-label={t("Schließen")} on:click=move |_| st.notes_open.set(false)><Icon name="x"/></button>
                </div>
                {move || {
                    let items = st.notes.get().map(|n| n.items).unwrap_or_default();
                    if items.is_empty() {
                        return view! { <p class="muted notes-empty">{t("Keine Benachrichtigungen.")}</p> }.into_any();
                    }
                    items.into_iter().map(|n| {
                        let target = Page::from_slug(&n.link);
                        view! {
                            <button class={if n.read { "note" } else { "note unread" }} on:click=move |_| {
                                st.notes_open.set(false);
                                if let Some(page) = target { st.go(page); }
                            }>
                                <b>{n.subject}</b>
                                <small>{n.at}</small>
                                <span>{n.body}</span>
                            </button>
                        }
                    }).collect_view().into_any()
                }}
            </div>
        </Show>
    }
}

/// Dialog: rejecting only with a reason.
#[component]
pub fn RejectDialog() -> impl IntoView {
    let st = use_app();
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Closes only after success: on an error the reason stays, and while sending the button is disabled.
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(id) = st.reject.get_untracked() else { return };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = model::dto::Decision { approve: false, accept_conflict: false, reason: reason.get_untracked() };
        spawn_local(async move {
            let result = api::post::<_, RequestView>(&format!("/api/requests/{id}/decision"), &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(request) => {
                    reason.set(String::new());
                    st.reject.set(None);
                    st.notify(tf!("Abgelehnt: {} für {}.", request.what, request.person_name));
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || st.reject.get().is_some()>
            <div class="pal-backdrop" on:click=move |_| st.reject.set(None)>
                <form class="dialog" role="dialog" aria-modal="true" aria-label={t("Antrag ablehnen")} on:click=|ev| ev.stop_propagation()
                    on:keydown=move |ev| if ev.key() == "Escape" { st.reject.set(None); }
                    on:submit=submit>
                    <h3>{t("Antrag ablehnen")}</h3>
                    <p class="muted">{t("Die Begründung geht an die Person, die den Antrag gestellt hat.")}</p>
                    <textarea id="reject-reason" autofocus rows="3" required minlength="3" maxlength="500" placeholder={t("Warum wird das abgelehnt?")}
                        prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
                    {form_error(error)}
                    <div class="btns">
                        <button class="btn pri" type="submit" disabled=move || busy.get()>{t("Ablehnen")}</button>
                        <button class="btn" type="button" on:click=move |_| st.reject.set(None)>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}

// ---------------------------------------------------------------- Requests

#[component]
pub fn RequestsPage() -> impl IntoView {
    let st = use_app();
    let list = RwSignal::new(None::<Vec<RequestView>>);
    let filter = RwSignal::new("offen".to_string());
    let open_comments = RwSignal::new(None::<i64>);
    let risk = RwSignal::new(String::new());
    let system = RwSignal::new(String::new());
    let period = RwSignal::new(String::new());
    let sort = RwSignal::new("new".to_string());
    // Request number from the address (#request in the search): shows exactly this request, regardless of the filters.
    let number = RwSignal::new(String::new());
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<Vec<RequestView>>("/api/requests").await {
                Ok(data) => {
                    list.try_set(Some(data));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let seg = move |value: &'static str, label: &'static str| {
        view! {
            <button class=move || if filter.get() == value { "seg-btn on" } else { "seg-btn" } on:click=move |_| filter.set(value.into())>{t(label)}</button>
        }
    };
    let shown = move || -> Vec<RequestView> {
        let days = period.get().parse::<i64>().ok();
        if let Ok(wanted) = number.get().parse::<i64>() {
            return list.get().unwrap_or_default().into_iter().filter(|r| r.id == wanted).collect();
        }
        let mut items: Vec<RequestView> = list
            .get()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| match filter.get().as_str() {
                "meine" => r.own,
                "alle" => true,
                _ => r.status == RequestStatus::Open,
            })
            .filter(|r| risk.with(|v| v.is_empty() || v == r.risk.slug()))
            .filter(|r| {
                system.with(|v| {
                    v.is_empty()
                        || (v == "role" && r.role_id.is_some())
                        || (r.role_id.is_none() && v == r.system.slug())
                })
            })
            .filter(|r| days.is_none_or(|d| days_since(&r.created).is_some_and(|age| age <= d)))
            .collect();
        let risk_rank = |r: &RequestView| match r.risk {
            Risk::High => 0,
            Risk::Medium => 1,
            Risk::Low => 2,
        };
        match sort.get().as_str() {
            "old" => items.sort_by_key(|r| r.id),
            "waiting" => items.sort_by(|a, b| b.waiting_days.cmp(&a.waiting_days).then(a.id.cmp(&b.id))),
            "risk" => items.sort_by(|a, b| risk_rank(a).cmp(&risk_rank(b)).then(b.id.cmp(&a.id))),
            _ => items.sort_by_key(|i| std::cmp::Reverse(i.id)),
        }
        items
    };
    let table = move || {
        let mut out = Table::new(&[
            t("Nr."),
            t("Änderung"),
            t("Recht oder Rolle"),
            t("Person"),
            t("Bereich"),
            t("Risiko"),
            t("Begründung"),
            t("Beantragt von"),
            t("Gestellt"),
            t("Befristet bis"),
            t("Stand"),
            t("Es fehlt"),
            t("Entschieden von"),
            t("Grund"),
        ]);
        for r in shown() {
            let state = match r.status {
                RequestStatus::Open => t("offen"),
                RequestStatus::Approved => t("genehmigt"),
                RequestStatus::Rejected => t("abgelehnt"),
                RequestStatus::Withdrawn => t("zurückgezogen"),
            };
            out.row(vec![
                r.id.to_string(),
                t(r.change.label()).into(),
                r.what.clone(),
                r.person_name.clone(),
                r.area_name.clone(),
                t(r.risk.label()).into(),
                r.reason.clone(),
                r.requested_by.clone(),
                r.created.clone(),
                r.valid_until.clone(),
                state.into(),
                r.waiting_for.clone(),
                r.decided_by.clone(),
                r.decision_reason.clone(),
            ]);
        }
        out
    };
    let fields = vec![
        ("auswahl", filter),
        ("risiko", risk),
        ("system", system),
        ("zeitraum", period),
        ("sortierung", sort),
        ("nr", number),
    ];
    let defaults = st.bind_params(&fields);
    let filters_of = fields.clone();
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Anträge")}</h1>
                    <p class="pg-sub">{move || match st.decidable() {
                        0 => t("Anträge aus den Bereichen, die du siehst. Bei jedem Antrag steht, welche Freigaben noch fehlen.").into_any(),
                        n => view! {
                            <b>{if n == 1 { t("1 Antrag wartet auf deine Entscheidung.").to_string() } else { tf!("{} Anträge warten auf deine Entscheidung.", n) }}</b>
                            " "<button class="linkbtn" on:click=move |_| st.go(Page::Work)>{t("Zu meinen Aufgaben")}</button>
                        }.into_any(),
                    }}</p>
                </div>
                {move || (!st.areas_with(Level::Request).is_empty()).then(|| view! {
                    <button id="request-new" class="btn pri" on:click=move |_| st.go(Page::Shop)><Icon name="plus"/>{t("Neuer Antrag")}</button>
                })}
            </header>
            <FilterBar
                lead=move || view! {
                    <div class="seg" role="group" aria-label={t("Auswahl")}>
                        {seg("offen", "Offen")}
                        {seg("meine", "Von mir gestellt")}
                        {seg("alle", "Alle")}
                    </div>
                }
                filters=vec![
                    Filter::select("Risiko", "req-risk", risk, || opts(&[("", "alle"), ("high", "hoch"), ("medium", "mittel"), ("low", "gering")])),
                    Filter::select("System", "req-system", system, || opts(&[
                        ("", "alle"), ("ad", "Active Directory"), ("entra", "Entra ID"), ("files", "Dateiserver"), ("exchange", "Exchange Online"), ("manual", "Handarbeit"), ("role", "Rollen"),
                    ])),
                    Filter::select("Gestellt", "req-period", period, || opts(&[("", "jederzeit"), ("7", "letzte 7 Tage"), ("30", "letzte 30 Tage"), ("90", "letzte 90 Tage")])),
                    Filter::select("Sortieren", "req-sort", sort, || opts(&[("new", "neueste zuerst"), ("old", "älteste zuerst"), ("waiting", "wartet am längsten"), ("risk", "höchstes Risiko zuerst")])).neutral("new").sort(),
                ]
                views=Views::new("antraege", fields, Some(defaults))
                tail=move || {
                    let filters_of = filters_of.clone();
                    view! {
                        <span class="fbar-count">{move || tf!("{} Anträge", shown().len())}</span>
                        <ExportMenu list="Anträge" table=move |_| table() filters=move |_| filter_text(&filters_of)/>
                    }
                }
            />
            {move || (!number.get().is_empty()).then(|| view! {
                <p id="req-number" class="banner"><Icon name="search"/>
                    {tf!("Antrag #{}", number.get())}
                    <button class="btn sm" on:click=move |_| number.set(String::new())>{t("Alle Anträge zeigen")}</button>
                </p>
            })}
            {move || match list.get() {
                None => loading(),
                Some(_) => {
                    let items = shown();
                    if items.is_empty() && !number.get().is_empty() {
                        return view! { <p class="pg-empty">{t("Diesen Antrag gibt es nicht oder du darfst ihn nicht sehen.")}</p> }.into_any();
                    }
                    if items.is_empty() {
                        return view! { <p class="pg-empty">{t("Keine Anträge. Einen neuen stellst du über „Neuer Antrag“ oder auf der Seite einer Person.")}</p> }.into_any();
                    }
                    // Bulk requests: approve all open ones I may decide at once.
                    let batch_ids = |batch: i64, all: &[RequestView]| -> Vec<i64> {
                        all.iter().filter(|x| x.batch_id == Some(batch) && x.can_decide && !x.needs_review()).map(|x| x.id).collect()
                    };
                    let all = items.clone();
                    let mut shown_batches: Vec<i64> = Vec::new();
                    view! {
                        <div class="req-table">
                            <div class="req-head">
                                <span>{t("Antrag und Person")}</span><span>{t("Freigabeweg")}</span><span>{t("Aktionen")}</span>
                            </div>
                            {items.into_iter().map(|r| {
                                let first_of_batch = r.batch_id.filter(|b| !shown_batches.contains(b));
                                if let Some(b) = first_of_batch { shown_batches.push(b); }
                                let batch_open = first_of_batch.map(|b| batch_ids(b, &all)).filter(|ids| ids.len() > 1);
                                view! {
                                    {batch_open.map(|ids| {
                                        let count = ids.len();
                                        view! {
                                            <div class="batch-head">
                                                <span>{tf!("Sammelantrag für {}, {} Rechte", r.person_name, count)}</span>
                                                <button class="btn sm pri" on:click=move |_| st.approve(ids.clone(), false)>{t("Alle genehmigen")}</button>
                                            </div>
                                        }
                                    })}
                                    {request_row(st, r, Some(open_comments))}
                                }
                            }).collect_view()}
                        </div>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

// ---------------------------------------------------------------- My account

#[component]
pub fn AccountPage() -> impl IntoView {
    let st = use_app();
    let current = RwSignal::new(String::new());
    let new = RwSignal::new(String::new());
    let repeat = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if new.get_untracked() != repeat.get_untracked() {
            st.fail("Die beiden neuen Passwörter stimmen nicht überein.");
            return;
        }
        busy.set(true);
        let body = PasswordChange { current: current.get_untracked(), new: new.get_untracked() };
        spawn_local(async move {
            match api::post_unit("/api/me/password", &st.csrf(), &body).await {
                Ok(()) => {
                    current.set(String::new());
                    new.set(String::new());
                    repeat.set(String::new());
                    st.notify("Passwort geändert. Andere Sitzungen wurden beendet.");
                }
                Err(err) => st.handle(err),
            }
            busy.set(false);
        });
    };
    let password_form = move |sso_only: bool| {
        view! {
            {sso_only.then(|| view! {
                <p class="banner info"><Icon name="cloud"/>{t("Dein Konto meldet sich mit Microsoft an und hat kein eigenes Passwort.")}</p>
            })}
            <form class="card-box form" class:hidden=sso_only on:submit=submit>
                <h3>{t("Passwort ändern")}</h3>
                <p class="muted">{t("Danach werden alle anderen Sitzungen beendet.")}</p>
                <div class="form-grid three">
                    <label class="field"><span>{t("Bisheriges Passwort")}</span>
                        <input id="pw-current" type="password" autocomplete="current-password" required prop:value=move || current.get() on:input=move |ev| current.set(event_target_value(&ev))/>
                    </label>
                    <label class="field"><span>{t("Neues Passwort (mind. 12 Zeichen)")}</span>
                        <input id="pw-new" type="password" autocomplete="new-password" required minlength="12" prop:value=move || new.get() on:input=move |ev| new.set(event_target_value(&ev))/>
                    </label>
                    <label class="field"><span>{t("Neues Passwort wiederholen")}</span>
                        <input id="pw-repeat" type="password" autocomplete="new-password" required minlength="12" prop:value=move || repeat.get() on:input=move |ev| repeat.set(event_target_value(&ev))/>
                    </label>
                </div>
                <div class="btns"><button class="btn pri" type="submit" disabled=move || busy.get()>{t("Passwort ändern")}</button></div>
            </form>
        }
    };
    let tab = st.account_tab;
    // Keep the notification draft outside the account view so it survives
    // session refreshes that rebuild the view.
    let draft = RwSignal::new(None::<(String, bool)>);
    view! {
        {move || st.me.get().map(|me| {
            let ways: Vec<String> = [
                me.totp.then(|| t("Authenticator-App").to_string()),
                (me.passkeys > 0).then(|| if me.passkeys == 1 { t("1 Passkey").to_string() } else { tf!("{} Passkeys", me.passkeys) }),
            ]
            .into_iter()
            .flatten()
            .collect();
            let mfa_text = match (me.mfa_enabled, me.mfa_required) {
                (true, _) => tf!("{}, {} Wiederherstellungscodes übrig", ways.join(" und "), me.recovery_left),
                (false, true) => t("Pflicht, aber noch nicht eingerichtet").to_string(),
                (false, false) => t("Nicht eingerichtet (freiwillig)").to_string(),
            };
            let sso_text = match (me.sso_linked, me.sso_only) {
                (true, true) => Some(t("verknüpft, Anmeldung nur mit Microsoft")),
                (true, false) => Some(t("verknüpft")),
                _ => None,
            };
            let duties: Vec<String> = me.duties.iter().map(|d| format!("{} ({})", t(d.duty.label()), d.area_name)).collect();
            let groups = if me.groups.is_empty() { t("keine").to_string() } else { me.groups.join(", ") };
            // Without a second factor (administrator or mandatory): notice where it is set up.
            let mfa_missing = !me.mfa_enabled && (me.is_admin || me.mfa_required);
            let notify_text = if me.notify_email && !me.email.is_empty() { tf!("auch per E-Mail an {}", me.email) } else { t("nur hier bei der Glocke").to_string() };
            let me = StoredValue::new(me);
            let hint = move |tk: AccountTab| -> String {
                me.with_value(|me| match tk {
                    AccountTab::Overview => if me.is_admin { t("Administrator").into() } else { tf!("{} Bereiche", me.areas.len()) },
                    AccountTab::Security => if me.mfa_enabled { t("Zwei-Faktor aktiv").into() } else { t("Zwei-Faktor aus").into() },
                    AccountTab::Sessions => t("Geräte, überall abmelden").into(),
                    AccountTab::Notifications => if me.notify_email && !me.email.is_empty() { t("auch per E-Mail").into() } else { t("nur in Pakt").into() },
                    AccountTab::Delegation => t("bei Abwesenheit").into(),
                    AccountTab::Appearance => String::new(),
                })
            };
            let setup_button = move |id: &'static str| {
                me.with_value(|me| (!me.totp).then(|| {
                    let enabled = me.mfa_enabled;
                    view! {
                        <button id=id class={if enabled { "btn" } else { "btn pri" }} on:click=move |_| st.phase.set(Phase::MfaSetup)>
                            <Icon name="lock"/>{if enabled { t("Zusätzlich Authenticator-App einrichten") } else { t("Zwei-Faktor einrichten") }}
                        </button>
                    }
                }))
            };
            let recommendation = move || mfa_missing.then(|| {
                let text = me.with_value(|me| if me.mfa_required {
                    t("Für dein Konto ist der zweite Faktor Pflicht. Bitte jetzt einrichten.")
                } else {
                    t("Empfehlung: Als Administrator kannst du alles ändern. Ein zweiter Faktor schützt das Konto, falls das Passwort in falsche Hände gerät.")
                });
                view! { <p class="banner warn"><Icon name="alert"/>{text}</p> }
            });
            let tile = move |target: AccountTab, title: &'static str, value: String, warn: bool| view! {
                <button class={if warn { "acct-tile warn" } else { "acct-tile" }} on:click=move |_| tab.set(target)>
                    <span class="acct-tile-l">{t(title)}</span>
                    <b>{value}</b>
                    <span class="acct-tile-go">{t(target.label())}<Icon name="arrow"/></span>
                </button>
            };
            view! {
                <div class="pg">
                    <header class="pg-head">
                        <div>
                            <h1>{t("Mein Konto")}</h1>
                            <p class="pg-sub">{me.with_value(|me| format!("{}, {}", me.display_name, me.username))}</p>
                        </div>
                        <button class="btn" on:click=move |_| st.logout()><Icon name="logout"/>{t("Abmelden")}</button>
                    </header>
                    <div class="acct">
                        <nav class="acct-nav" aria-label={t("Einstellungen")}>
                            {AccountTab::ALL.into_iter().map(|tk| {
                                let text = hint(tk);
                                let warn = tk == AccountTab::Security && mfa_missing;
                                view! {
                                    <button id=format!("konto-{}", tk.slug())
                                        class=move || if tab.get() == tk { "acct-item on" } else { "acct-item" }
                                        aria-current=move || if tab.get() == tk { "page" } else { "false" }
                                        on:click=move |_| if tab.get_untracked() != tk {
                                            st.guard(move || tab.set(tk));
                                        }>
                                        <Icon name=tk.icon()/>
                                        <span>
                                            {t(tk.label())}
                                            <small class=if warn { "warn-text" } else { "" }>
                                                {move || if tk == AccountTab::Appearance { t(st.theme.get().label()).to_string() } else { text.clone() }}
                                            </small>
                                        </span>
                                    </button>
                                }
                            }).collect_view()}
                        </nav>
                        <div class="acct-pane">
                            {move || match tab.get() {
                                AccountTab::Overview => view! {
                                    {recommendation()}
                                    {mfa_missing.then(|| view! { <div class="btns">{setup_button("setup-totp")}</div> })}
                                    <div class="acct-tiles">
                                        {tile(AccountTab::Security, "Zwei-Faktor", if me.with_value(|m| m.mfa_enabled) { t("eingerichtet").into() } else { t("nicht eingerichtet").into() }, mfa_missing)}
                                        {tile(AccountTab::Security, "Passkeys", me.with_value(|m| match m.passkeys { 0 => t("keiner").to_string(), 1 => t("1 Passkey").into(), n => tf!("{} Passkeys", n) }), false)}
                                        {tile(AccountTab::Notifications, "Benachrichtigungen", notify_text.clone(), false)}
                                        {tile(AccountTab::Appearance, "Darstellung", t(st.theme.get().label()).to_string(), false)}
                                    </div>
                                    <div class="cards-2">
                                        <section class="card-box">
                                            <h3>{t("Profil")}</h3>
                                            <dl class="kv">
                                                <dt>{t("Name")}</dt><dd>{me.with_value(|m| m.display_name.clone())}</dd>
                                                <dt>{t("Benutzername")}</dt><dd class="mono">{me.with_value(|m| m.username.clone())}</dd>
                                                <dt>{t("Rolle")}</dt><dd>{if me.with_value(|m| m.is_admin) { t("Administrator") } else { t("Konto") }}</dd>
                                                <dt>{t("Kontogruppen")}</dt><dd>{groups.clone()}</dd>
                                                <dt>{t("Zwei-Faktor")}</dt><dd>{mfa_text.clone()}</dd>
                                                {sso_text.map(|text| view! { <dt>{t("Microsoft")}</dt><dd>{text}</dd> })}
                                                {(!duties.is_empty()).then(|| view! { <dt>{t("Zusatzstufen")}</dt><dd>{duties.join(", ")}</dd> })}
                                            </dl>
                                        </section>
                                        <section class="card-box">
                                            <h3>{t("Sichtbare Bereiche")}</h3>
                                            <ul class="area-list">
                                                {me.with_value(|m| m.areas.clone()).into_iter().map(|a| view! {
                                                    <li><span>{a.name}<small>{t(a.kind.label())}</small></span>{level_tag(a.level)}</li>
                                                }).collect_view()}
                                            </ul>
                                        </section>
                                    </div>
                                }.into_any(),
                                AccountTab::Security => view! {
                                    <section class="card-box">
                                        <h3>{t("Zwei-Faktor-Anmeldung")}</h3>
                                        <p class="muted">{t("Nach dem Passwort fragt Pakt einen Code aus der Authenticator-App oder einen Passkey ab.")}</p>
                                        <dl class="kv">
                                            <dt>{t("Stand")}</dt><dd>{mfa_text.clone()}</dd>
                                            {sso_text.map(|text| view! { <dt>{t("Microsoft")}</dt><dd>{text}</dd> })}
                                        </dl>
                                        {recommendation()}
                                        <div class="btns">{setup_button("setup-totp-2")}</div>
                                    </section>
                                    <crate::account::PasskeyBox/>
                                    {(st.sso.get_untracked() && !me.with_value(|m| m.sso_linked)).then(|| view! { <crate::account::SsoLinkBox/> })}
                                    {password_form(me.with_value(|m| m.sso_only))}
                                }.into_any(),
                                AccountTab::Sessions => view! { <crate::account::SessionBox/> }.into_any(),
                                AccountTab::Notifications => account_settings(st, me.with_value(|m| m.email.clone()), me.with_value(|m| m.notify_email), draft).into_any(),
                                AccountTab::Delegation => view! { <DelegationBox/> }.into_any(),
                                AccountTab::Appearance => view! {
                                    <section class="card-box">
                                        <h3>{t("Darstellung")}</h3>
                                        <p class="muted">{t("Gilt für dein Konto, auf jedem Rechner. „wie System“ folgt der Einstellung von Windows oder macOS. Oben rechts schaltet Sonne bzw. Mond schnell um.")}</p>
                                        <div class="seg" role="group" aria-label={t("Darstellung")}>
                                            {Theme::ALL.into_iter().map(|theme| view! {
                                                <button id={format!("theme-{}", theme.label().to_lowercase().replace(' ', "-"))}
                                                    class=move || if st.theme.get() == theme { "seg-btn on" } else { "seg-btn" }
                                                    on:click=move |_| st.set_theme(theme)>{t(theme.label())}</button>
                                            }).collect_view()}
                                        </div>
                                    </section>
                                    <section class="card-box">
                                        <h3>{t("Sprache")}</h3>
                                        <p class="muted">{t("Sprache der Oberfläche, gilt für dein Konto auf jedem Rechner. Benachrichtigungen per E-Mail, Berichte und Exporte bleiben auf Deutsch.")}</p>
                                        <div class="seg" role="group" aria-label={t("Sprache")}>
                                            {[("de", "Deutsch"), ("en", "English")].into_iter().map(|(code, name)| view! {
                                                <button id={format!("lang-{code}")}
                                                    class=if crate::i18n::lang() == code { "seg-btn on" } else { "seg-btn" }
                                                    on:click=move |_| set_language(st, code)>{name}</button>
                                            }).collect_view()}
                                        </div>
                                    </section>
                                }.into_any(),
                            }}
                        </div>
                    </div>
                </div>
            }
        })}
    }
}

/// Save the language and reload the UI so that everything is in one language.
fn set_language(st: AppState, code: &'static str) {
    if code == crate::i18n::lang() {
        return;
    }
    spawn_local(async move {
        let body = model::dto::LanguageInput { language: code.into() };
        match api::post_unit("/api/me/language", &st.csrf(), &body).await {
            Ok(()) => {
                crate::i18n::adopt(code);
            }
            Err(err) => st.handle(err),
        }
    });
}

fn account_settings(
    st: AppState,
    email: String,
    notify: bool,
    draft: RwSignal<Option<(String, bool)>>,
) -> impl IntoView {
    let saved_email = email.clone();
    let saved_notify = notify;
    // Resume a draft that survived a rebuild of the account page.
    let (email, notify) = draft.get_untracked().unwrap_or((email, notify));
    let email = RwSignal::new(email);
    let notify = RwSignal::new(notify);
    let saving = RwSignal::new(false);
    Effect::new(move |_| {
        let (e, n) = (email.get(), notify.get());
        let dirty = e != saved_email || n != saved_notify;
        draft.set(dirty.then_some((e, n)));
        st.unsaved.set(dirty);
    });
    on_cleanup(move || {
        st.unsaved.try_set(false);
        // Leaving the tab discards the draft; a mere rebuild keeps it.
        if st.account_tab.try_get_untracked() != Some(AccountTab::Notifications) {
            draft.try_set(None);
        }
    });
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if saving.get_untracked() {
            return;
        }
        saving.set(true);
        let body = MySettings { email: email.get_untracked(), notify_email: notify.get_untracked() };
        spawn_local(async move {
            match api::post_unit("/api/me/settings", &st.csrf(), &body).await {
                Ok(()) => {
                    if !saving.is_disposed() {
                        // Saved: the rebuilt form starts from the new values, not the draft.
                        draft.try_set(None);
                        st.me.update(|me| {
                            if let Some(me) = me {
                                me.email = body.email.trim().to_lowercase();
                                me.notify_email = body.notify_email;
                            }
                        });
                    }
                    st.notify("Gespeichert.");
                }
                Err(err) => st.handle(err),
            }
            saving.try_set(false);
        });
    };
    view! {
        <form class="card-box form" on:submit=save>
            <h3>{t("Benachrichtigungen")}</h3>
            <p class="muted">{t("Anträge, Rückfragen, Erinnerungen und Abläufe erscheinen oben bei der Glocke und auf Wunsch per E-Mail.")}</p>
            <label class="field"><span>{t("E-Mail-Adresse")}</span>
                <input disabled=move || saving.get() id="me-email" type="email" maxlength="200" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev))/>
            </label>
            <label class="check"><input disabled=move || saving.get() id="me-notify" type="checkbox" prop:checked=move || notify.get() on:change=move |ev| notify.set(event_target_checked(&ev))/>{t("auch per E-Mail benachrichtigen")}</label>
            <div class="btns"><button disabled=move || saving.get() class="btn pri" type="submit">{t("Speichern")}</button></div>
        </form>
    }
}

#[component]
fn DelegationBox() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<DelegationsPage>);
    let version = RwSignal::new(0u32);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            if let Ok(page) = api::get::<DelegationsPage>("/api/me/delegations").await {
                data.try_set(Some(page));
            }
        });
    });
    let delegate = RwSignal::new(String::new());
    let starts = RwSignal::new(String::new());
    let ends = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(delegate_id) = delegate.get_untracked().parse::<i64>() else {
            st.fail("Bitte eine Vertretung wählen.");
            return;
        };
        let body = DelegationInput {
            delegate_id,
            starts: starts.get_untracked(),
            ends: ends.get_untracked(),
            reason: reason.get_untracked(),
        };
        spawn_local(async move {
            match api::post_unit("/api/me/delegations", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Vertretung eingetragen.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box narrow">
            <h3>{t("Vertretung")}</h3>
            <p class="muted">{t("Wer dich vertritt, kann in dieser Zeit Anträge an deiner Stelle freigeben. Höchstens drei Monate, jede Freigabe wird mit beiden Namen protokolliert.")}</p>
            {move || data.get().map(|page| view! {
                {page.mine.into_iter().map(|d| {
                    let id = d.id;
                    view! {
                        <p class="deleg">
                            <span>{tf!("{} vertritt dich vom {} bis {}{}", d.delegate_name, d.starts, d.ends, if d.reason.is_empty() { String::new() } else { format!(", {}", d.reason) })}</span>
                            {d.active.then(|| view! { <span class="tag ok">{t("aktiv")}</span> })}
                            <button class="btn sm danger" on:click={
                                let name = d.delegate_name.clone();
                                move |_| st.ask(
                                    tf!("Vertretung durch {} beenden?", name),
                                    t("Ab sofort kann die Vertretung keine Anträge mehr an deiner Stelle freigeben."),
                                    t("Vertretung beenden"),
                                    move || spawn_local(async move {
                                        match api::delete_unit(&format!("/api/me/delegations/{id}"), &st.csrf()).await {
                                            Ok(()) => {
                                                st.notify("Vertretung beendet.");
                                                version.update(|v| *v += 1);
                                            }
                                            Err(err) => st.handle(err),
                                        }
                                    }),
                                )
                            }>{t("Beenden")}</button>
                        </p>
                    }
                }).collect_view()}
                {page.to_me.into_iter().map(|d| view! {
                    <p class="deleg"><span>{tf!("Du vertrittst {} vom {} bis {}", d.account_name, d.starts, d.ends)}</span>{d.active.then(|| view! { <span class="tag info">{t("aktiv")}</span> })}</p>
                }).collect_view()}
                <form class="form-grid" on:submit=add>
                    <label class="field full"><span>{t("Vertretung")}</span>
                        <select id="deleg-who" on:change=move |ev| delegate.set(event_target_value(&ev)) prop:value=move || delegate.get()>
                            <option value="">{t("Konto wählen")}</option>
                            {page.accounts.into_iter().map(|a| view! { <option value={a.id.to_string()}>{a.name}</option> }).collect_view()}
                        </select>
                    </label>
                    <label class="field"><span>{t("Von")}</span><input id="deleg-from" type="date" prop:value=move || starts.get() on:input=move |ev| starts.set(event_target_value(&ev))/></label>
                    <label class="field"><span>{t("Bis")}</span><input id="deleg-to" type="date" prop:value=move || ends.get() on:input=move |ev| ends.set(event_target_value(&ev))/></label>
                    <label class="field full"><span>{t("Anlass (optional)")}</span><input id="deleg-reason" maxlength="200" prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))/></label>
                    <div class="btns full"><button class="btn pri" type="submit">{t("Vertretung eintragen")}</button></div>
                </form>
            })}
        </section>
    }
}

#[component]
pub fn Placeholder(page: Page) -> impl IntoView {
    view! {
        <div class="ph">
            <div class="ph-ico"><Icon name={page.icon()}/></div>
            <h1>{t(page.title())}</h1>
            <p>{page.blurb()}</p>
            <span class="tag neutral">{t("Folgt im nächsten Schritt")}</span>
        </div>
    }
}

// ---------------------------------------------------------------- Palette, message, switcher

#[derive(Clone)]
struct Hit {
    title: String,
    hint: String,
    icon: &'static str,
    page: Page,
    /// Address parameters set after the switch (e.g. search on the target page).
    params: Vec<(&'static str, String)>,
}

impl Hit {
    fn page(title: String, hint: String, icon: &'static str, page: Page) -> Self {
        Hit { title, hint, icon, page, params: Vec::new() }
    }

    fn open(&self, st: AppState) {
        st.go(self.page);
        for (key, value) in &self.params {
            st.set_param(key, value, "");
        }
        st.palette.set(false);
    }
}

/// Keep earlier German and English page names searchable.
fn old_names(page: Page) -> &'static [&'static str] {
    match page {
        Page::Overview => &["Dashboard"],
        Page::Shop => &["Beantragen", "Request access", "Katalog", "Catalogue"],
        Page::Work => &["Aufgaben", "Tasks"],
        Page::Equipment => &["Ausstattung", "Equipment"],
        Page::Tasks => &["Umsetzung", "Fulfilment"],
        _ => &[],
    }
}

/// Command palette shortcuts: Ctrl+K, arrow keys and Enter.
#[component]
pub fn Palette() -> impl IntoView {
    let st = use_app();
    let query = RwSignal::new(String::new());
    let active = RwSignal::new(0usize);
    let input: NodeRef<leptos::html::Input> = NodeRef::new();

    Effect::new(move |_| {
        if st.palette.get() {
            query.set(String::new());
            active.set(0);
            request_animation_frame(move || {
                if let Some(el) = input.get_untracked() {
                    let _ = el.focus();
                }
            });
        }
    });

    // Load roles and rights only on opening (only what the account may see).
    let roles = RwSignal::new(Vec::<(String, String)>::new());
    let rights = RwSignal::new(Vec::<(String, String)>::new());
    Effect::new(move |_| {
        if !st.palette.get() {
            return;
        }
        spawn_local(async move {
            if let Ok(page) = api::get::<RolesData>("/api/roles").await {
                roles.try_set(page.roles.into_iter().map(|r| (r.name, r.area_name)).collect());
            }
            if let Ok(items) = api::get::<Vec<CatalogItem>>("/api/catalog").await {
                rights.try_set(items.into_iter().map(|i| (i.title, t(i.system.label()).to_string())).collect());
            }
        });
    });

    let hits = move || {
        let raw = query.get();
        let q = raw.trim().to_lowercase();
        let mut list: Vec<Hit> = Vec::new();
        let matches = |text: &str| q.is_empty() || text.to_lowercase().contains(&q);
        // Request number: "#123" or "123".
        if let Ok(number) = q.trim_start_matches('#').parse::<i64>()
            && st.nav_items().iter().any(|(page, ..)| *page == Page::Requests)
        {
            list.push(Hit {
                title: tf!("Antrag #{}", number),
                hint: t("Antrag öffnen").into(),
                icon: "inbox",
                page: Page::Requests,
                params: vec![("nr", number.to_string())],
            });
        }
        for (page, label, icon, _) in st.nav_items() {
            if matches(t(label)) || (!q.is_empty() && old_names(page).iter().any(|old| matches(old))) {
                list.push(Hit::page(tf!("Gehe zu {}", t(label)), t("Seite").into(), icon, page));
            }
        }
        if matches(t("Mein Konto")) || matches(t("Passwort, Zwei-Faktor")) {
            list.push(Hit::page(t("Mein Konto").into(), t("Passwort, Zwei-Faktor").into(), "user", Page::Account));
        }
        // Actions
        let can_create = !st.areas_with(Level::Request).is_empty();
        if can_create && !q.is_empty() && (matches(t("Person anlegen")) || matches(t("Neue Person"))) {
            list.push(Hit {
                title: t("Person anlegen").into(),
                hint: t("Aktion").into(),
                icon: "userplus",
                page: Page::People,
                params: vec![("neu", "person".into())],
            });
        }
        if st.is_admin() {
            for tab in crate::state::AdminTab::ALL {
                if !q.is_empty() && matches(t(tab.label())) {
                    list.push(Hit::page(
                        tf!("Verwaltung → {}", t(tab.label())),
                        t("Verwaltung").into(),
                        "sliders",
                        Page::Admin(tab),
                    ));
                }
            }
        }
        for p in st.persons.get() {
            if q.is_empty() || p.name.to_lowercase().contains(&q) || p.area_name.to_lowercase().contains(&q) {
                list.push(Hit::page(
                    p.name.clone(),
                    format!("{}, {}", p.area_name, p.function),
                    "user",
                    Page::Person(p.id),
                ));
            }
        }
        if !q.is_empty() {
            for (name, area) in roles.get() {
                if name.to_lowercase().contains(&q) {
                    list.push(Hit {
                        title: name.clone(),
                        hint: tf!("Rolle: {}", area),
                        icon: "layers",
                        page: Page::Roles,
                        params: vec![("suche", name)],
                    });
                }
            }
            let shop = st.nav_items().iter().any(|(page, ..)| *page == Page::Shop);
            for (title, system) in rights.get() {
                if title.to_lowercase().contains(&q) {
                    let page = if shop { Page::Shop } else { Page::Roles };
                    list.push(Hit {
                        title: title.clone(),
                        hint: tf!("Recht: {}", system),
                        icon: "key",
                        page,
                        params: vec![("suche", title)],
                    });
                }
            }
        }
        list.truncate(10);
        list
    };

    view! {
        <Show when=move || st.palette.get() && st.phase.get() == Phase::Ready>
            <div class="pal-backdrop" on:click=move |_| st.palette.set(false)>
                <div class="pal" role="dialog" aria-modal="true" aria-label={t("Suchen und springen")} on:click=|ev| ev.stop_propagation()>
                    <div class="pal-input">
                        <Icon name="search"/>
                        <input
                            node_ref=input
                            placeholder={t("Person, Seite, Rolle, Recht oder #Antrag …")}
                            aria-label={t("Suchbegriff")}
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                query.set(event_target_value(&ev));
                                active.set(0);
                            }
                            on:keydown=move |ev| {
                                let count = hits().len();
                                match ev.key().as_str() {
                                    "ArrowDown" if count > 0 => {
                                        ev.prevent_default();
                                        active.update(|a| *a = (*a + 1) % count);
                                    }
                                    "ArrowUp" if count > 0 => {
                                        ev.prevent_default();
                                        active.update(|a| *a = (*a + count - 1) % count);
                                    }
                                    "Enter" => {
                                        if let Some(hit) = hits().get(active.get_untracked()) {
                                            hit.open(st);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        />
                        <kbd>{t("Esc")}</kbd>
                    </div>
                    <div class="pal-list">
                        {move || {
                            let list = hits();
                            if list.is_empty() {
                                return view! { <p class="pal-empty">{t("Keine Treffer.")}</p> }.into_any();
                            }
                            list.into_iter()
                                .enumerate()
                                .map(|(index, hit)| {
                                    let title = hit.title.clone();
                                    let hint = hit.hint.clone();
                                    let icon = hit.icon;
                                    view! {
                                        <button
                                            class=move || if active.get() == index { "pal-item on" } else { "pal-item" }
                                            on:click=move |_| hit.open(st)
                                            on:mouseenter=move |_| active.set(index)
                                        >
                                            <span class="pal-ico"><Icon name={icon}/></span>
                                            <span><b>{title}</b><small>{hint}</small></span>
                                            <Icon name="arrow" cls="pal-go"/>
                                        </button>
                                    }
                                })
                                .collect_view()
                                .into_any()
                        }}
                    </div>
                    <div class="pal-foot">
                        <span><kbd>"↑"</kbd><kbd>"↓"</kbd>{t(" auswählen")}</span>
                        <span><kbd>{t("Enter")}</kbd>{t(" öffnen")}</span>
                        <span><kbd>"1"</kbd>"–"<kbd>"9"</kbd>{t(" Bereiche")}</span>
                    </div>
                </div>
            </div>
        </Show>
    }
}

/// Messages in an area that is always there: screen readers then read new messages out reliably
/// (notices politely, errors immediately). Every message can be closed; waiting approvals
/// offer 'Undo'.
#[component]
pub fn Toast() -> impl IntoView {
    let st = use_app();
    let close = move || {
        view! {
            <button class="toast-x" aria-label={t("Meldung schließen")} title={t("Schließen")} on:click=move |_| st.close_toast()><Icon name="x"/></button>
        }
    };
    view! {
        <div class="toast-region" aria-live="polite" aria-atomic="true">
            {move || st.toast.get().filter(|note| !note.error).map(|note| view! {
                <div class={if note.undo { "toast undo" } else { "toast" }} role="status">
                    <Icon name={if note.undo { "clock" } else { "check" }}/>
                    <span>{note.text}</span>
                    {note.undo.then(|| view! {
                        <button id="toast-undo" class="toast-act" on:click=move |_| st.undo_approvals()>{t("Rückgängig")}</button>
                    })}
                    {(!note.undo).then(close)}
                </div>
            })}
        </div>
        <div class="toast-region" aria-live="assertive" aria-atomic="true">
            {move || st.toast.get().filter(|note| note.error).map(|note| view! {
                <div class="toast err" role="alert"><Icon name="alert"/><span>{note.text}</span>{close()}</div>
            })}
        </div>
    }
}

/// Confirmation before consequential steps. Focus is on 'Cancel' so that Enter triggers nothing.
#[component]
pub fn ConfirmDialog() -> impl IntoView {
    let st = use_app();
    // Focus on 'Cancel' when opening, back on the button that asked when closing.
    let before = StoredValue::new_local(None::<web_sys::HtmlElement>);
    Effect::new(move |_| {
        use wasm_bindgen::JsCast;
        let document = web_sys::window().and_then(|w| w.document());
        if st.confirm.with(|c| c.is_some()) {
            let active = document
                .as_ref()
                .and_then(|d| d.active_element())
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok());
            before.set_value(active);
            request_animation_frame(move || focus_id("confirm-cancel"));
        } else if let Some(element) = before.get_value() {
            before.set_value(None);
            let _ = element.focus();
        }
    });
    view! {
        {move || st.confirm.get().map(|c| {
            let run = c.run.clone();
            view! {
                <div class="pal-backdrop" on:click=move |_| st.confirm.set(None)>
                    <div id="confirm" class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-text"
                        on:click=|ev| ev.stop_propagation()
                        on:keydown=move |ev| if ev.key() == "Escape" { st.confirm.set(None); }>
                        <h3 id="confirm-title"><Icon name="alert"/>{c.title.clone()}</h3>
                        <p id="confirm-text">{c.text.clone()}</p>
                        <div class="btns">
                            <button id="confirm-ok" class="btn danger" on:click=move |_| { st.confirm.set(None); run(); }>{c.button.clone()}</button>
                            <button id="confirm-cancel" class="btn" autofocus on:click=move |_| st.confirm.set(None)>{t("Abbrechen")}</button>
                        </div>
                    </div>
                </div>
            }
        })}
    }
}

/// Bring the element into view if it is not fully visible.
fn reveal(element: &web_sys::Element) {
    let height = web_sys::window().and_then(|w| w.inner_height().ok()).and_then(|h| h.as_f64()).unwrap_or(0.0);
    let rect = element.get_bounding_client_rect();
    // Below the fixed header bar (48px) counts as covered; offsets come from scroll-margin.
    if rect.bottom() > height && rect.height() < height - 80.0 {
        element.scroll_into_view_with_bool(false);
    } else if rect.top() < 48.0 || rect.bottom() > height {
        element.scroll_into_view();
    }
}

/// Is the cursor in an input field?
pub fn in_field() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element())
        .is_some_and(|el| el.tag_name().eq_ignore_ascii_case("input"))
}

/// Focus on an element with this ID (after opening a dialog).
pub fn focus_id(id: &str) {
    use wasm_bindgen::JsCast;
    if let Some(element) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(id))
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = element.focus();
    }
}

/// Warning shortly before the session ends, with remaining time and 'Stay signed in'.
#[component]
pub fn SessionWarning() -> impl IntoView {
    let st = use_app();
    let open = Memo::new(move |_| st.session_left.get().is_some() && st.phase.get() == Phase::Ready);
    Effect::new(move |_| {
        if open.get() {
            request_animation_frame(|| focus_id("session-stay"));
        }
    });
    view! {
        <Show when=move || open.get()>
            <div class="pal-backdrop">
                <div id="session-warning" class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="session-title" aria-describedby="session-text">
                    <h3 id="session-title"><Icon name="clock"/>{t("Sitzung endet gleich")}</h3>
                    <p id="session-text">{move || {
                        let left = st.session_left.get().unwrap_or(0);
                        let time = format!("{}:{:02}", left / 60, left % 60);
                        if st.session_final.get() {
                            tf!("Eine Sitzung dauert aus Sicherheitsgründen höchstens 10 Stunden. Pakt meldet dich in {} ab; bitte jetzt speichern und danach erneut anmelden.", time)
                        } else {
                            tf!("Ohne Aktivität meldet Pakt dich in {} ab. Nicht gespeicherte Eingaben gehen dabei verloren.", time)
                        }
                    }}</p>
                    {move || if st.session_final.get() {
                        view! {
                            <div class="btns">
                                <button id="session-stay" class="btn pri" autofocus on:click=move |_| { st.session_final_seen.set(true); st.session_left.set(None); }>{t("Weiterarbeiten")}</button>
                                <button class="btn" on:click=move |_| st.logout()>{t("Jetzt abmelden")}</button>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="btns">
                                <button id="session-stay" class="btn pri" autofocus on:click=move |_| st.stay_signed_in()>{t("Angemeldet bleiben")}</button>
                                <button class="btn" on:click=move |_| st.logout()>{t("Abmelden")}</button>
                            </div>
                        }.into_any()
                    }}
                </div>
            </div>
        </Show>
    }
}

/// Account summary for the draft frames.
pub fn me_initials(st: AppState) -> String {
    st.me.with(|me| me.as_ref().map(|me| me.initials.clone()).unwrap_or_default())
}

pub fn me_name(st: AppState) -> String {
    st.me.with(|me| me.as_ref().map(|me| me.display_name.clone()).unwrap_or_default())
}

pub fn me_role(st: AppState) -> String {
    st.me.with(|me| match me {
        Some(me) if me.is_admin => t("Administrator").to_string(),
        Some(me) => me.groups.first().cloned().unwrap_or_else(|| t("Konto").into()),
        None => String::new(),
    })
}
