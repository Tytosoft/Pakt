//! My account: set up and remove passkeys, view and end active sessions.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{PasskeyOptions, PasskeyView, RecoveryCodes, SessionView};

use crate::i18n::t;
use crate::state::use_app;
use crate::widgets::Icon;
use crate::{api, webauthn};

/// Link a Microsoft account deliberately: Pakt does not link administrator accounts, guests or unverified
/// addresses automatically via the email address. After confirming, the user goes to Microsoft and back.
#[component]
pub fn SsoLinkBox() -> impl IntoView {
    let st = use_app();
    let busy = RwSignal::new(false);
    let start = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, model::dto::SsoLinkStart>("/api/sso/link", &st.csrf(), &()).await {
                Ok(link) => {
                    if let Some(window) = web_sys::window() {
                        let _ = window.location().set_href(&link.url);
                    }
                }
                Err(e) => {
                    st.fail(e.message());
                    busy.set(false);
                }
            }
        });
    };
    view! {
        <section class="card-box">
            <h3>{t("Anmeldung mit Microsoft")}</h3>
            <p class="muted">{t("Verknüpft dein Konto mit deinem Microsoft-Konto. Danach kannst du dich auch mit „Mit Microsoft anmelden“ anmelden.")}</p>
            <div class="btns">
                <button id="sso-link" class="btn" disabled=move || busy.get() on:click=start><Icon name="key"/>{t("Mit Microsoft verknüpfen")}</button>
            </div>
        </section>
    }
}

#[component]
pub fn PasskeyBox() -> impl IntoView {
    let st = use_app();
    let list = RwSignal::new(None::<Vec<PasskeyView>>);
    let version = RwSignal::new(0u32);
    let name = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let codes = RwSignal::new(Vec::<String>::new());
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            if let Ok(items) = api::get::<Vec<PasskeyView>>("/api/passkeys").await {
                list.try_set(Some(items));
            }
        });
    });
    let supported = webauthn::supported();
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let label = name.get_untracked();
        spawn_local(async move {
            let result = async {
                let options = api::post::<_, PasskeyOptions>("/api/passkeys/register/start", &st.csrf(), &())
                    .await
                    .map_err(|e| e.message())?;
                let registration = webauthn::create(&options, label).await?;
                api::post::<_, RecoveryCodes>("/api/passkeys/register/finish", &st.csrf(), &registration)
                    .await
                    .map_err(|e| e.message())
            }
            .await;
            match result {
                Ok(result) => {
                    name.set(String::new());
                    codes.set(result.codes);
                    st.notify("Passkey eingerichtet.");
                    version.update(|v| *v += 1);
                    st.refresh_me();
                }
                Err(message) => st.fail(message),
            }
            busy.set(false);
        });
    };
    let remove = move |id: i64| {
        spawn_local(async move {
            match api::delete_unit(&format!("/api/passkeys/{id}"), &st.csrf()).await {
                Ok(()) => {
                    st.notify("Passkey entfernt.");
                    version.update(|v| *v += 1);
                    st.refresh_me();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box narrow">
            <h3>{t("Passkeys")}</h3>
            <p class="muted">{t("Anmelden mit Windows Hello, Fingerabdruck oder Sicherheitsschlüssel: als zweiter Faktor statt des Codes aus der App oder ganz ohne Passwort. Pakt speichert nur den öffentlichen Schlüssel.")}</p>
            {move || list.get().map(|items| {
                if items.is_empty() {
                    view! { <p class="muted">{t("Noch kein Passkey eingerichtet.")}</p> }.into_any()
                } else {
                    view! {
                        <div class="list">
                            {items.into_iter().map(|k| {
                                let id = k.id;
                                let k_name = k.name.clone();
                                view! {
                                    <div class="list-row">
                                        <span><b>{k.name}</b><small>{tf!("eingerichtet {}", k.created)}</small></span>
                                        <span class="muted">{if k.last_used.is_empty() { t("noch nicht benutzt").to_string() } else { tf!("zuletzt {}", k.last_used) }}</span>
                                        <span></span>
                                        <button class="btn sm danger" aria-label=tf!("Passkey {} entfernen", k_name.clone()) on:click=move |_| {
                                            st.ask(
                                                tf!("Passkey „{}“ entfernen?", k_name),
                                                t("Mit diesem Gerät oder Schlüssel kannst du dich danach nicht mehr anmelden. Richte vorher einen anderen Weg ein, wenn es dein letzter ist."),
                                                t("Passkey entfernen"),
                                                move || remove(id),
                                            );
                                        }>{t("Entfernen")}</button>
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                    }
                    .into_any()
                }
            })}
            {move || (!codes.get().is_empty()).then(|| view! {
                <div class="banner warn codes-box">
                    <Icon name="key"/>
                    <div>
                        <b>{t("Wiederherstellungscodes: jetzt notieren, sie erscheinen nur einmal.")}</b>
                        <ul class="codes">{codes.get().into_iter().map(|c| view! { <li class="mono">{c}</li> }).collect_view()}</ul>
                    </div>
                </div>
            })}
            {if supported {
                view! {
                    <form class="grant-form" on:submit=add>
                        <input id="passkey-name" class="note-input wide" required maxlength="60" placeholder={t("Name, z. B. Laptop Büro")} aria-label={t("Name des Passkeys")}
                            prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                        <button id="passkey-add" class="btn sm pri" type="submit" disabled=move || busy.get()><Icon name="plus"/>{t("Passkey hinzufügen")}</button>
                    </form>
                }
                .into_any()
            } else {
                view! { <p class="banner"><Icon name="lock"/>{t("Dieser Browser kann hier keine Passkeys (nur über HTTPS).")}</p> }.into_any()
            }}
        </section>
    }
}

#[component]
pub fn SessionBox() -> impl IntoView {
    let st = use_app();
    let list = RwSignal::new(None::<Vec<SessionView>>);
    let version = RwSignal::new(0u32);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            if let Ok(items) = api::get::<Vec<SessionView>>("/api/me/sessions").await {
                list.try_set(Some(items));
            }
        });
    });
    let end = move |path: String, message: &'static str| {
        spawn_local(async move {
            match api::delete_unit(&path, &st.csrf()).await {
                Ok(()) => {
                    st.notify(message);
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box narrow">
            <div class="group-head">
                <div>
                    <h3>{t("Aktive Sitzungen")}</h3>
                    <p class="muted">{t("Wo du gerade angemeldet bist. Unbekannte Geräte beenden und das Passwort ändern.")}</p>
                </div>
                {move || list.get().is_some_and(|l| l.len() > 1).then(|| view! {
                    <button id="sessions-end-others" class="btn sm" on:click=move |_| end("/api/me/sessions/others".into(), "Alle anderen Sitzungen beendet.")>
                        <Icon name="logout"/>{t("Überall sonst abmelden")}
                    </button>
                })}
            </div>
            {move || list.get().map(|items| view! {
                <div class="list">
                    {items.into_iter().map(|s| {
                        let id = s.id;
                        view! {
                            <div class="list-row">
                                <span><b>{s.device}</b><small>{format!("{}, {}", if s.ip.is_empty() { t("Adresse unbekannt").to_string() } else { s.ip.clone() }, s.method)}</small></span>
                                <span><small>{tf!("angemeldet {}", s.created)}</small><small>{tf!("zuletzt aktiv {}", s.last_seen)}</small></span>
                                <span>{s.current.then(|| view! { <span class="tag ok">{t("diese Sitzung")}</span> })}</span>
                                {if s.current {
                                    view! { <span></span> }.into_any()
                                } else {
                                    view! {
                                        <button class="btn sm" on:click=move |_| end(format!("/api/me/sessions/{id}"), "Sitzung beendet.")>{t("Beenden")}</button>
                                    }
                                    .into_any()
                                }}
                            </div>
                        }
                    }).collect_view()}
                </div>
            })}
        </section>
    }
}
