//! UI frame as a control room: dark, dense, keyboard first, built like a dashboard.
//! Header bar across the full width (path, search, bell, appearance, account), below it the
//! navigation, which can collapse to icons. The start page is the overview from
//! `dashboard`; the other pages come from `pages` and `manage` and get their look from
//! the stylesheet `style/app.css`.

use leptos::prelude::*;

use crate::dashboard::DashboardPage;
use crate::i18n::t;
use crate::pages::{NotesPanel, me_initials, me_name, me_role, routed};
use crate::state::{AdminTab, AppState, Page, small_device, store, stored, use_app};
use crate::widgets::{Avatar, Icon, PaktMark, menu_click, menu_keys};

fn mfa_on(st: AppState) -> bool {
    st.me.with(|me| me.as_ref().is_some_and(|me| me.mfa_enabled))
}

fn toggle_nav(st: AppState) {
    let open = !st.nav_open.get_untracked();
    store("pakt-nav", if open { "auf" } else { "zu" });
    st.nav_open.set(open);
}

#[component]
pub fn PaktShell() -> impl IntoView {
    let st = use_app();
    // Notice on small devices until it is dismissed (per browser).
    let small = RwSignal::new(small_device() && stored("pakt-klein").is_none());
    view! {
        <Show when=move || small.get()>
            <div id="small-screen" class="small-screen" role="note">
                <Icon name="alert"/>
                <span>{t("Pakt ist für Computer ausgelegt. Auf diesem Gerät ist die Darstellung verkleinert.")}</span>
                <button class="btn" on:click=move |_| { store("pakt-klein", "ok"); small.set(false); }>{t("Verstanden")}</button>
            </div>
        </Show>
        <div class=move || if st.nav_open.get() { "rg" } else { "rg nav-shut" }>
            // For keyboard and screen reader: straight to the content (without hash, which would switch the page).
            <button class="skip-link" on:click=move |_| {
                if let Some(main) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("inhalt")) {
                    use wasm_bindgen::JsCast;
                    if let Ok(el) = main.dyn_into::<web_sys::HtmlElement>() { let _ = el.focus(); }
                }
            }>{t("Zum Inhalt springen")}</button>
            <header class="rg-top">
                <button id="nav-toggle" class="rg-icon-btn" title={t("Navigation ein- oder ausklappen")}
                    aria-label={t("Navigation ein- oder ausklappen")} aria-expanded=move || st.nav_open.get().to_string()
                    on:click=move |_| toggle_nav(st)>
                    <Icon name="sidebar"/>
                </button>
                <button class="rg-brand" on:click=move |_| st.go(Page::Overview) aria-label={t("Zur Übersicht")}>
                    <PaktMark/>
                    <span>{t("Pakt")}</span>
                </button>
                <FirmSwitch/>
                // The title of a main page is also its heading: with little space the path is left out there.
                <nav class=move || if matches!(st.page.get(), Page::Person(_) | Page::Review(_)) { "rg-crumbs sub" } else { "rg-crumbs" } aria-label={t("Pfad")}>
                    <span class="rg-sep">"/"</span>
                    {move || {
                        let page = st.page.get();
                        // On detail pages: parent page as a link, followed by the name.
                        let subpage = match page {
                            Page::Person(id) => Some(st.persons.with(|l| l.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default())),
                            Page::Review(_) => Some(t("Prüfung").to_string()),
                            _ => None,
                        };
                        match subpage {
                            Some(name) => view! {
                                <button class="linkbtn" on:click=move |_| st.go(page.section())>{t(page.title())}</button>
                                <span class="rg-sep">"/"</span>
                                <b>{name}</b>
                            }.into_any(),
                            None => view! { <b>{t(page.title())}</b> }.into_any(),
                        }
                    }}
                </nav>
                <button class="rg-cmd" on:click=move |_| st.palette.set(true)>
                    <Icon name="search"/>
                    // In a narrow window the short text; which one is shown is up to the stylesheet.
                    <span class="rg-cmd-l">{t("Person, Seite oder Bereich suchen …")}</span>
                    <span class="rg-cmd-s">{t("Suchen …")}</span>
                    <kbd>{t("Strg K")}</kbd>
                </button>
                <div class="rg-top-r">
                    <div class="rg-bell-wrap">
                        <button id="bell" class="rg-icon-btn rg-bell" aria-label={t("Benachrichtigungen")} title={t("Benachrichtigungen")}
                            on:click=move |_| st.notes_open.update(|open| *open = !*open)>
                            <Icon name="bell"/>
                            {move || (st.unread() > 0).then(|| view! { <em class="rg-badge">{st.unread()}</em> })}
                        </button>
                        <NotesPanel/>
                    </div>
                    <button id="help-toggle" class="rg-icon-btn" title={t("Hilfe und Begriffe (?)")} aria-label={t("Hilfe und Begriffe")}
                        on:click=move |_| st.help.set(true)>
                        <Icon name="help"/>
                    </button>
                    {move || {
                        let light = st.is_light();
                        let label = if light { t("Dunkel anzeigen") } else { t("Hell anzeigen") };
                        view! {
                            <button id="theme-toggle" class="rg-icon-btn" title=label aria-label=label on:click=move |_| st.toggle_theme()>
                                <Icon name={if light { "moon" } else { "sun" }}/>
                            </button>
                        }
                    }}
                    <button class="rg-me-btn" title={t("Mein Konto")} on:click=move |_| st.go(Page::Account)>
                        <Avatar initials={me_initials(st)} id=0/>
                        <span class="rg-me-t"><span>{move || me_name(st)}</span><small>{move || me_role(st)}</small></span>
                        <span class=move || if mfa_on(st) { "rg-lamp" } else { "rg-lamp off" } role="img"
                            aria-label=move || if mfa_on(st) { t("Angemeldet mit zweitem Faktor") } else { t("Ohne zweiten Faktor angemeldet") }
                            title=move || if mfa_on(st) { t("Angemeldet mit zweitem Faktor") } else { t("Ohne zweiten Faktor angemeldet") }></span>
                    </button>
                    <button class="rg-logout" on:click=move |_| st.logout()>{t("Abmelden")}</button>
                </div>
            </header>
            <aside class="rg-side">
                <nav class="rg-nav" aria-label={t("Bereiche")}>
                    {move || {
                        let mut last = None;
                        let items = st.nav_items();
                        items.clone()
                        .into_iter()
                        .map(|(page, label, icon, key)| {
                            let group = crate::state::nav_group(page);
                            let first = last != Some(group);
                            let divided = first && last.is_some();
                            last = Some(group);
                            let heading = crate::state::nav_heading(&items, group).filter(|_| first);
                            let separator = divided && heading.is_none();
                            view! {
                                {heading.map(|text| view! { <p class={if divided { "rg-nav-h sep" } else { "rg-nav-h" }}>{t(text)}</p> })}
                                <button
                                    class=move || match (st.page.get().section() == page, separator) {
                                        (true, true) => "rg-nav-item on sep",
                                        (true, false) => "rg-nav-item on",
                                        (false, true) => "rg-nav-item sep",
                                        (false, false) => "rg-nav-item",
                                    }
                                    // The shortcut is a hint only; the counter next to the name must stay readable.
                                    title=if key.is_empty() { t(label).to_string() } else { tf!("{} (Taste {})", t(label), key) }
                                    aria-keyshortcuts=(!key.is_empty()).then_some(key)
                                    aria-current=move || (st.page.get().section() == page).then_some("page")
                                    on:click=move |_| st.go(page)
                                >
                                    <Icon name={icon}/>
                                    <span class="rg-nav-l">{t(label)}</span>
                                    {move || st.badge(page).map(|n| view! { <em>{n}</em> })}
                                </button>
                            }
                        })
                        .collect_view()
                    }}
                </nav>
                <div class="rg-side-foot">
                    <span class=move || if mfa_on(st) { "rg-lamp" } else { "rg-lamp off" } aria-hidden="true"></span>
                    <span class="rg-side-t">
                        {move || if mfa_on(st) { t("Zweiter Faktor aktiv") } else { t("Ohne zweiten Faktor") }}
                        <small>{t("Abmeldung nach 30 Min. ohne Aktivität")}</small>
                    </span>
                </div>
                <VersionFoot/>
            </aside>
            <main id="inhalt" class="rg-content" tabindex="-1">
                {routed(|| view! { <DashboardPage/> }.into_any())}
            </main>
        </div>
    }
}

/// Version at the bottom of the navigation, visible to everyone. Administrators also see there whether there is an update
/// (from the update feed the server queries once a day); a click leads to Administration → Operations.
#[component]
fn VersionFoot() -> impl IntoView {
    let st = use_app();
    let info = RwSignal::new(None::<model::dto::VersionInfo>);
    Effect::new(move |_| {
        if !st.is_admin() {
            return;
        }
        leptos::task::spawn_local(async move {
            // Errors (e.g. access only from admin networks) deliberately silent: the version number is still shown.
            if let Ok(v) = crate::api::get::<model::dto::VersionInfo>("/api/admin/version").await {
                info.try_set(Some(v));
            }
        });
    });
    let update = move || {
        info.get().and_then(|v| {
            let target = if !v.branch_fix.is_empty() {
                v.branch_fix.clone()
            } else if v.newer {
                v.latest.clone()
            } else {
                String::new()
            };
            let security = v.security || !v.branch_fix.is_empty();
            (!target.is_empty()).then_some((target, security))
        })
    };
    view! {
        <div id="version-foot" class="rg-ver">
            <span class="rg-ver-t">{format!("Pakt {}", env!("CARGO_PKG_VERSION"))}</span>
            {move || match update() {
                Some((target, security)) => {
                    let label = if security { tf!("Sicherheitsupdate {}", target) } else { tf!("Update {}", target) };
                    view! {
                        <button id="version-update" class=if security { "rg-ver-up sec" } else { "rg-ver-up" } title=label.clone()
                            on:click=move |_| st.go(Page::Admin(AdminTab::Operations))>
                            <span class="rg-ver-dot" aria-hidden="true"></span>
                            <span class="rg-ver-l">{label.clone()}</span>
                        </button>
                    }.into_any()
                }
                None => match info.get() {
                    Some(v) if v.feed && v.error.is_empty() && !v.checked.is_empty() => view! { <span class="rg-ver-ok">{t("aktuell")}</span> }.into_any(),
                    _ => ().into_any(),
                },
            }}
        </div>
    }
}

/// Switch of the main company at the top left. Pages with 'this company' then show only its structure;
/// 'All companies' exists only for administrators.
#[component]
fn FirmSwitch() -> impl IntoView {
    let st = use_app();
    let open = RwSignal::new(false);
    let mark = |name: &str| {
        name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
    };
    view! {
        <div class="firm-wrap" on:keydown=move |ev| menu_keys(&ev, open)>
            <button id="firm-switch" class=move || if open.get() { "firm-sw on" } else { "firm-sw" }
                aria-haspopup="menu" aria-expanded=move || open.get().to_string()
                title={t("Hauptfirma wechseln")}
                on:click=move |ev| menu_click(&ev, open)>
                {move || match st.firm() {
                    Some(firm) => view! {
                        <span class={format!("firm-sq c{}", firm.id.rem_euclid(6))}>{mark(&firm.name)}</span>
                        <span class="firm-t">{firm.name.clone()}<small>{t("Hauptfirma")}</small></span>
                    }.into_any(),
                    None => view! {
                        <span class="firm-sq all">"∗"</span>
                        <span class="firm-t">{st.org_name()}<small>{t("Gesamtansicht")}</small></span>
                    }.into_any(),
                }}
                <Icon name="chevrons"/>
            </button>
            <Show when=move || open.get()>
                <div class="amenu-scrim" on:click=move |_| open.set(false)></div>
                <div class="firm-menu" role="menu" aria-label={t("Hauptfirma wechseln")}>
                    <div class="firm-menu-h">{t("Hauptfirmen")}</div>
                    {move || {
                        let current = st.firm_id();
                        st.firms().into_iter().map(|firm| {
                            let id = firm.id;
                            let level = if st.is_admin() { t("Administrator") } else { t(firm.level.label()) };
                            view! {
                                <button role="menuitemradio" aria-checked={(current == Some(id)).to_string()}
                                    class={if current == Some(id) { "firm-item on" } else { "firm-item" }}
                                    on:click=move |_| { st.set_firm(Some(id)); open.set(false); }>
                                    <span class={format!("firm-sq c{}", id.rem_euclid(6))}>{mark(&firm.name)}</span>
                                    <span class="firm-t">{firm.name.clone()}<small>{level}</small></span>
                                    {(current == Some(id)).then(|| view! { <Icon name="check"/> })}
                                </button>
                            }
                        }).collect_view()
                    }}
                    {move || st.is_admin().then(|| view! {
                        <button role="menuitemradio" aria-checked={st.firm().is_none().to_string()}
                            class={if st.firm().is_none() { "firm-item sep on" } else { "firm-item sep" }}
                            on:click=move |_| { st.set_firm(None); open.set(false); }>
                            <span class="firm-sq all">"∗"</span>
                            <span class="firm-t">{t("Alle Firmen")}<small>{t("Nur für Administratoren: alles in einer Ansicht")}</small></span>
                        </button>
                        <button id="firm-new" role="menuitem" class="firm-item add" on:click=move |_| {
                            open.set(false);
                            st.go(Page::Admin(AdminTab::Areas));
                            st.set_param("neu", "firma", "");
                        }>
                            <Icon name="plus"/><span class="firm-t">{t("Hauptfirma anlegen")}</span>
                        </button>
                    })}
                </div>
            </Show>
        </div>
    }
}
