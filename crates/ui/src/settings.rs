//! Administration → Settings: maintain mail server, Teams, ticket system, login with Microsoft and deadlines in the
//! app, each section with 'Check connection'. The setup wizard uses the same forms.

use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{SettingsInput, SettingsPage, SettingsSection, TestResult};

use crate::api;
use crate::i18n::t;
use crate::pages::loading;
use crate::state::use_app;
use crate::widgets::Icon;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Number,
    Secret,
    Check,
    Select(&'static [(&'static str, &'static str)]),
}

struct Field {
    key: &'static str,
    label: &'static str,
    kind: Kind,
    hint: &'static str,
}

fn field(key: &'static str, label: &'static str, kind: Kind, hint: &'static str) -> Field {
    Field { key, label, kind, hint }
}

const SECURITY: &[(&str, &str)] =
    &[("starttls", "STARTTLS (Port 587)"), ("tls", "TLS (Port 465)"), ("none", "ohne Verschlüsselung (Port 25)")];
const TICKETS: &[(&str, &str)] = &[
    ("", "– wählen –"),
    ("jira", "Jira"),
    ("zammad", "Zammad"),
    ("servicenow", "ServiceNow"),
    ("otrs", "OTRS / Znuny"),
];

fn fields(key: &str) -> Vec<Field> {
    match key {
        "mail" => vec![
            field("host", t("Mailserver"), Kind::Text, "mail.example.com"),
            field("port", t("Port (leer = üblich)"), Kind::Number, ""),
            field("security", t("Verschlüsselung"), Kind::Select(SECURITY), ""),
            field("from", t("Absender"), Kind::Text, "pakt@example.com"),
            field("user", t("Benutzername (leer = ohne Anmeldung)"), Kind::Text, ""),
            field("password", t("Passwort"), Kind::Secret, ""),
        ],
        "teams" => vec![field("webhook", t("Adresse des Workflow-Webhooks"), Kind::Secret, "https://…")],
        "ticket" => vec![
            field("kind", t("System"), Kind::Select(TICKETS), ""),
            field("url", t("Adresse"), Kind::Text, "https://jira.example.com"),
            field("queue", t("Projekt, Gruppe oder Queue"), Kind::Text, "IAM"),
            field("user", t("Benutzername (leer = nur Token)"), Kind::Text, ""),
            field("token", t("Token oder Passwort"), Kind::Secret, ""),
            field("table", t("Tabelle (nur ServiceNow)"), Kind::Text, "sc_task"),
        ],
        "microsoft" => vec![
            field(
                "issuer",
                t("Mandanten-ID (Tenant) oder Aussteller"),
                Kind::Text,
                "00000000-0000-0000-0000-000000000000",
            ),
            field("client_id", t("Anwendungs-ID (Client-ID)"), Kind::Text, ""),
            field("client_secret", t("Geheimer Clientschlüssel"), Kind::Secret, ""),
            field(
                "trust_mfa",
                t("Zwei-Faktor-Pflicht gilt immer als erfüllt (nur, wenn bedingter Zugriff MFA erzwingt)"),
                Kind::Check,
                "",
            ),
            field("link_email", t("Konten beim ersten Mal über die E-Mail-Adresse verknüpfen"), Kind::Check, ""),
        ],
        _ => vec![
            field("remind_days", t("Offene Anträge: erinnern nach Tagen"), Kind::Number, ""),
            field("escalate_days", t("Offene Anträge: eskalieren nach Tagen"), Kind::Number, ""),
            field("unused_days", t("Rechte gelten als ungenutzt ab Tagen"), Kind::Number, ""),
        ],
    }
}

fn title(key: &str) -> (&'static str, &'static str) {
    match key {
        "mail" => (
            t("Mailserver"),
            t("Für Benachrichtigungen, Erinnerungen und Eskalationen. Ohne Mailserver erscheinen sie nur in Pakt."),
        ),
        "teams" => (
            t("Teams-Kanal"),
            t(
                "Neue Anträge und Eskalationen zusätzlich in einen Kanal. Den Webhook legt man in Teams über „Workflows“ an.",
            ),
        ),
        "ticket" => {
            (t("Ticketsystem"), t("IT-Aufgaben als Tickets. Welche Systeme Tickets bekommen, steht unter Anbindungen."))
        }
        "microsoft" => (
            t("Anmeldung mit Microsoft"),
            t("Entra ID über OpenID Connect. Änderungen gelten erst, wenn ein zweiter Administrator bestätigt."),
        ),
        _ => (t("Fristen"), t("Wann erinnert, eskaliert und ein Recht als ungenutzt gemeldet wird.")),
    }
}

/// A section with form, check and save. `done` runs after saving.
#[component]
pub fn SettingsForm(
    section: SettingsSection,
    locked: bool,
    #[prop(into)] test_to: String,
    #[prop(into)] redirect_uri: String,
    #[prop(optional, into)] done: Option<Callback<()>>,
    #[prop(optional)] current: Option<RwSignal<SettingsSection>>,
    #[prop(optional)] dirty: Option<RwSignal<bool>>,
    #[prop(optional)] pending: Option<RwSignal<Option<String>>>,
) -> impl IntoView {
    let st = use_app();
    let key = section.key.clone();
    let list = fields(&key);
    let (heading, lead) = title(&key);
    let values: Vec<(&'static str, Kind, RwSignal<String>)> = list
        .iter()
        .map(|f| {
            let value = section.values.get(f.key).cloned().unwrap_or_else(|| match (f.key, f.kind) {
                ("security", _) => "starttls".into(),
                ("link_email", _) => "1".into(),
                (_, Kind::Check) => "0".into(),
                _ => String::new(),
            });
            (f.key, f.kind, RwSignal::new(value))
        })
        .collect();
    if let Some(dirty) = dirty {
        // The test address is only for the connection test, not a stored value.
        let initial: Vec<_> = values.iter().map(|(_, _, field)| (*field, field.get_untracked())).collect();
        Effect::new(move |_| dirty.set(initial.iter().any(|(field, original)| field.with(|v| v != original))));
    }
    let test_to = RwSignal::new(test_to);
    let result = RwSignal::new(None::<TestResult>);
    let busy = RwSignal::new(false);
    let saving = RwSignal::new(false);
    let values = StoredValue::new(values);
    let body = move || {
        let mut input = SettingsInput { to: test_to.get_untracked(), ..Default::default() };
        values.with_value(|list| {
            for (key, kind, signal) in list {
                let map: &mut BTreeMap<String, String> =
                    if *kind == Kind::Secret { &mut input.secrets } else { &mut input.values };
                map.insert(key.to_string(), signal.get_untracked());
            }
        });
        input
    };
    // When saving, update only this section. Until the response, its fields stay
    // locked so that the response does not overwrite newer input.
    // `note`: the change waits for a second administrator. `sent`: the saved input.
    let finish = move |note: Option<String>, sent: Option<SettingsInput>| async move {
        if let Some(pending) = pending {
            pending.try_set(note.clone());
        }
        if let Some(current) = current {
            let Some(key) = current.try_with_untracked(|s| s.key.clone()) else { return };
            match api::get::<SettingsPage>("/api/admin/settings").await {
                Ok(page) => {
                    if let Some(section) = page.sections.into_iter().find(|s| s.key == key) {
                        current.try_set(section);
                    }
                }
                Err(err) => {
                    st.handle(err);
                    // Reload failed: rebuild the form anyway so it is no longer dirty. A saved
                    // change is in effect, so take its values; one awaiting confirmation is not,
                    // so the stored values stay and the hint above the form says so.
                    current.try_update(|section| {
                        if let Some(sent) = sent.filter(|_| note.is_none()) {
                            section.values.extend(sent.values);
                            for (key, secret) in sent.secrets {
                                if !secret.is_empty() {
                                    section.secrets.insert(key, true);
                                }
                            }
                            section.source = "db".into();
                        }
                    });
                }
            }
        }
        if let Some(done) = done {
            done.try_run(());
        }
    };
    let key_save = key.clone();
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        saving.set(true);
        let (body, path) = (body(), format!("/api/admin/settings/{key_save}"));
        spawn_local(async move {
            match api::change("post", &path, &st.csrf(), &body).await {
                Ok(outcome) => {
                    let note = outcome.as_ref().filter(|o| o.pending).map(|o| o.message.clone());
                    st.notify(outcome.map(|o| o.message).unwrap_or_else(|| "Gespeichert.".into()));
                    finish(note, Some(body)).await;
                }
                Err(err) => st.handle(err),
            }
            saving.try_set(false);
        });
    };
    let key_test = key.clone();
    let check = move |_| {
        busy.set(true);
        result.set(None);
        let (body, path) = (body(), format!("/api/admin/settings/{key_test}/test"));
        spawn_local(async move {
            match api::post::<_, TestResult>(&path, &st.csrf(), &body).await {
                Ok(r) => {
                    result.try_set(Some(r));
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    let key_reset = key.clone();
    let reset = move |_| {
        saving.set(true);
        let path = format!("/api/admin/settings/{key_reset}");
        spawn_local(async move {
            match api::change("delete", &path, &st.csrf(), &()).await {
                Ok(outcome) => {
                    let note = outcome.as_ref().filter(|o| o.pending).map(|o| o.message.clone());
                    st.notify(outcome.map(|o| o.message).unwrap_or_else(|| "Zurückgesetzt.".into()));
                    finish(note, None).await;
                }
                Err(err) => st.handle(err),
            }
            saving.try_set(false);
        });
    };
    let source = match section.source.as_str() {
        "db" => ("tag ok", t("im Programm gepflegt")),
        "env" => ("tag info", t("aus Umgebungsvariablen")),
        _ => ("tag neutral", t("nicht eingerichtet")),
    };
    let stored = section.source == "db";
    let updated =
        (!section.updated_by.is_empty()).then(|| tf!("zuletzt {} von {}", section.updated_at, section.updated_by));
    let secrets = section.secrets.clone();
    let is_mail = key == "mail";
    let is_ms = key == "microsoft";
    let testable = key != "fristen";
    let form_id = format!("set-{key}");
    view! {
        <section id=form_id class="card-box">
            <div class="row-head">
                <h3>{heading}</h3>
                <span class=source.0>{source.1}</span>
            </div>
            <p class="muted">{lead}{updated.map(|u| view! { <small class="muted">", "{u}</small> })}</p>
            {move || pending.and_then(|p| p.get()).map(|note| view! { <p class="banner info"><Icon name="clock"/>{crate::i18n::tr(&note)}</p> })}
            {is_ms.then(|| view! { <p class="muted small-text">{t("Umleitungs-URI für die App-Registrierung (Plattform Web): ")}<code class="mono">{redirect_uri}</code></p> })}
            <form class="form" on:submit=save>
                <fieldset class="plain" disabled=move || locked || saving.get()>
                    <div class="form-grid">
                        {list.into_iter().map(|f| {
                            let signal = values.with_value(|v| v.iter().find(|x| x.0 == f.key).map(|x| x.2)).unwrap_or_else(|| RwSignal::new(String::new()));
                            let id = format!("set-{key}-{}", f.key);
                            let has = secrets.get(f.key).copied().unwrap_or(false);
                            match f.kind {
                                Kind::Check => view! {
                                    <label class="check full"><input id=id type="checkbox" prop:checked=move || signal.get() == "1"
                                        on:change=move |ev| signal.set(if event_target_checked(&ev) { "1".into() } else { "0".into() })/>{f.label}</label>
                                }.into_any(),
                                Kind::Select(options) => view! {
                                    <label class="field"><span>{f.label}</span>
                                        <select id=id on:change=move |ev| signal.set(event_target_value(&ev))>
                                            {options.iter().map(|(v, l)| view! { <option value=*v selected=move || signal.get() == *v>{crate::i18n::tr(l)}</option> }).collect_view()}
                                        </select>
                                    </label>
                                }.into_any(),
                                Kind::Secret => view! {
                                    <label class="field"><span>{f.label}</span>
                                        <input id=id type="password" autocomplete="new-password" maxlength="2000"
                                            placeholder={if has { t("hinterlegt (leer lassen = unverändert)") } else { f.hint }}
                                            prop:value=move || signal.get() on:input=move |ev| signal.set(event_target_value(&ev))/>
                                    </label>
                                }.into_any(),
                                kind => view! {
                                    <label class="field"><span>{f.label}</span>
                                        <input id=id type={if kind == Kind::Number { "number" } else { "text" }} maxlength="200" placeholder=f.hint
                                            prop:value=move || signal.get() on:input=move |ev| signal.set(event_target_value(&ev))/>
                                    </label>
                                }.into_any(),
                            }
                        }).collect_view()}
                        {is_mail.then(|| view! {
                            <label class="field"><span>{t("Testmail an")}</span>
                                <input id="set-mail-to" type="email" maxlength="200" prop:value=move || test_to.get() on:input=move |ev| test_to.set(event_target_value(&ev))/>
                            </label>
                        })}
                    </div>
                </fieldset>
                <div aria-live="polite">
                    {move || result.get().map(|r| view! { <p class={if r.ok { "banner ok" } else { "banner bad" }}><Icon name={if r.ok { "check" } else { "alert" }}/>{crate::i18n::tr(&r.message)}</p> })}
                </div>
                <div class="btns">
                    <button class="btn pri set-save" type="submit" disabled=move || busy.get() || saving.get() || locked>{t("Speichern")}</button>
                    {testable.then(|| view! { <button class="btn set-test" type="button" disabled=move || busy.get() || saving.get() on:click=check><Icon name="sync"/>{t("Verbindung prüfen")}</button> })}
                    {(stored && !locked).then(|| view! { <button class="btn set-reset" type="button" disabled=move || busy.get() || saving.get() on:click=reset>{t("Zurück auf Umgebungsvariablen")}</button> })}
                </div>
            </form>
        </section>
    }
}

/// Loads the settings; increasing `version` reloads.
pub fn load_settings(version: RwSignal<u32>, data: RwSignal<Option<SettingsPage>>) {
    let st = use_app();
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<SettingsPage>("/api/admin/settings").await {
                Ok(page) => {
                    data.try_set(Some(page));
                }
                Err(err) => st.handle(err),
            }
        });
    });
}

#[component]
pub fn SettingsTab() -> impl IntoView {
    let st = use_app();
    on_cleanup(move || {
        st.unsaved.try_set(false);
    });
    let data = RwSignal::new(None::<SettingsPage>);
    let version = RwSignal::new(0u32);
    load_settings(version, data);
    view! {
        {move || match data.get() {
            None => loading(),
            Some(page) => {
                let dirty: Vec<_> = page.sections.iter().map(|_| RwSignal::new(false)).collect();
                let flags = dirty.clone();
                Effect::new(move |_| st.unsaved.set(flags.iter().any(|flag| flag.get())));
                view! {
                    <p class="banner info"><Icon name="lock"/>{t("Passwörter und Schlüssel liegen verschlüsselt in der Datenbank und werden nie wieder angezeigt. Änderungen gelten sofort, ohne Neustart.")}</p>
                    {page.locked.then(|| view! { <p class="banner warn"><Icon name="alert"/>{t("Gesperrt: Diese Installation pflegt die Einstellungen nur über Umgebungsvariablen (PAKT_SETTINGS_LOCKED).")}</p> })}
                    <div class="sections-2 settings">
                        {page.sections.into_iter().zip(dirty).map(|(section, dirty)| {
                            // Only renew the saved form, other drafts remain.
                            let current = RwSignal::new(section);
                            // Survives the rebuild after saving, so the confirmation hint stays.
                            let pending = RwSignal::new(None::<String>);
                            let test_to = page.test_to.clone();
                            let redirect = page.redirect_uri.clone();
                            move || view! {
                                <SettingsForm section=current.get() locked=page.locked test_to=test_to.clone()
                                    redirect_uri=redirect.clone() dirty=dirty current=current pending=pending/>
                            }
                        }).collect_view()}
                    </div>
                }.into_any()
            },
        }}
    }
}
