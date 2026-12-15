//! 'My team': slim page for managers. List of own employees, report entry and exit,
//! request rights or report them as 'no longer needed'. No technical details, no individual IT items.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{Change, PersonKind, RightKind, Risk, Status};
use model::team::{
    EquipmentState, NewTeamPerson, TeamCatalogItem, TeamEquipment, TeamExitInput, TeamForm, TeamMember,
    TeamPage as TeamData, TeamPersonView, TeamPhase, TeamRequest, TeamRevokeInput, TeamRightsInput, TeamRoleHintInput,
};

use crate::api;
use crate::i18n::t;
use crate::pages::{form_error, form_fail, german_date, loading};
use crate::state::{AppState, use_app};
use crate::widgets::Icon;
use crate::work::{shift_iso, today_iso};
use wasm_bindgen::JsCast;

/// State of the page: what is open and what has been loaded.
#[derive(Clone, Copy)]
struct Ui {
    data: RwSignal<Option<TeamData>>,
    /// Side window of a person.
    open: RwSignal<Option<i64>>,
    detail: RwSignal<Option<TeamPersonView>>,
    form: RwSignal<Option<TeamForm>>,
    new_open: RwSignal<bool>,
    rights_for: RwSignal<Option<(i64, String)>>,
    /// Person, catalogue entry, title.
    revoke: RwSignal<Option<(i64, i64, String)>>,
    /// Person, role, name of the role.
    role_hint: RwSignal<Option<(i64, i64, String)>>,
    exit_for: RwSignal<Option<TeamMember>>,
}

impl Ui {
    fn close_all(self) {
        self.open.set(None);
        self.new_open.set(false);
        self.rights_for.set(None);
        self.revoke.set(None);
        self.role_hint.set(None);
        self.exit_for.set(None);
    }

    /// Load questions, catalogue entries and colleagues once per form.
    fn ensure_form(self, st: AppState) {
        if self.form.get_untracked().is_some() {
            return;
        }
        spawn_local(async move {
            match api::get::<TeamForm>("/api/team/form").await {
                Ok(form) => {
                    self.form.try_set(Some(form));
                }
                Err(err) => st.handle(err),
            }
        });
    }
}

fn phase_text(m: &TeamMember) -> String {
    let text = match m.phase {
        TeamPhase::Leaving => {
            tf!("Austritt {} · IT {} von {}", german_date(&m.exit_date), m.progress_done, m.progress_total)
        }
        TeamPhase::Joining => tf!("ab {}", german_date(&m.entry_date)),
        TeamPhase::Left => t("ausgetreten").to_string(),
        TeamPhase::Active if m.status == Status::Suspended => t("ruht").to_string(),
        TeamPhase::Active => t("aktiv").to_string(),
    };
    if m.kind == PersonKind::External && m.phase != TeamPhase::Leaving && !m.exit_date.is_empty() {
        tf!("{} · befristet bis {}", text, german_date(&m.exit_date))
    } else {
        text
    }
}

fn phase_tone(phase: TeamPhase) -> &'static str {
    match phase {
        TeamPhase::Leaving => "tag warn",
        TeamPhase::Joining => "tag info",
        TeamPhase::Left => "tag",
        TeamPhase::Active => "tag ok",
    }
}

fn request_text(r: &TeamRequest) -> String {
    let what = match r.change {
        Change::Revoke => tf!("Entzug „{}“ beantragt", r.title),
        Change::Grant => tf!("„{}“ beantragt", r.title),
    };
    if r.waiting_for.is_empty() { what } else { tf!("{} · wartet auf {}", what, r.waiting_for) }
}

#[component]
pub fn TeamPage() -> impl IntoView {
    let st = use_app();
    let ui = Ui {
        data: RwSignal::new(None),
        open: RwSignal::new(None),
        detail: RwSignal::new(None),
        form: RwSignal::new(None),
        new_open: RwSignal::new(false),
        rights_for: RwSignal::new(None),
        revoke: RwSignal::new(None),
        role_hint: RwSignal::new(None),
        exit_for: RwSignal::new(None),
    };
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<TeamData>("/api/team").await {
                Ok(data) => {
                    ui.data.try_set(Some(data));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    Effect::new(move |_| {
        st.revision.get();
        let Some(id) = ui.open.get() else {
            ui.detail.set(None);
            return;
        };
        spawn_local(async move {
            match api::get::<TeamPersonView>(&format!("/api/team/persons/{id}")).await {
                Ok(detail) => {
                    ui.detail.try_set(Some(detail));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    // Escape closes side windows and dialogs, even if the focus is still in the list.
    let escape = window_event_listener(ev::keydown, move |event| {
        if event.key() == "Escape" {
            ui.close_all();
        }
    });
    on_cleanup(move || escape.remove());

    view! {
        <div class="pg" id="team-page">
            <header class="pg-head">
                <div>
                    <h1>{move || match ui.data.get() {
                        Some(d) if !d.area_name.is_empty() => tf!("Mein Team ({})", d.area_name),
                        _ => t("Mein Team").to_string(),
                    }}</h1>
                    <p class="pg-sub">{t("Deine Mitarbeitenden und ihre Rechte. Eintritte und Austritte meldest du hier; die IT bekommt alles, was zu tun ist.")}</p>
                </div>
                <div class="btns">
                    <button id="team-new" class="btn pri" on:click=move |_| { ui.ensure_form(st); ui.new_open.set(true); }>
                        <Icon name="plus"/>{t("Neue Person")}
                    </button>
                </div>
            </header>
            {move || match ui.data.get() {
                None => loading(),
                Some(d) => team_table(ui, d.members).into_any(),
            }}
            {move || ui.open.get().map(|_| person_drawer(st, ui))}
            <NewPersonDialog ui=ui/>
            <RightsDialog ui=ui/>
            <ReasonDialog ui=ui revoke=true/>
            <ReasonDialog ui=ui revoke=false/>
            <ExitDialog ui=ui/>
        </div>
    }
}

fn team_table(ui: Ui, members: Vec<TeamMember>) -> impl IntoView {
    let st = use_app();
    view! {
        <section class="card-box team-box">
            <table class="pt full team-table">
                <thead>
                    <tr><th>{t("Name")}</th><th>{t("Funktion")}</th><th>{t("Rechte")}</th><th>{t("Stand")}</th><th></th></tr>
                </thead>
                <tbody>
                    {members.into_iter().map(|m| {
                        let id = m.id;
                        let text = phase_text(&m);
                        let tone = phase_tone(m.phase);
                        let can_exit = matches!(m.phase, TeamPhase::Active | TeamPhase::Joining) && m.status != Status::Left;
                        let leaving = m.can_cancel;
                        let member = m.clone();
                        view! {
                            <tr class="team-row" data-id=id.to_string() on:click=move |_| ui.open.set(Some(id))>
                                <td><button class="linkbtn team-name" on:click=move |ev| { ev.stop_propagation(); ui.open.set(Some(id)); }>{m.name.clone()}</button></td>
                                <td>{m.function.clone()}</td>
                                <td>{m.grants}</td>
                                <td><span class=tone>{text}</span></td>
                                <td class="team-act">
                                    {if can_exit {
                                        view! {
                                            <button class="btn sm team-exit" on:click=move |ev| { ev.stop_propagation(); ui.exit_for.set(Some(member.clone())); }>
                                                {t("Austritt melden")}
                                            </button>
                                        }.into_any()
                                    } else if leaving {
                                        view! {
                                            <button class="btn sm team-cancel" on:click=move |ev| { ev.stop_propagation(); cancel_exit(st, id); }>
                                                {t("Austritt zurücknehmen")}
                                            </button>
                                        }.into_any()
                                    } else {
                                        ().into_any()
                                    }}
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </section>
    }
}

fn cancel_exit(st: AppState, id: i64) {
    spawn_local(async move {
        match api::post_unit(&format!("/api/team/persons/{id}/exit/cancel"), &st.csrf(), &()).await {
            Ok(()) => {
                st.notify(t("Austritt zurückgenommen."));
                st.reload();
            }
            Err(err) => st.handle(err),
        }
    });
}

fn person_drawer(st: AppState, ui: Ui) -> impl IntoView {
    let close = move || ui.open.set(None);
    view! {
        <div class="drawer-back" on:click=move |_| close()>
            <aside class="drawer team-drawer" role="dialog" aria-modal="true" aria-label={t("Person")} on:click=|ev| ev.stop_propagation()>
                {move || match ui.detail.get() {
                    None => loading(),
                    Some(p) => drawer_body(st, ui, p).into_any(),
                }}
            </aside>
        </div>
    }
}

fn drawer_body(st: AppState, ui: Ui, p: TeamPersonView) -> impl IntoView {
    let id = p.member.id;
    let name = p.member.name.clone();
    let active = !matches!(p.member.status, Status::Left | Status::Suspended);
    let revoking: Vec<String> =
        p.requests.iter().filter(|r| r.change == Change::Revoke).map(|r| r.title.clone()).collect();
    let sub = [p.member.function.clone(), p.email.clone()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let exit = (p.member.phase == TeamPhase::Leaving).then(|| {
        let reason = p.exit_reason.clone();
        view! {
            <div class="banner warn team-exit-info">
                <b>{tf!("Austritt zum {}", german_date(&p.member.exit_date))}{if p.exit_urgent { format!(" · {}", t("fristlos")) } else { String::new() }}</b>
                <span>{tf!("IT: {} von {} Punkten erledigt", p.member.progress_done, p.member.progress_total)}</span>
                {(!reason.is_empty()).then(|| view! { <small>{reason}</small> })}
            </div>
        }
    });
    let onboarding = (p.onboarding_total > 0).then(|| {
        view! { <p class="muted">{tf!("Eintritt: {} von {} Punkten noch offen", p.onboarding_open, p.onboarding_total)}</p> }
    });
    let requests = p.requests.clone();
    let equipment = p.equipment.clone();
    let name_for_rights = name.clone();
    view! {
        <header class="drawer-h">
            <div class="drawer-ht">
                <h3>{name.clone()}</h3>
                <small class="muted">{sub}</small>
            </div>
            <button class="icon-btn drawer-x" aria-label={t("Schließen")} on:click=move |_| ui.open.set(None)><Icon name="x"/></button>
        </header>
        <div class="drawer-b">
            {exit}
            {onboarding}
            {(!requests.is_empty()).then(|| view! {
                <section class="team-sec">
                    <h4>{t("Offene Anträge")}</h4>
                    <ul class="team-list">
                        {requests.iter().map(|r| view! { <li class="team-req">{request_text(r)}</li> }).collect_view()}
                    </ul>
                </section>
            })}
            {(!equipment.is_empty()).then(move || view! {
                <section class="team-sec team-equip">
                    <h4>{t("Ausstattung")}</h4>
                    <ul class="team-list">{equipment.into_iter().map(equipment_row).collect_view()}</ul>
                </section>
            })}
            <section class="team-sec">
                <h4>{t("Rechte")}</h4>
                {if p.grants.is_empty() {
                    view! { <p class="muted">{t("Keine Rechte.")}</p> }.into_any()
                } else {
                    RightKind::ALL.into_iter().filter(|kind| p.grants.iter().any(|g| g.kind == *kind)).map(|kind| view! {
                      <div class="team-kind">
                        <h5 class="team-kind-h"><span class="kind-ico"><Icon name={kind.icon()}/></span>{t(kind.label())}</h5>
                        <ul class="team-list">
                            {p.grants.iter().filter(|g| g.kind == kind).map(|g| {
                                let catalog_id = g.catalog_id;
                                let title = g.title.clone();
                                let mut facts = vec![g.section.clone(), tf!("seit {}", g.since)];
                                if !g.valid_until.is_empty() {
                                    facts.push(tf!("bis {}", g.valid_until));
                                }
                                let action = match g.role_id {
                                    Some(role_id) => {
                                        let role = g.role_name.clone();
                                        let label = tf!("über Rolle {}", role);
                                        view! {
                                            <small class="muted">{label}</small>
                                            {active.then(|| view! {
                                                <button class="btn sm team-role-hint" on:click=move |_| { ui.open.set(None); ui.role_hint.set(Some((id, role_id, role.clone()))); }>
                                                    {t("Rolle passt nicht mehr")}
                                                </button>
                                            })}
                                        }.into_any()
                                    }
                                    None if revoking.contains(&title) => view! { <span class="tag warn">{t("Entzug beantragt")}</span> }.into_any(),
                                    None if active => {
                                        let title = title.clone();
                                        view! {
                                            <button class="btn sm team-revoke" on:click=move |_| { ui.open.set(None); ui.revoke.set(Some((id, catalog_id, title.clone()))); }>
                                                {t("Nicht mehr nötig")}
                                            </button>
                                        }.into_any()
                                    }
                                    None => ().into_any(),
                                };
                                view! {
                                    <li class={if g.role_id.is_some() { "team-grant role" } else { "team-grant" }}>
                                        <span><b>{g.title.clone()}</b><small>{facts.join(" · ")}</small></span>
                                        <span class="team-grant-act">{action}</span>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                      </div>
                    }).collect_view().into_any()
                }}
            </section>
        </div>
        <footer class="drawer-f">
            <div class="btns">
                {active.then(|| view! {
                    <button id="team-request" class="btn pri" on:click=move |_| {
                        ui.ensure_form(st);
                        ui.open.set(None);
                        ui.rights_for.set(Some((id, name_for_rights.clone())));
                    }>{t("Recht beantragen")}</button>
                })}
            </div>
        </footer>
    }
}

/// 'Like': adopts the directly granted rights of a colleague (without the person themselves).
fn like_select(
    ui: Ui,
    chosen: RwSignal<Vec<i64>>,
    id: &'static str,
    except: impl Fn() -> Option<i64> + Send + Sync + Copy + 'static,
) -> impl IntoView {
    view! {
        <label class="field"><span>{t("Wie bei")}</span>
            <select id=id on:change=move |ev| {
                let value: i64 = event_target_value(&ev).parse().unwrap_or(0);
                let ids = ui.form.with_untracked(|f| f.as_ref().and_then(|f| f.colleagues.iter().find(|c| c.id == value).map(|c| c.catalog_ids.clone())));
                if let Some(ids) = ids {
                    let offered: Vec<i64> = ui.form.with_untracked(|f| f.as_ref().map(|f| f.catalog.iter().map(|c| c.id).collect()).unwrap_or_default());
                    chosen.update(|c| for id in ids { if offered.contains(&id) && !c.contains(&id) { c.push(id); } });
                }
            }>
                <option value="">{t("– Kollegin oder Kollegen wählen –")}</option>
                {move || ui.form.get().map(|f| f.colleagues.into_iter().filter(|c| Some(c.id) != except()).map(|c| view! {
                    <option value=c.id.to_string()>{format!("{} ({})", c.name, c.function)}</option>
                }).collect_view())}
            </select>
        </label>
    }
}

/// Icon for an equipment item by its name.
fn equipment_icon(title: &str) -> &'static str {
    let title = title.to_lowercase();
    if ["laptop", "notebook", "rechner", "pc"].iter().any(|w| title.contains(w)) {
        "laptop"
    } else if ["handy", "telefon", "phone", "smartphone", "mobil"].iter().any(|w| title.contains(w)) {
        "phone"
    } else if ["karte", "ausweis", "badge", "card"].iter().any(|w| title.contains(w)) {
        "card"
    } else if title.contains("schlüssel") || title.contains("key") {
        "key"
    } else {
        "clipboard"
    }
}

fn equipment_row(e: TeamEquipment) -> impl IntoView {
    let (tone, state, when) = match e.state {
        EquipmentState::Issued => ("tag ok", t("ausgegeben"), tf!("am {}", e.date)),
        EquipmentState::Ready => ("tag ok", t("bereitgestellt"), tf!("erledigt am {}", e.date)),
        EquipmentState::Requested => (
            "tag warn",
            t("beantragt, IT noch offen"),
            if e.date.is_empty() { String::new() } else { tf!("fällig {}", e.date) },
        ),
    };
    view! {
        <li class="team-equip-row">
            <span class="kind-ico"><Icon name=equipment_icon(&e.title)/></span>
            <b>{e.title.clone()}</b>
            <span class=tone>{state}</span>
            <small class="muted">{when}</small>
        </li>
    }
}

/// Does the search match the entry (title, area or type)?
fn hit(query: &str, c: &TeamCatalogItem) -> bool {
    query.is_empty()
        || c.title.to_lowercase().contains(query)
        || c.section.to_lowercase().contains(query)
        || t(c.kind.label()).to_lowercase().contains(query)
}

fn shown(visible: bool) -> &'static str {
    if visible { "" } else { "none" }
}

/// Selection from the catalogue: one collapsible group with ticks per type, inside by area, plus the search.
/// The groups are drawn once; search and selection only toggle visibility and ticks
/// (otherwise focus would be lost when ticking).
fn rights_picker(ui: Ui, chosen: RwSignal<Vec<i64>>, prefix: &'static str) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let q = Memo::new(move |_| query.get().trim().to_lowercase());
    let no_hits = move || {
        let q = q.get();
        !q.is_empty() && ui.form.with(|f| f.as_ref().is_some_and(|f| !f.catalog.iter().any(|c| hit(&q, c))))
    };
    view! {
        <div class="team-picker">
            <div class="kind-tools">
                <label class="field">
                    <span>{t("Recht suchen")}</span>
                    <input id=format!("{prefix}-search") type="search" autocomplete="off" placeholder={t("z. B. Postfach, Ordner, Lizenz")}
                        prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
                </label>
                <span class=format!("{prefix}-count kind-count") aria-live="polite">{move || match chosen.with(|c| c.len()) {
                    0 => t("Noch nichts gewählt").to_string(),
                    1 => t("1 Recht gewählt").to_string(),
                    n => tf!("{} Rechte gewählt", n),
                }}</span>
            </div>
            {move || match ui.form.get() {
                None => loading(),
                Some(f) => kind_groups(f.catalog, chosen, q).into_any(),
            }}
            {move || no_hits().then(|| view! { <p class="muted">{t("Nichts gefunden. Unten unter „Fehlt etwas?“ beschreiben.")}</p> })}
        </div>
    }
}

fn kind_groups(catalog: Vec<TeamCatalogItem>, chosen: RwSignal<Vec<i64>>, q: Memo<String>) -> impl IntoView {
    view! {
        <div class="kind-groups">
            {RightKind::ALL.into_iter().filter_map(|kind| {
                let items: Vec<TeamCatalogItem> = catalog.iter().filter(|c| c.kind == kind).cloned().collect();
                if items.is_empty() {
                    return None;
                }
                let ids: Vec<i64> = items.iter().map(|c| c.id).collect();
                let picked = move || chosen.with(|c| ids.iter().filter(|i| c.contains(i)).count());
                let opened = RwSignal::new(false);
                let hits = {
                    let items = items.clone();
                    Memo::new(move |_| q.with(|q| items.iter().filter(|c| hit(q, c)).count()))
                };
                let mut sections: Vec<String> = Vec::new();
                for c in &items {
                    if !sections.contains(&c.section) {
                        sections.push(c.section.clone());
                    }
                }
                let split = sections.len() > 1;
                let total = items.len();
                let body = sections.into_iter().map(|section| {
                    let in_section: Vec<TeamCatalogItem> = items.iter().filter(|c| c.section == section).cloned().collect();
                    let probe = in_section.clone();
                    let any = Memo::new(move |_| q.with(|q| probe.iter().any(|c| hit(q, c))));
                    view! {
                        {split.then(|| view! { <p class="kind-sub" style:display=move || shown(any.get())>{section.clone()}</p> })}
                        {in_section.into_iter().map(|c| kind_item(c, chosen, q)).collect_view()}
                    }
                }).collect_view();
                Some(view! {
                    <details class="kind-grp" data-kind=kind.slug() style:display=move || shown(hits.get() > 0)
                        prop:open=move || if q.get().is_empty() { opened.get() } else { hits.get() > 0 }
                        on:toggle=move |ev| {
                            if q.get_untracked().is_empty() {
                                let open = ev.target().and_then(|el| el.dyn_into::<web_sys::HtmlDetailsElement>().ok()).is_some_and(|d| d.open());
                                opened.set(open);
                            }
                        }>
                        <summary class="kind-h">
                            <span class="kind-ico"><Icon name={kind.icon()}/></span>
                            <b>{t(kind.label())}</b>
                            <small class="muted">{if total == 1 { t("1 Eintrag").to_string() } else { tf!("{} Einträge", total) }}</small>
                            {move || match picked() {
                                0 => ().into_any(),
                                n => view! { <span class="tag info">{tf!("{} gewählt", n)}</span> }.into_any(),
                            }}
                        </summary>
                        <div class="kind-body">{body}</div>
                    </details>
                })
            }).collect_view()}
        </div>
    }
}

fn kind_item(c: TeamCatalogItem, chosen: RwSignal<Vec<i64>>, q: Memo<String>) -> impl IntoView {
    let id = c.id;
    let probe = c.clone();
    view! {
        <label class="check kind-item" title=c.description.clone() style:display=move || shown(q.with(|q| hit(q, &probe)))>
            <input type="checkbox" class="kind-pick" prop:checked=move || chosen.with(|v| v.contains(&id))
                on:change=move |ev| {
                    let on = event_target_checked(&ev);
                    chosen.update(|v| {
                        v.retain(|x| *x != id);
                        if on {
                            v.push(id);
                        }
                    });
                }/>
            <span>{c.title.clone()}</span>
            {(c.risk == Risk::High).then(|| view! { <span class="tag bad">{t("hohes Risiko")}</span> })}
        </label>
    }
}

#[component]
fn NewPersonDialog(ui: Ui) -> impl IntoView {
    let st = use_app();
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let entry = RwSignal::new(String::new());
    let function = RwSignal::new(String::new());
    let external = RwSignal::new(false);
    let end = RwSignal::new(String::new());
    let answers = RwSignal::new(Vec::<i64>::new());
    let chosen = RwSignal::new(Vec::<i64>::new());
    let missing = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if ui.new_open.get() {
            for signal in [name, email, entry, function, end, missing] {
                signal.set(String::new());
            }
            entry.set(shift_iso(&today_iso(), 14));
            external.set(false);
            answers.set(Vec::new());
            chosen.set(Vec::new());
            error.set(None);
        }
    });
    let close = move || ui.new_open.set(false);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = NewTeamPerson {
            name: name.get_untracked(),
            email: email.get_untracked(),
            entry_date: entry.get_untracked(),
            function: function.get_untracked(),
            kind: if external.get_untracked() { PersonKind::External } else { PersonKind::Employee },
            exit_date: end.get_untracked(),
            answers: answers.get_untracked(),
            catalog_ids: chosen.get_untracked(),
            missing: missing.get_untracked(),
        };
        spawn_local(async move {
            let result = api::post::<_, TeamMember>("/api/team/persons", &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(m) => {
                    ui.new_open.set(false);
                    st.notify(tf!("Eintritt gemeldet: {}. Die IT und die Freigaben sind informiert.", m.name));
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || ui.new_open.get()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id="team-new-dialog" class="dialog wide team-dialog" role="dialog" aria-modal="true" aria-labelledby="tn-title"
                    on:click=|ev| ev.stop_propagation() on:submit=submit>
                    <h3 id="tn-title">{t("Eintritt melden")}</h3>
                    <div class="form-grid">
                        <label class="field"><span>{t("Name")}</span>
                            <input id="tn-name" required minlength="2" maxlength="120" autocomplete="off" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/></label>
                        <label class="field"><span>{t("E-Mail (optional)")}</span>
                            <input id="tn-email" type="email" maxlength="200" autocomplete="off" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev))/></label>
                        <label class="field"><span>{t("Erster Arbeitstag")}</span>
                            <input id="tn-entry" type="date" required prop:value=move || entry.get() on:input=move |ev| entry.set(event_target_value(&ev))/></label>
                        <label class="field"><span>{t("Funktion")}</span>
                            <input id="tn-function" required maxlength="80" autocomplete="off" prop:value=move || function.get() on:input=move |ev| function.set(event_target_value(&ev))/></label>
                        <label class="check full"><input id="tn-external" type="checkbox" prop:checked=move || external.get() on:change=move |ev| external.set(event_target_checked(&ev))/>
                            {t("Extern (befristet, z. B. Leiharbeit)")}</label>
                        {move || external.get().then(|| view! {
                            <label class="field"><span>{t("Vertragsende")}</span>
                                <input id="tn-end" type="date" required prop:value=move || end.get() on:input=move |ev| end.set(event_target_value(&ev))/></label>
                        })}
                    </div>
                    <fieldset class="team-fs">
                        <legend>{t("Ausstattung")}</legend>
                        {move || match ui.form.get() {
                            None => loading(),
                            Some(f) if f.questions.is_empty() => view! { <p class="muted">{t("Keine Fragen hinterlegt.")}</p> }.into_any(),
                            Some(f) => f.questions.into_iter().map(|q| {
                                let qid = q.template_id;
                                view! {
                                    <label class="check tn-question" title=q.hint.clone()>
                                        <input type="checkbox" prop:checked=move || answers.get().contains(&qid)
                                            on:change=move |ev| {
                                                let on = event_target_checked(&ev);
                                                answers.update(|a| { a.retain(|x| *x != qid); if on { a.push(qid); } });
                                            }/>
                                        {q.title}
                                    </label>
                                }
                            }).collect_view().into_any(),
                        }}
                    </fieldset>
                    <fieldset class="team-fs">
                        <legend>{t("Rechte")}</legend>
                        {like_select(ui, chosen, "tn-like", || None)}
                        {rights_picker(ui, chosen, "tn")}
                        <label class="field"><span>{t("Fehlt etwas?")}</span>
                            <input id="tn-missing" maxlength="200" autocomplete="off" placeholder={t("Recht, das es noch nicht gibt, z. B. Adobe Creative Cloud")}
                                prop:value=move || missing.get() on:input=move |ev| missing.set(event_target_value(&ev))/></label>
                    </fieldset>
                    {form_error(error)}
                    <div class="btns">
                        <button id="tn-submit" class="btn pri" type="submit" disabled=move || busy.get()>{t("Eintritt melden")}</button>
                        <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}

#[component]
fn RightsDialog(ui: Ui) -> impl IntoView {
    let st = use_app();
    let chosen = RwSignal::new(Vec::<i64>::new());
    let missing = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if ui.rights_for.get().is_some() {
            chosen.set(Vec::new());
            missing.set(String::new());
            reason.set(String::new());
            error.set(None);
        }
    });
    let close = move || ui.rights_for.set(None);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some((id, _)) = ui.rights_for.get_untracked() else { return };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = TeamRightsInput {
            catalog_ids: chosen.get_untracked(),
            missing: missing.get_untracked(),
            reason: reason.get_untracked(),
        };
        let asked = body.catalog_ids.len();
        spawn_local(async move {
            let result =
                api::post::<_, Vec<TeamRequest>>(&format!("/api/team/persons/{id}/requests"), &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(made) => {
                    ui.rights_for.set(None);
                    // The server skips what exists already and what has been requested.
                    let skipped = asked.saturating_sub(made.len());
                    st.notify(if skipped == 0 {
                        t("Recht beantragt. Die Freigabe läuft, du siehst den Stand an der Person.").to_string()
                    } else {
                        tf!(
                            "{} beantragt, {} übersprungen: hat die Person schon oder ist schon beantragt.",
                            made.len(),
                            skipped
                        )
                    });
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || ui.rights_for.get().is_some()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id="team-rights-dialog" class="dialog wide team-dialog" role="dialog" aria-modal="true" aria-labelledby="tr-title"
                    on:click=|ev| ev.stop_propagation() on:submit=submit>
                    <h3 id="tr-title">{move || tf!("Recht beantragen für {}", ui.rights_for.get().map(|(_, n)| n).unwrap_or_default())}</h3>
                    {like_select(ui, chosen, "tr-like", move || ui.rights_for.get_untracked().map(|(id, _)| id))}
                    {rights_picker(ui, chosen, "tr")}
                    <label class="field"><span>{t("Fehlt etwas?")}</span>
                        <input id="tr-missing" maxlength="200" autocomplete="off" prop:value=move || missing.get() on:input=move |ev| missing.set(event_target_value(&ev))/></label>
                    <label class="field"><span>{t("Begründung")}</span>
                        <textarea id="tr-reason" rows="2" required minlength="3" maxlength="480" placeholder={t("Wofür wird das Recht gebraucht?")}
                            prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea></label>
                    {form_error(error)}
                    <div class="btns">
                        <button id="tr-submit" class="btn pri" type="submit" disabled=move || busy.get()>{t("Beantragen")}</button>
                        <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}

/// Ask for a reason: 'No longer needed' (`revoke`) or 'Role no longer fits'.
#[component]
fn ReasonDialog(ui: Ui, revoke: bool) -> impl IntoView {
    let st = use_app();
    let target = if revoke { ui.revoke } else { ui.role_hint };
    let prefix = if revoke { "trv" } else { "trh" };
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if target.get().is_some() {
            reason.set(String::new());
            error.set(None);
        }
    });
    let close = move || target.set(None);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some((person, item, _)) = target.get_untracked() else { return };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let text = reason.get_untracked();
        spawn_local(async move {
            let result = if revoke {
                api::post::<_, TeamRequest>(
                    &format!("/api/team/persons/{person}/revoke"),
                    &st.csrf(),
                    &TeamRevokeInput { catalog_id: item, reason: text },
                )
                .await
                .map(|_| ())
            } else {
                api::post_unit(
                    &format!("/api/team/persons/{person}/role-hint"),
                    &st.csrf(),
                    &TeamRoleHintInput { role_id: item, reason: text },
                )
                .await
            };
            busy.set(false);
            match result {
                Ok(()) => {
                    target.set(None);
                    st.notify(if revoke { t("Entzug beantragt.") } else { t("Hinweis an die Verwaltung geschickt.") });
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || target.get().is_some()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id=if revoke { "team-revoke-dialog" } else { "team-role-dialog" } class="dialog" role="dialog" aria-modal="true"
                    aria-labelledby=format!("{prefix}-title") on:click=|ev| ev.stop_propagation() on:submit=submit>
                    <h3 id=format!("{prefix}-title")>{move || {
                        let what = target.get().map(|(_, _, title)| title).unwrap_or_default();
                        if revoke { tf!("„{}“ nicht mehr nötig", what) } else { tf!("Rolle „{}“ passt nicht mehr", what) }
                    }}</h3>
                    <p class="muted">{if revoke {
                        t("Das wird ein Antrag auf Entzug. Jemand anderes gibt ihn frei, danach entfernt die IT das Recht.")
                    } else {
                        t("Rollen verwaltet die Verwaltung des Bereichs. Sie bekommt deinen Hinweis.")
                    }}</p>
                    <label class="field"><span>{t("Begründung")}</span>
                        <textarea id=format!("{prefix}-reason") rows="2" required minlength="3" maxlength="480"
                            prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea></label>
                    {form_error(error)}
                    <div class="btns">
                        <button id=format!("{prefix}-submit") class="btn pri" type="submit" disabled=move || busy.get()>{t("Senden")}</button>
                        <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}

#[component]
fn ExitDialog(ui: Ui) -> impl IntoView {
    let st = use_app();
    let date = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let urgent = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        if ui.exit_for.get().is_some() {
            date.set(String::new());
            reason.set(String::new());
            urgent.set(false);
            error.set(None);
        }
    });
    let close = move || ui.exit_for.set(None);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(m) = ui.exit_for.get_untracked() else { return };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = TeamExitInput {
            date: date.get_untracked(),
            reason: reason.get_untracked(),
            urgent: urgent.get_untracked(),
        };
        spawn_local(async move {
            let result = api::post_unit(&format!("/api/team/persons/{}/exit", m.id), &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(()) => {
                    ui.exit_for.set(None);
                    st.notify(tf!("Austritt gemeldet: {}. Die IT hat ihre Liste bekommen.", m.name));
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || ui.exit_for.get().is_some()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id="team-exit-dialog" class="dialog" role="dialog" aria-modal="true" aria-labelledby="te-title"
                    on:click=|ev| ev.stop_propagation() on:submit=submit>
                    <h3 id="te-title">{move || tf!("Austritt melden: {}", ui.exit_for.get().map(|m| m.name).unwrap_or_default())}</h3>
                    <p class="muted">{t("Die IT bekommt sofort ihre Liste: Konten sperren, Rechte entziehen, Geräte zurücknehmen. Du siehst hier den Fortschritt.")}</p>
                    <label class="field"><span>{t("Letzter Arbeitstag")}</span>
                        <input id="te-date" type="date" required min=today_iso() prop:value=move || date.get() on:input=move |ev| date.set(event_target_value(&ev))/></label>
                    <label class="field"><span>{t("Grund")}</span>
                        <textarea id="te-reason" rows="2" required minlength="3" maxlength="480" placeholder={t("z. B. eigene Kündigung, Vertragsende")}
                            prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea></label>
                    <label class="check"><input id="te-urgent" type="checkbox" prop:checked=move || urgent.get() on:change=move |ev| urgent.set(event_target_checked(&ev))/>
                        {t("Fristlos: Die IT wird sofort mit Vorrang benachrichtigt.")}</label>
                    {form_error(error)}
                    <div class="btns">
                        <button id="te-submit" class="btn pri" type="submit" disabled=move || busy.get()>{t("Austritt melden")}</button>
                        <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}
