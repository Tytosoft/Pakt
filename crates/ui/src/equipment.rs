//! Devices and checklists: checklists for joining and exit, plus keys, access cards and devices (who has
//! what, issue, take back, report lost). Also the section in the "Accounts and devices" tab on the person
//! page.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    AssetInput, AssetIssueInput, AssetIssueView, AssetKind, AssetReturnInput, AssetView, AssetsPage, ChecklistAction,
    ChecklistItemView, ChecklistsPage, Status,
};

use crate::api;
use crate::filters::{Filter, FilterBar, Search, all_and};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views};
use crate::pages::loading;
use crate::state::{AppState, Page, use_app};
use crate::widgets::{ActionMenu, Icon, MenuItem};

fn kind_icon(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Key => "key",
        AssetKind::Card => "lock",
        AssetKind::Device => "clipboard",
        AssetKind::Other => "folder",
    }
}

fn act_item(st: AppState, id: i64, done: bool, lost: bool, note: String, ok: &'static str) {
    spawn_local(async move {
        match api::post_unit(&format!("/api/checklists/{id}"), &st.csrf(), &ChecklistAction { done, lost, note }).await
        {
            Ok(()) => {
                st.notify(ok);
                st.reload();
            }
            Err(err) => st.handle(err),
        }
    });
}

/// A checklist item that can be ticked off; returns can also be reported as lost.
pub fn checklist_row(st: AppState, item: ChecklistItemView, show_person: bool) -> impl IntoView {
    let id = item.id;
    let lost_open = RwSignal::new(false);
    let note = RwSignal::new(String::new());
    let kind = if item.kind == "join" { t("Eintritt") } else { t("Austritt") };
    let due = if item.due.is_empty() { kind.to_string() } else { tf!("{}, fällig {}", kind, item.due) };
    let person = item.person_id;
    let exit_file = item.leave_person.filter(|_| show_person);
    view! {
        <div class={if item.done { "list-row check-row off" } else { "list-row check-row" }}>
            <span>
                <b>{item.title.clone()}</b>
                <small>{if item.hint.is_empty() { due.clone() } else { format!("{due}, {}", item.hint) }}</small>
            </span>
            <span>
                {if show_person {
                    match person {
                        Some(pid) => view! { <button class="linkbtn" on:click=move |_| st.go(Page::Person(pid))>{item.person_name.clone()}</button> }.into_any(),
                        None => view! { <b>{item.person_name.clone()}</b> }.into_any(),
                    }
                } else {
                    ().into_any()
                }}
                <small>{if show_person { item.person_info.clone() } else { String::new() }}</small>
                <small>{if item.group_name.is_empty() { t("ohne zuständige Gruppe").to_string() } else { tf!("zuständig: {}", item.group_name) }}</small>
                {exit_file.map(|id| view! { <button class="linkbtn ob-link" on:click=move |_| st.go(Page::Offboarding(id))>{t("Austrittsakte")}</button> })}
            </span>
            <span>
                {if item.done {
                    view! { <span class="tag ok">{tf!("erledigt {}", item.done_at)}</span><small>{if item.note.is_empty() { item.done_by.clone() } else { format!("{}, {}", item.done_by, item.note) }}</small> }.into_any()
                } else if item.overdue {
                    view! { <span class="tag bad">{t("überfällig")}</span> }.into_any()
                } else {
                    view! { <span class="tag neutral">{t("offen")}</span> }.into_any()
                }}
            </span>
            {match (item.can_act, item.done, item.is_return) {
                (true, false, false) => view! {
                    <button class="btn sm pri" on:click=move |_| act_item(st, id, true, false, String::new(), "Erledigt.")><Icon name="check"/>{t("Erledigt")}</button>
                }.into_any(),
                (true, false, true) => view! {
                    <ActionMenu label={t("Rückgabe")} items=vec![
                        MenuItem::new("Zurückgenommen", "Die Sache ist wieder da und kann neu ausgegeben werden", move || act_item(st, id, true, false, String::new(), "Zurückgenommen.")),
                        MenuItem::new("Verloren melden", "Nicht zurückgekommen; kurz notieren, was passiert ist", move || lost_open.set(true)).danger(),
                    ]/>
                }.into_any(),
                (true, true, false) => view! {
                    <button class="linkbtn small" on:click=move |_| act_item(st, id, false, false, String::new(), "Wieder geöffnet.")>{t("wieder öffnen")}</button>
                }.into_any(),
                _ => view! { <span></span> }.into_any(),
            }}
            <Show when=move || lost_open.get()>
                <form class="add-row lost-form" on:submit=move |ev| {
                    ev.prevent_default();
                    act_item(st, id, true, true, note.get_untracked(), "Als verloren gemeldet.");
                    lost_open.set(false);
                }>
                    <input class="note-input wide" required minlength="3" maxlength="300" placeholder={t("Was ist passiert?")} aria-label={t("Notiz zum Verlust")}
                        prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                    <button class="btn sm danger" type="submit">{t("Verloren melden")}</button>
                    <button class="btn sm" type="button" on:click=move |_| lost_open.set(false)>{t("Abbrechen")}</button>
                </form>
            </Show>
        </div>
    }
}

#[component]
pub fn EquipmentPage() -> impl IntoView {
    let st = use_app();
    let tab = RwSignal::new(0u8);
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Geräte und Checklisten")}</h1>
                    <p class="pg-sub">{t("Checklisten für Ein- und Austritte sowie Schlüssel, Zutrittskarten und Geräte: wer hat was, und was muss beim Austritt zurück.")}</p>
                </div>
            </header>
            <div class="pp-tabs" role="tablist">
                {[(0u8, t("Checklisten")), (1, t("Schlüssel, Karten, Geräte"))].into_iter().map(|(i, label)| view! {
                    <button role="tab" id=format!("eq-tab-{i}") class=move || if tab.get() == i { "pp-tab on" } else { "pp-tab" } aria-selected=move || (tab.get() == i).to_string() on:click=move |_| tab.set(i)>{t(label)}</button>
                }).collect_view()}
            </div>
            {move || if tab.get() == 0 { checklists_tab(st).into_any() } else { assets_tab(st).into_any() }}
        </div>
    }
}

fn checklists_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<ChecklistsPage>);
    let all = RwSignal::new(false);
    let only_mine = RwSignal::new(true);
    Effect::new(move |_| {
        st.revision.get();
        let path = if all.get() { "/api/checklists?all=true" } else { "/api/checklists" };
        spawn_local(async move {
            match api::get::<ChecklistsPage>(path).await {
                Ok(page) => {
                    data.try_set(Some(page));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    view! {
        <section class="card-box">
            <div class="row-head">
                <h3>{move || data.with(|d| d.as_ref().map(|d| tf!("Checklisten ({} offen für dich)", d.mine)).unwrap_or_else(|| t("Checklisten").into()))}</h3>
                <div class="btns">
                    <ExportMenu list="Checklisten" table=move |_| {
                        let mut out = Table::new(&[t("Punkt"), t("Person"), t("Anlass"), t("Zuständig"), t("Fällig"), t("Stand"), t("Erledigt von"), t("Notiz")]);
                        for i in data.get().map(|p| p.items).unwrap_or_default().into_iter().filter(|i| !only_mine.get() || i.can_act || i.done) {
                            let state = if i.done { t("erledigt") } else if i.overdue { t("überfällig") } else { t("offen") };
                            out.row(vec![i.title, i.person_name, if i.kind == "join" { t("Eintritt").into() } else { t("Austritt").into() }, i.group_name, i.due, state.into(), i.done_by, i.note]);
                        }
                        out
                    }/>
                    <label class="check small"><input id="check-mine" type="checkbox" prop:checked=move || only_mine.get() on:change=move |ev| only_mine.set(event_target_checked(&ev))/>{t("nur meine")}</label>
                    <label class="check small"><input id="check-all" type="checkbox" prop:checked=move || all.get() on:change=move |ev| all.set(event_target_checked(&ev))/>{t("mit Erledigten (90 Tage)")}</label>
                </div>
            </div>
            <p class="muted">{t("Die Punkte entstehen aus den Vorlagen unter Verwaltung → Checklisten, sobald ein Eintritt bevorsteht oder ein Austritt geplant ist. Beim Austritt kommt je ausgegebener Sache eine Rückgabe dazu.")}</p>
            {move || match data.get() {
                None => loading(),
                Some(page) => {
                    let items: Vec<ChecklistItemView> = page.items.into_iter().filter(|i| !only_mine.get() || i.can_act || i.done).collect();
                    if items.is_empty() {
                        return view! { <p class="muted">{t("Keine offenen Punkte.")}</p> }.into_any();
                    }
                    view! { <div class="list">{items.into_iter().map(|item| checklist_row(st, item, true)).collect_view()}</div> }.into_any()
                }
            }}
        </section>
    }
}

fn status_text(a: &AssetView) -> (String, &'static str) {
    match (a.status.as_str(), &a.holder) {
        ("issued", Some(h)) => (
            if h.due_back.is_empty() {
                tf!("bei {}", h.person_name)
            } else {
                tf!("bei {} bis {}", h.person_name, h.due_back)
            },
            if h.overdue { "tag bad" } else { "tag info" },
        ),
        ("lost", _) => (t("verloren").into(), "tag bad"),
        ("retired", _) => (t("ausgemustert").into(), "tag neutral"),
        _ => (t("verfügbar").into(), "tag ok"),
    }
}

fn assets_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<AssetsPage>);
    let query = RwSignal::new(String::new());
    let kind_filter = RwSignal::new(String::new());
    let creating = RwSignal::new(false);
    let issuing = RwSignal::new(None::<i64>);
    let editing = RwSignal::new(None::<i64>);
    let losing = RwSignal::new(None::<i64>);
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<AssetsPage>("/api/assets").await {
                Ok(page) => {
                    data.try_set(Some(page));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    view! {
        <section class="card-box">
            <div class="row-head">
                <h3>{t("Schlüssel, Karten, Geräte")}</h3>
                <div class="btns">
                    {move || data.with(|d| d.as_ref().is_some_and(|d| !d.areas.is_empty())).then(|| view! {
                        <button id="asset-new" class="btn sm pri" on:click=move |_| creating.update(|c| *c = !*c)><Icon name="plus"/>{t("Neu")}</button>
                    })}
                </div>
            </div>
            <FilterBar
                search=Search { signal: query, id: "asset-search", placeholder: "Bezeichnung, Beschreibung oder Person", label: "Schlüssel, Karten und Geräte durchsuchen" }
                filters=vec![Filter::select("Art", "asset-kind-filter", kind_filter, || all_and(AssetKind::ALL.into_iter().map(|k| (k.slug().to_string(), t(k.label()).to_string()))))]
                views=Views::new("ausstattung", vec![("art", kind_filter), ("suche", query)], None)
                tail=move || view! {
                    <ExportMenu list="Ausstattung" table=move |_| {
                        let mut out = Table::new(&[t("Bezeichnung"), t("Art"), t("Beschreibung"), t("Bereich"), t("Zuständig"), t("Stand"), t("Ausgegeben an"), t("Zurück bis")]);
                        for a in data.get().map(|p| p.assets).unwrap_or_default() {
                            let q = query.get().to_lowercase();
                            let hit = kind_filter.with(|k| k.is_empty() || k == a.kind.slug())
                                && (q.is_empty() || a.label.to_lowercase().contains(&q) || a.description.to_lowercase().contains(&q) || a.holder.as_ref().is_some_and(|h| h.person_name.to_lowercase().contains(&q)));
                            if hit {
                                let (state, _) = status_text(&a);
                                let (who, due) = a.holder.as_ref().map(|h| (h.person_name.clone(), h.due_back.clone())).unwrap_or_default();
                                out.row(vec![a.label.clone(), t(a.kind.label()).into(), a.description.clone(), a.area_name.clone(), a.group_name.clone(), state, who, due]);
                            }
                        }
                        out
                    }/>
                }
            />
            {move || (creating.get() && data.get().is_some()).then(|| asset_form(st, None, data.get_untracked().unwrap_or_default(), creating, editing))}
            {move || match data.get() {
                None => loading(),
                Some(page) => {
                    let q = query.get().to_lowercase();
                    let list: Vec<AssetView> = page
                        .assets
                        .iter()
                        .filter(|a| kind_filter.with(|k| k.is_empty() || k == a.kind.slug()))
                        .filter(|a| q.is_empty() || a.label.to_lowercase().contains(&q) || a.description.to_lowercase().contains(&q) || a.holder.as_ref().is_some_and(|h| h.person_name.to_lowercase().contains(&q)))
                        .cloned()
                        .collect();
                    if list.is_empty() {
                        return view! { <p class="muted">{t("Keine Ausstattung erfasst. Mit „Neu“ legst du Schlüssel, Karten und Geräte an und gibst sie danach aus.")}</p> }.into_any();
                    }
                    view! {
                        <div class="list">
                            {list.into_iter().map(|a| {
                                let id = a.id;
                                let (status, class) = status_text(&a);
                                let page_for_edit = page.clone();
                                let stored = StoredValue::new(a.clone());
                                let menu = a.can_manage.then(|| {
                                    let available = a.status == "available";
                                    let issued = a.status == "issued";
                                    let retired = a.status == "retired";
                                    view! {
                                        <ActionMenu items=vec![
                                            MenuItem::new("Ausgeben", "An eine Person, auf Wunsch mit Rückgabedatum", move || issuing.set(Some(id)))
                                                .off_if(!available, "Nur wenn verfügbar"),
                                            MenuItem::new("Zurücknehmen", "Wieder da und neu ausgebbar", move || return_asset(st, id, false, String::new()))
                                                .off_if(!issued, "Ist gerade nicht ausgegeben"),
                                            MenuItem::new("Bearbeiten", "Bezeichnung, Bereich, zuständige Gruppe", move || editing.set(Some(id))),
                                            MenuItem::new(if retired { t("Wieder in Gebrauch") } else { t("Ausmustern") }, if retired { t("Kann wieder ausgegeben werden") } else { t("Wird nicht mehr ausgegeben") }, move || retire(st, stored.get_value(), !retired))
                                                .off_if(issued, "Erst zurücknehmen"),
                                            MenuItem::new("Verloren melden", "Nicht zurückgekommen; kurz notieren, was passiert ist", move || losing.set(Some(id)))
                                                .danger()
                                                .off_if(!issued, "Ist gerade nicht ausgegeben"),
                                        ]/>
                                    }
                                });
                                view! {
                                    <div class={if a.status == "retired" { "list-row off" } else { "list-row" }}>
                                        <span class="asset-name"><Icon name=kind_icon(a.kind)/><span><b>{a.label.clone()}</b><small>{format!("{}, {}", t(a.kind.label()), a.description)}</small></span></span>
                                        <span>{a.area_name.clone()}<small>{if a.group_name.is_empty() { t("ohne zuständige Gruppe").to_string() } else { tf!("gibt aus: {}", a.group_name) }}</small></span>
                                        <span><span class=class>{status}</span></span>
                                        {menu}
                                        {move || (issuing.get() == Some(id)).then(|| issue_form(st, id, issuing))}
                                        {move || (losing.get() == Some(id)).then(|| lost_form(st, id, losing))}
                                        {move || (editing.get() == Some(id)).then(|| asset_form(st, Some(stored.get_value()), page_for_edit.clone(), creating, editing))}
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    }
                    .into_any()
                }
            }}
        </section>
    }
}

fn return_asset(st: AppState, id: i64, lost: bool, note: String) {
    spawn_local(async move {
        match api::post_unit(&format!("/api/assets/{id}/return"), &st.csrf(), &AssetReturnInput { lost, note }).await {
            Ok(()) => {
                st.notify(if lost { t("Als verloren gemeldet.") } else { t("Zurückgenommen.") });
                st.reload();
            }
            Err(err) => st.handle(err),
        }
    });
}

fn retire(st: AppState, a: AssetView, retired: bool) {
    let body = AssetInput {
        area_id: a.area_id,
        kind: a.kind,
        label: a.label,
        description: a.description,
        group_id: a.group_id,
        retired,
    };
    spawn_local(async move {
        match api::patch_unit(&format!("/api/assets/{}", a.id), &st.csrf(), &body).await {
            Ok(()) => {
                st.notify(if retired { t("Ausgemustert.") } else { t("Wieder in Gebrauch.") });
                st.reload();
            }
            Err(err) => st.handle(err),
        }
    });
}

fn lost_form(st: AppState, id: i64, losing: RwSignal<Option<i64>>) -> impl IntoView {
    let note = RwSignal::new(String::new());
    view! {
        <form class="add-row lost-form" on:submit=move |ev| {
            ev.prevent_default();
            return_asset(st, id, true, note.get_untracked());
            losing.set(None);
        }>
            <input class="note-input wide" required minlength="3" maxlength="300" placeholder={t("Was ist passiert?")} aria-label={t("Notiz zum Verlust")}
                prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
            <button class="btn sm danger" type="submit">{t("Verloren melden")}</button>
            <button class="btn sm" type="button" on:click=move |_| losing.set(None)>{t("Abbrechen")}</button>
        </form>
    }
}

fn issue_form(st: AppState, id: i64, issuing: RwSignal<Option<i64>>) -> impl IntoView {
    let person = RwSignal::new(String::new());
    let due = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let persons = st.persons.get_untracked().into_iter().filter(|p| p.status != Status::Left).collect::<Vec<_>>();
    view! {
        <form class="panel-form issue-form" on:submit=move |ev| {
            ev.prevent_default();
            let Ok(person_id) = person.get_untracked().parse::<i64>() else {
                st.fail("Bitte eine Person wählen.");
                return;
            };
            let body = AssetIssueInput { person_id, due_back: due.get_untracked(), note: note.get_untracked() };
            spawn_local(async move {
                match api::post_unit(&format!("/api/assets/{id}/issue"), &st.csrf(), &body).await {
                    Ok(()) => {
                        st.notify("Ausgegeben.");
                        issuing.set(None);
                        st.reload();
                    }
                    Err(err) => st.handle(err),
                }
            });
        }>
            <div class="form-grid three">
                <label class="field"><span>{t("An")}</span>
                    <select id="issue-person" required on:change=move |ev| person.set(event_target_value(&ev))>
                        <option value="">{t("Person wählen …")}</option>
                        {persons.into_iter().map(|p| view! { <option value=p.id.to_string()>{format!("{} · {}", p.name, p.area_name)}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Zurück bis (optional)")}</span>
                    <input id="issue-due" type="date" prop:value=move || due.get() on:input=move |ev| due.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Notiz (optional)")}</span>
                    <input id="issue-note" maxlength="300" prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                </label>
            </div>
            <div class="btns">
                <button id="issue-submit" class="btn pri" type="submit">{t("Ausgeben")}</button>
                <button class="btn" type="button" on:click=move |_| issuing.set(None)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

fn asset_form(
    st: AppState,
    asset: Option<AssetView>,
    page: AssetsPage,
    creating: RwSignal<bool>,
    editing: RwSignal<Option<i64>>,
) -> impl IntoView {
    let id = asset.as_ref().map(|a| a.id);
    let kind = RwSignal::new(asset.as_ref().map(|a| a.kind.slug()).unwrap_or("key").to_string());
    let label = RwSignal::new(asset.as_ref().map(|a| a.label.clone()).unwrap_or_default());
    let description = RwSignal::new(asset.as_ref().map(|a| a.description.clone()).unwrap_or_default());
    let area = RwSignal::new(
        asset
            .as_ref()
            .map(|a| a.area_id.to_string())
            .or_else(|| page.areas.first().map(|a| a.id.to_string()))
            .unwrap_or_default(),
    );
    let group = RwSignal::new(asset.as_ref().and_then(|a| a.group_id).map(|g| g.to_string()).unwrap_or_default());
    let retired = asset.as_ref().is_some_and(|a| a.status == "retired");
    let mut areas = page.areas.clone();
    if let Some(a) = &asset
        && !areas.iter().any(|x| x.id == a.area_id)
    {
        areas.push(model::dto::NamedId { id: a.area_id, name: a.area_name.clone() });
    }
    let close = move || {
        creating.set(false);
        editing.set(None);
    };
    view! {
        <form class="panel-form asset-form" on:submit=move |ev| {
            ev.prevent_default();
            let Ok(area_id) = area.get_untracked().parse::<i64>() else {
                st.fail("Bitte einen Bereich wählen.");
                return;
            };
            let body = AssetInput {
                area_id,
                kind: AssetKind::parse(&kind.get_untracked()),
                label: label.get_untracked(),
                description: description.get_untracked(),
                group_id: group.get_untracked().parse().ok(),
                retired,
            };
            spawn_local(async move {
                let result = match id {
                    Some(id) => api::patch_unit(&format!("/api/assets/{id}"), &st.csrf(), &body).await,
                    None => api::post::<_, AssetView>("/api/assets", &st.csrf(), &body).await.map(|_| ()),
                };
                match result {
                    Ok(()) => {
                        st.notify("Gespeichert.");
                        close();
                        st.reload();
                    }
                    Err(err) => st.handle(err),
                }
            });
        }>
            <div class="form-grid three">
                <label class="field"><span>{t("Art")}</span>
                    <select id="asset-kind" on:change=move |ev| kind.set(event_target_value(&ev))>
                        {AssetKind::ALL.into_iter().map(|k| view! { <option value=k.slug() selected=move || kind.get() == k.slug()>{t(k.label())}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Bezeichnung")}</span>
                    <input id="asset-label" required maxlength="80" placeholder={t("z. B. Schlüssel Lager 2")} prop:value=move || label.get() on:input=move |ev| label.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Beschreibung")}</span>
                    <input id="asset-desc" maxlength="200" placeholder={t("z. B. Tor 2 und Nebeneingang")} prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Bereich")}</span>
                    <select id="asset-area" on:change=move |ev| area.set(event_target_value(&ev))>
                        {areas.into_iter().map(|a| { let v = a.id.to_string(); view! { <option value=v.clone() selected=move || area.get() == v>{a.name}</option> } }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Gibt aus (Kontogruppe)")}</span>
                    <select id="asset-group" on:change=move |ev| group.set(event_target_value(&ev))>
                        <option value="">{t("– keine –")}</option>
                        {page.groups.clone().into_iter().map(|g| { let v = g.id.to_string(); view! { <option value=v.clone() selected=move || group.get() == v>{g.name}</option> } }).collect_view()}
                    </select>
                </label>
            </div>
            <div class="btns">
                <button id="asset-save" class="btn pri" type="submit">{if id.is_some() { t("Speichern") } else { t("Anlegen") }}</button>
                <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

/// Section "Keys, cards, devices" in the "Accounts and devices" tab of the person page: what the person has
/// and their checklist items.
#[component]
pub fn PersonEquipment(person_id: i64) -> impl IntoView {
    let st = use_app();
    let issues = RwSignal::new(None::<Vec<AssetIssueView>>);
    let items = RwSignal::new(None::<Vec<ChecklistItemView>>);
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            if let Ok(list) = api::get::<Vec<AssetIssueView>>(&format!("/api/persons/{person_id}/assets")).await {
                issues.try_set(Some(list));
            }
            if let Ok(list) = api::get::<Vec<ChecklistItemView>>(&format!("/api/persons/{person_id}/checklist")).await {
                items.try_set(Some(list));
            }
        });
    });
    view! {
        <section class="card-box">
            <h3>{t("Schlüssel, Karten, Geräte")}</h3>
            {move || match issues.get() {
                None => loading(),
                Some(list) if list.is_empty() => view! { <p class="muted">{t("Nichts ausgegeben.")}</p> }.into_any(),
                Some(list) => view! {
                    <div class="list">
                        {list.into_iter().map(|i| {
                            let (state, class) = match i.outcome.as_str() {
                                "returned" => (tf!("zurück {}", i.returned), "tag neutral"),
                                "lost" => (tf!("verloren {}", i.returned), "tag bad"),
                                _ if i.overdue => (tf!("überfällig seit {}", i.due_back), "tag bad"),
                                _ if !i.due_back.is_empty() => (tf!("bis {}", i.due_back), "tag info"),
                                _ => (t("ausgegeben").to_string(), "tag info"),
                            };
                            view! {
                                <div class={if i.outcome.is_empty() { "list-row" } else { "list-row off" }}>
                                    <span class="asset-name"><Icon name=kind_icon(i.asset_kind)/><span><b>{i.asset_label.clone()}</b><small>{t(i.asset_kind.label())}</small></span></span>
                                    <span>{tf!("seit {}", i.issued)}<small>{tf!("von {}", i.issued_by)}</small></span>
                                    <span><span class=class>{state}</span></span>
                                    <span class="muted small-text">{i.note.clone()}</span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }.into_any(),
            }}
            <p class="muted small-text">{t("Ausgeben und zurücknehmen unter Geräte und Checklisten.")}</p>
        </section>
        <section class="card-box">
            <h3>{t("Checkliste")}</h3>
            {move || match items.get() {
                None => loading(),
                Some(list) if list.is_empty() => view! { <p class="muted">{t("Keine Punkte. Sie entstehen, wenn ein Eintritt bevorsteht oder ein Austritt geplant ist.")}</p> }.into_any(),
                Some(list) => view! { <div class="list">{list.into_iter().map(|item| checklist_row(st, item, false)).collect_view()}</div> }.into_any(),
            }}
        </section>
    }
}
