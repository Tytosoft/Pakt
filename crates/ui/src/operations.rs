//! Administration for operations: checklist templates, import for the initial fill, health and
//! backup, API keys for other systems.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    AdminData, AdminImportRequest, AdminImportResult, ApiTokenCreated, ApiTokenInput, ApiTokenView,
    ChecklistTemplateInput, ChecklistTemplateView, HealthReport,
};

use crate::api;
use crate::i18n::t;
use crate::pages::loading;
use crate::state::AppState;
use crate::widgets::{ActionMenu, Icon, MenuItem};

fn due_text(kind: &str, days: i32) -> String {
    match (kind == "join", days) {
        (true, 0) => t("am Tag des Eintritts").to_string(),
        (false, 0) => t("am Tag des Austritts").to_string(),
        (true, d) if d < 0 => tf!("{} Tage vor dem Eintritt", -d),
        (false, d) if d < 0 => tf!("{} Tage vor dem Austritt", -d),
        (true, d) => tf!("{} Tage nach dem Eintritt", d),
        (false, d) => tf!("{} Tage nach dem Austritt", d),
    }
}

// ---------------------------------------------------------------- Checklists

pub fn checklists_tab(st: AppState, data: AdminData) -> impl IntoView {
    let list = RwSignal::new(None::<Vec<ChecklistTemplateView>>);
    let version = RwSignal::new(0u32);
    let editing = RwSignal::new(None::<Option<i64>>);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<Vec<ChecklistTemplateView>>("/api/admin/checklist-templates").await {
                Ok(items) => {
                    list.try_set(Some(items));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let refresh = move || version.update(|v| *v += 1);
    let std_open = RwSignal::new(false);
    let std_groups: Vec<(i64, String)> = data.groups.iter().map(|g| (g.id, g.name.clone())).collect();
    let data = StoredValue::new(data);
    let save = move |id: Option<i64>, body: ChecklistTemplateInput, ok: &'static str| {
        spawn_local(async move {
            let result = match id {
                Some(id) => api::patch_unit(&format!("/api/admin/checklist-templates/{id}"), &st.csrf(), &body).await,
                None => api::post_unit("/api/admin/checklist-templates", &st.csrf(), &body).await,
            };
            match result {
                Ok(()) => {
                    st.notify(ok);
                    editing.set(None);
                    refresh();
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <p class="banner info"><Icon name="clipboard"/>{t("Aus diesen Vorlagen entstehen die Checklisten für Ein- und Austritte unter Geräte und Checklisten, für die zuständige Kontogruppe und fällig relativ zum Stichtag. Rückgaben ausgegebener Schlüssel, Karten und Geräte kommen beim Austritt automatisch dazu.")}</p>
        <div class="btns">
            <button id="tpl-new" class="btn pri" on:click=move |_| editing.set(Some(None))><Icon name="plus"/>{t("Neuer Punkt")}</button>
            <button id="tpl-standard" class="btn" on:click=move |_| std_open.set(true)><Icon name="clipboard"/>{t("Standardpaket")}</button>
        </div>
        <crate::standard::StandardDialog open=std_open version=version groups=std_groups.clone() focus="checklist"/>
        {move || editing.get().filter(|e| e.is_none()).map(|_| template_form(None, data.get_value(), editing, save))}
        {move || match list.get() {
            None => loading(),
            Some(items) => ["join", "leave"].into_iter().map(|kind| {
                let rows: Vec<ChecklistTemplateView> = items.iter().filter(|tk| tk.kind == kind).cloned().collect();
                view! {
                    <section class="card-box">
                        <h3>{if kind == "join" { t("Eintritt") } else { t("Austritt") }}</h3>
                        {if rows.is_empty() {
                            view! { <p class="muted">{t("Noch keine Punkte. Mit „Neuer Punkt“ legst du fest, was bei Ein- oder Austritt zu tun ist und wer es erledigt.")}</p> }.into_any()
                        } else {
                            view! {
                                <div class="list">
                                    {rows.into_iter().map(|tk| {
                                        let id = tk.id;
                                        let stored = StoredValue::new(tk.clone());
                                        let toggle = move || {
                                            let tk = stored.get_value();
                                            let body = ChecklistTemplateInput { kind: tk.kind, title: tk.title, hint: tk.hint, group_id: tk.group_id, area_id: tk.area_id, days: tk.days, position: tk.position, active: !tk.active, ask_manager: tk.ask_manager };
                                            save(Some(id), body, if tk.active { t("Punkt pausiert.") } else { t("Punkt aktiv.") });
                                        };
                                        let remove = move || spawn_local(async move {
                                            match api::delete_unit(&format!("/api/admin/checklist-templates/{id}"), &st.csrf()).await {
                                                Ok(()) => { st.notify("Gelöscht. Schon erzeugte Punkte bleiben."); refresh(); }
                                                Err(err) => st.handle(err),
                                            }
                                        });
                                        view! {
                                            <div class={if tk.active { "list-row" } else { "list-row off" }}>
                                                <span><b>{tk.title.clone()}</b>{tk.ask_manager.then(|| view! { <span class="tag info">{t("Frage an die Führungskraft")}</span> })}<small>{tk.hint.clone()}</small></span>
                                                <span>{if tk.group_name.is_empty() { t("ohne Gruppe").to_string() } else { tk.group_name.clone() }}<small>{if tk.area_name.is_empty() { t("alle Bereiche").to_string() } else { tf!("nur {}", tk.area_name) }}</small></span>
                                                <span class="muted">{due_text(&tk.kind, tk.days)}</span>
                                                <ActionMenu items=vec![
                                                    MenuItem::new("Bearbeiten", "Titel, Gruppe, Bereich, Fälligkeit", move || editing.set(Some(Some(id)))),
                                                    MenuItem::new(if tk.active { t("Pausieren") } else { t("Aktivieren") }, if tk.active { t("Erzeugt keine neuen Punkte mehr") } else { t("Erzeugt wieder Punkte") }, toggle),
                                                    MenuItem::new("Löschen", "Vorlage entfernen; erzeugte Punkte bleiben", remove).danger(),
                                                ]/>
                                                {move || (editing.get() == Some(Some(id))).then(|| template_form(Some(stored.get_value()), data.get_value(), editing, save))}
                                            </div>
                                        }
                                    }).collect_view()}
                                </div>
                            }.into_any()
                        }}
                    </section>
                }
            }).collect_view().into_any(),
        }}
    }
}

fn template_form(
    tk: Option<ChecklistTemplateView>,
    data: AdminData,
    editing: RwSignal<Option<Option<i64>>>,
    save: impl Fn(Option<i64>, ChecklistTemplateInput, &'static str) + Copy + 'static,
) -> impl IntoView {
    let id = tk.as_ref().map(|tk| tk.id);
    let kind = RwSignal::new(tk.as_ref().map(|tk| tk.kind.clone()).unwrap_or_else(|| "join".into()));
    let title = RwSignal::new(tk.as_ref().map(|tk| tk.title.clone()).unwrap_or_default());
    let hint = RwSignal::new(tk.as_ref().map(|tk| tk.hint.clone()).unwrap_or_default());
    let group = RwSignal::new(tk.as_ref().and_then(|tk| tk.group_id).map(|g| g.to_string()).unwrap_or_default());
    let area = RwSignal::new(tk.as_ref().and_then(|tk| tk.area_id).map(|a| a.to_string()).unwrap_or_default());
    let days = RwSignal::new(tk.as_ref().map(|tk| tk.days.to_string()).unwrap_or_else(|| "0".into()));
    let position = tk.as_ref().map(|tk| tk.position).unwrap_or(10);
    let active = tk.as_ref().map(|tk| tk.active).unwrap_or(true);
    let ask_manager = RwSignal::new(tk.as_ref().map(|tk| tk.ask_manager).unwrap_or(false));
    view! {
        <form class="panel-form tpl-form" on:submit=move |ev| {
            ev.prevent_default();
            let body = ChecklistTemplateInput {
                kind: kind.get_untracked(),
                title: title.get_untracked(),
                hint: hint.get_untracked(),
                group_id: group.get_untracked().parse().ok(),
                area_id: area.get_untracked().parse().ok(),
                days: days.get_untracked().trim().parse().unwrap_or(0),
                position,
                active,
                ask_manager: ask_manager.get_untracked() && kind.get_untracked() == "join",
            };
            save(id, body, if id.is_some() { t("Gespeichert.") } else { t("Punkt angelegt.") });
        }>
            <div class="form-grid three">
                <label class="field"><span>{t("Bei")}</span>
                    <select id="tpl-kind" on:change=move |ev| kind.set(event_target_value(&ev))>
                        <option value="join" selected=move || kind.get() == "join">{t("Eintritt")}</option>
                        <option value="leave" selected=move || kind.get() == "leave">{t("Austritt")}</option>
                    </select>
                </label>
                <label class="field"><span>{t("Titel")}</span>
                    <input id="tpl-title" required minlength="2" maxlength="120" placeholder={t("z. B. Zutrittskarte ausgeben")} prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Hinweis")}</span>
                    <input id="tpl-hint" maxlength="300" prop:value=move || hint.get() on:input=move |ev| hint.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Zuständig (Kontogruppe)")}</span>
                    <select id="tpl-group" on:change=move |ev| group.set(event_target_value(&ev))>
                        <option value="">{t("– keine –")}</option>
                        {data.groups.into_iter().map(|g| { let v = g.id.to_string(); view! { <option value=v.clone() selected=move || group.get() == v>{g.name}</option> } }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Nur für Bereich (mit Unterbereichen)")}</span>
                    <select id="tpl-area" on:change=move |ev| area.set(event_target_value(&ev))>
                        <option value="">{t("alle Bereiche")}</option>
                        {data.areas.into_iter().map(|a| { let v = a.id.to_string(); view! { <option value=v.clone() selected=move || area.get() == v>{a.name}</option> } }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Fällig (Tage relativ zum Stichtag, −3 = vorher)")}</span>
                    <input id="tpl-days" type="number" min="-90" max="90" prop:value=move || days.get() on:input=move |ev| days.set(event_target_value(&ev))/>
                </label>
                {move || (kind.get() == "join").then(|| view! {
                    <label class="check full"><input id="tpl-ask" type="checkbox" prop:checked=move || ask_manager.get() on:change=move |ev| ask_manager.set(event_target_checked(&ev))/>
                        {t("Frage an die Führungskraft: erscheint im Eintrittsformular von „Mein Team“ und entsteht nur, wenn sie angekreuzt wird")}</label>
                })}
            </div>
            <div class="btns">
                <button id="tpl-save" class="btn pri" type="submit">{if id.is_some() { t("Speichern") } else { t("Anlegen") }}</button>
                <button class="btn" type="button" on:click=move |_| editing.set(None)>{t("Abbrechen")}</button>
            </div>
        </form>
    }
}

// ---------------------------------------------------------------- Import

fn import_help(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "catalog" => (
            "Spalten: Titel, Abschnitt, System (AD, Entra ID, Dateiserver, Exchange, Handarbeit), Stufe, Risiko (gering, mittel, hoch); optional Kurzname, Technisch, Owner (Benutzername), Ziel, Kosten, Beschreibung. Bekannte Titel werden aktualisiert.",
            "Titel;Abschnitt;System;Stufe;Risiko;Technisch;Kosten\nCRM, Benutzer;Anwendungen;AD;Benutzer;gering;GG_App_CRM;25,00\nOrdner Einkauf, lesen;Ordner;Dateiserver;Lesen;gering;\\\\fs01\\Daten\\Einkauf;",
        ),
        "roles" => (
            "Spalten: Rolle, Bereich; optional Beschreibung, Rechte (Titel aus dem Katalog, mit | getrennt), Owner, Abteilungen und Funktionen (je mit | getrennt), Automatisch (ja/nein). Bekannte Rollen bekommen fehlende Rechte dazu, nichts wird entfernt.",
            "Rolle;Bereich;Rechte;Abteilungen;Automatisch\nRolle Einkauf;Einkauf;Ordner Einkauf, lesen|CRM, Benutzer;Einkauf;ja",
        ),
        _ => (
            "Spalten: Name, Art (Firma, Tochterfirma, Bereich), Gehört zu (Name des übergeordneten Bereichs). Übergeordnete Bereiche zuerst nennen.",
            "Name;Art;Gehört zu\nMuster AG;Firma;\nMuster Service GmbH;Tochterfirma;Muster AG\nKundendienst;Bereich;Muster Service GmbH",
        ),
    }
}

pub fn import_tab(st: AppState) -> impl IntoView {
    let kind = RwSignal::new("areas".to_string());
    let text = RwSignal::new(String::new());
    let result = RwSignal::new(None::<AdminImportResult>);
    let busy = RwSignal::new(false);
    let file_input: NodeRef<leptos::html::Input> = NodeRef::new();
    let load_file = move |_| {
        let Some(input) = file_input.get_untracked() else { return };
        let Some(file) = input.files().and_then(|files| files.get(0)) else { return };
        spawn_local(async move {
            if let Ok(value) = wasm_bindgen_futures::JsFuture::from(file.text()).await {
                text.set(value.as_string().unwrap_or_default());
                result.set(None);
            }
        });
    };
    let send = move |apply: bool| {
        busy.set(true);
        let body = AdminImportRequest { kind: kind.get_untracked(), csv: text.get_untracked(), apply };
        spawn_local(async move {
            match api::post::<_, AdminImportResult>("/api/admin/import", &st.csrf(), &body).await {
                Ok(value) => {
                    if value.applied {
                        st.notify(tf!("Übernommen: {} neu, {} geändert.", value.created, value.updated));
                        st.reload();
                    }
                    result.set(Some(value));
                }
                Err(err) => st.handle(err),
            }
            busy.set(false);
        });
    };
    view! {
        <p class="banner info"><Icon name="arrow"/>{t("Erstbefüllung aus Excel: Tabelle als „CSV UTF-8“ speichern, Datei wählen oder Inhalt einfügen, erst prüfen, dann übernehmen. Reihenfolge: Bereiche, dann Katalog, dann Rollen. Personen kommen über Personen → Import.")}</p>
        <section class="card-box form">
            <div class="seg" role="group" aria-label={t("Was importieren")}>
                {[("areas", "Bereiche"), ("catalog", "Rechtekatalog"), ("roles", "Rollen")].into_iter().map(|(value, label)| view! {
                    <button id=format!("imp-{value}") class=move || if kind.get() == value { "seg-btn on" } else { "seg-btn" }
                        on:click=move |_| { kind.set(value.into()); result.set(None); }>{t(label)}</button>
                }).collect_view()}
            </div>
            <p class="muted">{move || import_help(&kind.get()).0}</p>
            <details class="import-example">
                <summary>{t("Beispiel")}</summary>
                <pre class="mono-area">{move || import_help(&kind.get()).1}</pre>
            </details>
            <input id="admin-import-file" type="file" aria-label={t("CSV-Datei wählen")} accept=".csv,text/csv,.txt" node_ref=file_input on:change=load_file/>
            <label class="field"><span>{t("Inhalt (oder hier einfügen)")}</span>
                <textarea id="admin-import-text" rows="6" class="mono-area" prop:value=move || text.get() on:input=move |ev| { text.set(event_target_value(&ev)); result.set(None); }></textarea>
            </label>
            <div class="btns">
                <button id="admin-import-check" class="btn" disabled=move || busy.get() || text.get().trim().is_empty() on:click=move |_| send(false)>{t("Prüfen")}</button>
                {move || result.get().filter(|r| !r.applied && r.created + r.updated > 0).map(|_| view! {
                    <button id="admin-import-apply" class="btn pri" disabled=move || busy.get() on:click=move |_| send(true)>{t("Übernehmen")}</button>
                })}
            </div>
            {move || result.get().map(|r| view! {
                <p class={if r.errors > 0 { "banner warn" } else { "banner ok" }}>
                    {tf!("{}{} neu, {} geändert, {} unverändert, {} Fehler", if r.applied { t("Übernommen: ") } else { t("Vorschau: ") }, r.created, r.updated, r.unchanged, r.errors)}
                </p>
                <div class="list">
                    {r.rows.into_iter().map(|row| {
                        let tone = match row.action.as_str() { "neu" => "tag ok", "geändert" => "tag info", "Fehler" => "tag bad", _ => "tag neutral" };
                        view! {
                            <div class="list-row">
                                <span><b>{row.key.clone()}</b><small>{tf!("Zeile {}", row.line)}</small></span>
                                <span class="muted">{row.detail.clone()}</span>
                                <span></span>
                                <span class=tone>{crate::i18n::tr(&row.action)}</span>
                            </div>
                        }
                    }).collect_view()}
                </div>
            })}
        </section>
    }
}

// ---------------------------------------------------------------- Operations

#[component]
pub fn OperationsTab() -> impl IntoView {
    let st = crate::state::use_app();
    let report = RwSignal::new(None::<HealthReport>);
    let version = RwSignal::new(0u32);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<HealthReport>("/api/admin/health").await {
                Ok(r) => {
                    report.try_set(Some(r));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    view! {
        {move || match report.get() {
            None => loading(),
            Some(r) => {
                let (class, text) = match r.status.as_str() {
                    "fail" => ("banner bad", t("Mindestens eine Prüfung schlägt fehl. Administratoren bekommen dazu einmal am Tag eine Benachrichtigung.")),
                    "warn" => ("banner warn", t("Läuft, aber nicht alles ist eingerichtet oder aktuell.")),
                    _ => ("banner ok", t("Alles in Ordnung.")),
                };
                view! {
                    <p class=class><Icon name={if r.status == "ok" { "check" } else { "alert" }}/>{text}</p>
                    <section class="card-box">
                        <div class="row-head">
                            <h3>{t("Gesundheitsprüfung")}</h3>
                            <button id="health-refresh" class="btn sm" on:click=move |_| version.update(|v| *v += 1)><Icon name="sync"/>{t("Neu prüfen")}</button>
                        </div>
                        <div class="list health">
                            {r.checks.into_iter().map(|c| {
                                let (tone, label) = match c.state.as_str() { "fail" => ("tag bad", t("Fehler")), "warn" => ("tag warn", t("Hinweis")), _ => ("tag ok", "ok") };
                                view! {
                                    <div class="list-row">
                                        <span><b>{crate::i18n::tr(&c.name)}</b></span>
                                        <span class="muted">{c.detail.clone()}</span>
                                        <span></span>
                                        <span class=tone>{label}</span>
                                    </div>
                                }
                            }).collect_view()}
                        </div>
                        <p class="muted small-text">{tf!("Version {}. Für das Monitoring: /health (Gesamtstand) und mit PAKT_HEALTH_TOKEN alle Prüfungen, siehe docs/de/operations.md.", r.version)}</p>
                    </section>
                    <section class="card-box">
                        <h3>{t("Datensicherungen")}</h3>
                        {if r.backups.is_empty() {
                            view! { <p class="muted">{t("Keine Sicherungen gefunden. Eingerichtet wird die Sicherung mit dem Container „backup“ und PAKT_BACKUP_DIR (docs/de/operations.md).")}</p> }.into_any()
                        } else {
                            view! {
                                <div class="list">
                                    {r.backups.into_iter().map(|b| view! {
                                        <div class="list-row">
                                            <span class="mono">{b.name}</span>
                                            <span class="muted">{b.at}</span>
                                            <span></span>
                                            <span class="muted">{b.size}</span>
                                        </div>
                                    }).collect_view()}
                                </div>
                            }.into_any()
                        }}
                        <p class="muted small-text">{t("Wiederherstellen: tools/restore.sh mit dem privaten Schlüssel der Sicherung (docs/de/operations.md). Der Hauptschlüssel liegt verschlüsselt daneben; ohne den privaten Schlüssel ist beides nicht lesbar.")}</p>
                    </section>
                }.into_any()
            }
        }}
        <VersionCard/>
        <crate::security::AdminNetworks/>
    }
}

/// Installed and latest version, what is new and how to update.
#[component]
fn VersionCard() -> impl IntoView {
    let st = crate::state::use_app();
    let info = RwSignal::new(None::<model::dto::VersionInfo>);
    let version = RwSignal::new(0u32);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<model::dto::VersionInfo>("/api/admin/version").await {
                Ok(v) => {
                    info.try_set(Some(v));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let set_channel = move |channel: String| {
        spawn_local(async move {
            match api::post_unit("/api/admin/channel", &st.csrf(), &model::dto::ChannelInput { channel }).await {
                Ok(()) => {
                    st.notify("Kanal gewechselt.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        {move || info.get().map(|v| {
            let state = if !v.feed {
                ("tag neutral", t("kein Update-Feed"))
            } else if v.newer && v.security {
                ("tag bad", t("Sicherheitsupdate verfügbar"))
            } else if v.newer {
                ("tag warn", t("neue Version verfügbar"))
            } else if !v.error.is_empty() && v.latest.is_empty() {
                ("tag warn", t("Feed nicht erreichbar"))
            } else {
                ("tag ok", t("aktuell"))
            };
            view! {
                <section id="version-card" class="card-box">
                    <div class="row-head">
                        <h3>{t("Version und Updates")}</h3>
                        <span class=state.0>{state.1}</span>
                    </div>
                    <dl class="kv">
                        <dt>{t("Installiert")}</dt><dd><span class="mono">{v.installed.clone()}</span>" "{v.preview.then(|| view! { <span class="tag warn">{t("Vorschau")}</span> })}</dd>
                        {(!v.supported_until.is_empty()).then(|| {
                            let date = crate::pages::german_date(&v.supported_until);
                            let (class, text) = match v.support.as_str() {
                                "ended" => ("tag bad", tf!("beendet am {}", date)),
                                "soon" => ("tag warn", tf!("noch {} Tage (bis {})", v.support_days, date)),
                                _ => ("tag ok", tf!("bis {}", date)),
                            };
                            view! { <dt>{t("Unterstützung")}</dt><dd><span id="support-state" class=class>{text}</span></dd> }
                        })}
                        <dt>{t("Kanal")}</dt><dd>
                            <select id="update-channel" class="inline-select" aria-label={t("Release-Kanal")} on:change=move |ev| set_channel(event_target_value(&ev))>
                                <option value="stable" selected=v.channel != "preview">{t("stabil")}</option>
                                <option value="preview" selected=v.channel == "preview">{t("Vorschau (neue Funktionen früher, kurzer Zeitraum)")}</option>
                            </select>
                        </dd>
                        {(!v.latest.is_empty()).then(|| view! { <dt>{t("Neueste")}</dt><dd class="mono">{v.latest.clone()}</dd> })}
                        {(!v.checked.is_empty()).then(|| view! { <dt>{t("Geprüft")}</dt><dd>{v.checked.clone()}</dd> })}
                    </dl>
                    {(!v.branch_fix.is_empty()).then(|| view! { <p class="banner warn"><Icon name="alert"/>{tf!("Für deine Reihe gibt es das Sicherheitsupdate {}: deploy/update.sh {}", v.branch_fix, v.branch_fix)}</p> })}
                    {(!v.pending.is_empty()).then(|| view! {
                        <div class="release-notes">
                            {v.pending.iter().map(|r| view! {
                                <h4 class="sub-h">{r.version.clone()}" "{r.security.then(|| view! { <span class="tag bad">{t("Sicherheit")}</span> })}{(r.channel == "preview").then(|| view! { <span class="tag warn">{t("Vorschau")}</span> })}{(!r.supported_until.is_empty()).then(|| view! { <small class="muted">" "{tf!("unterstützt bis {}", crate::pages::german_date(&r.supported_until))}</small> })}</h4>
                                <ul>{r.notes.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}</ul>
                            }).collect_view()}
                        </div>
                    })}
                    {(!v.installed_notes.is_empty()).then(|| view! {
                        <details class="anchor-check">
                            <summary>{tf!("Neu in {}", v.installed)}</summary>
                            <ul>{v.installed_notes.iter().map(|n| view! { <li>{n.clone()}</li> }).collect_view()}</ul>
                        </details>
                    })}
                    <p class="muted small-text">{if v.feed {
                        t("Aktualisieren mit deploy/update.sh <Version>: sichert vorher, prüft die Migrationen an einer Kopie der Datenbank und kehrt zur vorigen Version zurück, wenn die neue nicht antwortet (docs/de/operations.md).")
                    } else {
                        t("Hinweise auf neue Versionen: PAKT_UPDATE_FEED auf die Adresse des Update-Feeds setzen (update.json aus dem Release). Es geht nur die Versionsnummer hinaus.")
                    }}</p>
                </section>
            }
        })}
    }
}

// ---------------------------------------------------------------- API keys

#[component]
pub fn ApiTokens() -> impl IntoView {
    let st = crate::state::use_app();
    let list = RwSignal::new(None::<Vec<ApiTokenView>>);
    let accounts = RwSignal::new(Vec::<(i64, String)>::new());
    let version = RwSignal::new(0u32);
    let created = RwSignal::new(None::<String>);
    let account = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let scope = RwSignal::new("read".to_string());
    let days = RwSignal::new(String::new());
    let networks = RwSignal::new(String::new());
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            if let Ok(items) = api::get::<Vec<ApiTokenView>>("/api/admin/tokens").await {
                list.try_set(Some(items));
            }
            if let Ok(data) = api::get::<AdminData>("/api/admin").await {
                accounts.try_set(
                    data.accounts
                        .into_iter()
                        .filter(|a| a.active)
                        .map(|a| (a.id, format!("{} ({})", a.display_name, a.username)))
                        .collect(),
                );
            }
        });
    });
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Ok(account_id) = account.get_untracked().parse::<i64>() else {
            st.fail("Bitte ein Konto wählen.");
            return;
        };
        let body = ApiTokenInput {
            account_id,
            name: name.get_untracked(),
            scope: scope.get_untracked(),
            days: days.get_untracked().trim().parse().ok(),
            networks: networks.get_untracked(),
        };
        spawn_local(async move {
            match api::post::<_, ApiTokenCreated>("/api/admin/tokens", &st.csrf(), &body).await {
                Ok(c) => {
                    created.set(Some(c.token));
                    name.set(String::new());
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <section class="card-box">
            <h3>{t("API-Zugänge")}</h3>
            <p class="muted">{t("Für andere Systeme (Personalsoftware, Service-Desk, Skripte). Ein Schlüssel handelt mit den Stufen seines Kontos, nur lesend oder auch schreibend; Verwaltung und das eigene Konto gehen nie über Schlüssel. Am besten ein eigenes Konto je System anlegen. Anleitung: docs/de/api.md.")}</p>
            {move || created.get().map(|token| view! {
                <div class="banner warn secret-box">
                    <Icon name="key"/>
                    <span>{t("Schlüssel, nur jetzt sichtbar: ")}<code id="api-token" class="token">{token}</code><small>{t("Sicher im anderen System hinterlegen. Pakt speichert nur den Hash.")}</small></span>
                    <button class="icon-btn" aria-label={t("Ausblenden")} on:click=move |_| created.set(None)><Icon name="x"/></button>
                </div>
            })}
            {move || match list.get() {
                None => loading(),
                Some(items) if items.is_empty() => view! { <p class="muted">{t("Noch keine Schlüssel. Am besten ein eigenes Konto je System anlegen und dafür unten einen Schlüssel erzeugen.")}</p> }.into_any(),
                Some(items) => view! {
                    <div class="list">
                        {items.into_iter().map(|tk| {
                            let id = tk.id;
                            let state = if tk.revoked { ("tag neutral", t("widerrufen")) } else if tk.expired { ("tag neutral", t("abgelaufen")) } else { ("tag ok", t("aktiv")) };
                            let revoke = move || spawn_local(async move {
                                match api::delete_unit(&format!("/api/admin/tokens/{id}"), &st.csrf()).await {
                                    Ok(()) => { st.notify("Schlüssel widerrufen."); version.update(|v| *v += 1); }
                                    Err(err) => st.handle(err),
                                }
                            });
                            let active = !tk.revoked && !tk.expired;
                            view! {
                                <div class={if active { "list-row" } else { "list-row off" }}>
                                    <span><b>{tk.name.clone()}</b><small>{format!("{}, {}", tk.account_name, if tk.scope == "write" { t("lesen und schreiben") } else { t("nur lesen") })}</small></span>
                                    <span>
                                        <small>{tf!("angelegt {} von {}", tk.created, tk.created_by)}</small>
                                        {(!tk.networks.is_empty()).then(|| view! { <small>{tf!("nur aus {}", tk.networks.join(", "))}</small> })}
                                        <small>{tf!("{}, zuletzt benutzt {}", if tk.expires.is_empty() { t("unbefristet").to_string() } else { tf!("gültig bis {}", tk.expires) }, if tk.last_used.is_empty() { t("nie").to_string() } else { tk.last_used.clone() })}</small>
                                    </span>
                                    <span class=state.0>{state.1}</span>
                                    {active.then(|| view! {
                                        <ActionMenu items=vec![MenuItem::new("Widerrufen", "Der Schlüssel gilt sofort nicht mehr", revoke).danger()]/>
                                    })}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }.into_any(),
            }}
            <form class="grant-form" on:submit=create>
                <select id="token-account" aria-label={t("Konto")} required on:change=move |ev| account.set(event_target_value(&ev))>
                    <option value="">{t("Konto …")}</option>
                    {move || accounts.get().into_iter().map(|(id, label)| view! { <option value=id.to_string()>{label}</option> }).collect_view()}
                </select>
                <input id="token-name" class="note-input" required minlength="2" maxlength="80" placeholder={t("Name, z. B. Personio")} aria-label={t("Name des Schlüssels")}
                    prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                <select id="token-scope" aria-label={t("Umfang")} on:change=move |ev| scope.set(event_target_value(&ev))>
                    <option value="read">{t("nur lesen")}</option>
                    <option value="write">{t("lesen und schreiben")}</option>
                </select>
                <select id="token-days" aria-label={t("Gültigkeit")} on:change=move |ev| days.set(event_target_value(&ev))>
                    <option value="">{t("unbefristet")}</option>
                    <option value="30">{t("30 Tage")}</option>
                    <option value="90">{t("90 Tage")}</option>
                    <option value="365">{t("1 Jahr")}</option>
                </select>
                <input id="token-networks" class="note-input" maxlength="1000" placeholder={t("Nur aus Netzen (optional), z. B. 10.0.0.0/8")} aria-label={t("Erlaubte Netze")}
                    prop:value=move || networks.get() on:input=move |ev| networks.set(event_target_value(&ev))/>
                <button id="token-create" class="btn sm pri" type="submit"><Icon name="plus"/>{t("Schlüssel anlegen")}</button>
            </form>
        </section>
    }
}
