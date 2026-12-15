//! Security in administration: confirmations under the four-eyes principle, networks for administration
//! and verification of the log chain against an anchor stored outside.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    AdminChangeView, AdminChangesPage, AnchorCheckInput, AnchorCheckResult, DecisionNote, SecuritySettings,
    SecuritySettingsInput,
};

use crate::api;
use crate::i18n::t;
use crate::pages::loading;
use crate::state::use_app;
use crate::widgets::Icon;

fn status_tag(status: &str) -> (&'static str, &'static str) {
    match status {
        "approved" => ("tag ok", "bestätigt"),
        "rejected" => ("tag bad", "abgelehnt"),
        "withdrawn" => ("tag neutral", "zurückgezogen"),
        "expired" => ("tag neutral", "verfallen"),
        _ => ("tag warn", "wartet"),
    }
}

/// Administration → Confirmations: confirm or reject open changes, history of the last 90 days.
#[component]
pub fn ChangesTab() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<AdminChangesPage>);
    let version = RwSignal::new(0u32);
    let rejecting = RwSignal::new(None::<i64>);
    let note = RwSignal::new(String::new());
    Effect::new(move |_| {
        version.get();
        st.revision.get();
        spawn_local(async move {
            match api::get::<AdminChangesPage>("/api/admin/changes").await {
                Ok(page) => {
                    data.try_set(Some(page));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let decide = move |id: i64, approve: bool, text: String| {
        spawn_local(async move {
            let result = if approve {
                api::post_unit(&format!("/api/admin/changes/{id}/approve"), &st.csrf(), &()).await
            } else {
                api::post_unit(&format!("/api/admin/changes/{id}/reject"), &st.csrf(), &DecisionNote { note: text })
                    .await
            };
            match result {
                Ok(()) => {
                    st.notify(if approve { t("Bestätigt. Die Änderung gilt jetzt.") } else { t("Erledigt.") });
                    rejecting.set(None);
                    note.set(String::new());
                    version.update(|v| *v += 1);
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    let row = move |c: AdminChangeView| {
        let id = c.id;
        let open = c.status == "open";
        let mine = c.mine;
        let (tag, label) = status_tag(&c.status);
        let meta = if open {
            crate::tf!("beantragt von {} am {}", c.requested_by, c.requested)
        } else if c.note.is_empty() {
            crate::tf!("{} von {} am {}", t(label), c.decided_by, c.decided)
        } else {
            crate::tf!("{} von {} am {}, Grund: {}", t(label), c.decided_by, c.decided, c.note)
        };
        view! {
            <div class="list-row">
                <span><b>{crate::i18n::tr(&c.summary)}</b><small>{meta}</small></span>
                <span class="muted small-text">{if open { crate::tf!("beantragt von {}", c.requested_by) } else { c.requested_by.clone() }}</span>
                <span><span class=tag>{t(label)}</span></span>
                {open.then(|| view! {
                    <span class="btns">
                        {(!mine).then(|| view! {
                            <button class="btn sm pri change-approve" on:click=move |_| decide(id, true, String::new())>{t("Bestätigen")}</button>
                            <button class="btn sm change-reject" on:click=move |_| rejecting.set(Some(id))>{t("Ablehnen")}</button>
                        })}
                        {mine.then(|| view! {
                            <button class="btn sm change-withdraw" on:click=move |_| decide(id, false, String::new())>{t("Zurückziehen")}</button>
                        })}
                    </span>
                })}
            </div>
        }
    };
    view! {
        <p class="banner info"><Icon name="users"/>{t("Neue Administratoren, entzogene Administratorrollen, das Abschalten der 2FA- oder Passkey-Pflicht und geänderte Löschfristen gelten erst, wenn ein zweiter Administrator bestätigt. Wer beantragt hat oder selbst betroffen ist, bestätigt nicht. Offene Änderungen verfallen nach 7 Tagen.")}</p>
        {move || match data.get() {
            None => loading(),
            Some(page) => view! {
                {(page.admins < 2).then(|| view! {
                    <p class="banner warn"><Icon name="alert"/>{t("Es gibt nur einen aktiven Administrator: Änderungen gelten deshalb sofort (protokolliert). Mit einem zweiten Administrator greift das Vier-Augen-Prinzip.")}</p>
                })}
                <section class="card-box">
                    <h3>{crate::tf!("Offen ({})", page.open.len())}</h3>
                    {if page.open.is_empty() {
                        view! { <p class="muted">{t("Nichts wartet auf Bestätigung.")}</p> }.into_any()
                    } else {
                        view! { <div id="changes-open" class="list">{page.open.into_iter().map(row).collect_view()}</div> }.into_any()
                    }}
                    {move || rejecting.get().map(|id| view! {
                        <form class="grant-form" on:submit=move |ev: leptos::ev::SubmitEvent| {
                            ev.prevent_default();
                            decide(id, false, note.get_untracked());
                        }>
                            <input id="change-note" required minlength="3" maxlength="500" placeholder={t("Warum wird das abgelehnt?")}
                                prop:value=move || note.get() on:input=move |ev| note.set(event_target_value(&ev))/>
                            <button class="btn pri" type="submit">{t("Ablehnen")}</button>
                            <button class="btn" type="button" on:click=move |_| rejecting.set(None)>{t("Abbrechen")}</button>
                        </form>
                    })}
                </section>
                <section class="card-box">
                    <h3>{t("Entschieden (90 Tage)")}</h3>
                    {if page.recent.is_empty() {
                        view! { <p class="muted">{t("Keine Einträge.")}</p> }.into_any()
                    } else {
                        view! { <div class="list">{page.recent.into_iter().map(row).collect_view()}</div> }.into_any()
                    }}
                </section>
            }.into_any(),
        }}
    }
}

/// Administration → Operations: from which networks administration is reachable.
#[component]
pub fn AdminNetworks() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<SecuritySettings>);
    let text = RwSignal::new(String::new());
    let version = RwSignal::new(0u32);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<SecuritySettings>("/api/admin/security").await {
                Ok(s) => {
                    text.set(s.admin_networks.join(", "));
                    data.try_set(Some(s));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = SecuritySettingsInput { admin_networks: text.get_untracked() };
        spawn_local(async move {
            match api::post_unit("/api/admin/security", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Gespeichert.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box form">
            <h3>{t("Zugriff auf die Verwaltung")}</h3>
            <p class="muted">{t("Nur aus diesen Netzen ist die Verwaltung erreichbar (z. B. Firmennetz oder VPN). Leer heißt: von überall. Alle anderen Seiten bleiben erreichbar. Notausgang auf dem Server: server admin-networks --clear.")}</p>
            {move || data.get().map(|s| view! {
                <p class="small-text muted">{crate::tf!("Deine Adresse: {}", s.client_ip)}</p>
            })}
            <form class="grant-form" on:submit=save>
                <input id="admin-networks" class="note-input wide" maxlength="2000" placeholder={t("z. B. 10.0.0.0/8, 192.168.10.0/24")}
                    prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))/>
                <button id="admin-networks-save" class="btn pri" type="submit">{t("Speichern")}</button>
            </form>
        </section>
    }
}

/// Reports → Log: verify the chain against an anchor that lies outside Pakt (SIEM, mail).
#[component]
pub fn AnchorCheck() -> impl IntoView {
    let st = use_app();
    let id = RwSignal::new(String::new());
    let hash = RwSignal::new(String::new());
    let result = RwSignal::new(None::<AnchorCheckResult>);
    let check = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(number) = id.get_untracked().trim().parse::<i64>() else {
            st.fail(t("Bitte die Nummer des Eintrags angeben."));
            return;
        };
        let body = AnchorCheckInput { id: number, hash: hash.get_untracked() };
        spawn_local(async move {
            match api::post::<_, AnchorCheckResult>("/api/audit/anchor-check", &st.csrf(), &body).await {
                Ok(r) => result.set(Some(r)),
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <details class="anchor-check">
            <summary>{t("Mit Anker prüfen")}</summary>
            <p class="muted small-text">{t("Einmal am Tag hält Pakt Nummer und Hash des letzten Eintrags fest und gibt beides ans SIEM und auf Wunsch per Mail weiter. Mit einem solchen Anker lässt sich zeigen, dass auch niemand mit Datenbankzugriff das Protokoll umgeschrieben hat.")}</p>
            <form class="grant-form" on:submit=check>
                <input id="anchor-id" inputmode="numeric" maxlength="12" placeholder={t("Eintrag")} prop:value=move || id.get() on:input=move |ev| id.set(event_target_value(&ev))/>
                <input id="anchor-hash" class="note-input wide mono" maxlength="64" placeholder={t("Hash (64 Zeichen)")} prop:value=move || hash.get() on:input=move |ev| hash.set(event_target_value(&ev))/>
                <button id="anchor-check" class="btn" type="submit">{t("Prüfen")}</button>
            </form>
            {move || result.get().map(|r| view! {
                <p id="anchor-result" class=if r.ok { "banner ok" } else { "banner bad" }><Icon name={if r.ok { "check" } else { "alert" }}/>{r.message}</p>
            })}
        </details>
    }
}
