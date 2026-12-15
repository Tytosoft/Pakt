//! Roles, reconciliation, reports and recertification. What someone may do is decided by the server;
//! the UI only shows the matching buttons.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::access::Duty;
use model::access::Level;
use model::dto::{
    CatalogItem, ForwardOptions, NamedId, NewReview, PersonKind, ReportData, ReportGrant, ReviewBulk, ReviewBulkResult,
    ReviewDecision, ReviewDetail, ReviewForward, ReviewItemView, ReviewerMode, RoleInput, RoleItemInput, RoleRule,
    RoleSuggestion, RoleView, RolesPage as RolesData, ScheduleInput, ScheduleView, Step, SyncSummary,
};

use crate::api;
use crate::connect::{AuditView, has_duty};
use crate::filters::{FilterBar, Search};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table};
use crate::pages::loading;
use crate::state::{AppState, Page, use_app};
use crate::widgets::{ActionMenu, Icon, MenuItem, tag_class};

/// Reloads when `version` or the global revision changes.
fn fetch<T>(st: AppState, path: impl Fn() -> String + 'static, version: RwSignal<u32>, target: RwSignal<Option<T>>)
where
    T: serde::de::DeserializeOwned + Send + Sync + 'static,
{
    Effect::new(move |_| {
        st.revision.get();
        version.get();
        let path = path();
        spawn_local(async move {
            match api::get::<T>(&path).await {
                Ok(value) => {
                    target.try_set(Some(value));
                }
                Err(err) => st.handle(err),
            }
        });
    });
}

/// Choose the singular or plural label for the rights count.
pub fn rights(n: usize) -> String {
    if n == 1 { t("1 Recht").to_string() } else { tf!("{} Rechte", n) }
}

fn sync_message(sync: &SyncSummary) -> String {
    tf!("Gespeichert · {}.", sync.sentence())
}

// ---------------------------------------------------------------- Roles

#[component]
pub fn RolesPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<RolesData>);
    let catalog = RwSignal::new(Vec::<CatalogItem>::new());
    let version = RwSignal::new(0u32);
    let open = RwSignal::new(None::<i64>);
    let editing = RwSignal::new(None::<i64>);
    let query = RwSignal::new(String::new());
    // Search in the address (e.g. from Ctrl+K: role or right).
    st.bind_params(&[("suche", query)]);
    fetch(st, || "/api/roles".to_string(), version, data);
    spawn_local(async move {
        if let Ok(items) = api::get::<Vec<CatalogItem>>("/api/catalog").await {
            catalog.try_set(items);
        }
    });
    let refresh = move || version.update(|v| *v += 1);
    let can_create = move || !st.areas_with(Level::Manage).is_empty();
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Rollen")}</h1>
                    <p class="pg-sub">{t("Rechtepakete mit Regel und Owner. Eine Regel ordnet die Rolle allen Personen im Bereich zu, auf Wunsch nur mit bestimmter Abteilung oder Funktion.")}</p>
                </div>
                <div class="btns">
                    {move || can_create().then(|| view! {
                        <button class="btn pri" on:click=move |_| editing.set(Some(0))><Icon name="plus"/>{t("Neue Rolle")}</button>
                    })}
                </div>
            </header>
            <FilterBar
                search=Search { signal: query, id: "role-search", placeholder: "Rolle oder Recht", label: "Rollen durchsuchen" }
                tail=move || view! {
                    <ExportMenu list="Rollen" table=move |_| {
                        let mut out = Table::new(&[t("Rolle"), t("Beschreibung"), t("Bereich"), t("Owner"), t("Regel"), t("Rechte"), t("Mitglieder"), t("Risiko"), t("Bestätigt")]);
                        let q = query.get().to_lowercase();
                        for r in data.get().map(|d| d.roles).unwrap_or_default() {
                            if q.is_empty() || r.name.to_lowercase().contains(&q) || r.items.iter().any(|i| i.title.to_lowercase().contains(&q)) {
                                let items = r.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>().join(", ");
                                out.row(vec![r.name, r.description, r.area_name, r.owner_name, r.rule_text, items, r.member_count.to_string(), t(r.risk.label()).into(), r.recertified]);
                            }
                        }
                        out
                    }/>
                }
            />
            {move || match data.get() {
                None => loading(),
                Some(page) => {
                    let q = query.get().to_lowercase();
                    let roles: Vec<RoleView> = page
                        .roles
                        .iter()
                        .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.items.iter().any(|i| i.title.to_lowercase().contains(&q)))
                        .cloned()
                        .collect();
                    let accounts = page.accounts.clone();
                    let depts = page.depts.clone();
                    let functions = page.functions.clone();
                    view! {
                        {(editing.get() == Some(0)).then(|| role_form(st, None, accounts.clone(), depts.clone(), functions.clone(), editing, refresh))}
                        {can_create().then(|| view! { <Suggestions refresh=version/> })}
                        {if roles.is_empty() {
                            view! { <p class="pg-empty">{t("Keine Rollen gefunden.")}</p> }.into_any()
                        } else {
                            view! {
                                <div class="role-list">
                                    {roles.into_iter().map(|role| {
                                        role_card(st, role, catalog, open, editing, accounts.clone(), depts.clone(), functions.clone(), refresh)
                                    }).collect_view()}
                                </div>
                            }
                            .into_any()
                        }}
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

#[allow(clippy::too_many_arguments)]
fn role_card(
    st: AppState,
    role: RoleView,
    catalog: RwSignal<Vec<CatalogItem>>,
    open: RwSignal<Option<i64>>,
    editing: RwSignal<Option<i64>>,
    accounts: Vec<NamedId>,
    depts: Vec<String>,
    functions: Vec<String>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let id = role.id;
    let my_id = st.me.with_untracked(|me| me.as_ref().map(|me| me.id).unwrap_or(0));
    let can_confirm = role.can_manage || role.owner_id == Some(my_id);
    let pick = RwSignal::new(String::new());
    let stored = StoredValue::new(role.clone());
    // Status of the confirmation (recertification of the role): date, in warning colour when due or never.
    let recert = if role.recertified.is_empty() {
        ("warn-text", t("noch nie").to_string())
    } else if role.recert_due {
        ("warn-text", tf!("{}, fällig", role.recertified))
    } else {
        ("", role.recertified.clone())
    };
    let chain =
        (!role.chain.is_empty()).then(|| role.chain.iter().map(|s| t(s.label())).collect::<Vec<_>>().join(" → "));
    view! {
        <section class="card-box role-box">
            <div class="role-head">
                <div>
                    <h3>{role.name.clone()}</h3>
                    <span class="role-area"><Icon name="building"/>{role.area_name.clone()}</span>
                </div>
                <span class={tag_class(role.risk.tone())}>{tf!("Risiko {}", t(role.risk.label()))}</span>
            </div>
            {(!role.description.is_empty()).then(|| view! { <p class="role-desc">{role.description.clone()}</p> })}
            <dl class="role-facts">
                <dt>{t("Regel")}</dt>
                <dd>{role.rule_text.clone()}</dd>
                <dt>{t("Owner")}</dt>
                <dd>{if role.owner_name.is_empty() { view! { <span class="warn-text">{t("ohne Owner")}</span> }.into_any() } else { role.owner_name.clone().into_any() }}</dd>
                {chain.map(|chain| view! { <dt>{t("Freigabe")}</dt><dd>{chain}</dd> })}
                <dt>{t("Bestätigt")}</dt>
                <dd class=recert.0>{recert.1}</dd>
            </dl>
            <div class="role-stats">
                <span><b>{role.items.len()}</b>{if role.items.len() == 1 { t("Recht") } else { t("Rechte") }}</span>
                <span><b>{role.member_count}</b>{if role.member_count == 1 { t("Person") } else { t("Personen") }}</span>
            </div>
            <div class="card-foot">
                <button class="btn sm" on:click=move |_| open.update(|o| *o = if *o == Some(id) { None } else { Some(id) })>
                    {move || if open.get() == Some(id) { t("Weniger") } else { t("Inhalt und Mitglieder") }}
                </button>
                {(role.can_manage || can_confirm).then(|| {
                    let mut items = Vec::new();
                    if role.can_manage {
                        items.push(MenuItem::new("Bearbeiten", "Name, Regel, Owner und Freigabekette ändern; hier auch löschen", move || editing.set(Some(id))));
                    }
                    if can_confirm {
                        items.push(MenuItem::new("Bestätigen", "Inhalt und Regel sind richtig (Rezertifizierung der Rolle)", move || {
                            spawn_local(async move {
                                match api::post_unit(&format!("/api/roles/{id}/recertify"), &st.csrf(), &()).await {
                                    Ok(()) => {
                                        st.notify("Rolle bestätigt.");
                                        refresh();
                                    }
                                    Err(err) => st.handle(err),
                                }
                            })
                        }));
                    }
                    view! { <ActionMenu items=items/> }
                })}
            </div>
            {move || (editing.get() == Some(id)).then(|| role_form(st, Some(stored.get_value()), accounts.clone(), depts.clone(), functions.clone(), editing, refresh))}
            {move || (open.get() == Some(id)).then(|| {
                let role = stored.get_value();
                let in_role: Vec<i64> = role.items.iter().map(|i| i.catalog_id).collect();
                view! {
                    <div class="role-detail">
                        <h4>{t("Rechte")}</h4>
                        <div class="chips">
                            {if role.items.is_empty() { Some(view! { <span class="muted">{t("Noch keine Rechte.")}</span> }) } else { None }}
                            {role.items.iter().map(|item| {
                                let catalog_id = item.catalog_id;
                                view! {
                                    <span class="chip member">
                                        <Icon name={item.system.icon()}/>{item.title.clone()}
                                        {role.can_manage.then(|| view! {
                                            <button class="chip-x" aria-label={t("Aus der Rolle nehmen")} on:click=move |_| {
                                                spawn_local(async move {
                                                    match api::delete::<SyncSummary>(&format!("/api/roles/{id}/items/{catalog_id}"), &st.csrf()).await {
                                                        Ok(sync) => {
                                                            st.notify(sync_message(&sync));
                                                            refresh();
                                                        }
                                                        Err(err) => st.handle(err),
                                                    }
                                                });
                                            }><Icon name="x"/></button>
                                        })}
                                    </span>
                                }
                            }).collect_view()}
                        </div>
                        {role.can_manage.then(|| view! {
                            <div class="add-row">
                                <select aria-label={t("Recht hinzufügen")} on:change=move |ev| pick.set(event_target_value(&ev)) prop:value=move || pick.get()>
                                    <option value="">{t("Recht hinzufügen …")}</option>
                                    {move || catalog.get().into_iter().filter(|c| c.active && !in_role.contains(&c.id)).map(|c| view! {
                                        <option value={c.id.to_string()}>{tf!("{} · Risiko {}", c.title, t(c.risk.label()))}</option>
                                    }).collect_view()}
                                </select>
                                <button class="btn sm" on:click=move |_| {
                                    let Ok(catalog_id) = pick.get_untracked().parse::<i64>() else { return };
                                    spawn_local(async move {
                                        match api::post::<_, SyncSummary>(&format!("/api/roles/{id}/items"), &st.csrf(), &RoleItemInput { catalog_id }).await {
                                            Ok(sync) => {
                                                st.notify(sync_message(&sync));
                                                refresh();
                                            }
                                            Err(err) => st.handle(err),
                                        }
                                    });
                                }>{t("Hinzufügen")}</button>
                            </div>
                        })}
                        <h4>{t("Mitglieder")}</h4>
                        <div class="chips">
                            {if role.members.is_empty() { Some(view! { <span class="muted">{t("Niemand, den du sehen darfst.")}</span> }) } else { None }}
                            {role.members.iter().map(|m| {
                                let person = m.person_id;
                                let how = if m.via_rule { t("Regel") } else { t("von Hand") };
                                let until = if m.valid_until.is_empty() { String::new() } else { tf!(", bis {}", m.valid_until) };
                                view! {
                                    <button class="chip" on:click=move |_| st.go(Page::Person(person))>
                                        {m.name.clone()}<small class="muted">{format!("{how}{until}")}</small>
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                        {role.can_manage.then(|| view! {
                            <div class="btns">
                                <button class="btn sm danger" on:click=move |_| {
                                    let (name, members) = stored.with_value(|r| (r.name.clone(), r.members.len()));
                                    st.ask(
                                        tf!("Rolle „{}“ löschen?", name),
                                        tf!("Die Rolle verschwindet mit Regel und Inhalt. {} Personen verlieren die Rechte, die sie nur über diese Rolle haben. Das lässt sich nicht rückgängig machen.", members),
                                        t("Rolle löschen"),
                                        move || spawn_local(async move {
                                            match api::delete::<SyncSummary>(&format!("/api/roles/{id}"), &st.csrf()).await {
                                                Ok(sync) => {
                                                    st.notify(tf!("Rolle gelöscht · {}.", sync.sentence()));
                                                    refresh();
                                                }
                                                Err(err) => st.handle(err),
                                            }
                                        }),
                                    );
                                }><Icon name="trash"/>{t("Rolle löschen")}</button>
                            </div>
                        })}
                    </div>
                }
            })}
        </section>
    }
}

/// Split a comma-separated list into individual values.
fn split_list(value: &str) -> Vec<String> {
    value.split([',', ';']).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
}

/// Own approval chain; empty means default.
pub fn chain_picker(chain: RwSignal<Vec<Step>>) -> impl IntoView {
    view! {
        <div class="field full">
            <span class="field-label">{t("Freigabekette (leer = Standard: Verwalten im Bereich, Owner falls gesetzt, bei hohem Risiko eine zweite Person)")}</span>
            <div class="chips">
                {Step::ALL.into_iter().map(|step| view! {
                    <label class="check small"><input type="checkbox" prop:checked=move || chain.get().contains(&step)
                        on:change=move |ev| chain.update(|list| if event_target_checked(&ev) { list.push(step) } else { list.retain(|s| *s != step) })/>{t(step.label())}</label>
                }).collect_view()}
            </div>
        </div>
    }
}

fn role_form(
    st: AppState,
    role: Option<RoleView>,
    accounts: Vec<NamedId>,
    depts: Vec<String>,
    functions: Vec<String>,
    editing: RwSignal<Option<i64>>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let areas = st.areas_with(Level::Manage);
    let id = role.as_ref().map(|r| r.id);
    let name = RwSignal::new(role.as_ref().map(|r| r.name.clone()).unwrap_or_default());
    let description = RwSignal::new(role.as_ref().map(|r| r.description.clone()).unwrap_or_default());
    let area = RwSignal::new(
        role.as_ref().map(|r| r.area_id).or(areas.first().map(|a| a.id)).map(|v| v.to_string()).unwrap_or_default(),
    );
    let owner = RwSignal::new(role.as_ref().and_then(|r| r.owner_id).map(|v| v.to_string()).unwrap_or_default());
    let auto = RwSignal::new(role.as_ref().map(|r| r.auto).unwrap_or(true));
    let rule = role.as_ref().map(|r| r.rule.clone()).unwrap_or_default();
    let dept = RwSignal::new(rule.depts.join(", "));
    let function = RwSignal::new(rule.functions.join(", "));
    let location = RwSignal::new(rule.locations.join(", "));
    let cost_center = RwSignal::new(rule.cost_centers.join(", "));
    let contract = RwSignal::new(rule.contracts.join(", "));
    let kinds = RwSignal::new(rule.kinds.clone());
    let chain = RwSignal::new(role.as_ref().map(|r| r.chain.clone()).unwrap_or_default());
    let busy = RwSignal::new(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(area_id) = area.get_untracked().parse::<i64>() else {
            st.fail("Bitte einen Bereich wählen.");
            return;
        };
        let body = RoleInput {
            area_id,
            name: name.get_untracked(),
            description: description.get_untracked(),
            owner_id: owner.get_untracked().parse().ok(),
            auto: auto.get_untracked(),
            rule: RoleRule {
                depts: split_list(&dept.get_untracked()),
                functions: split_list(&function.get_untracked()),
                locations: split_list(&location.get_untracked()),
                cost_centers: split_list(&cost_center.get_untracked()),
                contracts: split_list(&contract.get_untracked()),
                kinds: kinds.get_untracked(),
            },
            chain: chain.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                None => api::post::<_, NamedId>("/api/roles", &st.csrf(), &body)
                    .await
                    .map(|_| t("Rolle angelegt.").to_string()),
                Some(id) => api::patch::<_, SyncSummary>(&format!("/api/roles/{id}"), &st.csrf(), &body)
                    .await
                    .map(|s| sync_message(&s)),
            };
            busy.set(false);
            match result {
                Ok(message) => {
                    editing.set(None);
                    st.notify(message);
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let datalist = |list_id: &'static str, values: Vec<String>| {
        view! { <datalist id=list_id>{values.into_iter().map(|v| view! { <option value=v></option> }).collect_view()}</datalist> }
    };
    view! {
        <form class="card-box form" on:submit=submit>
            <h3>{if id.is_some() { t("Rolle bearbeiten") } else { t("Neue Rolle") }}</h3>
            <div class="form-grid">
                <label class="field"><span>{t("Name")}</span>
                    <input id="role-name" required minlength="2" maxlength="80" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Bereich (gilt dort und darunter)")}</span>
                    <select id="role-area" on:change=move |ev| area.set(event_target_value(&ev)) prop:value=move || area.get()>
                        {areas.into_iter().map(|a| view! { <option value={a.id.to_string()}>{format!("{} · {}", a.name, t(a.kind.label()))}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field full"><span>{t("Beschreibung")}</span>
                    <input id="role-desc" maxlength="300" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Owner (bestätigt Inhalt und Regel)")}</span>
                    <select id="role-owner" on:change=move |ev| owner.set(event_target_value(&ev)) prop:value=move || owner.get()>
                        <option value="">{t("– ohne Owner –")}</option>
                        {accounts.into_iter().map(|a| view! { <option value={a.id.to_string()}>{a.name}</option> }).collect_view()}
                    </select>
                </label>
                <label class="check"><input id="role-auto" type="checkbox" prop:checked=move || auto.get() on:change=move |ev| auto.set(event_target_checked(&ev))/>{t("Regel: Personen automatisch zuordnen")}</label>
                <div class="field full">
                    <span class="field-label">{t("Personenarten")}</span>
                    <div class="chips">
                        {PersonKind::ALL.into_iter().map(|kind| view! {
                            <label class="check small"><input type="checkbox" disabled=move || !auto.get() prop:checked=move || kinds.get().contains(&kind)
                                on:change=move |ev| kinds.update(|list| if event_target_checked(&ev) { list.push(kind) } else { list.retain(|k| *k != kind) })/>{t(kind.label())}</label>
                        }).collect_view()}
                    </div>
                </div>
                <p class="muted full">{t("Mehrere Werte mit Komma trennen (gilt dann einer davon). Leer heißt egal. Alle ausgefüllten Merkmale müssen passen.")}</p>
                <label class="field"><span>{t("Abteilung")}</span>
                    <input id="role-dept" list="dl-depts" maxlength="400" disabled=move || !auto.get() prop:value=move || dept.get() on:input=move |ev| dept.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Funktion")}</span>
                    <input id="role-function" list="dl-functions" maxlength="400" disabled=move || !auto.get() prop:value=move || function.get() on:input=move |ev| function.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Standort")}</span>
                    <input id="role-location" maxlength="400" disabled=move || !auto.get() prop:value=move || location.get() on:input=move |ev| location.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Kostenstelle")}</span>
                    <input id="role-cost" maxlength="400" disabled=move || !auto.get() prop:value=move || cost_center.get() on:input=move |ev| cost_center.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Vertragsart")}</span>
                    <input id="role-contract" maxlength="400" disabled=move || !auto.get() prop:value=move || contract.get() on:input=move |ev| contract.set(event_target_value(&ev))/>
                </label>
                {chain_picker(chain)}
            </div>
            {datalist("dl-depts", depts)}
            {datalist("dl-functions", functions)}
            <div class="btns">
                <button class="btn pri" type="submit" disabled=move || busy.get()>{t("Speichern")}</button>
                <button class="btn" type="button" on:click=move |_| editing.set(None)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

// ---------------------------------------------------------------- Reconciliation

// ---------------------------------------------------------------- Reports

/// Key figure with label in singular (`one`, for 1) or plural (`many`).
fn kpi(one: &'static str, many: &'static str, value: u32, warn: bool) -> impl IntoView {
    view! {
        <div class={if warn && value > 0 { "kpi warn" } else { "kpi" }}>
            <b>{value}</b>
            <span>{t(if value == 1 { one } else { many })}</span>
        </div>
    }
}

fn grant_list(st: AppState, title: &'static str, rows: Vec<ReportGrant>) -> impl IntoView {
    view! {
        <section class="card-box">
            <h3>{format!("{} ({})", t(title), rows.len())}</h3>
            <div class="list">
                {rows.into_iter().map(|g| {
                    let person = g.person_id;
                    view! {
                        <div class="list-row">
                            <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(person))>{g.person_name.clone()}</button><small>{g.area_name.clone()}</small></span>
                            <span>{g.title.clone()}<small>{g.source.clone()}</small></span>
                            <span>{(!g.valid_until.is_empty()).then(|| view! { <span class="tag info">{tf!("bis {}", g.valid_until)}</span> })}</span>
                            <span class={tag_class(g.risk.tone())}>{t(g.risk.label())}</span>
                        </div>
                    }
                }).collect_view()}
            </div>
        </section>
    }
}

/// Tabs of the reports. Privacy is a page of its own but appears here in the bar too.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportTab {
    Overview,
    Reviews,
    Costs,
    Audit,
    Privacy,
}

impl ReportTab {
    fn slug(self) -> &'static str {
        match self {
            Self::Overview => "ueberblick",
            Self::Reviews => "rezertifizierung",
            Self::Costs => "kosten",
            Self::Audit => "protokoll",
            Self::Privacy => "datenschutz",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Überblick",
            Self::Reviews => "Rezertifizierung",
            Self::Costs => "Kosten",
            Self::Audit => "Protokoll",
            Self::Privacy => "Datenschutz",
        }
    }

    fn from_slug(slug: &str) -> Self {
        [Self::Reviews, Self::Costs, Self::Audit].into_iter().find(|t| t.slug() == slug).unwrap_or(Self::Overview)
    }
}

/// Header of the reports with downloads and tab bar; identical on the privacy page so that nothing jumps.
pub fn report_head(st: AppState, tab: Option<RwSignal<String>>) -> impl IntoView {
    view! {
        <header class="pg-head">
            <div>
                <h1>{t("Berichte")}</h1>
                <p class="pg-sub">{t("Nachweise für Audits nach ISO 27001 und NIS2.")}</p>
            </div>
            <div class="btns">
                <a class="btn" href="/api/reports/grants.csv" download><Icon name="arrow"/>{t("Alle Rechte als CSV")}</a>
                <a id="report-pdf" class="btn pri" href="/api/reports/pruefbericht.pdf" download><Icon name="arrow"/>{t("Prüfbericht (PDF)")}</a>
            </div>
        </header>
        {report_tabs(st, tab)}
    }
}

/// Tab bar of the reports; `tab` is `None` on the privacy page.
fn report_tabs(st: AppState, tab: Option<RwSignal<String>>) -> impl IntoView {
    let mut tabs = vec![ReportTab::Overview, ReportTab::Reviews, ReportTab::Costs];
    if has_duty(st, Duty::Audit) {
        tabs.push(ReportTab::Audit);
    }
    if has_duty(st, Duty::Privacy) {
        tabs.push(ReportTab::Privacy);
    }
    let active = move || match tab {
        Some(tab) => ReportTab::from_slug(&tab.get()),
        None => ReportTab::Privacy,
    };
    view! {
        <div class="pp-tabs" role="tablist" aria-label={t("Berichte")}>
            {tabs.into_iter().map(|item| {
                let id = if item == ReportTab::Privacy { "go-privacy".to_string() } else { format!("report-tab-{}", item.slug()) };
                view! {
                    <button role="tab" id=id class=move || if active() == item { "pp-tab on" } else { "pp-tab" }
                        aria-selected=move || (active() == item).to_string()
                        on:click=move |_| match (item, tab) {
                            (ReportTab::Privacy, _) => st.go(Page::Privacy),
                            (_, Some(tab)) => tab.set(item.slug().to_string()),
                            (_, None) => {
                                st.go(Page::Reports);
                                st.set_param("teil", item.slug(), ReportTab::Overview.slug());
                            }
                        }>
                        {t(item.label())}
                    </button>
                }
            }).collect_view()}
        </div>
    }
}

#[component]
pub fn ReportsPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<ReportData>);
    let version = RwSignal::new(0u32);
    fetch(st, || "/api/reports".to_string(), version, data);
    let refresh = move || version.update(|v| *v += 1);
    let tab = RwSignal::new(ReportTab::Overview.slug().to_string());
    st.bind_params(&[("teil", tab)]);
    view! {
        <div class="pg">
            {report_head(st, Some(tab))}
            {move || match (ReportTab::from_slug(&tab.get()), data.get()) {
                (ReportTab::Audit, _) => view! { <AuditView/> }.into_any(),
                (_, None) => loading(),
                (ReportTab::Reviews, Some(r)) => reviews_section(st, r.reviews, refresh).into_any(),
                (ReportTab::Costs, Some(r)) => costs_view(r.costs).into_any(),
                (_, Some(r)) => overview(st, r).into_any(),
            }}
        </div>
    }
}

/// Overview: key figures, then only what needs attention; everything unremarkable is collected in one card.
fn overview(st: AppState, r: ReportData) -> impl IntoView {
    let mut fine: Vec<&'static str> = Vec::new();
    let sod = (!r.sod.is_empty()).then(|| view! {
        <section class="card-box">
            <h3>{tf!("Funktionstrennung ({})", r.sod.len())}</h3>
            <div class="list">
                {r.sod.clone().into_iter().map(|f| {
                    let person = f.person_id;
                    view! {
                        <div class="list-row">
                            <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(person))>{f.person_name.clone()}</button><small>{f.area_name.clone()}</small></span>
                            <span>{f.a.clone()}<small>{tf!("und {}", f.b)}</small></span>
                            <span class="warn-text">{f.reason.clone()}</span>
                            <span class="tag bad">{t("Verstoß")}</span>
                        </div>
                    }
                }).collect_view()}
            </div>
        </section>
    });
    if r.sod.is_empty() {
        fine.push("Keine Person hat zwei unvereinbare Rechte.");
    }
    let expiring = (!r.expiring.is_empty()).then(|| grant_list(st, "Läuft in 30 Tagen ab", r.expiring.clone()));
    if r.expiring.is_empty() {
        fine.push("In den nächsten 30 Tagen läuft nichts ab.");
    }
    let stale = (!r.stale_roles.is_empty()).then(|| view! {
        <section class="card-box">
            <h3>{tf!("Rollen ohne aktuelle Bestätigung ({})", r.stale_roles.len())}</h3>
            <div class="list">
                {r.stale_roles.clone().into_iter().map(|role| view! {
                    <div class="list-row">
                        <span><button class="linkbtn" on:click=move |_| st.go(Page::Roles)>{role.name.clone()}</button></span>
                        <span class="muted">{if role.owner_name.is_empty() { t("ohne Owner").to_string() } else { role.owner_name.clone() }}</span>
                        <span>{if role.recertified.is_empty() { t("nie bestätigt").to_string() } else { tf!("zuletzt {}", role.recertified) }}</span>
                    </div>
                }).collect_view()}
            </div>
        </section>
    });
    if r.stale_roles.is_empty() {
        fine.push("Alle Rollen sind im letzten Jahr bestätigt worden.");
    }
    let high = (!r.high_risk.is_empty()).then(|| grant_list(st, "Rechte mit hohem Risiko", r.high_risk.clone()));
    if r.high_risk.is_empty() {
        fine.push("Keine Rechte mit hohem Risiko vergeben.");
    }
    view! {
        <div class="kpis">
            {kpi("aktive Person", "aktive Personen", r.persons, false)}
            {kpi("vergebenes Recht", "vergebene Rechte", r.grants, false)}
            {kpi("Rolle in deinen Bereichen", "Rollen in deinen Bereichen", r.roles, false)}
            {kpi("direkt und unbefristet", "direkt und unbefristet", r.direct_unlimited, true)}
            {kpi("Verstoß Funktionstrennung", "Verstöße Funktionstrennung", r.sod.len() as u32, true)}
            {kpi("Rolle ohne Rezertifizierung", "Rollen ohne Rezertifizierung", r.stale_roles.len() as u32, true)}
        </div>
        <div class="report-grid">
            {sod}
            {expiring}
            {stale}
            {high}
        </div>
        {(!fine.is_empty()).then(|| view! {
            <section class="card-box report-fine">
                <h3>{t("In Ordnung")}</h3>
                <ul class="fine-list">
                    {fine.into_iter().map(|text| view! { <li><Icon name="check"/>{t(text)}</li> }).collect_view()}
                </ul>
            </section>
        })}
    }
}

fn reviews_section(
    st: AppState,
    reviews: Vec<model::dto::ReviewSummary>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let areas = st.areas_with(Level::Manage);
    let can_start = !areas.is_empty();
    let starting = RwSignal::new(false);
    let area = RwSignal::new(areas.first().map(|a| a.id.to_string()).unwrap_or_default());
    let title = RwSignal::new(String::new());
    let due = RwSignal::new(String::new());
    let reviewer = RwSignal::new("area".to_string());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(area_id) = area.get_untracked().parse::<i64>() else { return };
        let body = NewReview {
            area_id,
            title: title.get_untracked(),
            due_date: due.get_untracked(),
            reviewer: ReviewerMode::parse(&reviewer.get_untracked()),
        };
        spawn_local(async move {
            match api::post::<_, NamedId>("/api/reviews", &st.csrf(), &body).await {
                Ok(review) => {
                    starting.set(false);
                    st.notify("Rezertifizierung gestartet.");
                    refresh();
                    st.go(Page::Review(review.id));
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box">
            <div class="group-head">
                <div>
                    <h3>{t("Rezertifizierungen")}</h3>
                    <p class="muted">{t("Direkt vergebene Rechte und von Hand zugeordnete Rollen werden regelmäßig bestätigt oder entzogen. Rechte aus Regeln prüft der Owner über die Rolle.")}</p>
                </div>
                {can_start.then(|| view! { <button class="btn sm pri" on:click=move |_| starting.update(|s| *s = !*s)><Icon name="plus"/>{t("Starten")}</button> })}
            </div>
            {move || starting.get().then(|| view! {
                <form class="grant-form" on:submit=submit>
                    <select aria-label={t("Bereich")} on:change=move |ev| area.set(event_target_value(&ev)) prop:value=move || area.get()>
                        {areas.clone().into_iter().map(|a| view! { <option value={a.id.to_string()}>{format!("{} · {}", a.name, t(a.kind.label()))}</option> }).collect_view()}
                    </select>
                    <input class="note-input wide" required minlength="3" maxlength="120" placeholder={t("Titel, z. B. Q1 2027")} aria-label={t("Titel")}
                        prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev))/>
                    <input class="note-input" type="date" required aria-label={t("Fällig am")} prop:value=move || due.get() on:input=move |ev| due.set(event_target_value(&ev))/>
                    <select aria-label={t("Wer prüft")} on:change=move |ev| reviewer.set(event_target_value(&ev)) prop:value=move || reviewer.get()>
                        {ReviewerMode::ALL.into_iter().map(|m| view! { <option value={m.slug()}>{tf!("prüft: {}", t(m.label()))}</option> }).collect_view()}
                    </select>
                    <button class="btn sm pri" type="submit">{t("Starten")}</button>
                </form>
            })}
            {if reviews.is_empty() {
                view! { <p class="muted">{t("Noch keine Rezertifizierung. Mit „Starten“ prüfst du einmalig einen Bereich, mit einem Zeitplan regelmäßig.")}</p> }.into_any()
            } else {
                view! {
                    <div class="list">
                        {reviews.into_iter().map(|r| {
                            let id = r.id;
                            let state = if r.closed {
                                ("tag neutral", t("abgeschlossen").to_string())
                            } else if r.overdue {
                                ("tag bad", tf!("überfällig seit {}", r.due))
                            } else {
                                ("tag info", tf!("fällig {}", r.due))
                            };
                            let extra = match (r.reviewer, r.schedule.is_empty()) {
                                (ReviewerMode::Area, true) => String::new(),
                                (mode, true) => tf!(", prüft {}", t(mode.label())),
                                (mode, false) => tf!(", {}, prüft {}", r.schedule, t(mode.label())),
                            };
                            view! {
                                <div class={if r.closed { "list-row off" } else { "list-row" }}>
                                    <span><button class="linkbtn" on:click=move |_| st.go(Page::Review(id))>{r.title.clone()}</button><small>{tf!("{}, gestartet {} von {}{}", r.area_name, r.created, r.created_by, extra)}</small></span>
                                    <span><progress class="bar" max={r.total.max(1).to_string()} value={r.decided.to_string()}></progress><small>{tf!("{} von {} entschieden, {} entzogen", r.decided, r.total, r.revoked)}</small></span>
                                    <span class=state.0>{state.1}</span>
                                    <button class="btn sm" on:click=move |_| st.go(Page::Review(id))>{t("Öffnen")}</button>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
                .into_any()
            }}
            <Schedules/>
        </section>
    }
}

/// Recurring recertification: schedules per area.
#[component]
fn Schedules() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Vec<ScheduleView>>);
    let version = RwSignal::new(0u32);
    fetch(st, || "/api/review-schedules".to_string(), version, data);
    let refresh = move || version.update(|v| *v += 1);
    let areas = st.areas_with(Level::Manage);
    let adding = RwSignal::new(false);
    let area = RwSignal::new(areas.first().map(|a| a.id.to_string()).unwrap_or_default());
    let title = RwSignal::new(String::new());
    let every = RwSignal::new("6".to_string());
    let next = RwSignal::new(String::new());
    let days = RwSignal::new("21".to_string());
    let reviewer = RwSignal::new("manager".to_string());
    let body = move |active: bool| -> Option<ScheduleInput> {
        Some(ScheduleInput {
            area_id: area.get_untracked().parse().ok()?,
            title: title.get_untracked(),
            every_months: every.get_untracked().parse().ok()?,
            next_start: next.get_untracked(),
            days: days.get_untracked().parse().ok()?,
            reviewer: ReviewerMode::parse(&reviewer.get_untracked()),
            active,
        })
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(body) = body(true) else { return };
        spawn_local(async move {
            match api::post::<_, NamedId>("/api/review-schedules", &st.csrf(), &body).await {
                Ok(_) => {
                    adding.set(false);
                    st.notify("Zeitplan angelegt.");
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let every_text = |m: u32| match m {
        3 => t("vierteljährlich"),
        6 => t("halbjährlich"),
        _ => t("jährlich"),
    };
    view! {
        <div class="group-head">
            <div>
                <h3>{t("Zeitpläne")}</h3>
                <p class="muted">{t("Startet die Rezertifizierung automatisch, weist Prüfende zu und erinnert eine Woche und drei Tage vor der Frist.")}</p>
            </div>
            {(!areas.is_empty()).then(|| view! { <button id="schedule-add" class="btn sm" on:click=move |_| adding.update(|a| *a = !*a)><Icon name="plus"/>{t("Zeitplan")}</button> })}
        </div>
        {move || adding.get().then(|| view! {
            <form class="grant-form" on:submit=submit>
                <select aria-label={t("Bereich")} on:change=move |ev| area.set(event_target_value(&ev)) prop:value=move || area.get()>
                    {areas.clone().into_iter().map(|a| view! { <option value={a.id.to_string()}>{a.name}</option> }).collect_view()}
                </select>
                <input id="schedule-title" class="note-input wide" required minlength="3" maxlength="100" placeholder={t("Titel")} aria-label={t("Titel")}
                    prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev))/>
                <select aria-label={t("Wie oft")} on:change=move |ev| every.set(event_target_value(&ev)) prop:value=move || every.get()>
                    <option value="3">{t("vierteljährlich")}</option>
                    <option value="6">{t("halbjährlich")}</option>
                    <option value="12">{t("jährlich")}</option>
                </select>
                <input id="schedule-next" class="note-input" type="date" required aria-label={t("Nächster Start")} prop:value=move || next.get() on:input=move |ev| next.set(event_target_value(&ev))/>
                <input class="note-input" type="number" min="7" max="90" aria-label={t("Frist in Tagen")} prop:value=move || days.get() on:input=move |ev| days.set(event_target_value(&ev))/>
                <select aria-label={t("Wer prüft")} on:change=move |ev| reviewer.set(event_target_value(&ev)) prop:value=move || reviewer.get()>
                    {ReviewerMode::ALL.into_iter().map(|m| view! { <option value={m.slug()}>{tf!("prüft: {}", t(m.label()))}</option> }).collect_view()}
                </select>
                <button class="btn sm pri" type="submit">{t("Anlegen")}</button>
            </form>
        })}
        {move || data.get().map(|list| {
            if list.is_empty() {
                view! { <p class="muted">{t("Noch kein Zeitplan.")}</p> }.into_any()
            } else {
                view! {
                    <div class="list">
                        {list.into_iter().map(|s| {
                            let id = s.id;
                            let input = ScheduleInput {
                                area_id: s.area_id,
                                title: s.title.clone(),
                                every_months: s.every_months,
                                next_start: s.next_start.clone(),
                                days: s.days,
                                reviewer: s.reviewer,
                                active: !s.active,
                            };
                            let toggle = move || {
                                let input = input.clone();
                                spawn_local(async move {
                                    match api::patch_unit(&format!("/api/review-schedules/{id}"), &st.csrf(), &input).await {
                                        Ok(()) => refresh(),
                                        Err(err) => st.handle(err),
                                    }
                                });
                            };
                            let remove = move || {
                                spawn_local(async move {
                                    match api::delete_unit(&format!("/api/review-schedules/{id}"), &st.csrf()).await {
                                        Ok(()) => refresh(),
                                        Err(err) => st.handle(err),
                                    }
                                });
                            };
                            view! {
                                <div class={if s.active { "list-row" } else { "list-row off" }}>
                                    <span><b>{s.title.clone()}</b><small>{tf!("{}, angelegt von {}", s.area_name, s.created_by)}</small></span>
                                    <span>{tf!("{}, {} Tage Frist", every_text(s.every_months), s.days)}<small>{tf!("prüft {}", t(s.reviewer.label()))}</small></span>
                                    <span class={if s.active { "tag info" } else { "tag neutral" }}>{if s.active { tf!("nächster Start {}", crate::pages::german_date(&s.next_start)) } else { t("pausiert").to_string() }}</span>
                                    {if s.can_manage {
                                        view! {
                                            <ActionMenu items=vec![
                                                MenuItem::new(
                                                    if s.active { t("Pausieren") } else { t("Fortsetzen") },
                                                    if s.active { t("Keine neuen Rezertifizierungen starten") } else { t("Wieder planmäßig starten") },
                                                    toggle,
                                                ),
                                                MenuItem::new("Löschen", "Zeitplan entfernen; laufende Rezertifizierungen bleiben", remove).danger(),
                                            ]/>
                                        }
                                        .into_any()
                                    } else {
                                        view! { <span></span> }.into_any()
                                    }}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
                .into_any()
            }
        })}
    }
}

#[component]
pub fn ReviewPage(id: i64) -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<ReviewDetail>);
    let version = RwSignal::new(0u32);
    let scope = RwSignal::new("offen".to_string());
    let picked = RwSignal::new(Vec::<i64>::new());
    let busy = RwSignal::new(false);
    fetch(st, move || format!("/api/reviews/{id}"), version, data);
    let refresh = move || version.update(|v| *v += 1);
    let close = move |_| {
        spawn_local(async move {
            match api::post_unit(&format!("/api/reviews/{id}/close"), &st.csrf(), &()).await {
                Ok(()) => {
                    st.notify("Rezertifizierung abgeschlossen.");
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let shown = move || -> Vec<ReviewItemView> {
        data.get()
            .map(|d| d.items)
            .unwrap_or_default()
            .into_iter()
            .filter(|i| match scope.get().as_str() {
                "alle" => true,
                "entziehen" => i.keep.is_none() && i.advice == Some(false),
                _ => i.keep.is_none(),
            })
            .collect()
    };
    // What has a recommendation and what this account may decide can be selected.
    let markable = move || -> Vec<i64> {
        shown().into_iter().filter(|i| i.can_decide && i.advice.is_some()).map(|i| i.id).collect()
    };
    let apply = move |_| {
        let body = ReviewBulk { items: picked.get_untracked() };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, ReviewBulkResult>(&format!("/api/reviews/{id}/advice"), &st.csrf(), &body).await {
                Ok(r) => {
                    let mut text = tf!("Empfehlungen übernommen: {} behalten, {} entzogen.", r.kept, r.revoked);
                    if r.skipped > 0 {
                        text.push_str(&tf!(" {} übersprungen.", r.skipped));
                    }
                    st.notify(text);
                    picked.set(Vec::new());
                    refresh();
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    let table = move || {
        let mut out = Table::new(&[
            t("Person"),
            t("Bereich"),
            t("Recht oder Rolle"),
            t("Herkunft"),
            t("Risiko"),
            t("Empfehlung"),
            t("Grund"),
            t("Prüft"),
            t("Entscheidung"),
            t("Entschieden von"),
            t("Notiz"),
        ]);
        for i in shown() {
            let advice = match i.advice {
                Some(true) => t("behalten"),
                Some(false) => t("entziehen"),
                None => "",
            };
            let decision = match i.keep {
                Some(true) => t("behalten"),
                Some(false) => t("entzogen"),
                None => t("offen"),
            };
            out.row(vec![
                i.person_name,
                i.area_name,
                i.what,
                i.source,
                t(i.risk.label()).into(),
                advice.into(),
                crate::i18n::tr(&i.advice_text),
                i.reviewer_name,
                decision.into(),
                i.decided_by,
                i.note,
            ]);
        }
        out
    };
    view! {
        <div class="pp">
            <button class="pp-back" on:click=move |_| st.go(Page::Reports)><Icon name="arrowleft"/>{t("Berichte")}</button>
            {move || match data.get() {
                None => loading(),
                Some(detail) => {
                    let r = detail.review.clone();
                    let kept = r.decided.saturating_sub(r.revoked);
                    let open = r.total.saturating_sub(r.decided);
                    let forwarded = detail.items.iter().filter(|i| i.keep.is_none() && !i.forwarded_by.is_empty()).count();
                    let percent = (r.decided * 100).checked_div(r.total).unwrap_or(100);
                    let seg = move |value: &'static str, label: &'static str| view! {
                        <button class=move || if scope.get() == value { "seg-btn on" } else { "seg-btn" } on:click=move |_| { scope.set(value.into()); picked.set(Vec::new()); }>{label}</button>
                    };
                    view! {
                        <header class="pg-head">
                            <div>
                                <h1>{r.title.clone()}</h1>
                                <p class="pg-sub">{tf!("{}, fällig {}, gestartet {} von {}, {} von {} entschieden, {} entzogen", r.area_name, r.due, r.created, r.created_by, r.decided, r.total, r.revoked)}</p>
                            </div>
                            <div class="btns">
                                <div class="seg" role="group" aria-label={t("Filter")}>
                                    {seg("offen", t("Offen"))}
                                    {seg("entziehen", t("Entziehen empfohlen"))}
                                    {seg("alle", t("Alle"))}
                                </div>
                                <ExportMenu list="Rezertifizierung" table=move |_| table()/>
                                {r.can_manage.then(|| view! { <button class="btn" on:click=close>{t("Abschließen")}</button> })}
                            </div>
                        </header>
                        <div id="review-progress" class="review-progress">
                            <progress class="bar wide" max={r.total.max(1).to_string()} value={r.decided.to_string()} aria-label={t("Fortschritt der Rezertifizierung")}></progress>
                            <span><b>{tf!("{} %", percent)}</b>" "{tf!("{} behalten, {} entzogen, {} offen", kept, r.revoked, open)}{(forwarded > 0).then(|| tf!(", {} weitergegeben", forwarded))}</span>
                        </div>
                        {r.closed.then(|| view! { <p class="banner"><Icon name="lock"/>{t("Abgeschlossen. Entscheidungen sind nicht mehr möglich.")}</p> })}
                        {move || {
                            let all = markable();
                            (!all.is_empty()).then(|| {
                                let all2 = all.clone();
                                let count = all.len();
                                view! {
                                    <div class="bulk-bar" role="region" aria-label={t("Empfehlungen")}>
                                        <label class="check"><input id="review-all" type="checkbox"
                                            prop:checked=move || { let p = picked.get(); !all.is_empty() && all.iter().all(|i| p.contains(i)) }
                                            on:change=move |ev| picked.set(if event_target_checked(&ev) { all2.clone() } else { Vec::new() })/>
                                            {tf!("Alle mit Empfehlung markieren ({})", count)}</label>
                                        <button id="review-advice" class="btn sm pri" disabled=move || busy.get() || picked.with(|p| p.is_empty()) on:click=apply>
                                            <Icon name="check"/>{move || tf!("Empfehlungen übernehmen ({})", picked.with(|p| p.len()))}
                                        </button>
                                        <small class="muted">{t("Grundlage ist die Nutzung im Zielsystem aus dem Abgleich.")}</small>
                                    </div>
                                }
                            })
                        }}
                        {move || {
                            let items = shown();
                            if items.is_empty() {
                                return view! { <p class="pg-empty">{if scope.get() == "alle" { t("Keine Einträge.") } else { t("Alles entschieden.") }}</p> }.into_any();
                            }
                            view! { <div class="list review-list">{items.into_iter().map(|item| review_row(st, id, item, picked, version)).collect_view()}</div> }.into_any()
                        }}
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

/// One entry: recommendation, note and keep, revoke or 'don't know'.
fn review_row(
    st: AppState,
    review: i64,
    item: ReviewItemView,
    picked: RwSignal<Vec<i64>>,
    version: RwSignal<u32>,
) -> impl IntoView {
    let item_id = item.id;
    let person = item.person_id;
    let note = RwSignal::new(String::new());
    let passing = RwSignal::new(false);
    let decide = move |keep: bool| {
        let body = ReviewDecision { keep, note: note.get_untracked() };
        spawn_local(async move {
            match api::post_unit(&format!("/api/reviews/{review}/items/{item_id}"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify(if keep { t("Behalten.") } else { t("Entzogen und protokolliert.") });
                    picked.update(|p| p.retain(|x| *x != item_id));
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let markable = item.can_decide && item.advice.is_some();
    let name = item.person_name.clone();
    let what = item.what.clone();
    let advice = item.advice.map(|keep| {
        let class = if keep { "tag ok" } else { "tag warn" };
        let text = if keep { t("Empfehlung: behalten") } else { t("Empfehlung: entziehen") };
        view! { <span class=class>{text}</span> }
    });
    view! {
        <div class="list-row">
            <span class="review-who">
                {markable.then(|| view! {
                    <input type="checkbox" class="review-pick" aria-label=tf!("{} bei {} markieren", what, name) prop:checked=move || picked.with(|p| p.contains(&item_id))
                        on:change=move |ev| { let on = event_target_checked(&ev); picked.update(|p| { p.retain(|x| *x != item_id); if on { p.push(item_id); } }); }/>
                })}
                <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(person))>{item.person_name.clone()}</button><small>{item.area_name.clone()}</small></span>
            </span>
            <span>
                {item.what.clone()}
                <small>{item.source.clone()}</small>
                {(!item.reviewer_name.is_empty()).then(|| view! { <small>{tf!("prüft {}", item.reviewer_name)}</small> })}
                {(!item.forwarded_by.is_empty() && item.keep.is_none()).then(|| view! { <small class="warn-text">{tf!("weitergegeben von {}", item.forwarded_by)}{(!item.forward_note.is_empty()).then(|| format!(": {}", item.forward_note))}</small> })}
            </span>
            <span class="review-advice">
                <span class={tag_class(item.risk.tone())}>{tf!("Risiko {}", t(item.risk.label()))}</span>
                {advice}
                {(!item.advice_text.is_empty()).then(|| view! { <small class="muted">{crate::i18n::tr(&item.advice_text)}</small> })}
            </span>
            {match item.keep {
                Some(keep) => view! {
                    <span>
                        <span class={if keep { "tag ok" } else { "tag bad" }}>{if keep { t("behalten") } else { t("entzogen") }}</span>
                        <small>{if item.note.is_empty() { item.decided_by.clone() } else { format!("{}, {}", item.decided_by, item.note) }}</small>
                    </span>
                }
                .into_any(),
                None if item.can_decide => view! {
                    <span class="btns">
                        <input class="note-input" maxlength="300" placeholder={t("Notiz (beim Entziehen Pflicht)")} aria-label={t("Notiz")}
                            prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                        <button class="btn sm" on:click=move |_| decide(true)>{t("Behalten")}</button>
                        <button class="btn sm danger" on:click=move |_| decide(false)>{t("Entziehen")}</button>
                        {item.can_forward.then(|| view! { <button class="btn sm review-unsure" aria-expanded=move || passing.get().to_string() on:click=move |_| passing.update(|p| *p = !*p)>{t("Weiß nicht")}</button> })}
                    </span>
                }
                .into_any(),
                None => view! { <span class="tag neutral">{t("offen")}</span> }.into_any(),
            }}
            {move || passing.get().then(|| view! { <ForwardForm review=review item=item_id version=version passing=passing/> })}
        </div>
    }
}

/// 'Don't know': pass on to owner, managers or 'manage' in the area.
#[component]
fn ForwardForm(review: i64, item: i64, version: RwSignal<u32>, passing: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let options = RwSignal::new(None::<ForwardOptions>);
    let account = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    spawn_local(async move {
        match api::get::<ForwardOptions>(&format!("/api/reviews/{review}/items/{item}/forward")).await {
            Ok(o) => {
                options.try_set(Some(o));
            }
            Err(err) => st.handle(err),
        }
    });
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = ReviewForward { account_id: account.get_untracked().parse().ok(), note: note.get_untracked() };
        spawn_local(async move {
            match api::post_unit(&format!("/api/reviews/{review}/items/{item}/forward"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Weitergegeben.");
                    passing.try_set(false);
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <form class="grant-form forward-form" on:submit=send>
            {move || options.get().map(|o| if o.options.is_empty() {
                view! { <span class="muted">{t("Es gibt niemanden sonst, der diesen Eintrag prüfen kann. Bitte entscheiden.")}</span> }.into_any()
            } else {
                view! {
                    <select aria-label={t("An wen")} on:change=move |ev| account.set(event_target_value(&ev))>
                        <option value="">{tf!("automatisch: {}", o.next)}</option>
                        {o.options.into_iter().map(|x| view! { <option value={x.id.to_string()}>{format!("{} · {}", x.name, crate::i18n::tr(&x.role))}</option> }).collect_view()}
                    </select>
                    <input class="note-input wide" maxlength="300" placeholder={t("Was ist unklar? (freiwillig)")} aria-label={t("Notiz")}
                        prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                    <button class="btn sm pri" type="submit">{t("Weitergeben")}</button>
                }.into_any()
            })}
            <button class="btn sm" type="button" on:click=move |_| passing.set(false)>{t("Abbrechen")}</button>
        </form>
    }
}

// ---------------------------------------------------------------- Suggestions

/// Rights that almost everyone in a department has directly: create as a role or add to the role.
#[component]
fn Suggestions(refresh: RwSignal<u32>) -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Vec<RoleSuggestion>>);
    let version = RwSignal::new(0u32);
    fetch(st, || "/api/roles/suggestions".to_string(), version, data);
    let apply = move |suggestion: RoleSuggestion| {
        spawn_local(async move {
            let role_id = match &suggestion.role {
                Some(role) => role.id,
                None => {
                    let body = RoleInput {
                        area_id: suggestion.area_id,
                        name: format!("{} {}", suggestion.dept, suggestion.area_name),
                        description: t("Aus einem Vorschlag angelegt").into(),
                        owner_id: None,
                        auto: true,
                        rule: RoleRule { depts: vec![suggestion.dept.clone()], ..RoleRule::default() },
                        chain: Vec::new(),
                    };
                    match api::post::<_, NamedId>("/api/roles", &st.csrf(), &body).await {
                        Ok(role) => role.id,
                        Err(err) => return st.handle(err),
                    }
                }
            };
            for item in &suggestion.items {
                if let Err(err) = api::post::<_, SyncSummary>(
                    &format!("/api/roles/{role_id}/items"),
                    &st.csrf(),
                    &RoleItemInput { catalog_id: item.catalog_id },
                )
                .await
                {
                    return st.handle(err);
                }
            }
            st.notify(
                "Übernommen. Die direkten Vergaben bleiben bestehen; bei der nächsten Rezertifizierung entziehen.",
            );
            refresh.update(|v| *v += 1);
            version.update(|v| *v += 1);
        });
    };
    view! {
        {move || data.get().filter(|list| !list.is_empty()).map(|list| view! {
            <section class="card-box suggest">
                <h3>{t("Vorschläge")}</h3>
                <p class="muted">{t("Rechte, die in einer Abteilung mindestens 60 % der Personen direkt haben. Als Rolle gepflegt, kommen sie bei neuen Personen automatisch.")}</p>
                <div class="list">
                    {list.into_iter().map(|suggestion| {
                        let label = match &suggestion.role { Some(role) => tf!("In {} aufnehmen", role.name), None => t("Als Rolle anlegen").to_string() };
                        let items = suggestion.items.iter().map(|i| format!("{} ({} %)", i.title, i.share)).collect::<Vec<_>>().join(", ");
                        let stored = suggestion.clone();
                        view! {
                            <div class="list-row">
                                <span><b>{tf!("Abteilung {}", suggestion.dept)}</b><small>{tf!("{}, {} Personen", suggestion.area_name, suggestion.persons)}</small></span>
                                <span>{items}</span>
                                <span></span>
                                <button class="btn sm pri" on:click=move |_| apply(stored.clone())>{label}</button>
                            </div>
                        }
                    }).collect_view()}
                </div>
            </section>
        })}
    }
}

/// Costs of the rights per month: per area and per right (only if costs are stored in the catalogue).
fn costs_view(costs: Option<model::dto::CostReport>) -> impl IntoView {
    let euro = |v: f64| format!("{} €", crate::admin::money_input(v));
    match costs {
        None => view! {
            <section class="card-box">
                <h3>{t("Kosten")}</h3>
                <p class="muted">{t("Noch keine Kosten hinterlegt. Unter Verwaltung → Rechtekatalog lassen sich je Recht Kosten je Monat eintragen (z. B. Lizenzen); hier steht dann die Summe je Bereich.")}</p>
            </section>
        }
        .into_any(),
        Some(c) => view! {
            <section id="costs" class="card-box">
                <div class="row-head">
                    <h3>{t("Kosten je Monat")}</h3>
                    <b class="cost-total">{euro(c.total)}</b>
                </div>
                <p class="muted">{t("Aus den Kosten im Rechtekatalog: je aktiver Person und Recht einmal gezählt, egal ob direkt oder über eine Rolle.")}</p>
                <div class="sections-2">
                    <div>
                        <h4 class="sub-h">{t("Je Bereich")}</h4>
                        <div class="list">
                            {c.by_area.into_iter().map(|l| view! {
                                <div class="list-row"><span><b>{l.name}</b></span><span class="muted">{if l.count == 1 { t("1 Vergabe").to_string() } else { tf!("{} Vergaben", l.count) }}</span><span></span><span class="mono">{euro(l.monthly)}</span></div>
                            }).collect_view()}
                        </div>
                    </div>
                    <div>
                        <h4 class="sub-h">{t("Je Recht")}</h4>
                        <div class="list">
                            {c.by_item.into_iter().map(|l| view! {
                                <div class="list-row"><span><b>{l.name}</b></span><span class="muted">{if l.count == 1 { t("1 Person").to_string() } else { tf!("{} Personen", l.count) }}</span><span></span><span class="mono">{euro(l.monthly)}</span></div>
                            }).collect_view()}
                        </div>
                    </div>
                </div>
            </section>
        }
        .into_any(),
    }
}
