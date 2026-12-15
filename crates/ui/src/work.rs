//! 'My tasks': everything waiting for the account, on one page. Each section uses the
//! building blocks of its actual page (request row, fulfilment task, checklist item).

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    Change, ChecklistItemView, ExpiringGrant, MyWork, NewRequest, RequestView, Risk, TaskStatus, TaskView,
};

use crate::api;
use crate::connect::task_line;
use crate::equipment::checklist_row;
use crate::i18n::t;
use crate::pages::{form_error, form_fail, loading};
use crate::state::{Page, use_app};
use crate::widgets::{Icon, person_groups, tag_class, waiting_text};

/// ISO date `YYYY-MM-DD` shifted by `days` days (computed in UTC, without time-zone jump).
pub(crate) fn shift_iso(iso: &str, days: i32) -> String {
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(&format!("{iso}T00:00:00Z")));
    if date.get_time().is_nan() {
        return String::new();
    }
    date.set_utc_date((date.get_utc_date() as i32 + days) as u32);
    format!("{:04}-{:02}-{:02}", date.get_utc_full_year(), date.get_utc_month() + 1, date.get_utc_date())
}

pub(crate) fn today_iso() -> String {
    let now = js_sys::Date::new_0();
    format!("{:04}-{:02}-{:02}", now.get_full_year(), now.get_month() + 1, now.get_date())
}

/// Dialog 'Extend': creates a request with a new end date; the approval chain is the same as when granting.
#[component]
fn ExtendDialog(open: RwSignal<Option<ExpiringGrant>>) -> impl IntoView {
    let st = use_app();
    let until = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // On opening: suggestion three months after the current end, at most up to the maximum duration.
    Effect::new(move |_| {
        if let Some(g) = open.get() {
            let latest = g.max_days.map(|days| shift_iso(&today_iso(), days));
            let mut proposal = shift_iso(&g.valid_until_iso, 91);
            if let Some(latest) = latest.filter(|l| !l.is_empty() && *l < proposal) {
                proposal = latest;
            }
            until.set(proposal);
            reason.set(String::new());
            error.set(None);
        }
    });
    let close = move || open.set(None);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(g) = open.get_untracked() else { return };
        if busy.get_untracked() {
            return;
        }
        let Some(catalog_id) = g.catalog_id else { return };
        busy.set(true);
        error.set(None);
        let body = NewRequest {
            person_id: g.person_id,
            catalog_id: Some(catalog_id),
            role_id: None,
            change: Change::Grant,
            reason: reason.get_untracked(),
            valid_until: until.get_untracked(),
            hours: None,
        };
        spawn_local(async move {
            let result = api::post::<_, RequestView>("/api/requests", &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(_) => {
                    open.set(None);
                    st.notify(t("Verlängerung beantragt. Jemand mit „Verwalten“ entscheidet."));
                    st.reload();
                }
                Err(err) => form_fail(st, error, err),
            }
        });
    };
    view! {
        <Show when=move || open.get().is_some()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id="extend-dialog" class="dialog" role="dialog" aria-modal="true" aria-labelledby="extend-title" on:click=|ev| ev.stop_propagation()
                    on:keydown=move |ev| if ev.key() == "Escape" { close(); }
                    on:submit=submit>
                    {move || open.get().map(|g| view! {
                        <h3 id="extend-title">{tf!("„{}“ verlängern", g.title)}</h3>
                        <p class="muted">{tf!("{} hat das Recht bis {}. Die Verlängerung ist ein Antrag und braucht dieselben Freigaben wie das Erteilen.", g.person_name, g.valid_until)}</p>
                    })}
                    <label class="field">
                        <span>{t("Neues Enddatum")}</span>
                        <input id="extend-until" type="date" required prop:value=move || until.get()
                            min=move || open.get().map(|g| shift_iso(&g.valid_until_iso, 1)).unwrap_or_default()
                            max=move || open.get().and_then(|g| g.max_days).map(|days| shift_iso(&today_iso(), days)).unwrap_or_default()
                            on:input=move |ev| until.set(event_target_value(&ev))/>
                    </label>
                    <label class="field">
                        <span>{t("Begründung")}</span>
                        <textarea id="extend-reason" autofocus rows="3" required minlength="3" maxlength="480" placeholder={t("Warum wird das Recht weiter gebraucht?")}
                            prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
                    </label>
                    {form_error(error)}
                    <div class="btns">
                        <button class="btn pri" type="submit" disabled=move || busy.get()>{t("Verlängerung beantragen")}</button>
                        <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                    </div>
                </form>
            </div>
        </Show>
    }
}

#[component]
pub fn WorkPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<MyWork>);
    // Expanded person blocks survive the reload after an action.
    let opened = RwSignal::new(Vec::<String>::new());
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<MyWork>("/api/my/work").await {
                Ok(work) => {
                    st.work_total.set(work.total);
                    data.try_set(Some(work));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Meine Aufgaben")}</h1>
                    <p class="pg-sub">{t("Alles, wofür du gerade zuständig bist. Erledigtes verschwindet von selbst.")}</p>
                </div>
            </header>
            {move || match data.get() {
                None => loading(),
                Some(w) if w.total == 0 => view! {
                    <div class="ph work-empty">
                        <div class="ph-ico"><Icon name="check"/></div>
                        <h2>{t("Nichts zu tun")}</h2>
                        <p>{t("Gerade wartet nichts auf dich. Neue Aufgaben erscheinen hier und bei der Glocke.")}</p>
                    </div>
                }.into_any(),
                Some(w) => work_view(w, opened).into_any(),
            }}
        </div>
    }
}

fn section_head(title: &'static str, count: usize, hint: &'static str) -> impl IntoView {
    view! {
        <div class="work-h">
            <h3>{t(title)}<span class="work-n">{count}</span></h3>
            <p class="muted small-text">{t(hint)}</p>
        </div>
    }
}

fn count_text(n: usize, one: &'static str, many: &'static str) -> String {
    if n == 1 { format!("1 {}", t(one)) } else { format!("{n} {}", t(many)) }
}

/// Header of a person group for approvals: count, highest risk, how long already.
fn decide_summary(list: &[RequestView]) -> AnyView {
    let risk = list.iter().map(|r| r.risk).max_by_key(|r| match r {
        Risk::High => 2,
        Risk::Medium => 1,
        Risk::Low => 0,
    });
    let days = list.iter().map(|r| r.waiting_days).max().unwrap_or(0);
    view! {
        <span>{count_text(list.len(), "Antrag", "Anträge")}</span>
        {risk.map(|r| view! { <span class={tag_class(r.tone())}>{tf!("Risiko {}", t(r.label()))}</span> })}
        <span class="muted">{waiting_text(days)}</span>
    }
    .into_any()
}

pub(crate) fn task_key(tk: &TaskView) -> crate::widgets::PersonKey {
    (tk.person_id, tk.person_name.clone(), tk.person_info.clone())
}

/// Header of a person group for IT tasks: count, failed ones, how long already.
pub(crate) fn task_summary(list: &[TaskView]) -> AnyView {
    let failed = list.iter().filter(|tk| tk.status == TaskStatus::Failed).count();
    let open = list.iter().filter(|tk| tk.status.is_open()).count();
    let days = list.iter().filter(|tk| tk.status.is_open()).map(|tk| tk.waiting_days).max();
    view! {
        <span>{count_text(list.len(), "Aufgabe", "Aufgaben")}</span>
        {(open > 0 && open < list.len()).then(|| view! { <span class="tag info">{tf!("{} offen", open)}</span> })}
        {(failed > 0).then(|| view! { <span class="tag bad">{tf!("{} fehlgeschlagen", failed)}</span> })}
        {days.map(|d| view! { <span class="muted">{waiting_text(d)}</span> })}
    }
    .into_any()
}

/// Header of a person group for checklists: count and overdue ones.
fn checklist_summary(list: &[ChecklistItemView]) -> AnyView {
    let overdue = list.iter().filter(|i| i.overdue).count();
    let leave = list.iter().any(|i| i.kind == "leave");
    view! {
        <span>{count_text(list.len(), "Punkt", "Punkte")}</span>
        <span class="tag neutral">{if leave { t("Austritt") } else { t("Eintritt") }}</span>
        {(overdue > 0).then(|| view! { <span class="tag bad">{tf!("{} überfällig", overdue)}</span> })}
    }
    .into_any()
}

fn work_view(w: MyWork, opened: RwSignal<Vec<String>>) -> impl IntoView {
    let st = use_app();
    let extend = RwSignal::new(None::<ExpiringGrant>);
    // Wide screens: on the left what one works through (per person), on the right the short lists. Two columns only
    // if both sides show something; narrow shows everything stacked.
    let main = !(w.decide.is_empty() && w.tasks.is_empty() && w.checklist.is_empty());
    let side = !(w.reviews.is_empty() && w.expiring.is_empty() && w.admin_changes.is_empty() && w.returns.is_empty());
    let work_class = if main && side { "work-grid two" } else { "work-grid" };
    view! {
        <ExtendDialog open=extend/>
        <div class="work-jump" role="navigation" aria-label={t("Abschnitte")}>
            {[
                ("Freigaben", w.decide.len(), "work-decide"),
                ("IT-Aufgaben", w.tasks.len(), "work-tasks"),
                ("Checklisten", w.checklist.len(), "work-checklist"),
                ("Rezertifizierung", w.reviews.iter().map(|r| r.open_for_me as usize).sum(), "work-reviews"),
                ("Befristungen", w.expiring.len(), "work-expiring"),
                ("Verwaltung", w.admin_changes.len(), "work-admin"),
                ("Rückgaben", w.returns.len(), "work-returns"),
            ]
            .into_iter()
            .filter(|(_, n, _)| *n > 0)
            .map(|(label, n, id)| view! {
                <button class="chip" on:click=move |_| {
                    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(id)) {
                        el.scroll_into_view();
                    }
                }>{t(label)}<small>{n}</small></button>
            })
            .collect_view()}
        </div>
        <div class=work_class>
            <div class="work-main">
                {(!w.decide.is_empty()).then(|| view! {
                    <section id="work-decide" class="card-box">
                        {section_head("Freigaben", w.decide.len(), "Anträge, die du entscheiden darfst.")}
                        {person_groups(
                            opened,
                            "decide",
                            w.decide,
                            |r| (Some(r.person_id), r.person_name.clone(), r.area_name.clone()),
                            decide_summary,
                            move |r| crate::pages::request_row(st, r, None).into_any(),
                            "req-table",
                        )}
                    </section>
                })}
                {(!w.tasks.is_empty()).then(|| view! {
                    <section id="work-tasks" class="card-box">
                        {section_head("IT-Aufgaben", w.tasks.len(), "Genehmigte Änderungen, die deine Gruppe im Zielsystem umsetzt.")}
                        {person_groups(opened, "tasks", w.tasks, task_key, task_summary, move |tk| task_line(st, tk).into_any(), "list tasks")}
                    </section>
                })}
                {(!w.checklist.is_empty()).then(|| view! {
                    <section id="work-checklist" class="card-box">
                        {section_head("Checklisten", w.checklist.len(), "Punkte aus Ein- und Austritten, für die du oder deine Gruppe zuständig seid.")}
                        {person_groups(
                            opened,
                            "checklist",
                            w.checklist,
                            |i| (i.person_id, i.person_name.clone(), i.person_info.clone()),
                            checklist_summary,
                            move |item| checklist_row(st, item, true).into_any(),
                            "list",
                        )}
                    </section>
                })}
            </div>
            <div class="work-side">
                {(!w.reviews.is_empty()).then(|| view! {
                    <section id="work-reviews" class="card-box">
                        {section_head("Rezertifizierung", w.reviews.iter().map(|r| r.open_for_me as usize).sum(), "Laufende Prüfungen mit Einträgen, die du entscheiden sollst.")}
                        <div class="list">
                            {w.reviews.into_iter().map(|r| {
                                let id = r.id;
                                view! {
                                    <div class="list-row">
                                        <span><b>{r.title.clone()}</b><small>{r.area_name.clone()}</small></span>
                                        <span class={if r.overdue { "warn-text" } else { "muted" }}>{tf!("fällig {}", r.due)}</span>
                                        <span class="tag info">{tf!("{} offen für dich", r.open_for_me)}</span>
                                        <button class="btn sm" on:click=move |_| st.go(Page::Review(id))>{t("Öffnen")}</button>
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    </section>
                })}
                {(!w.expiring.is_empty()).then(|| view! {
                    <section id="work-expiring" class="card-box">
                        {section_head("Befristungen", w.expiring.len(), "Befristete Rechte deiner Leute, die in den nächsten 14 Tagen enden. Wird ein Recht weiter gebraucht, beantrage die Verlängerung, sonst endet es von selbst.")}
                        <div class="list">
                            {w.expiring.into_iter().map(|g| {
                                let person = g.person_id;
                                let when = match g.days_left { 0 => t("heute").to_string(), 1 => t("morgen").to_string(), d => tf!("in {} Tagen", d) };
                                let why = match g.why.as_str() {
                                    "Führungskraft" => t("als Führungskraft"),
                                    "Sponsor" => t("als Sponsor"),
                                    _ => t("Verwalten im Bereich"),
                                };
                                let extendable = g.catalog_id.is_some();
                                let label = tf!("„{}“ für {} verlängern", g.title, g.person_name);
                                let item = g.clone();
                                view! {
                                    <div class="list-row">
                                        <span><button class="linkbtn" on:click=move |_| st.go(Page::Person(person))>{g.person_name.clone()}</button><small>{g.area_name.clone()}</small></span>
                                        <span>{g.title.clone()}<small>{tf!("bis {}", g.valid_until)}</small></span>
                                        <span class={if g.days_left <= 3 { "tag warn" } else { "tag neutral" }}>{tf!("endet {}", when)}</span>
                                        {if extendable {
                                            view! { <button class="btn sm extend-btn" aria-label=label title=why on:click=move |_| extend.set(Some(item.clone()))>{t("Verlängern")}</button> }.into_any()
                                        } else {
                                            view! { <span class="muted small-text">{why}</span> }.into_any()
                                        }}
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    </section>
                })}
                {(!w.admin_changes.is_empty()).then(|| view! {
                    <section id="work-admin" class="card-box">
                        {section_head("Verwaltung bestätigen", w.admin_changes.len(), "Änderungen, die ein anderer Administrator beantragt hat und die erst mit deiner Bestätigung gelten.")}
                        <div class="list">
                            {w.admin_changes.into_iter().map(|c| view! {
                                <div class="list-row">
                                    <span><b>{crate::i18n::tr(&c.summary)}</b><small>{tf!("beantragt von {} am {}", c.requested_by, c.requested)}</small></span>
                                    <span></span>
                                    <span><span class="tag warn">{t("wartet")}</span></span>
                                    <button class="btn sm" on:click=move |_| st.go(Page::Admin(crate::state::AdminTab::Changes))>{t("Zu den Bestätigungen")}</button>
                                </div>
                            }).collect_view()}
                        </div>
                    </section>
                })}
                {(!w.returns.is_empty()).then(|| view! {
                    <section id="work-returns" class="card-box">
                        {section_head("Rückgaben", w.returns.len(), "Ausgegebene Schlüssel, Karten und Geräte, die bald oder schon zurück sein sollten.")}
                        <div class="list">
                            {w.returns.into_iter().map(|i| view! {
                                <div class="list-row">
                                    <span><b>{i.asset_label.clone()}</b><small>{t(i.asset_kind.label())}</small></span>
                                    <span>{i.person_name.clone()}<small>{tf!("ausgegeben {} von {}", i.issued, i.issued_by)}</small></span>
                                    <span class={if i.overdue { "tag bad" } else { "tag warn" }}>{tf!("zurück bis {}", i.due_back)}</span>
                                    <button class="btn sm" on:click=move |_| st.go(Page::Equipment)>{t("Zu Geräten und Checklisten")}</button>
                                </div>
                            }).collect_view()}
                        </div>
                    </section>
                })}
            </div>
        </div>
    }
}
