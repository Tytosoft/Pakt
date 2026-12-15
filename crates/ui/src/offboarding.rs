//! Exit file: everything IT does when a person exits, in one place - IT's list
//! (templates and returns), rights that are revoked (first as a preview, then as tasks).

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::team::OffboardingView;

use crate::api;
use crate::connect::task_line;
use crate::equipment::checklist_row;
use crate::i18n::t;
use crate::pages::loading;
use crate::state::{AppState, use_app};
use crate::widgets::Icon;

fn execute_now(st: AppState, id: i64, name: String) {
    st.ask(
        tf!("Austritt von {} jetzt umsetzen?", name),
        t("Alle Rechte und Rollen werden sofort entzogen, offene Anträge zurückgezogen und die Konten zum Sperren gemeldet. Das lässt sich nicht rückgängig machen."),
        t("Jetzt umsetzen"),
        move || {
            spawn_local(async move {
                match api::post_unit(&format!("/api/persons/{id}/offboarding/now"), &st.csrf(), &()).await {
                    Ok(()) => {
                        st.notify(t("Austritt umgesetzt. Die Entzüge stehen jetzt als Aufgaben in der Akte."));
                        st.reload();
                    }
                    Err(err) => st.handle(err),
                }
            });
        },
    );
}

#[component]
pub fn OffboardingPage(id: i64) -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<OffboardingView>);
    Effect::new(move |_| {
        st.revision.get();
        spawn_local(async move {
            match api::get::<OffboardingView>(&format!("/api/persons/{id}/offboarding")).await {
                Ok(view) => {
                    data.try_set(Some(view));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    view! {
        <div class="pg" id="offboarding-page">
            {move || match data.get() {
                None => loading(),
                Some(v) => exit_file(st, v).into_any(),
            }}
        </div>
    }
}

fn exit_file(st: AppState, v: OffboardingView) -> impl IntoView {
    let id = v.person_id;
    let name = v.name.clone();
    let state = if v.left {
        view! { <span class="tag">{t("ausgetreten")}</span> }.into_any()
    } else if v.urgent {
        view! { <span class="tag bad">{t("fristlos")}</span> }.into_any()
    } else {
        view! { <span class="tag warn">{t("Austritt geplant")}</span> }.into_any()
    };
    let complete = v.total > 0 && v.done == v.total;
    view! {
        <header class="pg-head">
            <div>
                <h1>{tf!("Austrittsakte: {}", v.name)}</h1>
                <p class="pg-sub">{t("Alles, was beim Austritt zu tun ist: die Liste der IT, Rückgaben und die Rechte, die entzogen werden.")}</p>
            </div>
            {v.can_execute.then(|| {
                let name = name.clone();
                view! {
                    <div class="btns">
                        <button id="ob-now" class="btn danger" on:click=move |_| execute_now(st, id, name.clone())>{t("Jetzt umsetzen")}</button>
                    </div>
                }
            })}
        </header>
        <section class="card-box ob-head">
            <dl class="ob-facts">
                <dt>{t("Führungskraft")}</dt><dd>{if v.manager.is_empty() { "–".to_string() } else { v.manager.clone() }}</dd>
                <dt>{t("Austritt")}</dt><dd>{v.exit_date.clone()} " " {state}</dd>
                <dt>{t("Grund")}</dt><dd>{if v.exit_reason.is_empty() { t("ohne Angabe").to_string() } else { v.exit_reason.clone() }}</dd>
                <dt>{t("Fortschritt")}</dt>
                <dd class="ob-progress">
                    {tf!("{} von {} erledigt", v.done, v.total)}
                    {complete.then(|| view! { " " <span class="tag ok"><Icon name="check"/>{t("vollständig")}</span> })}
                </dd>
            </dl>
        </section>
        <section id="ob-checklist" class="card-box">
            <h2>{t("Liste der IT")}</h2>
            {if v.checklist.is_empty() {
                view! { <p class="muted">{t("Keine Punkte. Austrittspunkte entstehen aus den Vorlagen unter Verwaltung → Checklisten.")}</p> }.into_any()
            } else {
                view! { <div class="list">{v.checklist.into_iter().map(|item| checklist_row(st, item, false)).collect_view()}</div> }.into_any()
            }}
        </section>
        {(!v.left && !v.preview.is_empty()).then(|| view! {
            <section id="ob-preview" class="card-box">
                <h2>{t("Rechte, die entzogen werden")}</h2>
                <div class="list">
                    {v.preview.into_iter().map(|p| view! {
                        <div class="list-row ob-preview-row">
                            <span><b>{p.title}</b><small>{t(p.system.label())}</small></span>
                            <span><small>{tf!("wird am {} entzogen", p.revoke_on)}</small></span>
                        </div>
                    }).collect_view()}
                </div>
            </section>
        })}
        {(!v.tasks.is_empty()).then(|| view! {
            <section id="ob-tasks" class="card-box">
                <h2>{t("Entzüge und Sperren")}</h2>
                <div class="list tasks">{v.tasks.into_iter().map(|tk| task_line(st, tk)).collect_view()}</div>
            </section>
        })}
    }
}
