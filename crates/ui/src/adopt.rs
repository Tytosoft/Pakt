//! Administration → Adoption: from the agent's latest snapshot, suggest OUs as areas, accounts as people and
//! groups as rights; select, review and adopt them.

use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    AdoptAreaInput, AdoptGroupInput, AdoptInput, AdoptPage, AdoptPersonInput, AdoptResult, AreaKind, Risk, System,
};

use crate::api;
use crate::i18n::t;
use crate::pages::loading;
use crate::state::{AdminTab, Page, use_app};
use crate::widgets::Icon;

/// Selected OUs with name and kind, groups with title and risk.
type OuPick = BTreeMap<String, (String, AreaKind)>;
type GroupPick = BTreeMap<(String, String), (String, Risk)>;

#[component]
pub fn AdoptTab() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<AdoptPage>);
    let version = RwSignal::new(0u32);
    let root = RwSignal::new(String::new());
    let ous = RwSignal::new(OuPick::new());
    let people = RwSignal::new(Vec::<(String, String)>::new());
    let groups = RwSignal::new(GroupPick::new());
    let memberships = RwSignal::new(true);
    let result = RwSignal::new(None::<AdoptResult>);
    let busy = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<AdoptPage>("/api/admin/adopt").await {
                Ok(page) => {
                    // If the user has already left the tab, its signals are disposed of: do nothing more
                    // (get_untracked would crash the UI).
                    let Some(current_root) = root.try_get_untracked() else { return };
                    if current_root.is_empty()
                        && let Some(first) = page.areas.first()
                    {
                        root.set(first.id.to_string());
                    }
                    data.try_set(Some(page));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    // A new selection invalidates the last review.
    Effect::new(move |_| {
        ous.track();
        people.track();
        groups.track();
        memberships.track();
        root.track();
        result.set(None);
    });
    let send = move |apply: bool| {
        let Ok(root_area) = root.get_untracked().parse::<i64>() else { return };
        let page = data.get_untracked().unwrap_or_default();
        let body = AdoptInput {
            root_area,
            areas: ous
                .get_untracked()
                .into_iter()
                .map(|(ou, (name, kind))| AdoptAreaInput { ou, name, kind })
                .collect(),
            persons: people
                .get_untracked()
                .into_iter()
                .map(|(system, login)| AdoptPersonInput { system, login })
                .collect(),
            groups: groups
                .get_untracked()
                .into_iter()
                .filter_map(|((system, name), (title, risk))| {
                    page.groups.iter().find(|g| g.system == system && g.name == name).map(|g| AdoptGroupInput {
                        system,
                        name,
                        title,
                        section: g.section.clone(),
                        level: g.level.clone(),
                        risk,
                        target_system: System::parse(&g.target_system),
                        tech: g.tech.clone(),
                    })
                })
                .collect(),
            memberships: memberships.get_untracked(),
            apply,
        };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, AdoptResult>("/api/admin/adopt", &st.csrf(), &body).await {
                Ok(r) => {
                    let applied = r.applied;
                    if applied {
                        st.notify(tf!(
                            "Übernommen: Bereiche {}, Personen {}, Rechte {}.",
                            r.areas,
                            r.persons,
                            r.catalog
                        ));
                        ous.set(OuPick::new());
                        people.set(Vec::new());
                        groups.set(GroupPick::new());
                        version.update(|v| *v += 1);
                        st.refresh_me();
                        st.reload();
                    }
                    // Set after clearing the selection, otherwise the effect wipes out the result.
                    set_timeout(
                        move || {
                            result.try_set(Some(r));
                        },
                        std::time::Duration::from_millis(30),
                    );
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    let nothing = move || ous.with(|o| o.is_empty()) && people.with(|p| p.is_empty()) && groups.with(|g| g.is_empty());
    let matches = move |text: &str| {
        let q = query.get().to_lowercase();
        q.is_empty() || text.to_lowercase().contains(&q)
    };
    view! {
        <p class="banner info"><Icon name="arrow"/>{t("Grundlage ist die letzte Momentaufnahme des Agenten. Auswählen, prüfen, übernehmen; am AD selbst ändert sich nichts. Bestehende Bereiche, Personen und Rechte bleiben, doppelt wird nichts angelegt.")}</p>
        {move || match data.get() {
            None => loading(),
            Some(page) if page.systems.is_empty() => view! {
                <section class="card-box">
                    <p class="muted">{t("Noch keine Momentaufnahme. Zuerst einen Agenten anmelden, dann erscheinen hier seine OUs, Konten und Gruppen.")}</p>
                    <div class="btns"><button class="btn pri" on:click=move |_| st.go(Page::Admin(AdminTab::Integrations))>{t("Agent anlegen")}</button></div>
                </section>
            }.into_any(),
            Some(page) => {
                let (ou_list, account_list, group_list) = (page.ous.clone(), page.accounts.clone(), page.groups.clone());
                let free_accounts: Vec<(String, String)> = page.accounts.iter().filter(|a| !a.service).map(|a| (a.system.clone(), a.login.clone())).collect();
                let new_ous: Vec<(String, String)> = page.ous.iter().filter(|o| o.area_id.is_none() && o.depth > 0).map(|o| (o.path.clone(), o.name.clone())).collect();
                let all_groups: Vec<((String, String), String)> = page.groups.iter().filter(|g| g.members > 0).map(|g| ((g.system.clone(), g.name.clone()), g.title.clone())).collect();
                view! {
                    <div class="flt-bar">
                        <label class="flt"><span>{t("Übernehmen unter")}</span>
                            <select id="adopt-root" on:change=move |ev| root.set(event_target_value(&ev))>
                                {page.areas.iter().map(|a| { let v = a.id.to_string(); let v2 = v.clone(); view! { <option value=v selected=move || root.get() == v2>{a.name.clone()}</option> } }).collect_view()}
                            </select>
                        </label>
                        <label class="pg-search"><Icon name="search"/>
                            <input id="adopt-search" type="search" placeholder={t("OU, Konto oder Gruppe")} aria-label={t("Vorschläge durchsuchen")} prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
                        </label>
                        <span class="flt-count">{move || tf!("Gewählt: Bereiche {}, Personen {}, Rechte {}", ous.with(|o| o.len()), people.with(|p| p.len()), groups.with(|g| g.len()))}</span>
                    </div>
                    <section id="adopt-ous" class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Organisationseinheiten als Bereiche ({})", ou_list.len())}</h3>
                            <button class="btn sm" on:click=move |_| ous.update(|o| for (path, name) in &new_ous {
                                o.entry(path.clone()).or_insert_with(|| (name.clone(), AreaKind::Unit));
                            })>{t("Alle neuen wählen")}</button>
                        </div>
                        {if ou_list.is_empty() {
                            view! { <p class="muted">{t("Keine OUs gemeldet. Der Agent liefert sie ab Version 1.2.")}</p> }.into_any()
                        } else {
                            view! { <div class="pick-table">{ou_list.into_iter().map(|o| {
                                let (path, path2, path3, path4, name) = (o.path.clone(), o.path.clone(), o.path.clone(), o.path.clone(), o.name.clone());
                                let search = o.path.clone();
                                let depth = o.depth.min(8);
                                view! {
                                    <div class=move || if matches(&search) { format!("pick-row ind-{depth}") } else { "hidden".to_string() }>
                                        <label class="check">
                                            <input type="checkbox" prop:checked=move || ous.with(|x| x.contains_key(&path))
                                                on:change=move |ev| { let on = event_target_checked(&ev); let (p, n) = (path2.clone(), name.clone()); ous.update(|x| if on { x.insert(p, (n, AreaKind::Unit)); } else { x.remove(&p); }); }/>
                                            <span class="mono">{o.name.clone()}</span>
                                        </label>
                                        <small class="muted">{tf!("Konten: {}", o.accounts)}</small>
                                        {if o.area_id.is_some() { view! { <span class="tag ok">{tf!("Bereich „{}“ gibt es", o.area_name)}</span> }.into_any() } else { view! { <span class="tag neutral">{t("neu")}</span> }.into_any() }}
                                        {move || ous.with(|x| x.get(&path3).cloned()).map(|(name, kind)| {
                                            let (p1, p2) = (path4.clone(), path4.clone());
                                            view! {
                                                <span class="pick-edit">
                                                    <input class="note-input" maxlength="80" aria-label={t("Name des Bereichs")} value=name
                                                        on:change=move |ev| { let v = event_target_value(&ev); ous.update(|x| if let Some(e) = x.get_mut(&p1) { e.0 = v; }); }/>
                                                    <select aria-label={t("Art")} on:change=move |ev| { let v = event_target_value(&ev); ous.update(|x| if let Some(e) = x.get_mut(&p2) { e.1 = if v == "subsidiary" { AreaKind::Subsidiary } else { AreaKind::Unit }; }); }>
                                                        <option value="unit" selected=kind == AreaKind::Unit>{t(AreaKind::Unit.label())}</option>
                                                        <option value="subsidiary" selected=kind == AreaKind::Subsidiary>{t(AreaKind::Subsidiary.label())}</option>
                                                    </select>
                                                </span>
                                            }
                                        })}
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                    </section>
                    <section id="adopt-people" class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Konten als Personen ({})", account_list.len())}</h3>
                            <button class="btn sm" on:click=move |_| { let all = free_accounts.clone(); people.update(|p| for a in all { if !p.contains(&a) { p.push(a); } }); }>{t("Alle außer Dienstkonten wählen")}</button>
                        </div>
                        {if account_list.is_empty() {
                            view! { <p class="muted">{t("Alle aktiven Konten gehören schon zu einer Person.")}</p> }.into_any()
                        } else {
                            view! { <div class="pick-table">{account_list.into_iter().map(|a| {
                                let key = (a.system.clone(), a.login.clone());
                                let (k1, k2) = (key.clone(), key);
                                let search = format!("{} {} {} {} {}", a.name, a.login, a.ou, a.department, a.mail);
                                let place = [a.department.clone(), a.job_title.clone(), a.ou.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
                                view! {
                                    <div class=move || if matches(&search) { "pick-row" } else { "hidden" }>
                                        <label class="check">
                                            <input type="checkbox" prop:checked=move || people.with(|p| p.contains(&k1))
                                                on:change=move |ev| { let on = event_target_checked(&ev); let k = k2.clone(); people.update(|p| if on { p.push(k); } else { p.retain(|x| *x != k); }); }/>
                                            <span><b>{if a.name.is_empty() { a.login.clone() } else { a.name.clone() }}</b>" "<small class="mono muted">{a.login.clone()}</small></span>
                                        </label>
                                        <small class="muted">{place}</small>
                                        {a.service.then(|| view! { <span class="tag warn">{t("Dienstkonto?")}</span> })}
                                        <small class="muted">{if a.employee_id.is_empty() { a.mail.clone() } else { format!("{}, {}", a.employee_id, a.mail) }}</small>
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                    </section>
                    <section id="adopt-groups" class="card-box">
                        <div class="row-head">
                            <h3>{tf!("Gruppen als Rechte ({})", group_list.len())}</h3>
                            <button class="btn sm" on:click=move |_| groups.update(|g| for (key, title) in &all_groups {
                                g.entry(key.clone()).or_insert_with(|| (title.clone(), Risk::Low));
                            })>{t("Alle mit Mitgliedern wählen")}</button>
                        </div>
                        <label class="check"><input id="adopt-members" type="checkbox" prop:checked=move || memberships.get() on:change=move |ev| memberships.set(event_target_checked(&ev))/>{t("Bestehende Mitgliedschaften als Rechte übernehmen (gelten sofort als umgesetzt; sonst erscheinen sie im Abgleich)")}</label>
                        {if group_list.is_empty() {
                            view! { <p class="muted">{t("Alle gemeldeten Gruppen stehen schon im Katalog.")}</p> }.into_any()
                        } else {
                            view! { <div class="pick-table">{group_list.into_iter().map(|g| {
                                let key = (g.system.clone(), g.name.clone());
                                let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key);
                                let title = g.title.clone();
                                let search = format!("{} {} {}", g.name, g.title, g.description);
                                let target = System::parse(&g.target_system);
                                view! {
                                    <div class=move || if matches(&search) { "pick-row" } else { "hidden" }>
                                        <label class="check">
                                            <input type="checkbox" prop:checked=move || groups.with(|x| x.contains_key(&k1))
                                                on:change=move |ev| { let on = event_target_checked(&ev); let (k, title) = (k2.clone(), title.clone()); groups.update(|x| if on { x.insert(k, (title, Risk::Low)); } else { x.remove(&k); }); }/>
                                            <span class="mono">{g.name.clone()}</span>
                                        </label>
                                        <small class="muted">{tf!("{} Mitglieder, {}, {}", g.members, t(target.label()), g.level)}</small>
                                        <small class="muted">{g.description.clone()}</small>
                                        {move || groups.with(|x| x.get(&k3).cloned()).map(|(title, risk)| {
                                            let (p1, p2) = (k4.clone(), k4.clone());
                                            view! {
                                                <span class="pick-edit">
                                                    <input class="note-input wide" maxlength="120" aria-label={t("Titel im Katalog")} value=title
                                                        on:change=move |ev| { let v = event_target_value(&ev); groups.update(|x| if let Some(e) = x.get_mut(&p1) { e.0 = v; }); }/>
                                                    <select aria-label={t("Risiko")} on:change=move |ev| { let v = event_target_value(&ev); groups.update(|x| if let Some(e) = x.get_mut(&p2) { e.1 = Risk::parse(&v); }); }>
                                                        {[Risk::Low, Risk::Medium, Risk::High].into_iter().map(|r| view! { <option value=r.slug() selected=r == risk>{tf!("Risiko {}", t(r.label()))}</option> }).collect_view()}
                                                    </select>
                                                </span>
                                            }
                                        })}
                                    </div>
                                }
                            }).collect_view()}</div> }.into_any()
                        }}
                    </section>
                }.into_any()
            }
        }}
        <div class="adopt-foot" aria-live="polite">
            {move || result.get().map(|r| view! {
                <p class={if r.applied { "banner ok" } else { "banner info" }}><Icon name="check"/>
                    {if r.applied { tf!("Übernommen: Bereiche {}, Personen {}, Rechte {}, Mitgliedschaften {}.", r.areas, r.persons, r.catalog, r.grants) }
                     else { tf!("Das würde übernommen: Bereiche {}, Personen {}, Rechte {}, Mitgliedschaften {}.", r.areas, r.persons, r.catalog, r.grants) }}
                </p>
                {(!r.notes.is_empty()).then(|| view! { <ul class="muted small-text">{r.notes.iter().take(30).map(|n| view! { <li>{crate::i18n::tr(n)}</li> }).collect_view()}</ul> })}
            })}
            <div class="btns">
                <button id="adopt-check" class="btn" disabled=move || busy.get() || nothing() on:click=move |_| send(false)>{t("Prüfen")}</button>
                {move || result.get().filter(|r| !r.applied).map(|_| view! { <button id="adopt-apply" class="btn pri" disabled=move || busy.get() on:click=move |_| send(true)>{t("Übernehmen")}</button> })}
            </div>
        </div>
    }
    .into_any()
}
