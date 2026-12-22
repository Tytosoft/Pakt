//! Connection to the target systems and evidence: fulfilment tasks, reconciliation (deviations,
//! orphaned accounts, unused rights, folders and mailboxes), privacy, log and
//! management of agents and fulfilment paths.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::access::Duty;
use model::dto::{
    AuditPage, Change, ConnectorInput, ConnectorToken, DirAccountView, DriftView, FulfilMode, IntegrationsPage,
    LinkInput, NamedId, NewRequest, OrphansPage, PrivacyPage as PrivacyData, ResourcesPage, RetentionSettings,
    RouteInput, SnapshotInfo, System, TaskAction, TaskStatus, TaskView, TasksPage as TasksData, UnusedPage,
};
use wasm_bindgen::JsCast;

use crate::api;
use crate::filters::{Filter, FilterBar, Search, all_and};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views, filter_text};
use crate::pages::loading;
use crate::state::{AppState, Page, use_app};
use crate::widgets::{ActionMenu, Icon, MenuItem, tag_class};

fn load<T>(st: AppState, path: impl Fn() -> String + 'static, version: RwSignal<u32>, target: RwSignal<Option<T>>)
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

fn system_label(slug: &str) -> &'static str {
    match slug {
        "ad" => "Active Directory",
        "entra" => "Entra ID",
        "files" => "Dateiserver",
        "exchange" => "Exchange",
        _ => "Handarbeit",
    }
}

/// Can the account open the person? Fulfillers often do not see the area.
pub fn sees_person(st: AppState, id: i64) -> bool {
    st.persons.with(|list| list.iter().any(|p| p.id == id))
}

// ---------------------------------------------------------------- IT tasks

/// Tasks of one person. Who it is stands above the list (group head or page), not in every row; the account does, because
/// a person can have several.
pub fn task_list(st: AppState, tasks: Vec<TaskView>) -> AnyView {
    view! {
        <div class="task-box">
            <div class="list tasks">
                <div class="task-head">
                    <span>{t("Aufgabe und Ziel")}</span><span>{t("Zielkonto")}</span><span>{t("Status")}</span><span>{t("Aktionen")}</span>
                </div>
                {tasks.into_iter().map(|tk| task_line(st, tk)).collect_view()}
            </div>
        </div>
    }
    .into_any()
}

fn task_line(st: AppState, tk: TaskView) -> impl IntoView {
    let id = tk.id;
    let note = RwSignal::new(String::new());
    let show_note = RwSignal::new(false);
    let act = move |done: bool| {
        let body = TaskAction { done, note: note.get_untracked() };
        spawn_local(async move {
            match api::post_unit(&format!("/api/tasks/{id}"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify(if done { t("Als umgesetzt bestätigt.") } else { t("Als fehlgeschlagen gemeldet.") });
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let retry = move |_| {
        spawn_local(async move {
            match api::post_unit(&format!("/api/tasks/{id}/retry"), &st.csrf(), &()).await {
                Ok(()) => {
                    st.notify("Neu angestoßen.");
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let mut parts = vec![tk.target.clone()];
    if tk.tech != tk.target {
        parts.push(tk.tech.clone());
    }
    let tech = parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    let since = match tk.waiting_days {
        0 => t(", seit heute").to_string(),
        1 => t(", seit gestern").to_string(),
        n => tf!(", seit {} Tagen", n),
    };
    let how = match tk.mode {
        FulfilMode::Ticket if !tk.ticket_ref.is_empty() => tf!("Ticket {}", tk.ticket_ref),
        FulfilMode::Ticket => t("Ticket wird angelegt").to_string(),
        FulfilMode::Agent => t("Agent").to_string(),
        FulfilMode::Task => {
            if tk.group_name.is_empty() {
                t("Administration").to_string()
            } else {
                tk.group_name.clone()
            }
        }
    };
    let failed = tk.status == TaskStatus::Failed;
    view! {
        <div class={if tk.status.is_open() { "list-row task" } else { "list-row task off" }}>
            <span>
                <b>{format!("{}: {}", t(tk.change.label()), tk.title)}</b>
                <small class="mono">{format!("{}, {}", t(tk.system.label()), tech)}</small>
                {(!tk.note.is_empty()).then(|| view! { <small class={if failed { "warn-text" } else { "" }}>{tk.note.clone()}</small> })}
            </span>
            <span class="task-login">
                <small class="cell-l">{t("Zielkonto")}</small>
                {if tk.logins.is_empty() {
                    view! { <span class="muted">{t("kein Konto bekannt")}</span> }.into_any()
                } else {
                    view! { <span class="mono">{tk.logins.join(", ")}</span> }.into_any()
                }}
            </span>
            <span class="task-state">
                <span class={tag_class(tk.status.tone())}>{t(tk.status.label())}</span>
                <small>
                    {if tk.ticket_url.is_empty() {
                        view! { <span>{how.clone()}</span> }.into_any()
                    } else {
                        view! { <a href={tk.ticket_url.clone()} target="_blank" rel="noopener noreferrer">{how.clone()}</a> }.into_any()
                    }}
                    {since}
                    {tk.from_drift.then(|| t(", aus dem Abgleich"))}
                    {(!tk.status.is_open() && !tk.done_by.is_empty()).then(|| format!(", {}", tk.done_by))}
                </small>
            </span>
            {if tk.can_act {
                view! {
                    <span class="btns">
                        // The note only appears when it is needed: when reporting an error it is mandatory.
                        {move || show_note.get().then(|| view! {
                            <input class="note-input" maxlength="500" placeholder={t("Was ist schiefgegangen?")} aria-label={t("Notiz")} autofocus
                                prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                        })}
                        {failed.then(|| view! { <button class="btn sm" on:click=retry>{t("Erneut")}</button> })}
                        <button class="btn sm" on:click=move |_| if show_note.get_untracked() { act(false) } else { show_note.set(true) }>{t("Fehlgeschlagen")}</button>
                        <button class="btn sm pri" on:click=move |_| act(true)><Icon name="check"/>{t("Umgesetzt")}</button>
                    </span>
                }
                .into_any()
            } else {
                view! { <span></span> }.into_any()
            }}
        </div>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum TaskFilter {
    Mine,
    Open,
    All,
}

/// What the list below shows, in numbers.
fn listed(tasks: usize, open: usize, people: usize) -> String {
    let people = if people == 1 { t("1 Person").to_string() } else { tf!("{} Personen", people) };
    match (tasks, open) {
        (0, _) => t("Keine Aufgaben in dieser Auswahl.").to_string(),
        (1, 1) => tf!("1 offene Aufgabe für {}.", people),
        (_, open) if open == tasks => tf!("{} offene Aufgaben für {}.", tasks, people),
        (1, _) => tf!("1 erledigte Aufgabe für {}.", people),
        _ => tf!("{} Aufgaben für {}, davon {} offen.", tasks, people, open),
    }
}

#[component]
pub fn TasksPage() -> impl IntoView {
    let st = use_app();
    let scope = RwSignal::new("meine".to_string());
    let query = RwSignal::new(String::new());
    let system = RwSignal::new(String::new());
    let filter = Memo::new(move |_| match scope.get().as_str() {
        "alle" => TaskFilter::All,
        "offen" => TaskFilter::Open,
        _ => TaskFilter::Mine,
    });
    let data = RwSignal::new(None::<TasksData>);
    let version = RwSignal::new(0u32);
    load(st, move || format!("/api/tasks?all={}", filter.get() == TaskFilter::All), version, data);
    // Without own tasks show all open ones right away.
    Effect::new(move |_| {
        if let Some(d) = data.get()
            && d.mine == 0
            && scope.get_untracked() == "meine"
        {
            scope.set("offen".into());
        }
    });
    let rows = move || -> Vec<TaskView> {
        let q = query.get().to_lowercase();
        data.get()
            .map(|d| d.tasks)
            .unwrap_or_default()
            .into_iter()
            .filter(|tk| match filter.get() {
                TaskFilter::Mine => tk.can_act,
                TaskFilter::Open => tk.status.is_open(),
                TaskFilter::All => true,
            })
            .filter(|tk| system.with(|v| v.is_empty() || v == tk.system.slug()))
            .filter(|tk| {
                q.is_empty()
                    || tk.title.to_lowercase().contains(&q)
                    || tk.person_name.to_lowercase().contains(&q)
                    || tk.group_name.to_lowercase().contains(&q)
            })
            .collect()
    };
    let summary = move || {
        data.with(Option::is_some).then(|| {
            let rows = rows();
            let mut people: Vec<_> = rows.iter().map(|tk| (tk.person_id, &tk.person_name)).collect();
            people.sort();
            people.dedup();
            listed(rows.len(), rows.iter().filter(|tk| tk.status.is_open()).count(), people.len())
        })
    };
    let table = move || {
        let mut out = Table::new(&[
            t("Nr."),
            t("Änderung"),
            t("Recht"),
            t("Person"),
            t("System"),
            t("Ziel"),
            t("Konten"),
            t("Weg"),
            t("Zuständig"),
            t("Stand"),
            t("Angelegt"),
            t("Erledigt von"),
            t("Notiz"),
        ]);
        for tk in rows() {
            out.row(vec![
                tk.id.to_string(),
                t(tk.change.label()).into(),
                tk.title,
                tk.person_name,
                t(tk.system.label()).into(),
                tk.target,
                tk.logins.join(", "),
                t(tk.mode.label()).into(),
                tk.group_name,
                t(tk.status.label()).into(),
                tk.created,
                tk.done_by,
                tk.note,
            ]);
        }
        out
    };
    let fields = vec![("auswahl", scope), ("suche", query), ("system", system)];
    let filters_of = fields.clone();
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("IT-Aufgaben")}</h1>
                    <p class="pg-sub">{summary}" "{t("Ein Recht wird wirksam, sobald die zugehörige Aufgabe erledigt ist.")}</p>
                </div>
            </header>
            <FilterBar
                search=Search { signal: query, id: "task-search", placeholder: "Recht, Person oder Gruppe", label: "IT-Aufgaben durchsuchen" }
                lead=move || view! {
                    <div class="seg" role="group" aria-label={t("Auswahl")}>
                        {[("meine", t("Für mich")), ("offen", t("Alle offenen")), ("alle", t("Mit Erledigten"))].into_iter().map(|(v, label)| view! {
                            <button class=move || if scope.get() == v { "seg-btn on" } else { "seg-btn" } on:click=move |_| scope.set(v.into())>{label}</button>
                        }).collect_view()}
                    </div>
                }
                filters=vec![Filter::select("System", "task-system", system, || all_and(System::ALL.into_iter().map(|x| (x.slug().to_string(), t(x.label()).to_string()))))]
                views=Views::new("umsetzung", fields, None)
                tail=move || {
                    let filters_of = filters_of.clone();
                    view! {
                        <ExportMenu list="Umsetzung" table=move |_| table() filters=move |_| filter_text(&filters_of)/>
                    }
                }
            />
            {move || match data.get() {
                None => loading(),
                Some(_) => {
                    let rows = rows();
                    let failed = rows.iter().filter(|t| t.status == TaskStatus::Failed).count();
                    view! {
                        {(failed > 0).then(|| view! { <p class="banner bad"><Icon name="alert"/>{tf!("{} Aufgaben sind fehlgeschlagen und brauchen Aufmerksamkeit.", failed)}</p> })}
                        {if rows.is_empty() {
                            view! { <p class="pg-empty">{t("Nichts umzusetzen. Sobald ein Antrag genehmigt ist, erscheint hier die Aufgabe für die zuständige Gruppe.")}</p> }.into_any()
                        } else {
                            crate::widgets::person_groups(st, "tasks", rows, crate::work::task_key, crate::work::task_summary, move |list| task_list(st, list))
                        }}
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

// ---------------------------------------------------------------- Accounts of a person

pub fn person_accounts(accounts: Vec<DirAccountView>) -> impl IntoView {
    view! {
        <section class="card-box">
            <h3>{t("Konten in den Zielsystemen")}</h3>
            <p class="muted">{t("Aus der letzten Momentaufnahme des Agenten, zugeordnet über Personalnummer, E-Mail oder von Hand.")}</p>
            {if accounts.is_empty() {
                view! { <p class="muted">{t("Kein Konto zugeordnet oder noch kein Abgleich.")}</p> }.into_any()
            } else {
                view! { <div class="list">{accounts.into_iter().map(account_row).collect_view()}</div> }.into_any()
            }}
        </section>
    }
}

fn account_row(a: DirAccountView) -> impl IntoView {
    view! {
        <div class={if a.enabled { "list-row" } else { "list-row off" }}>
            <span><b class="mono">{a.login.clone()}</b><small>{format!("{}, {}", system_label(&a.system), a.display_name)}</small></span>
            <span><small>{tf!("letzte Anmeldung {}", a.last_logon)}</small><small>{if a.groups == 1 { t("1 Gruppe").to_string() } else { tf!("{} Gruppen", a.groups) }}</small></span>
            <span>{(!a.matched.is_empty()).then(|| view! { <span class="tag neutral">{a.matched.clone()}</span> })}</span>
            <span class={if a.enabled { "tag ok" } else { "tag neutral" }}>{if a.enabled { t("aktiv") } else { t("gesperrt") }}</span>
        </div>
    }
}

// ---------------------------------------------------------------- Reconciliation

fn systems_strip(systems: Vec<SnapshotInfo>) -> impl IntoView {
    let all = ["ad", "entra", "files", "exchange"];
    view! {
        <div class="sys-strip">
            {all.into_iter().map(|slug| {
                let info = systems.iter().find(|s| s.system == slug).cloned();
                let system = System::parse(slug);
                view! {
                    <div class="sys-card">
                        <span class={format!("gr-ico s-{}", system.slug())}><Icon name={system.icon()}/></span>
                        <b>{t(system.label())}</b>
                        <small class="muted">{info.as_ref().map(|i| i.counts.clone()).unwrap_or_else(|| t("noch nicht angebunden").into())}</small>
                        {match info {
                            Some(i) => view! { <span class="tag ok" title={i.connector.clone()}>{tf!("Stand {}", i.at)}</span> }.into_any(),
                            None => view! { <span class="tag neutral">"–"</span> }.into_any(),
                        }}
                    </div>
                }
            }).collect_view()}
        </div>
    }
}

fn drift_actions(st: AppState, d: &DriftView) -> AnyView {
    let id = d.id;
    if !d.can_resolve {
        return view! { <span class="muted">{t("nur lesen")}</span> }.into_any();
    }
    let act = move |action: &'static str, message: &'static str| move || st.resolve_drift(id, action, message);
    let exception = MenuItem::new(
        "Ausnahme",
        "Bleibt so und wird bei neuen Läufen nicht mehr gemeldet",
        act("exception", "Als Ausnahme behalten."),
    );
    let items = match d.kind.as_str() {
        "extra" => {
            let mut items = Vec::new();
            if d.person_id.is_some() {
                items.push(MenuItem::new(
                    "Übernehmen",
                    "Als Recht in Pakt aufnehmen; im Zielsystem ändert sich nichts",
                    act("adopt", "In Pakt übernommen."),
                ));
            }
            items.push(exception);
            items.push(
                MenuItem::new(
                    "Entfernen",
                    "Aufgabe anlegen: im Zielsystem entfernen",
                    act("remove", "Entfernen beauftragt."),
                )
                .danger(),
            );
            items
        }
        "missing" => vec![
            MenuItem::new(
                "Erneut umsetzen",
                "Neue Aufgabe: im Zielsystem einrichten",
                act("redo", "Neue IT-Aufgabe angelegt."),
            ),
            exception,
        ],
        "" => vec![
            MenuItem::new(
                "In Rolle",
                "Vorschlag an den Owner der Rolle schicken",
                act("adopt", "Vorschlag an den Rollen-Owner geschickt."),
            ),
            exception,
            MenuItem::new("Entfernen", "Entfernen planen", act("remove", "Entfernen ist geplant.")).danger(),
        ],
        _ => vec![
            MenuItem::new(
                "Klären",
                "Zur Klärung an den Owner schicken",
                act("clarify", "Zur Klärung an den Owner geschickt."),
            ),
            MenuItem::new(
                "Bekannt",
                "Als bekannt markieren, wird nicht mehr gemeldet",
                act("exception", "Als bekannt markiert."),
            ),
        ],
    };
    view! { <ActionMenu items=items/> }.into_any()
}

fn drifts_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<Vec<DriftView>>);
    load(st, || "/api/drifts".to_string(), RwSignal::new(0), data);
    view! {
        {move || match data.get() {
            None => loading(),
            Some(drifts) => {
                let (open, done): (Vec<DriftView>, Vec<DriftView>) = drifts.into_iter().partition(|d| !d.resolved);
                view! {
                    <section class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Offene Abweichungen ({})", open.len())}</h3>
                            <ExportMenu list="Abweichungen" table=move |_| {
                                let mut out = Table::new(&[t("Objekt"), t("System"), t("Wer"), t("Bereich"), t("Seit"), t("Befund")]);
                                for d in data.get().unwrap_or_default().into_iter().filter(|d| !d.resolved) {
                                    let system = if d.system.is_empty() { String::new() } else { system_label(&d.system).to_string() };
                                    out.row(vec![d.object, system, d.who, d.area_name, d.since, d.finding]);
                                }
                                out
                            }/>
                        </div>
                        <p class="muted">{t("Ist ohne Soll: im Zielsystem, aber nicht in Pakt. Soll ohne Ist: in Pakt wirksam, im Zielsystem fehlt es. Dazu Auffälligkeiten in Ordnerrechten. Laufende Aufgaben gelten nicht als Abweichung.")}</p>
                        {if open.is_empty() {
                            view! { <p class="muted">{t("Keine offenen Abweichungen.")}</p> }.into_any()
                        } else {
                            view! {
                                <div class="list drifts">
                                    {open.into_iter().map(|d| {
                                        let person = d.person_id;
                                        let actions = drift_actions(st, &d);
                                        let where_ = if d.system.is_empty() { d.area_name.clone() } else { format!("{}, {}", system_label(&d.system), d.area_name) };
                                        view! {
                                            <div class="list-row">
                                                <span><b class="mono">{d.object.clone()}</b><small>{where_}</small></span>
                                                <span>
                                                    {match person {
                                                        Some(pid) => view! { <button class="linkbtn" on:click=move |_| st.go(Page::Person(pid))>{d.who.clone()}</button> }.into_any(),
                                                        None => view! { <span class="mono">{d.who.clone()}</span> }.into_any(),
                                                    }}
                                                    {(d.since != "–").then(|| view! { <small>{tf!("seit {}", d.since)}</small> })}
                                                </span>
                                                <span class="drift-what"><span class={tag_class(d.tone)}>{d.finding.clone()}</span></span>
                                                {actions}
                                            </div>
                                        }
                                    }).collect_view()}
                                </div>
                            }
                            .into_any()
                        }}
                    </section>
                    {(!done.is_empty()).then(|| view! {
                        <section class="card-box">
                            <h3>{t("Geklärt (90 Tage)")}</h3>
                            <div class="list">
                                {done.into_iter().map(|d| view! {
                                    <div class="list-row off">
                                        <span><b class="mono">{d.object.clone()}</b><small>{d.area_name.clone()}</small></span>
                                        <span>{d.who.clone()}</span>
                                        <span>{d.resolution.clone()}</span>
                                        <span class="muted">{d.resolved_by.clone()}</span>
                                    </div>
                                }).collect_view()}
                            </div>
                        </section>
                    })}
                }
                .into_any()
            }
        }}
    }
}

fn link_form(
    st: AppState,
    system: String,
    login: String,
    persons: Vec<NamedId>,
    version: RwSignal<u32>,
) -> impl IntoView {
    let person = RwSignal::new(String::new());
    let note = RwSignal::new(String::new());
    let save = move |person_id: Option<i64>| {
        let body = LinkInput { system: system.clone(), login: login.clone(), person_id, note: note.get_untracked() };
        spawn_local(async move {
            match api::post_unit("/api/sync/links", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Zuordnung gespeichert, Abgleich neu berechnet.");
                    version.update(|v| *v += 1);
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let save2 = save.clone();
    view! {
        <span class="btns">
            <select aria-label={t("Person")} on:change=move |ev| person.set(event_target_value(&ev)) prop:value=move || person.get()>
                <option value="">{t("Person wählen")}</option>
                {persons.into_iter().map(|p| view! { <option value={p.id.to_string()}>{p.name}</option> }).collect_view()}
            </select>
            <button class="btn sm" on:click=move |_| {
                if let Ok(id) = person.get_untracked().parse::<i64>() { save(Some(id)) } else { st.fail("Bitte eine Person wählen.") }
            }>{t("Zuordnen")}</button>
            <input class="note-input" maxlength="200" placeholder={t("Zweck, z. B. Dienstkonto")} aria-label={t("Notiz")}
                prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
            <button class="btn sm" title={t("Kein Personenkonto, z. B. Dienst- oder Testkonto")} on:click=move |_| save2(None)>{t("Ohne Person")}</button>
        </span>
    }
}

fn accounts_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<OrphansPage>);
    let version = RwSignal::new(0u32);
    load(st, || "/api/sync/orphans".to_string(), version, data);
    let unlink = move |system: String, login: String| {
        spawn_local(async move {
            let body = LinkInput { system, login, person_id: None, note: String::new() };
            match crate::api::delete_with("/api/sync/links", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Zuordnung gelöst.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        {move || match data.get() {
            None => loading(),
            Some(page) => {
                let admin = st.is_admin();
                let persons = page.persons.clone();
                view! {
                    <section class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Noch aktiv nach Austritt oder beim Ruhen ({})", page.still_enabled.len())}</h3>
                            <ExportMenu list="Konten im Abgleich" table=move |_| {
                                let mut out = Table::new(&[t("Befund"), t("System"), t("Konto"), t("Name"), t("Person"), t("E-Mail"), t("Letzte Anmeldung"), t("Gruppen")]);
                                let Some(p) = data.get() else { return out };
                                for (label, list) in [(t("noch aktiv"), p.still_enabled), (t("ohne Person"), p.unmatched), (t("Dienstkonto"), p.ignored)] {
                                    for a in list {
                                        out.row(vec![label.into(), system_label(&a.system).into(), a.login, a.display_name, a.person_name, a.mail, a.last_logon, a.groups.to_string()]);
                                    }
                                }
                                for w in p.without_account {
                                    out.row(vec![t("ohne Konto").into(), w.missing.join(", "), String::new(), w.name, String::new(), w.email, String::new(), String::new()]);
                                }
                                out
                            }/>
                        </div>
                        <p class="muted">{t("Diese Konten sollten gesperrt sein. Pakt hat beim Austritt eine Aufgabe „Konten sperren“ angelegt.")}</p>
                        {if page.still_enabled.is_empty() {
                            view! { <p class="muted">{t("Keine.")}</p> }.into_any()
                        } else {
                            view! { <div class="list">{page.still_enabled.clone().into_iter().map(|a| {
                                let pid = a.person_id;
                                view! {
                                    <div class="list-row">
                                        <span><b class="mono">{a.login.clone()}</b><small>{system_label(&a.system)}</small></span>
                                        <span>{match pid { Some(pid) => view! { <button class="linkbtn" on:click=move |_| st.go(Page::Person(pid))>{a.person_name.clone()}</button> }.into_any(), None => view! { <span></span> }.into_any() }}</span>
                                        <span><small>{tf!("letzte Anmeldung {}", a.last_logon)}</small></span>
                                        <span class="tag bad">{t("noch aktiv")}</span>
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                    </section>
                    {admin.then(|| view! {
                        <section class="card-box">
                            <h3>{tf!("Konten ohne Person ({})", page.unmatched.len())}</h3>
                            <p class="muted">{t("Aktive Konten, die zu keiner Person in Pakt passen (weder Personalnummer noch E-Mail). Zuordnen oder als Dienstkonto markieren, sonst sperren lassen.")}</p>
                            {if page.unmatched.is_empty() {
                                view! { <p class="muted">{t("Keine.")}</p> }.into_any()
                            } else {
                                view! { <div class="list">{page.unmatched.clone().into_iter().map(|a| {
                                    let form = link_form(st, a.system.clone(), a.login.clone(), persons.clone(), version).into_any();
                                    view! {
                                        <div class="list-row">
                                            <span><b class="mono">{a.login.clone()}</b><small>{format!("{}, {}", system_label(&a.system), a.display_name)}</small></span>
                                            <span><small>{tf!("letzte Anmeldung {}", a.last_logon)}</small><small>{if a.groups == 1 { tf!("1 Gruppe, angelegt {}", a.created) } else { tf!("{} Gruppen, angelegt {}", a.groups, a.created) }}</small></span>
                                            <span class="tag warn">{t("ohne Person")}</span>
                                            {form}
                                        </div>
                                    }
                                }).collect_view()}</div> }.into_any()
                            }}
                        </section>
                    })}
                    <section class="card-box">
                        <h3>{tf!("Personen ohne Konto ({})", page.without_account.len())}</h3>
                        <p class="muted">{t("Aktive Personen ohne Konto in einem gemeldeten Verzeichnis. Fehlt die Personalnummer im AD (employeeID), hilft die Zuordnung von Hand.")}</p>
                        {if page.without_account.is_empty() {
                            view! { <p class="muted">{t("Keine.")}</p> }.into_any()
                        } else {
                            view! { <div class="list">{page.without_account.clone().into_iter().map(|p| {
                                let pid = p.person_id;
                                view! {
                                    <div class="list-row">
                                        <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(pid))>{p.name.clone()}</button><small>{p.area_name.clone()}</small></span>
                                        <span class="mono">{if p.personnel_no.is_empty() { p.email.clone() } else { format!("{}, {}", p.personnel_no, p.email) }}</span>
                                        <span class="tag warn">{tf!("fehlt in {}", p.missing.join(", "))}</span>
                                        <span></span>
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                    </section>
                    {(admin && !page.ignored.is_empty()).then(|| view! {
                        <section class="card-box">
                            <h3>{tf!("Bewusst ohne Person ({})", page.ignored.len())}</h3>
                            <div class="list">{page.ignored.clone().into_iter().map(|a| {
                                let (system, login) = (a.system.clone(), a.login.clone());
                                view! {
                                    <div class="list-row off">
                                        <span><b class="mono">{a.login.clone()}</b><small>{system_label(&a.system)}</small></span>
                                        <span>{a.display_name.clone()}</span>
                                        <span class="tag neutral">{t("Dienstkonto")}</span>
                                        { let (system, login) = (system.clone(), login.clone()); view! { <button class="btn sm" on:click=move |_| unlink(system.clone(), login.clone())>{t("Zuordnung lösen")}</button> } }
                                    </div>
                                }
                            }).collect_view()}</div>
                        </section>
                    })}
                }
                .into_any()
            }
        }}
    }
}

fn unused_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<UnusedPage>);
    load(st, || "/api/sync/unused".to_string(), RwSignal::new(0), data);
    let request = move |person_id: i64, catalog_id: i64, days: String| {
        let body = NewRequest {
            person_id,
            catalog_id: Some(catalog_id),
            role_id: None,
            change: Change::Revoke,
            reason: tf!("Seit {} ungenutzt (Abgleich)", days),
            valid_until: String::new(),
            hours: None,
        };
        spawn_local(async move {
            match api::post_unit("/api/requests", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Entzug beantragt.");
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        {move || match data.get() {
            None => loading(),
            Some(page) => view! {
                <section class="card-box">
                    <div class="row-head">
                        <h3>{tf!("Länger als {} Tage ungenutzt ({})", page.days, page.rows.len())}</h3>
                        <ExportMenu list="Ungenutzte Rechte" table=move |_| {
                            let mut out = Table::new(&[t("Person"), t("Bereich"), t("Recht"), t("System"), t("Herkunft"), t("Zuletzt"), t("Tage"), t("Grundlage")]);
                            for r in data.get().map(|p| p.rows).unwrap_or_default() {
                                out.row(vec![r.person_name, r.area_name, r.title, t(r.system.label()).into(), r.source, r.last_used, r.days.map(|d| d.to_string()).unwrap_or_default(), r.basis]);
                            }
                            out
                        }/>
                    </div>
                    <p class="muted">{t("Grundlage ist die Nutzung der Gruppe, wenn der Agent sie meldet, sonst die letzte Anmeldung im Zielsystem. Rechte aus Rollen prüft man über die Rolle.")}</p>
                    {if page.rows.is_empty() {
                        view! { <p class="muted">{t("Nichts gefunden.")}</p> }.into_any()
                    } else {
                        view! { <div class="list">{page.rows.into_iter().map(|r| {
                            let (person, catalog) = (r.person_id, r.catalog_id);
                            let days = r.days.map(|d| tf!("{} Tagen", d)).unwrap_or_else(|| t("jeher").into());
                            let label = days.clone();
                            view! {
                                <div class="list-row">
                                    <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(person))>{r.person_name.clone()}</button><small>{r.area_name.clone()}</small></span>
                                    <span>{r.title.clone()}<small>{format!("{}, {}", t(r.system.label()), r.source)}</small></span>
                                    <span><span class="tag warn">{format!("{}: {}", r.basis, r.last_used)}</span></span>
                                    {if r.can_request {
                                        view! { <button class="btn sm" on:click=move |_| request(person, catalog, label.clone())>{t("Entzug beantragen")}</button> }.into_any()
                                    } else if r.role_id.is_some() {
                                        view! { <span class="muted">{t("über die Rolle")}</span> }.into_any()
                                    } else {
                                        view! { <span></span> }.into_any()
                                    }}
                                </div>
                            }
                        }).collect_view()}</div> }.into_any()
                    }}
                </section>
            }
            .into_any(),
        }}
    }
}

fn resources_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<ResourcesPage>);
    // Like the server: administrators and whoever sees the top-level company. Otherwise do not even ask.
    let allowed = st
        .me
        .with_untracked(|me| me.as_ref().is_some_and(|me| me.is_admin || me.areas.iter().any(|a| a.parent.is_none())));
    let failed = RwSignal::new(!allowed);
    Effect::new(move |_| {
        st.revision.get();
        if !allowed {
            return;
        }
        spawn_local(async move {
            match api::get::<ResourcesPage>("/api/sync/resources").await {
                Ok(page) => {
                    data.try_set(Some(page));
                }
                Err(_) => {
                    failed.try_set(true);
                }
            }
        });
    });
    view! {
        {move || if failed.get() {
            view! { <p class="banner"><Icon name="lock"/>{t("Ordner- und Postfachrechte sehen Administratoren und wer die oberste Firma sieht.")}</p> }.into_any()
        } else {
            match data.get() {
                None => loading(),
                Some(page) => view! {
                    <section class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Postfachrechte ({})", page.mailboxes.len())}</h3>
                            <ExportMenu list="Postfachrechte" table=move |_| {
                                let mut out = Table::new(&[t("Postfach"), t("Berechtigung"), t("Konto"), t("Person"), t("Katalog"), t("Gedeckt")]);
                                for m in data.get().map(|p| p.mailboxes).unwrap_or_default() {
                                    out.row(vec![m.mailbox, m.right, m.login, m.person_name, m.catalog, if m.covered { t("ja").into() } else { t("nein").into() }]);
                                }
                                out
                            }/>
                        </div>
                        <p class="muted">{t("Vollzugriff, „Senden als“ und „Senden im Auftrag“ aus Exchange. Gedeckt heißt: Es gibt das passende Recht in Pakt.")}</p>
                        <div class="list">
                            {page.mailboxes.into_iter().map(|m| {
                                let pid = m.person_id;
                                view! {
                                    <div class="list-row">
                                        <span><b class="mono">{m.mailbox}</b><small>{m.right}</small></span>
                                        <span>{match pid {
                                            Some(pid) => view! { <button class="linkbtn" on:click=move |_| st.go(Page::Person(pid))>{m.person_name.clone()}</button> }.into_any(),
                                            None => view! { <span class="mono">{m.login.clone()}</span> }.into_any(),
                                        }}</span>
                                        <span class="muted">{if m.catalog.is_empty() { t("nicht im Katalog").to_string() } else { m.catalog }}</span>
                                        <span class={if m.covered { "tag ok" } else { "tag warn" }}>{if m.covered { t("gedeckt") } else { t("ohne Recht") }}</span>
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    </section>
                }
                .into_any(),
            }
        }}
    }
}

#[component]
pub fn SyncPage() -> impl IntoView {
    let st = use_app();
    let tab = RwSignal::new(0u8);
    let systems = RwSignal::new(None::<Vec<SnapshotInfo>>);
    load(st, || "/api/sync/systems".to_string(), RwSignal::new(0), systems);
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Abgleich")}</h1>
                    <p class="pg-sub">{t("Hier prüfst du, ob die Systeme zu Pakt passen: Soll gegen Ist je Zielsystem, aus den Momentaufnahmen des Agenten. Mit Abweichungen, verwaisten Konten, ungenutzten Rechten, Ordnern und Postfächern.")}</p>
                </div>
            </header>
            {move || systems.get().map(systems_strip)}
            <div class="pp-tabs" role="tablist">
                {[t("Abweichungen"), t("Konten"), t("Ungenutzte Rechte"), t("Ordner"), t("Postfächer")].into_iter().enumerate().map(|(i, label)| {
                    let i = i as u8;
                    view! { <button role="tab" class=move || if tab.get() == i { "pp-tab on" } else { "pp-tab" } aria-selected=move || (tab.get() == i).to_string() on:click=move |_| tab.set(i)>{t(label)}</button> }
                }).collect_view()}
            </div>
            {move || match tab.get() {
                1 => accounts_tab(st).into_any(),
                2 => unused_tab(st).into_any(),
                3 => view! { <crate::folders::FoldersTab/> }.into_any(),
                4 => resources_tab(st).into_any(),
                _ => drifts_tab(st).into_any(),
            }}
        </div>
    }
}

// ---------------------------------------------------------------- Audit log

#[component]
pub fn AuditView() -> impl IntoView {
    let st = use_app();
    let q = RwSignal::new(String::new());
    let action = RwSignal::new(String::new());
    let from = RwSignal::new(String::new());
    let to = RwSignal::new(String::new());
    let page = RwSignal::new(None::<AuditPage>);
    let entries = RwSignal::new(Vec::<model::dto::AuditView>::new());
    let query = move |before: Option<i64>| {
        let mut parts = vec![
            format!("q={}", String::from(js_sys::encode_uri_component(&q.get_untracked()))),
            format!("action={}", String::from(js_sys::encode_uri_component(&action.get_untracked()))),
            format!("from={}", from.get_untracked()),
            format!("to={}", to.get_untracked()),
        ];
        if let Some(before) = before {
            parts.push(format!("before={before}"));
        }
        parts.join("&")
    };
    let search = move |before: Option<i64>| {
        let path = format!("/api/audit?{}", query(before));
        spawn_local(async move {
            match api::get::<AuditPage>(&path).await {
                Ok(result) => {
                    if before.is_some() {
                        entries.update(|list| list.extend(result.entries.clone()));
                    } else {
                        entries.set(result.entries.clone());
                    }
                    page.set(Some(result));
                }
                Err(err) => st.handle(err),
            }
        });
    };
    // Searches while typing and on every filter change, slightly delayed so that not every letter becomes a request.
    let ticket = StoredValue::new(0u32);
    Effect::new(move |first: Option<()>| {
        q.track();
        action.track();
        from.track();
        to.track();
        if first.is_none() {
            search(None);
            return;
        }
        let mine = ticket.get_value().wrapping_add(1);
        ticket.set_value(mine);
        let run = move || {
            if ticket.try_get_value() == Some(mine) {
                search(None);
            }
        };
        if let Some(window) = web_sys::window() {
            let callback = wasm_bindgen::closure::Closure::once_into_js(run);
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 350);
        }
    });
    view! {
        <section class="card-box">
            {move || page.get().map(|p| {
                let anchor = if p.anchor.is_empty() { String::new() } else { tf!(" Geprüft ab {}.", p.anchor) };
                if p.chain_ok {
                    view! { <p class="banner ok"><Icon name="check"/>{tf!("Protokollkette geprüft: kein Eintrag wurde nachträglich verändert oder gelöscht.{}", anchor)}</p> }.into_any()
                } else {
                    view! { <p class="banner bad"><Icon name="alert"/>{t("Die Protokollkette ist unterbrochen. Ein Eintrag wurde verändert oder gelöscht.")}</p> }.into_any()
                }
            })}
            <crate::security::AnchorCheck/>
            <FilterBar
                search=Search { signal: q, id: "audit-q", placeholder: "Person, Konto oder Text", label: "Protokoll durchsuchen" }
                filters=vec![
                    Filter::select("Aktion", "audit-action", action, move || {
                        let mut list = vec![(String::new(), t("alle Aktionen").to_string())];
                        if let Some(p) = page.get() {
                            list.extend(p.actions.into_iter().map(|a| (a.clone(), a)));
                        }
                        list
                    }),
                    Filter::date("Von", "audit-from", from),
                    Filter::date("Bis", "audit-to", to),
                ]
                tail=move || view! {
                    {move || page.get().map(|p| view! { <span class="fbar-count">{tf!("{} Treffer", p.total)}</span> })}
                    <a id="audit-export" class="btn sm" download href=move || {
                        // The link follows the filters.
                        q.track();
                        action.track();
                        from.track();
                        to.track();
                        format!("/api/audit.csv?{}", query(None))
                    }><Icon name="arrow"/>{t("CSV mit Hash-Kette")}</a>
                }
            />
            <ol class="hist audit">
                {move || entries.get().into_iter().map(|e| view! {
                    <li><time>{e.at}</time><span><b>{e.actor}</b>" · "<span class="mono">{e.action}</span><small>{e.detail}</small></span></li>
                }).collect_view()}
            </ol>
            {move || page.get().filter(|p| p.more).map(|_| view! {
                <button class="btn sm" on:click=move |_| {
                    let last = entries.with_untracked(|list| list.last().map(|e| e.id));
                    search(last);
                }>{t("Ältere laden")}</button>
            })}
        </section>
    }
}

// ---------------------------------------------------------------- Datenschutz

#[component]
pub fn PrivacyPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<PrivacyData>);
    let version = RwSignal::new(0u32);
    load(st, || "/api/privacy".to_string(), version, data);
    let person = RwSignal::new(String::new());
    view! {
        <div class="pg">
            {crate::manage::report_head(st, None)}
            <p class="muted">{t("Auskunft nach Art. 15 DSGVO und Löschfristen. Nach Ablauf der Frist anonymisiert Pakt ausgetretene Personen; das Protokoll bleibt über die Hash-Kette prüfbar.")}</p>
            {move || match data.get() {
                None => loading(),
                Some(d) => {
                    let s = d.settings.clone();
                    let persons = d.persons.clone();
                    view! {
                        <div class="cards-2">
                            <section class="card-box">
                                <h3>{t("Auskunft für eine Person")}</h3>
                                <p class="muted">{t("Alles, was Pakt über die Person weiß: Stammdaten, Rechte, Rollen, Anträge, Rezertifizierungen, IT-Aufgaben, Konten in den Zielsystemen und Protokolleinträge. Als JSON; die Auskunft steht im Protokoll.")}</p>
                                <div class="grant-form">
                                    <select id="disclosure-person" aria-label={t("Person")} on:change=move |ev| person.set(event_target_value(&ev)) prop:value=move || person.get()>
                                        <option value="">{t("Person wählen")}</option>
                                        {persons.into_iter().map(|p| view! { <option value={p.id.to_string()}>{p.name}</option> }).collect_view()}
                                    </select>
                                    {move || (!person.get().is_empty()).then(|| view! {
                                        <a id="disclosure-download" class="btn sm pri" href={format!("/api/persons/{}/disclosure", person.get())} download><Icon name="arrow"/>{t("Auskunft herunterladen")}</a>
                                    })}
                                </div>
                            </section>
                            {retention_form(st, s, d.can_edit, version)}
                        </div>
                        <section class="card-box">
                            <h3>{tf!("Anonymisierung in den nächsten 90 Tagen ({})", d.upcoming.len())}</h3>
                            <p class="muted">{tf!("Bisher anonymisiert: {} Personen. Ältester Protokolleintrag: {}.{}", d.anonymized, if d.audit_oldest.is_empty() { "–".to_string() } else { d.audit_oldest.clone() }, if d.audit_anchor.is_empty() { String::new() } else { tf!(" Anker der Kette: {}.", d.audit_anchor) })}</p>
                            {if d.upcoming.is_empty() {
                                view! { <p class="muted">{t("Keine.")}</p> }.into_any()
                            } else {
                                view! { <div class="list">{d.upcoming.into_iter().map(|c| view! {
                                    <div class="list-row">
                                        <span><b>{c.name}</b><small>{c.area_name}</small></span>
                                        <span>{tf!("ausgetreten {}", c.left)}</span>
                                        <span class="tag warn">{tf!("anonymisiert ab {}", c.due)}</span>
                                        <span></span>
                                    </div>
                                }).collect_view()}</div> }.into_any()
                            }}
                        </section>
                        <section class="card-box">
                            <h3>{t("Löschkonzept")}</h3>
                            <dl class="kv">
                                <dt>{t("Stammdaten und Freitexte")}</dt><dd>{tf!("{} Monate nach dem Austritt anonymisiert (Name, E-Mail, Kennungen, Begründungen, Notizen)", d.settings.retention_months)}</dd>
                                <dt>{t("Konten in Pakt")}</dt><dd>{t("beim Austritt gesperrt, mit der Person anonymisiert")}</dd>
                                <dt>{t("Benachrichtigungen")}</dt><dd>{tf!("nach {} Monaten gelöscht", d.settings.notification_retention_months)}</dd>
                                <dt>{t("Protokoll")}</dt><dd>{tf!("nach {} Monaten monatsweise gelöscht, die Kette bleibt ab dem Anker prüfbar", d.settings.audit_retention_months)}</dd>
                                <dt>{t("Momentaufnahmen")}</dt><dd>{t("jede Lieferung des Agenten ersetzt die vorige")}</dd>
                                <dt>{t("Sitzungen, Fehlversuche")}</dt><dd>{t("nach einem Tag gelöscht")}</dd>
                            </dl>
                            <p class="muted">{t("Ausführlich in docs/de/retention.md im Repository.")}</p>
                        </section>
                    }
                    .into_any()
                }
            }}
        </div>
    }
}

fn retention_form(st: AppState, s: RetentionSettings, can_edit: bool, version: RwSignal<u32>) -> impl IntoView {
    let persons = RwSignal::new(s.retention_months.to_string());
    let audit = RwSignal::new(s.audit_retention_months.to_string());
    let notes = RwSignal::new(s.notification_retention_months.to_string());
    let unused = RwSignal::new(s.unused_days.to_string());
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let number = |signal: RwSignal<String>| signal.get_untracked().trim().parse::<u32>().unwrap_or(0);
        let body = RetentionSettings {
            retention_months: number(persons),
            audit_retention_months: number(audit),
            notification_retention_months: number(notes),
            unused_days: number(unused),
        };
        spawn_local(async move {
            match api::change("post", "/api/privacy/settings", &st.csrf(), &body).await {
                Ok(Some(outcome)) => {
                    st.notify(outcome.message);
                    version.update(|v| *v += 1);
                }
                Ok(None) => {
                    st.notify("Fristen gespeichert.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let field = |label: &'static str, id: &'static str, value: RwSignal<String>| {
        view! {
            <label class="field"><span>{t(label)}</span>
                <input id=id type="number" min="1" disabled=!can_edit prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
            </label>
        }
    };
    view! {
        <form class="card-box form" on:submit=save>
            <h3>{t("Fristen")}</h3>
            {field("Personen nach dem Austritt (Monate)", "ret-persons", persons)}
            {field("Protokoll (Monate)", "ret-audit", audit)}
            {field("Benachrichtigungen (Monate)", "ret-notes", notes)}
            {field("Recht gilt als ungenutzt nach (Tagen)", "ret-unused", unused)}
            {can_edit.then(|| view! { <div class="btns"><button class="btn pri" type="submit">{t("Speichern")}</button></div> })}
        </form>
    }
}

// ---------------------------------------------------------------- Administration: connections

pub fn integrations_tab(st: AppState) -> impl IntoView {
    let data = RwSignal::new(None::<IntegrationsPage>);
    let version = RwSignal::new(0u32);
    load(st, || "/api/admin/integrations".to_string(), version, data);
    let token = RwSignal::new(None::<ConnectorToken>);
    let name = RwSignal::new(String::new());
    let writes = RwSignal::new(false);
    let networks = RwSignal::new(String::new());
    // Edit an agent's networks: (ID, name, fulfils, active) and the text.
    let editing = RwSignal::new(None::<(i64, String, bool, bool)>);
    let edit_text = RwSignal::new(String::new());
    let refresh = move || version.update(|v| *v += 1);
    let save_networks = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some((id, cname, cwrites, cactive)) = editing.get_untracked() else { return };
        let body = ConnectorInput {
            name: cname,
            writes: cwrites,
            active: cactive,
            networks: Some(edit_text.get_untracked()),
            enroll: false,
        };
        spawn_local(async move {
            match api::patch_unit(&format!("/api/admin/connectors/{id}"), &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Gespeichert.");
                    editing.set(None);
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let enroll = RwSignal::new(true);
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = ConnectorInput {
            name: name.get_untracked(),
            writes: writes.get_untracked(),
            active: true,
            networks: Some(networks.get_untracked()),
            enroll: enroll.get_untracked(),
        };
        spawn_local(async move {
            match api::post::<_, ConnectorToken>("/api/admin/connectors", &st.csrf(), &body).await {
                Ok(created) => {
                    name.set(String::new());
                    token.set(Some(created));
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        {move || token.get().map(|tk| view! {
            <div class="banner warn codes-box" role="alert">
                <Icon name="key"/>
                <div>
                    {if tk.code.is_empty() {
                        view! {
                            <b>{tf!("Schlüssel für „{}“: jetzt in die Konfiguration des Agenten übernehmen, er erscheint nur einmal.", tk.name)}</b>
                            <p id="agent-token" class="mono token">{tk.token.clone()}</p>
                        }.into_any()
                    } else {
                        view! {
                            <b>{tf!("Einmal-Code für „{}“, gültig bis {}:", tk.name, tk.expires)}</b>
                            <p id="agent-code" class="mono token">{tk.code.clone()}</p>
                            <p class="small-text">{t("Auf dem Windows-Server im entpackten Installationspaket (PowerShell als Administrator):")}</p>
                            <p class="mono token">{format!("Unblock-File .\\*.ps1; .\\pakt-agent-install.ps1 -Code {}", tk.code)}</p>
                            <p class="small-text">{t("Der Agent tauscht den Code gegen einen eigenen Schlüssel, den danach nur dieser Rechner kennt. Der Code gilt einmal.")}</p>
                        }.into_any()
                    }}
                    <button class="btn sm" on:click=move |_| token.set(None)>{t("Notiert")}</button>
                </div>
            </div>
        })}
        {move || match data.get() {
            None => loading(),
            Some(d) => {
                let groups = d.groups.clone();
                view! {
                    <section class="card-box">
                        <h3>{t("Agenten")}</h3>
                        {d.agent_problem.is_empty().then(|| view! {
                            <div class="btns"><a id="agent-package" class="btn sm" href="/api/admin/agent-package" download><Icon name="down"/>{t("Installationspaket herunterladen")}</a></div>
                        })}
                        {if d.agent_problem.is_empty() {
                            view! { <p class="muted small-text">{tf!("Aktuelle Version des Agenten: {}, signiert. Agenten mit „updateKey“ in der Konfiguration übernehmen sie selbst und prüfen dabei die Signatur.", d.agent_version)}</p> }.into_any()
                        } else {
                            view! { <p class="banner warn"><Icon name="alert"/>{tf!("Paket des Agenten: {}. Agenten aktualisieren sich erst mit gültig signiertem Paket.", crate::i18n::tr(&d.agent_problem))}</p> }.into_any()
                        }}
                        <p class="muted">{t("Der Agent läuft im Firmennetz (tools/agent/pakt-agent.ps1), liest AD, Entra ID, Dateiserver und Exchange und setzt auf Wunsch genehmigte Änderungen um. Pakt verbindet sich nie ins Firmennetz und kennt keine Zugangsdaten dafür.")}</p>
                        {if d.connectors.is_empty() {
                            view! { <p class="muted">{t("Noch kein Agent. Unten einen Namen eingeben und anlegen; mit dem Einmal-Code meldet sich der Agent auf dem Windows-Server selbst an.")}</p> }.into_any()
                        } else {
                            view! { <div class="list">{d.connectors.clone().into_iter().map(|c| {
                                let id = c.id;
                                let (cname, cwrites, cactive) = (c.name.clone(), c.writes, c.active);
                                let update = move |writes: bool, active: bool| {
                                    let body = ConnectorInput { name: cname.clone(), writes, active, networks: None, enroll: false };
                                    spawn_local(async move {
                                        match api::patch_unit(&format!("/api/admin/connectors/{id}"), &st.csrf(), &body).await {
                                            Ok(()) => refresh(),
                                            Err(err) => st.handle(err),
                                        }
                                    });
                                };
                                let update2 = update.clone();
                                let rotate = move || {
                                    spawn_local(async move {
                                        match api::post::<_, ConnectorToken>(&format!("/api/admin/connectors/{id}/token"), &st.csrf(), &()).await {
                                            Ok(t) => token.set(Some(t)),
                                            Err(err) => st.handle(err),
                                        }
                                    });
                                };
                                let health = if !c.active { ("tag neutral", t("abgeschaltet")) } else if c.healthy { ("tag ok", t("meldet sich")) } else { ("tag warn", t("still")) };
                                view! {
                                    <div class={if c.active { "list-row" } else { "list-row off" }}>
                                        <span><b>{c.name.clone()}</b><small>{tf!("{}, Version {}", if c.host.is_empty() { t("Rechner unbekannt").to_string() } else { c.host.clone() }, if c.version.is_empty() { "–".to_string() } else { c.version.clone() })}</small></span>
                                        <span>
                                            <small>{tf!("Systeme: {}", if c.systems.is_empty() { "–".to_string() } else { c.systems.iter().map(|s| system_label(s)).collect::<Vec<_>>().join(", ") })}</small>
                                            <small>{tf!("zuletzt gemeldet {}, Abgleich {}", c.last_seen, c.last_snapshot)}</small>
                                            {(!c.last_error.is_empty()).then(|| view! { <small class="warn-text">{c.last_error.clone()}</small> })}
                                            {(!c.networks.is_empty()).then(|| view! { <small>{tf!("nur aus {}", c.networks.join(", "))}</small> })}
                                            {c.outdated.then(|| view! { <small class="warn-text">{tf!("veraltet: aktualisiert sich beim nächsten Lauf (mit updateKey) auf {}", d.agent_version)}</small> })}
                                        </span>
                                        <span><span class=health.0>{health.1}</span>" "<span class={if c.writes { "tag info" } else { "tag neutral" }}>{if c.writes { t("setzt um") } else { t("liest nur") }}</span></span>
                                        {{
                                            let switch = MenuItem::new(
                                                if cactive { t("Abschalten") } else { t("Einschalten") },
                                                if cactive { t("Lieferungen und Aufgaben werden abgewiesen") } else { t("Der Agent darf wieder liefern") },
                                                move || update2(cwrites, !cactive),
                                            );
                                            let items = vec![
                                                MenuItem::new(
                                                    if cwrites { t("Nur lesen") } else { t("Umsetzen erlauben") },
                                                    if cwrites { t("Der Agent liefert nur noch Momentaufnahmen") } else { t("Der Agent setzt genehmigte Änderungen selbst um") },
                                                    move || update(!cwrites, cactive),
                                                ),
                                                MenuItem::new("Einmal-Code ausgeben", "Für einen neuen Server; der bisherige Schlüssel gilt, bis der Code eingelöst ist", move || {
                                    spawn_local(async move {
                                        match api::post::<_, ConnectorToken>(&format!("/api/admin/connectors/{id}/code"), &st.csrf(), &()).await {
                                            Ok(t) => token.set(Some(t)),
                                            Err(err) => st.handle(err),
                                        }
                                    });
                                }),
                                MenuItem::new("Neuer Schlüssel", "Der bisherige Schlüssel gilt sofort nicht mehr", rotate),
                                                {
                                                    let (ename, nets) = (c.name.clone(), c.networks.join(", "));
                                                    MenuItem::new("Netze festlegen", "Nur aus diesen Netzen darf der Agent liefern", move || {
                                                        edit_text.set(nets.clone());
                                                        editing.set(Some((id, ename.clone(), cwrites, cactive)));
                                                    })
                                                },
                                                if cactive { switch.danger() } else { switch },
                                            ];
                                            view! { <ActionMenu items=items/> }.into_any()
                                        }}
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                        {move || editing.get().map(|(_, ename, _, _)| view! {
                            <form class="grant-form" on:submit=save_networks>
                                <span class="muted small-text">{tf!("Netze für „{}“ (leer = von überall):", ename)}</span>
                                <input id="agent-networks-edit" maxlength="1000" placeholder={t("z. B. 10.0.0.0/8, 192.168.10.0/24")}
                                    prop:value=move || edit_text.get() on:input=move |ev| edit_text.set(event_target_value(&ev))/>
                                <button class="btn sm pri" type="submit">{t("Speichern")}</button>
                                <button class="btn sm" type="button" on:click=move |_| editing.set(None)>{t("Abbrechen")}</button>
                            </form>
                        })}
                        <form class="grant-form" on:submit=create>
                            <input id="agent-name" class="note-input wide" required minlength="2" maxlength="60" placeholder={t("Name, z. B. Agent srv-mgmt01")} aria-label={t("Name des Agenten")}
                                prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                            <input id="agent-networks" class="note-input" maxlength="1000" placeholder={t("Nur aus Netzen (optional)")} aria-label={t("Erlaubte Netze")}
                                prop:value=move || networks.get() on:input=move |ev| networks.set(event_target_value(&ev))/>
                            <label class="check"><input id="agent-writes" type="checkbox" prop:checked=move || writes.get() on:change=move |ev| writes.set(event_target_checked(&ev))/>{t("darf genehmigte Änderungen umsetzen")}</label>
                            <label class="check"><input id="agent-enroll" type="checkbox" prop:checked=move || enroll.get() on:change=move |ev| enroll.set(event_target_checked(&ev))/>{t("mit Einmal-Code anmelden (empfohlen)")}</label>
                            <button id="agent-create" class="btn sm pri" type="submit"><Icon name="plus"/>{t("Agent anlegen")}</button>
                        </form>
                    </section>
                    <section class="card-box">
                        <h3>{t("IT-Aufgaben je Zielsystem")}</h3>
                        <p class="muted">{t("Wer genehmigte Änderungen umsetzt: eine Kontogruppe in Pakt, das Ticketsystem oder der Agent (braucht ein technisches Ziel im Katalog). Je Recht lässt sich im Katalog eine andere Gruppe eintragen.")}</p>
                        <div class="list">
                            {d.routes.clone().into_iter().map(|r| {
                                let system = r.system;
                                let mode = RwSignal::new(r.mode.slug().to_string());
                                let group = RwSignal::new(r.group_id.map(|g| g.to_string()).unwrap_or_default());
                                let groups = groups.clone();
                                let save = move |_| {
                                    let body = RouteInput { mode: FulfilMode::parse(&mode.get_untracked()), group_id: group.get_untracked().parse().ok() };
                                    spawn_local(async move {
                                        match api::patch_unit(&format!("/api/admin/routes/{}", system.slug()), &st.csrf(), &body).await {
                                            Ok(()) => {
                                                st.notify("Gespeichert.");
                                                refresh();
                                            }
                                            Err(err) => st.handle(err),
                                        }
                                    });
                                };
                                view! {
                                    <div class="list-row">
                                        <span><b>{t(system.label())}</b></span>
                                        <span>
                                            <select id={format!("route-mode-{}", system.slug())} aria-label={t("Weg")} on:change=move |ev| mode.set(event_target_value(&ev)) prop:value=move || mode.get()>
                                                {FulfilMode::ALL.into_iter().filter(|m| !(system == System::Manual && *m == FulfilMode::Agent)).map(|m| view! { <option value={m.slug()}>{t(m.label())}</option> }).collect_view()}
                                            </select>
                                        </span>
                                        <span>
                                            <select id={format!("route-group-{}", system.slug())} aria-label={t("Umsetzende")} on:change=move |ev| group.set(event_target_value(&ev)) prop:value=move || group.get()>
                                                <option value="">{t("Administratoren")}</option>
                                                {groups.into_iter().map(|g| view! { <option value={g.id.to_string()}>{g.name}</option> }).collect_view()}
                                            </select>
                                        </span>
                                        <button class="btn sm" on:click=save>{t("Speichern")}</button>
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    </section>
                    <div class="cards-2">
                        <section class="card-box">
                            <h3>{t("Ticketsystem")}</h3>
                            {if d.ticket.is_empty() {
                                view! { <p class="muted">{t("Nicht eingerichtet, siehe Verwaltung → Einstellungen.")}</p> }.into_any()
                            } else {
                                view! { <p><span class="tag ok">{t("eingerichtet")}</span>" "<span class="mono">{d.ticket.clone()}</span></p> }.into_any()
                            }}
                        </section>
                        <section class="card-box">
                            <h3>{t("Anmeldung mit Microsoft")}</h3>
                            {if d.sso.is_empty() {
                                view! { <p class="muted">{t("Nicht eingerichtet, siehe Verwaltung → Einstellungen.")}</p> }.into_any()
                            } else {
                                view! { <p><span class="tag ok">{t("eingerichtet")}</span>" "<span class="mono">{d.sso.clone()}</span></p> }.into_any()
                            }}
                        </section>
                    </div>
                    <crate::operations::ApiTokens/>
                }
                .into_any()
            }
        }}
    }
}

/// Does the account have an additional level? (For buttons on the reports page.)
pub fn has_duty(st: AppState, duty: Duty) -> bool {
    st.me.with(|me| me.as_ref().is_some_and(|me| me.has_duty(duty)))
}

#[cfg(test)]
mod tests {
    use super::listed;

    #[test]
    fn subtitle_matches_the_list() {
        assert_eq!(listed(12, 12, 2), "12 offene Aufgaben für 2 Personen.");
        assert_eq!(listed(1, 1, 1), "1 offene Aufgabe für 1 Person.");
        assert_eq!(listed(9, 4, 3), "9 Aufgaben für 3 Personen, davon 4 offen.");
        assert_eq!(listed(3, 0, 1), "3 Aufgaben für 1 Person, davon 0 offen.");
        assert_eq!(listed(1, 0, 1), "1 erledigte Aufgabe für 1 Person.");
        assert_eq!(listed(0, 0, 0), "Keine Aufgaben in dieser Auswahl.");
    }
}
