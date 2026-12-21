//! Page of a single request (`#antrag<ID>`): what changes for the person, who still decides, and the
//! decision itself. Critical requests (high risk or segregation of duties) are decided only here.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{ImpactItem, ImpactState, RequestImpact, RequestStatus, RequestView};

use crate::api::{self, ApiError};
use crate::i18n::t;
use crate::pages::{comments_view, loading, pending_approval};
use crate::state::{AppState, Page, use_app};
use crate::widgets::{Icon, tag_class};

#[component]
pub fn RequestPage(id: i64) -> impl IntoView {
    let st = use_app();
    // None: loading; Some(None): not found or not visible.
    let data = RwSignal::new(None::<Option<(RequestView, RequestImpact)>>);
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            let request = api::get::<RequestView>(&format!("/api/requests/{id}")).await;
            let impact = api::get::<RequestImpact>(&format!("/api/requests/{id}/impact")).await;
            match (request, impact) {
                (Ok(r), Ok(i)) => {
                    data.try_set(Some(Some((r, i))));
                }
                (Err(err), _) | (_, Err(err)) if session_error(&err) => st.handle(err),
                _ => {
                    data.try_set(Some(None));
                }
            }
        });
    });
    view! {
        <div class="pg" id="request-page">
            {move || match data.get() {
                None => loading(),
                Some(None) => missing(st).into_any(),
                Some(Some((r, i))) => request_view(st, r, i).into_any(),
            }}
        </div>
    }
}

fn session_error(err: &ApiError) -> bool {
    matches!(err, ApiError::Unauthorized | ApiError::MfaPending | ApiError::MfaSetup | ApiError::PasswordChange)
}

fn missing(st: AppState) -> impl IntoView {
    view! {
        <div class="card-box rq-missing">
            <h3>{t("Antrag nicht gefunden")}</h3>
            <p class="muted">{t("Den Antrag gibt es nicht oder er liegt in einem Bereich, den du nicht siehst.")}</p>
            <button class="btn" on:click=move |_| st.go(Page::Requests)>{t("Zur Antragsliste")}</button>
        </div>
    }
}

fn request_view(st: AppState, r: RequestView, impact: RequestImpact) -> impl IntoView {
    let id = r.id;
    let person = r.person_id;
    let conflict = !r.conflict.is_empty();
    let until = r.hours.map(|h| tf!("{} Stunden", h)).unwrap_or_else(|| {
        if r.valid_until.is_empty() { t("unbefristet").into() } else { tf!("bis {}", r.valid_until) }
    });
    let today: Vec<ImpactItem> = impact.items.iter().filter(|i| i.state != ImpactState::Added).cloned().collect();
    let after = impact.items.clone();
    let risk_icon = (r.risk == model::dto::Risk::High).then(|| view! { <Icon name="alert"/> });
    view! {
        <nav class="rq-crumbs" aria-label={t("Pfad")}>
            <button class="linklike" on:click=move |_| st.go(Page::Requests)>{t("Anträge")}</button>
            <span class="rg-sep">"/"</span>
            <span class="mono">{format!("#{id}")}</span>
        </nav>
        <header class="pg-head rq-head">
            <div>
                <h1>{format!("{} „{}“", t(r.change.label()), r.what)}</h1>
                <p class="pg-sub">
                    <button class="req-person" on:click=move |_| st.go(Page::Person(person))>{r.person_name.clone()}</button>
                    " · " {r.area_name.clone()}
                    " · " {tf!("beantragt von {} am {}", r.requested_by, r.created)}
                </p>
            </div>
            <div class="rq-tags">
                <span class={tag_class(r.risk.tone())}>{risk_icon}{tf!("Risiko {}", t(r.risk.label()))}</span>
                <span class={tag_class(r.status.tone())}>{t(r.status.label())}</span>
            </div>
        </header>
        {conflict.then(|| view! {
            <div class="banner warn rq-conflict" role="alert">
                <Icon name="alert"/>
                <span><b>{t("Konflikt bei der Funktionstrennung")}</b><br/>{r.conflict.clone()}</span>
            </div>
        })}
        <div class="rq-body">
            <section class="card-box rq-main">
                <h3>{t("Was ändert sich?")}</h3>
                <div class="rq-compare">
                    <div class="rq-col">
                        <h4>{t("Heute")}</h4>
                        {if today.is_empty() {
                            view! { <p class="muted rq-none">{t("Nichts davon")}</p> }.into_any()
                        } else {
                            view! { <ul>{today.iter().map(|i| line(i, false)).collect_view()}</ul> }.into_any()
                        }}
                    </div>
                    <div class="rq-col">
                        <h4>{t("Nach Freigabe")}</h4>
                        {if after.is_empty() {
                            view! { <ul><li class="rq-line add"><Icon name="plus"/><span class="rq-t">{r.what.clone()}</span><span class="rq-state">{t("neu")}</span></li></ul> }.into_any()
                        } else {
                            view! { <ul>{after.iter().map(|i| line(i, true)).collect_view()}</ul> }.into_any()
                        }}
                    </div>
                </div>
                <dl class="rq-facts">
                    <dt>{t("Begründung")}</dt><dd>{if r.reason.is_empty() { "–".to_string() } else { format!("„{}“", r.reason) }}</dd>
                    <dt>{t("Befristung")}</dt><dd>{until}</dd>
                    {(!r.decision_reason.is_empty()).then(|| view! { <dt>{t("Entscheidung")}</dt><dd>{r.decision_reason.clone()}</dd> })}
                </dl>
                <h4>{t("Rückfragen")}</h4>
                {comments_view(st, id)}
            </section>
            {approval_path(r.clone())}
        </div>
        {decision_bar(st, &r)}
    }
}

/// One right in a column: symbol and word, never colour alone.
fn line(i: &ImpactItem, after: bool) -> impl IntoView {
    let (class, icon, state) = match (i.state, after) {
        (ImpactState::Added, _) => ("rq-line add", "plus", t("neu")),
        (ImpactState::Removed, true) => ("rq-line del", "x", t("entfällt")),
        _ => ("rq-line", "check", ""),
    };
    let source = if i.via.is_empty() { t(i.system.label()).to_string() } else { i.via.clone() };
    let conflict = (!i.conflict.is_empty()).then(|| {
        let reason = tf!("Funktionstrennung: {}", i.conflict);
        view! { <span class="rq-flag" title=reason.clone() aria-label=reason><Icon name="alert"/></span> }
    });
    view! {
        <li class=class>
            <Icon name=icon/>
            <span class="rq-t">{i.title.clone()}<small>{source}</small></span>
            {conflict}
            {(!state.is_empty()).then(|| view! { <span class="rq-state">{state}</span> })}
        </li>
    }
}

/// The chain from top to bottom: submitted, every step, and whose turn it is.
fn approval_path(r: RequestView) -> impl IntoView {
    let current = r.steps.iter().position(|s| s.done_by.is_empty());
    let open = r.status == RequestStatus::Open;
    let mine = r.can_decide;
    view! {
        <aside class="card-box rq-path">
            <h3>{t("Freigabeweg")}</h3>
            <ol>
                <li class="done">
                    <span class="rq-dot"><Icon name="check"/></span>
                    <span>{t("Antrag gestellt")}<small>{tf!("{} am {}", r.requested_by, r.created)}</small></span>
                </li>
                {r.steps.iter().enumerate().map(|(n, s)| {
                    let done = !s.done_by.is_empty();
                    let now = open && current == Some(n);
                    let class = if done { "done" } else if now { "now" } else { "" };
                    let note = if done { tf!("freigegeben von {}", s.done_by) } else { crate::i18n::tr(&s.label) };
                    view! {
                        <li class=class>
                            <span class="rq-dot">{done.then(|| view! { <Icon name="check"/> })}</span>
                            <span>
                                {t(s.step.label())}
                                {(now && mine).then(|| view! { <em class="rq-you">{t("Du bist dran")}</em> })}
                                <small>{note}</small>
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ol>
            {(open && !r.waiting_for.is_empty()).then(|| view! { <p class="muted">{tf!("Es fehlt: {}", r.waiting_for)}</p> })}
        </aside>
    }
}

/// Reject and approve; a conflict is approved only as a deliberate, confirmed exception.
fn decision_bar(st: AppState, r: &RequestView) -> AnyView {
    let id = r.id;
    if r.can_decide {
        let conflict = !r.conflict.is_empty();
        let checked = RwSignal::new(false);
        return view! {
            <div class="rq-bar">
                {conflict.then(|| view! {
                    <label class="check"><input id="rq-checked" type="checkbox" prop:checked=move || checked.get()
                        on:change=move |ev| checked.set(event_target_checked(&ev))/>{t("Ich habe den Konflikt geprüft.")}</label>
                })}
                {move || if st.approving(id) {
                    pending_approval(st).into_any()
                } else if conflict {
                    view! {
                        <span class="btns">
                            <button id="rq-reject" class="btn" on:click=move |_| st.decide(id, false)>{t("Ablehnen")}</button>
                            <button id="rq-approve" class="btn pri" prop:disabled=move || !checked.get()
                                on:click=move |_| st.approve(vec![id], true)>{t("Als Ausnahme genehmigen")}</button>
                        </span>
                    }.into_any()
                } else {
                    view! {
                        <span class="btns">
                            <button id="rq-reject" class="btn" on:click=move |_| st.decide(id, false)>{t("Ablehnen")}</button>
                            <button id="rq-approve" class="btn pri" on:click=move |_| st.decide(id, true)>{t("Genehmigen")}</button>
                        </span>
                    }.into_any()
                }}
            </div>
        }
        .into_any();
    }
    if r.can_withdraw {
        return view! {
            <div class="rq-bar">
                <span class="btns"><button id="rq-withdraw" class="btn" on:click=move |_| st.withdraw(id)>{t("Zurückziehen")}</button></span>
            </div>
        }
        .into_any();
    }
    let label = if r.status != RequestStatus::Open {
        t(r.status.label())
    } else if r.own {
        t("dein Antrag")
    } else {
        t("wartet auf andere")
    };
    view! { <div class="rq-bar"><span class={tag_class(r.status.tone())}>{label}</span></div> }.into_any()
}
