//! Page of a single request (`#antrag<ID>`): what changes for the person, who still decides, and the
//! decision itself. Critical requests (high risk or segregation of duties) are decided only here.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{ImpactItem, ImpactState, RequestImpact, RequestStatus, RequestView, Step, StepView};

use crate::api::{self, ApiError};
use crate::i18n::t;
use crate::pages::{comments_view, loading, pending_approval, request_title};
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
    let conflict_words = conflict_text(&r.person_name, &impact.items).unwrap_or_else(|| r.conflict.clone());
    let back = t(match st.origin.with_untracked(|o| o.as_ref().map(|o| o.page)) {
        None | Some(Page::Requests) => "Zurück zur Liste",
        Some(Page::Overview) => "Zurück zur Übersicht",
        Some(Page::Work) => "Zurück zu meinen Aufgaben",
        Some(_) => "Zurück",
    });
    view! {
        <nav class="rq-crumbs" aria-label={t("Pfad")}>
            <button id="rq-back" class="linklike" on:click=move |_| st.leave_request()><Icon name="arrowleft"/>{back}</button>
            <span class="rg-sep">"/"</span>
            <span class="mono">{format!("#{id}")}</span>
        </nav>
        <header class="pg-head rq-head">
            <div>
                <h1>{request_title(&r)}</h1>
                <p class="pg-sub">
                    <button class="req-person" on:click=move |_| st.go(Page::Person(person))>{r.person_name.clone()}</button>
                    " · " {r.area_name.clone()}
                    " · " {tf!("beantragt von {} am {}", r.requested_by, r.created)}
                </p>
            </div>
            <div class="rq-tags">
                <span class={tag_class(r.risk.tone())}>{tf!("Risiko {}", t(r.risk.label()))}</span>
                <span class={tag_class(r.status.tone())}>{t(r.status.label())}</span>
            </div>
        </header>
        {conflict.then(|| view! {
            <div class="banner warn rq-conflict" role="alert">
                <Icon name="alert"/>
                <span><b>{t("Konflikt bei der Funktionstrennung")}</b><br/>{conflict_words}</span>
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
        view! { <span class="rq-flag" role="img" title=reason.clone() aria-label=reason><Icon name="alert"/></span> }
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
    let mine = r.steps.iter().any(|s| s.mine);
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
                    let now = s.mine || (open && !mine && current == Some(n));
                    let class = if done { "done" } else if now { "now" } else { "" };
                    let note = if done { tf!("freigegeben von {}", s.done_by) } else { who(s) };
                    view! {
                        <li class=class>
                            <span class="rq-dot">{done.then(|| view! { <Icon name="check"/> })}</span>
                            <span>
                                {t(step_name(s.step))}
                                {s.mine.then(|| view! { <em class="rq-you">{t("Du bist dran")}</em> })}
                                <small>{note}</small>
                            </span>
                        </li>
                    }
                }).collect_view()}
            </ol>
            {if mine {
                view! { <div class="rq-after"><h4>{t("Nach deiner Freigabe")}</h4><p>{after_text(&r.steps)}</p></div> }.into_any()
            } else if open && !r.waiting_for.is_empty() {
                view! { <p class="muted">{tf!("Es fehlt: {}", crate::i18n::tr(&r.waiting_for))}</p> }.into_any()
            } else {
                ().into_any()
            }}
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
            <section class="rq-bar" aria-labelledby="rq-decide">
                <div class="rq-ask">
                    <h3 id="rq-decide">{t("Deine Entscheidung")}</h3>
                    {conflict.then(|| view! { <p class="muted">{t("Für eine Ausnahme bestätigst du zuerst, dass du den Konflikt geprüft hast.")}</p> })}
                </div>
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
            </section>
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

/// Name of a step on this page: what happens there, not which level it takes.
fn step_name(step: Step) -> &'static str {
    match step {
        Step::Area => "Freigabe im Bereich",
        Step::Second => "Zweite Person",
        other => other.label(),
    }
}

/// Name from a label like "Owner: Claudia Graf" (only if exactly one account can take the step).
fn named(s: &StepView) -> Option<&str> {
    let prefix = match s.step {
        Step::Owner => "Owner: ",
        Step::Manager => "Vorgesetzte: ",
        _ => return None,
    };
    s.label.strip_prefix(prefix)
}

/// Who can take a step, as second line below its name.
fn who(s: &StepView) -> String {
    match (named(s), s.step) {
        (Some(name), _) => name.to_string(),
        (None, Step::Second) => t("jemand anderes mit „Verwalten“ im Bereich").to_string(),
        _ => crate::i18n::tr(&s.label),
    }
}

/// What is still missing after the own approval.
fn after_text(steps: &[StepView]) -> String {
    let missing: Vec<String> = steps
        .iter()
        .filter(|s| s.done_by.is_empty() && !s.mine)
        .map(|s| match (named(s), s.step) {
            (Some(name), step) => format!("{name} ({})", t(step.label())),
            (None, Step::Second) => t("eine zweite Person").to_string(),
            _ => crate::i18n::tr(&s.label),
        })
        .collect();
    if missing.is_empty() {
        t("Damit sind alle Freigaben erteilt.").to_string()
    } else {
        tf!("Danach fehlt noch: {}.", missing.join(", "))
    }
}

/// The conflict in words: what the person has, what would be added, and the rule. Without both sides
/// (e.g. already decided) there is nothing to tell apart.
fn conflict_text(person: &str, items: &[ImpactItem]) -> Option<String> {
    let side = |state: ImpactState| items.iter().filter(move |i| i.state == state && !i.conflict.is_empty());
    let held: Vec<String> = side(ImpactState::Kept)
        .map(|i| {
            if i.via.is_empty() {
                format!("„{}“", i.title)
            } else {
                format!("„{}“ ({})", i.title, crate::i18n::tr(&i.via))
            }
        })
        .collect();
    let new: Vec<String> = side(ImpactState::Added).map(|i| format!("„{}“", i.title)).collect();
    if held.is_empty() || new.is_empty() {
        return None;
    }
    let mut rules: Vec<&str> = Vec::new();
    for item in items.iter().filter(|i| !i.conflict.is_empty()) {
        let rule = item.conflict.trim().trim_end_matches('.');
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    Some(tf!(
        "{} hat bereits {}. Neu dazu käme {}. Regel: {}.",
        person,
        held.join(", "),
        new.join(", "),
        rules.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::dto::System;

    fn step(step: Step, label: &str, done_by: &str, mine: bool) -> StepView {
        StepView { step, label: label.into(), done_by: done_by.into(), mine }
    }

    #[test]
    fn after_the_own_approval_only_the_others_are_missing() {
        let steps = [
            step(Step::Area, "Verwalten in Buchhaltung", "", true),
            step(Step::Owner, "Owner: Claudia Graf", "", false),
            step(Step::Second, "zweite Person mit Verwalten", "", false),
        ];
        assert_eq!(after_text(&steps), "Danach fehlt noch: Claudia Graf (Owner), eine zweite Person.");
        let steps =
            [step(Step::Area, "Verwalten in X", "Petra Lang", false), step(Step::Owner, "Owner: A B", "", true)];
        assert_eq!(after_text(&steps), "Damit sind alle Freigaben erteilt.");
    }

    fn right(title: &str, state: ImpactState, via: &str, conflict: &str) -> ImpactItem {
        ImpactItem {
            catalog_id: 1,
            title: title.into(),
            system: System::Manual,
            state,
            via: via.into(),
            conflict: conflict.into(),
        }
    }

    #[test]
    fn the_conflict_names_both_sides_and_the_rule() {
        let rule = "Wer Buchungen erfasst, gibt keine Zahlungen frei";
        let held = right("ERP · Buchungen erfassen", ImpactState::Kept, "Rolle Buchhaltung", rule);
        let new = right("ERP · Zahlungen freigeben", ImpactState::Added, "", rule);
        let other = right("ERP · Lesezugriff", ImpactState::Kept, "direkt", "");
        assert_eq!(
            conflict_text("Sara Nowak", &[held.clone(), other, new]).as_deref(),
            Some(
                "Sara Nowak hat bereits „ERP · Buchungen erfassen“ (Rolle Buchhaltung). Neu dazu käme „ERP · Zahlungen freigeben“. Regel: Wer Buchungen erfasst, gibt keine Zahlungen frei."
            )
        );
        assert_eq!(conflict_text("Sara Nowak", &[held]), None);
    }
}
