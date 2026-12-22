//! Administration for administrators: accounts, account groups with mandatory 2FA, areas and
//! subsidiaries with assignments, rights catalogue with segregation of duties, log. The server
//! checks every action again.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::access::Level;
use model::dto::{
    AccountProfile, AccountUpdate, AdminData, CatalogInput, CatalogItem, ConflictInput, ConflictView, GroupInput,
    GroupView, MemberInput, NewAccount, OneTimePassword, RightKind, Risk, Subject, System,
};

use crate::api;
use crate::filters::{Filter, FilterBar, all_and};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table};
use crate::manage::chain_picker;
use crate::pages::{level_tag, loading};
use crate::state::{AdminTab, AppState, Page, use_app};
use crate::structure::{self, AdminUi, Drawer};
use crate::widgets::{ActionMenu, Icon, MenuItem, tag_class};

/// Administration structured on the left: what belongs to the selected main company is at the top; what applies to all
/// companies, below that.
const NAV_GROUPS: [(&str, bool, &[AdminTab]); 5] = [
    ("Struktur", true, &[AdminTab::Areas, AdminTab::Accounts, AdminTab::Groups]),
    ("Rechte", false, &[AdminTab::Catalog, AdminTab::Checklists, AdminTab::Adopt]),
    ("Kontrolle", false, &[AdminTab::Changes, AdminTab::Audit]),
    ("Systeme", false, &[AdminTab::Integrations, AdminTab::Import]),
    ("System", false, &[AdminTab::Settings, AdminTab::Operations, AdminTab::Setup]),
];

#[component]
pub fn AdminPage(tab: AdminTab) -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<AdminData>);
    let version = RwSignal::new(0u32);
    let ui = AdminUi::new();
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<AdminData>("/api/admin").await {
                Ok(value) => {
                    let _ = data.try_set(Some(value));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let refresh = move || version.update(|v| *v += 1);
    let count = move |tk: AdminTab| {
        data.with(|d| {
            let d = d.as_ref()?;
            let firm = st.firm_id();
            Some(match tk {
                AdminTab::Areas => d.areas.iter().filter(|a| structure::in_firm(&d.areas, a.id, firm)).count(),
                AdminTab::Accounts => d.accounts.len(),
                AdminTab::Groups => d.groups.len(),
                _ => return None,
            })
        })
    };
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Verwaltung")}</h1>
                    <p class="pg-sub">{t("Wer sich anmelden darf, wer den zweiten Faktor braucht und wer welche Bereiche sieht.")}</p>
                </div>
            </header>
            <div class="adm-layout">
                <nav class="adm-nav" aria-label={t("Verwaltung")}>
                    {NAV_GROUPS.into_iter().map(|(label, firm_scoped, tabs)| view! {
                        <div class="adm-nav-g">
                            <span>{t(label)}</span>
                            <small>{move || if firm_scoped { st.org_name() } else { t("alle Firmen").to_string() }}</small>
                        </div>
                        {tabs.iter().copied().map(|tk| view! {
                            <button class={if tk == tab { "adm-nav-item on" } else { "adm-nav-item" }}
                                aria-current={if tk == tab { "page" } else { "false" }}
                                on:click=move |_| st.go(Page::Admin(tk))>
                                <span>{t(tk.label())}</span>
                                {move || count(tk).map(|n| view! { <em class="mono">{n}</em> })}
                            </button>
                        }).collect_view()}
                    }).collect_view()}
                </nav>
                <div class="adm-main">
                    {move || {
                        // The settings apply across companies and have their own drafts.
                        let content = if tab == AdminTab::Settings {
                            None
                        } else {
                            st.firm_choice.track();
                            data.get()
                        };
                        match (tab, content) {
                            (AdminTab::Settings, _) => view! { <crate::settings::SettingsTab/> }.into_any(),
                            (AdminTab::Audit, _) => view! { <crate::connect::AuditView/> }.into_any(),
                            (AdminTab::Changes, _) => view! { <crate::security::ChangesTab/> }.into_any(),
                            (AdminTab::Import, _) => crate::operations::import_tab(st).into_any(),
                            (AdminTab::Operations, _) => view! { <crate::operations::OperationsTab/> }.into_any(),
                            (AdminTab::Checklists, Some(d)) => crate::operations::checklists_tab(st, d).into_any(),
                            (AdminTab::Integrations, _) => crate::connect::integrations_tab(st).into_any(),
                            (AdminTab::Adopt, _) => view! { <crate::adopt::AdoptTab/> }.into_any(),
                            (AdminTab::Setup, _) => view! { <crate::setup::SetupTab/> }.into_any(),
                            (_, None) => loading(),
                            (AdminTab::Accounts, Some(d)) => accounts_tab(st, ui, d, refresh).into_any(),
                            (AdminTab::Groups, Some(d)) => groups_tab(st, ui, d, refresh).into_any(),
                            (AdminTab::Areas, Some(d)) => structure::areas_view(st, ui, d, refresh),
                            (AdminTab::Catalog, Some(d)) => catalog_tab(st, d).into_any(),
                        }
                    }}
                </div>
            </div>
            {move || data.get().map(|d| structure::drawer_view(st, ui, d, refresh))}
        </div>
    }
}

/// Runs an action, reports success and reloads.
pub(crate) fn run<F>(st: AppState, refresh: impl Fn() + Send + Sync + Copy + 'static, ok: &'static str, fut: F)
where
    F: std::future::Future<Output = Result<(), api::ApiError>> + 'static,
{
    spawn_local(async move {
        match fut.await {
            Ok(()) => {
                st.notify(ok);
                refresh();
            }
            Err(err) => st.handle(err),
        }
    });
}

/// Like `run`, for changes with the four-eyes principle: if the change waits for a second
/// administrator, that notice is shown instead of the success message.
pub fn run_change<F>(st: AppState, refresh: impl Fn() + Send + Sync + Copy + 'static, ok: &'static str, fut: F)
where
    F: std::future::Future<Output = Result<Option<model::dto::ChangeOutcome>, api::ApiError>> + 'static,
{
    spawn_local(async move {
        match fut.await {
            Ok(Some(outcome)) => {
                st.notify(outcome.message);
                refresh();
            }
            Ok(None) => {
                st.notify(ok);
                refresh();
            }
            Err(err) => st.handle(err),
        }
    });
}

// ---------------------------------------------------------------- Accounts

fn accounts_tab(
    st: AppState,
    ui: AdminUi,
    data: AdminData,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let username = RwSignal::new(String::new());
    let display = RwSignal::new(String::new());
    let admin = RwSignal::new(false);
    let secret = RwSignal::new(None::<OneTimePassword>);
    let my_id = st.me.with_untracked(|me| me.as_ref().map(|me| me.id).unwrap_or(0));
    let persons = data.persons.clone();
    let profile = RwSignal::new(None::<i64>);
    let firm = st.firm();
    let firm_id = firm.as_ref().map(|f| f.id);

    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = NewAccount {
            username: username.get_untracked(),
            display_name: display.get_untracked(),
            is_admin: admin.get_untracked(),
        };
        spawn_local(async move {
            match api::post::<_, OneTimePassword>("/api/admin/accounts", &st.csrf(), &body).await {
                Ok(result) => {
                    secret.set(Some(result));
                    username.set(String::new());
                    display.set(String::new());
                    admin.set(false);
                    // A new account has no access yet: otherwise it would disappear from the list.
                    ui.accounts_filter.set("alle");
                    refresh();
                }
                Err(err) => st.handle(err),
            }
        });
    };

    // Access per account in the selected company (administrators have access everywhere).
    let in_firm: Vec<(i64, bool)> = data
        .accounts
        .iter()
        .map(|a| (a.id, a.is_admin || !structure::grants_of(&data, Subject::Account(a.id), firm_id).is_empty()))
        .collect();
    let here = in_firm.iter().filter(|(_, yes)| *yes).count();
    let total = data.accounts.len();
    let firm_areas: Vec<(i64, String)> = firm_id
        .map(|f| {
            structure::subtree(&data.areas, f)
                .into_iter()
                .map(|(a, d)| (a.id, format!("{}{}", "· ".repeat(d), a.name)))
                .collect()
        })
        .unwrap_or_default();
    let accounts_for_profile = data.accounts.clone();
    let export_accounts = data.accounts.clone();
    let export_groups = data.groups.clone();
    let rows_data = data.clone();
    // The area filter in the bar works with text; it is remembered as a number.
    let area_text = RwSignal::new(ui.accounts_area.get_untracked().map(|v| v.to_string()).unwrap_or_default());
    Effect::new(move |_| ui.accounts_area.set(area_text.get().parse().ok()));
    let filter_button = move |key: &'static str, label: String| {
        view! {
            <button class=move || if ui.accounts_filter.get() == key { "seg-btn on" } else { "seg-btn" } aria-pressed=move || (ui.accounts_filter.get() == key).to_string()
                on:click=move |_| ui.accounts_filter.set(key)>{label}</button>
        }
    };
    view! {
        <div class="adm-pane-h">
            <div>
                <h2>{t("Konten")}</h2>
                <p class="muted">{match &firm {
                    Some(f) => tf!("Konten mit Zugriff in {}. Ein Konto kann in mehreren Firmen Zugriff haben; „Zugriff“ zeigt und ändert die Stufen je Bereich.", f.name),
                    None => t("Alle Konten aller Firmen. „Zugriff“ zeigt und ändert die Stufen je Bereich.").to_string(),
                }}</p>
            </div>
        </div>
        {move || profile.get().and_then(|id| accounts_for_profile.iter().find(|a| a.id == id).cloned()).map(|account| profile_form(st, account, persons.clone(), profile, refresh))}
        {move || secret.get().map(|one| view! {
            <div class="banner warn secret-box">
                <Icon name="key"/>
                <span>
                    {t("Einmalpasswort für ")}<b>{one.username.clone()}</b>": "<code class="secret">{one.password.clone()}</code>
                    <small>{t("Nur jetzt sichtbar. Persönlich übergeben; bei Pflicht folgt die 2FA-Einrichtung bei der ersten Anmeldung.")}</small>
                    {(!one.note.is_empty()).then(|| view! { <small>{crate::i18n::tr(&one.note)}</small> })}
                </span>
                <button class="icon-btn" aria-label={t("Ausblenden")} on:click=move |_| secret.set(None)><Icon name="x"/></button>
            </div>
        })}
        <div class="adm-filter">
            <FilterBar
                lead=move || firm_id.is_some().then(|| view! {
                    <div class="seg" role="group" aria-label={t("Konten filtern")}>
                        {filter_button("firma", tf!("Mit Zugriff hier ({})", here))}
                        {filter_button("ohne", tf!("Ohne Zugriff hier ({})", total - here))}
                        {filter_button("alle", tf!("Alle Konten ({})", total))}
                    </div>
                })
                filters=if firm_id.is_some() {
                    let firm_areas = firm_areas.clone();
                    vec![Filter::select("Bereich", "accounts-area", area_text, move || all_and(firm_areas.iter().map(|(id, label)| (id.to_string(), label.clone()))))]
                } else {
                    Vec::new()
                }
                tail=move || { let export_accounts = export_accounts.clone(); let export_groups = export_groups.clone(); view! {
                    <ExportMenu list="Konten" table=move |_| account_table(&export_accounts, &export_groups)/>
                } }
            />
        </div>
        <div class="adm-box"><div class="adm-table acc-table">
            <div class="adm-row acc-row adm-head">
                <span>{t("Konto")}</span>
                <span>{t("Zwei-Faktor-Anmeldung und Zugriff")}</span>
                <span>{t("Aktionen")}</span>
            </div>
            {move || {
                let data = &rows_data;
                let filter = ui.accounts_filter.get();
                let area_filter = ui.accounts_area.get();
                let shown: Vec<model::dto::AccountView> = data
                    .accounts
                    .iter()
                    .filter(|a| {
                        let has = in_firm.iter().any(|(id, yes)| *id == a.id && *yes);
                        let by_firm = firm_id.is_none() || match filter { "firma" => has, "ohne" => !has, _ => true };
                        let by_area = area_filter.is_none_or(|area| a.is_admin || structure::access(data, Subject::Account(a.id), area).level() > Level::None);
                        by_firm && by_area
                    })
                    .cloned()
                    .collect();
                if shown.is_empty() {
                    return view! { <div class="adm-row acc-row"><span class="muted">{t("Keine Konten für diesen Filter.")}</span></div> }.into_any();
                }
                shown.into_iter().map(|account| {
                    let id = account.id;
                    let me = id == my_id;
                    let names: Vec<String> = account.groups.iter().filter_map(|g| data.groups.iter().find(|x| x.id == *g).map(|x| x.name.clone())).collect();
                    let (mfa_class, mfa_text) = match (account.mfa_enabled, account.mfa_required) {
                        (true, true) => ("tag ok", t("eingerichtet, Pflicht")),
                        (true, false) => ("tag ok", t("eingerichtet")),
                        (false, true) => ("tag bad", t("Pflicht, fehlt noch")),
                        (false, false) => ("tag neutral", t("freiwillig, aus")),
                    };
                    let passkeys = account.passkeys;
                    let (sso_linked, sso_only) = (account.sso_linked, account.sso_only);
                    let active = account.active;
                    let is_admin = account.is_admin;
                    let scopes = structure::grants_of(data, Subject::Account(id), firm_id);
                    view! {
                        <div class={if active { "adm-row acc-row" } else { "adm-row acc-row off" }}>
                            <span class="adm-name">
                                <b>{account.display_name.clone()}</b>
                                <small class="mono">{account.username.clone()}</small>
                                <small>{match (account.person_name.is_empty(), account.email.is_empty()) {
                                    (true, true) => t("keine Person, keine E-Mail").to_string(),
                                    (true, false) => tf!("keine Person, {}", account.email),
                                    (false, true) => tf!("Person: {}, keine E-Mail", account.person_name),
                                    (false, false) => tf!("Person: {}, {}", account.person_name, account.email),
                                }}</small>
                                <small>{tf!("Letzte Anmeldung: {}", account.last_login)}</small>
                                <span class="adm-tags">
                                    {is_admin.then(|| view! { <span class="tag info">{t("Administrator")}</span> })}
                                    {(!active).then(|| view! { <span class="tag bad">{t("gesperrt")}</span> })}
                                    {me.then(|| view! { <span class="tag neutral">{t("du")}</span> })}
                                    {sso_linked.then(|| view! { <span class="tag info">{if sso_only { t("nur Microsoft") } else { t("Microsoft verknüpft") }}</span> })}
                                </span>
                            </span>
                            <span class="acc-rights">
                                <span>
                                    <span class=mfa_class>{mfa_text}</span>
                                    {(passkeys > 0).then(|| view! { <small>{if passkeys == 1 { t("1 Passkey").to_string() } else { tf!("{} Passkeys", passkeys) }}</small> })}
                                </span>
                                <span class="scope-list">
                                {if is_admin {
                                    view! { <span class="chip scope">{t("überall")}{level_tag(Level::Manage)}</span> }.into_any()
                                } else if scopes.is_empty() {
                                    view! { <span class="muted">{t("Kein Zugriff")}</span> }.into_any()
                                } else {
                                    scopes.into_iter().map(|(area, level, via)| structure::scope_chip(area, level, via)).collect_view().into_any()
                                }}
                                </span>
                                <small class="muted">{match names.len() {
                                    0 => t("Keine Kontogruppe").to_string(),
                                    1 => tf!("Gruppe · {}", names[0]),
                                    _ => tf!("Gruppen · {}", names.join(", ")),
                                }}</small>
                            </span>
                            <span class="btns">
                                <button class="btn sm open-access" on:click=move |_| ui.open(Drawer::Subject(Subject::Account(id)))><Icon name="key"/>{t("Zugriff")}</button>
                                {account_menu(st, refresh, profile, secret, AccountFlags { id, me, mfa: account.mfa_enabled, is_admin, active, sso_linked, sso_only })}
                            </span>
                        </div>
                    }
                }).collect_view().into_any()
            }}
        </div></div>
        <form class="card-box form inline-form" on:submit=create>
            <h3>{t("Neues Konto")}</h3>
            <label class="field"><span>{t("Benutzername")}</span>
                <input id="new-username" required pattern="[a-z0-9._\\-]{3,40}" placeholder={t("vorname.nachname")} prop:value=move || username.get() on:input=move |ev| username.set(event_target_value(&ev))/>
            </label>
            <label class="field"><span>{t("Anzeigename")}</span>
                <input id="new-display" required maxlength="80" placeholder={t("Vorname Nachname")} prop:value=move || display.get() on:input=move |ev| display.set(event_target_value(&ev))/>
            </label>
            <label class="check"><input id="new-admin" type="checkbox" prop:checked=move || admin.get() on:change=move |ev| admin.set(event_target_checked(&ev))/>{t("Administrator")}</label>
            <button class="btn pri" type="submit"><Icon name="userplus"/>{t("Anlegen")}</button>
        </form>
    }
}

fn account_table(accounts: &[model::dto::AccountView], groups: &[GroupView]) -> Table {
    let mut out = Table::new(&[
        t("Konto"),
        t("Name"),
        t("E-Mail"),
        t("Person"),
        t("Administrator"),
        t("Gesperrt"),
        t("Zwei-Faktor"),
        t("Passkeys"),
        t("Kontogruppen"),
        t("Letzte Anmeldung"),
    ]);
    let yes = |on: bool| if on { t("ja").to_string() } else { String::new() };
    for a in accounts {
        let names: Vec<String> =
            a.groups.iter().filter_map(|g| groups.iter().find(|x| x.id == *g).map(|x| x.name.clone())).collect();
        out.row(vec![
            a.username.clone(),
            a.display_name.clone(),
            a.email.clone(),
            a.person_name.clone(),
            yes(a.is_admin),
            yes(!a.active),
            yes(a.mfa_enabled),
            a.passkeys.to_string(),
            names.join(", "),
            a.last_login.clone(),
        ]);
    }
    out
}

/// Empty change to an account, for filling in individual fields.
#[derive(Clone, Copy)]
struct AccountFlags {
    id: i64,
    me: bool,
    mfa: bool,
    is_admin: bool,
    active: bool,
    sso_linked: bool,
    sso_only: bool,
}

/// All steps for an account in one menu; what is not possible for one's own account stays visible with the reason.
fn account_menu(
    st: AppState,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
    profile: RwSignal<Option<i64>>,
    secret: RwSignal<Option<OneTimePassword>>,
    f: AccountFlags,
) -> impl IntoView {
    let AccountFlags { id, me, mfa, is_admin, active, sso_linked, sso_only } = f;
    let own = "Nicht für das eigene Konto";
    let patch = move |ok: &'static str, body: AccountUpdate| {
        move || {
            let body = body.clone();
            // Locking an administrator waits for a second administrator (202): show the server's message then.
            run_change(st, refresh, ok, async move {
                api::change("patch", &format!("/api/admin/accounts/{id}"), &st.csrf(), &body).await
            })
        }
    };
    let mut items = vec![
        MenuItem::new("Person und E-Mail", "Mit einer Person verknüpfen, E-Mail für Benachrichtigungen", move || {
            profile.update(|p| *p = if *p == Some(id) { None } else { Some(id) })
        }),
        MenuItem::new("Einmalpasswort", "Neues Passwort erzeugen; es ist nur einmal sichtbar", move || {
            spawn_local(async move {
                match api::post::<_, OneTimePassword>(&format!("/api/admin/accounts/{id}/password"), &st.csrf(), &())
                    .await
                {
                    Ok(result) => secret.set(Some(result)),
                    Err(err) => st.handle(err),
                }
            })
        }),
        MenuItem::new(
            "Zwei-Faktor zurücksetzen",
            "Authenticator und Passkeys löschen, Sitzungen beenden",
            move || {
                run(st, refresh, "Zwei-Faktor zurückgesetzt, Sitzungen beendet.", async move {
                    api::post_unit(&format!("/api/admin/accounts/{id}/mfa-reset"), &st.csrf(), &()).await
                })
            },
        )
        .off_if(!me && !mfa, "Keine Zwei-Faktor-Anmeldung eingerichtet")
        .off_if(me, own),
        MenuItem::new(
            if is_admin { t("Kein Administrator mehr") } else { t("Zum Administrator machen") },
            if is_admin { t("Administratorrolle entziehen") } else { t("Sieht und verwaltet alles") },
            move || {
                let body = AccountUpdate { is_admin: Some(!is_admin), ..update() };
                let ok = if is_admin { t("Administratorrolle entzogen.") } else { t("Zum Administrator gemacht.") };
                run_change(st, refresh, ok, async move {
                    api::change("patch", &format!("/api/admin/accounts/{id}"), &st.csrf(), &body).await
                })
            },
        )
        .off_if(me, own),
    ];
    if st.sso.get_untracked() {
        items.push(
            MenuItem::new(
                if sso_only { t("Passwort wieder erlauben") } else { t("Nur Anmeldung mit Microsoft") },
                if sso_only {
                    t("Eigenes Passwort zusätzlich zulassen")
                } else {
                    t("Ohne eigenes Passwort, nur über Microsoft")
                },
                patch(
                    if sso_only { t("Passwort wieder erlaubt.") } else { t("Nur noch Anmeldung mit Microsoft.") },
                    AccountUpdate { sso_only: Some(!sso_only), ..update() },
                ),
            )
            .off_if(me, own),
        );
    }
    if sso_linked {
        items.push(MenuItem::new(
            "Microsoft-Verknüpfung lösen",
            "Das Microsoft-Konto ist danach nicht mehr verknüpft",
            patch("Verknüpfung mit Microsoft gelöst.", AccountUpdate { sso_unlink: true, ..update() }),
        ));
    }
    let lock = MenuItem::new(
        if active { t("Sperren") } else { t("Entsperren") },
        if active { t("Anmeldung verhindern, Sitzungen beenden") } else { t("Anmeldung wieder erlauben") },
        patch(
            if active { t("Konto gesperrt, Sitzungen beendet.") } else { t("Konto entsperrt.") },
            AccountUpdate { active: Some(!active), ..update() },
        ),
    )
    .off_if(me, own);
    items.push(if active { lock.danger() } else { lock });
    view! { <ActionMenu items=items/> }
}

fn update() -> AccountUpdate {
    AccountUpdate { active: None, is_admin: None, sso_only: None, sso_unlink: false }
}

/// Link account to person: self-approvals are blocked, managers become recognisable.
fn profile_form(
    st: AppState,
    account: model::dto::AccountView,
    persons: Vec<model::dto::NamedId>,
    profile: RwSignal<Option<i64>>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let id = account.id;
    let person = RwSignal::new(account.person_id.map(|p| p.to_string()).unwrap_or_default());
    let email = RwSignal::new(account.email.clone());
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = AccountProfile { person_id: person.get_untracked().parse().ok(), email: email.get_untracked() };
        run(st, refresh, "Gespeichert.", async move {
            let result = api::post_unit(&format!("/api/admin/accounts/{id}/profile"), &st.csrf(), &body).await;
            if result.is_ok() {
                profile.set(None);
            }
            result
        });
    };
    view! {
        <form class="card-box form inline-form" on:submit=save>
            <h3>{tf!("{}: Person und E-Mail", account.display_name)}</h3>
            <label class="field"><span>{t("Person")}</span>
                <select id="profile-person" on:change=move |ev| person.set(event_target_value(&ev)) prop:value=move || person.get()>
                    <option value="">{t("– keine –")}</option>
                    {persons.into_iter().map(|p| view! { <option value={p.id.to_string()}>{p.name}</option> }).collect_view()}
                </select>
            </label>
            <label class="field"><span>{t("E-Mail (leer = von der Person)")}</span>
                <input id="profile-email" type="email" maxlength="200" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev))/>
            </label>
            <span class="muted">{t("Über die Rechte der verknüpften Person entscheidet dann immer jemand anderes.")}</span>
            <span class="btns">
                <button class="btn pri" type="submit">{t("Speichern")}</button>
                <button class="btn" type="button" on:click=move |_| profile.set(None)>{t("Abbrechen")}</button>
            </span>
        </form>
    }
}

// ---------------------------------------------------------------- Account groups

fn groups_tab(
    st: AppState,
    ui: AdminUi,
    data: AdminData,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let mfa = RwSignal::new(true);
    let passkey = RwSignal::new(false);
    let accounts = data.accounts.clone();
    let create = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let body = GroupInput {
            name: name.get_untracked(),
            description: description.get_untracked(),
            mfa_required: mfa.get_untracked() || passkey.get_untracked(),
            passkey_required: passkey.get_untracked(),
        };
        run(st, refresh, "Kontogruppe angelegt.", async move {
            let result = api::post_unit("/api/admin/groups", &st.csrf(), &body).await;
            if result.is_ok() {
                name.set(String::new());
                description.set(String::new());
            }
            result
        });
    };
    view! {
        <div class="adm-pane-h">
            <div>
                <h2>{t("Kontogruppen")}</h2>
                <p class="muted">{t("Gruppen bündeln Konten. Die Stufen einer Gruppe gelten für alle Mitglieder; „Zugriff“ ändert sie je Bereich.")}</p>
            </div>
        </div>
        <p class="banner info"><Icon name="lock"/>{t("Ist bei einer Gruppe „2FA Pflicht“ gesetzt, müssen alle Mitglieder die Zwei-Faktor-Anmeldung nutzen. Wer sie noch nicht hat, wird beim nächsten Klick zur Einrichtung geschickt.")}</p>
        <p class="banner info"><Icon name="key"/>{t("„Nur Passkey“ lässt als zweiten Faktor nur Passkeys zu: Codes aus der App und Wiederherstellungscodes lassen sich abfischen und gelten dann nicht. Empfohlen für Administratoren. Abschalten bestätigt ein zweiter Administrator.")}</p>
        {group_sections(st, ui, &data, accounts.clone(), refresh)}
        <form class="card-box form inline-form" on:submit=create>
            <h3>{t("Neue Kontogruppe")}</h3>
            <label class="field"><span>{t("Name")}</span>
                <input id="group-name" required minlength="2" maxlength="80" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
            </label>
            <label class="field"><span>{t("Beschreibung")}</span>
                <input id="group-desc" maxlength="300" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))/>
            </label>
            <label class="check"><input id="group-mfa" type="checkbox" prop:checked=move || mfa.get() || passkey.get() on:change=move |ev| mfa.set(event_target_checked(&ev))/>{t("2FA Pflicht für alle Mitglieder")}</label>
            <label class="check"><input id="group-passkey" type="checkbox" prop:checked=move || passkey.get() on:change=move |ev| passkey.set(event_target_checked(&ev))/>{t("Nur Passkey (phishing-resistent, keine Codes)")}</label>
            <button class="btn pri" type="submit"><Icon name="plus"/>{t("Anlegen")}</button>
        </form>
    }
}

/// Groups by their relation to the selected company: only here, also in other companies, without access here.
fn group_sections(
    st: AppState,
    ui: AdminUi,
    data: &AdminData,
    accounts: Vec<model::dto::AccountView>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> AnyView {
    let firm = st.firm();
    let firm_id = firm.as_ref().map(|f| f.id);
    let mut own = Vec::new();
    let mut shared = Vec::new();
    let mut none = Vec::new();
    for group in &data.groups {
        let here = structure::grants_of(data, Subject::Group(group.id), firm_id);
        let everywhere = structure::grants_of(data, Subject::Group(group.id), None);
        let entry = (group.clone(), here.clone());
        if firm_id.is_none() {
            own.push(entry);
        } else if here.is_empty() {
            none.push(entry);
        } else if everywhere.len() > here.len() {
            shared.push(entry);
        } else {
            own.push(entry);
        }
    }
    let name = firm.map(|f| f.name).unwrap_or_default();
    let section = move |title: String,
                        hint: &'static str,
                        list: Vec<(GroupView, structure::Scope)>,
                        accounts: Vec<model::dto::AccountView>| {
        (!list.is_empty()).then(|| view! {
            <div class="sec-lab">{title}{(!hint.is_empty()).then(|| view! { <small>{t(hint)}</small> })}</div>
            <div class="group-grid">
                {list.into_iter().map(|(group, scope)| group_card(st, ui, group, scope, accounts.clone(), refresh)).collect_view()}
            </div>
        })
    };
    if firm_id.is_none() {
        return view! { {section(t("Alle Kontogruppen").to_string(), "", own, accounts)} }.into_any();
    }
    view! {
        {section(tf!("Gruppen von {}", name), "", own, accounts.clone())}
        {section(t("Firmenübergreifend").to_string(), ", auch in anderen Firmen zugewiesen", shared, accounts.clone())}
        {section(tf!("Ohne Zugriff in {}", name), ", hier noch keine Stufe", none, accounts)}
    }
    .into_any()
}

fn group_card(
    st: AppState,
    ui: AdminUi,
    group: GroupView,
    scope: structure::Scope,
    accounts: Vec<model::dto::AccountView>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let id = group.id;
    let pick = RwSignal::new(String::new());
    let mfa_required = group.mfa_required;
    let passkey_required = group.passkey_required;
    let name = group.name.clone();
    let description = group.description.clone();
    let members: Vec<(i64, String, bool)> = group
        .members
        .iter()
        .filter_map(|m| accounts.iter().find(|a| a.id == *m).map(|a| (a.id, a.display_name.clone(), a.mfa_enabled)))
        .collect();
    let candidates: Vec<(i64, String)> =
        accounts.iter().filter(|a| !group.members.contains(&a.id)).map(|a| (a.id, a.display_name.clone())).collect();
    let toggle_name = name.clone();
    let toggle_description = description.clone();
    let passkey_name = name.clone();
    let passkey_description = description.clone();
    view! {
        <section class="card-box group-card">
            <div class="group-head">
                <div>
                    <h3>{name.clone()}</h3>
                    <p class="muted">{if description.is_empty() { t("Ohne Beschreibung").to_string() } else { description.clone() }}</p>
                </div>
                <span class="btns">
                    <button class="btn sm open-access" on:click=move |_| ui.open(Drawer::Subject(Subject::Group(id)))><Icon name="key"/>{t("Zugriff")}</button>
                    <ActionMenu items=vec![
                        MenuItem::new("Löschen", "Kontogruppe entfernen; ihre Zuweisungen in Bereichen entfallen", move || run(st, refresh, "Kontogruppe gelöscht.", async move {
                            api::delete_unit(&format!("/api/admin/groups/{id}"), &st.csrf()).await
                        }))
                        .danger(),
                    ]/>
                </span>
            </div>
            <div class="scope-list">
                {if scope.is_empty() {
                    view! { <span class="muted small-text">{t("Hier noch keine Stufe.")}</span> }.into_any()
                } else {
                    scope.into_iter().map(|(area, level, via)| structure::scope_chip(area, level, via)).collect_view().into_any()
                }}
            </div>
            <label class="switch">
                <input type="checkbox" class="group-mfa-toggle" prop:checked=mfa_required on:change=move |ev| {
                    let on = event_target_checked(&ev);
                    let body = GroupInput { name: toggle_name.clone(), description: toggle_description.clone(), mfa_required: on, passkey_required: on && passkey_required };
                    let ok = if body.mfa_required { t("2FA ist jetzt Pflicht für diese Gruppe.") } else { t("2FA ist für diese Gruppe freiwillig.") };
                    run_change(st, refresh, ok, async move { api::change("patch", &format!("/api/admin/groups/{id}"), &st.csrf(), &body).await });
                }/>
                <span class="switch-ui"></span>
                <span>{if mfa_required { t("2FA Pflicht") } else { t("2FA freiwillig") }}</span>
            </label>
            <label class="switch">
                <input type="checkbox" class="group-passkey-toggle" prop:checked=passkey_required on:change=move |ev| {
                    let on = event_target_checked(&ev);
                    let body = GroupInput { name: passkey_name.clone(), description: passkey_description.clone(), mfa_required: mfa_required || on, passkey_required: on };
                    let ok = if on { t("Für diese Gruppe gilt jetzt: nur Passkey.") } else { t("Passkey-Pflicht abgeschaltet.") };
                    run_change(st, refresh, ok, async move { api::change("patch", &format!("/api/admin/groups/{id}"), &st.csrf(), &body).await });
                }/>
                <span class="switch-ui"></span>
                <span>{if passkey_required { t("Nur Passkey") } else { t("Passkey nicht verlangt") }}</span>
            </label>
            <div class="member-list">
                {if members.is_empty() {
                    view! { <span class="muted">{t("Noch keine Mitglieder.")}</span> }.into_any()
                } else {
                    members.into_iter().map(|(account_id, member, has_mfa)| view! {
                        <span class="chip member">
                            {member}
                            {(mfa_required && !has_mfa).then(|| view! { <span class="tag warn">{t("2FA fehlt noch")}</span> })}
                            <button class="chip-x" aria-label={t("Aus der Gruppe entfernen")} on:click=move |_| run_change(st, refresh, "Mitglied entfernt.", async move {
                                api::change("delete", &format!("/api/admin/groups/{id}/members/{account_id}"), &st.csrf(), &()).await
                            })><Icon name="x"/></button>
                        </span>
                    }).collect_view().into_any()
                }}
            </div>
            {(!candidates.is_empty()).then(|| view! {
                <div class="add-row">
                    <select aria-label={t("Konto hinzufügen")} on:change=move |ev| pick.set(event_target_value(&ev)) prop:value=move || pick.get()>
                        <option value="">{t("Konto hinzufügen …")}</option>
                        {candidates.into_iter().map(|(account_id, label)| view! { <option value={account_id.to_string()}>{label}</option> }).collect_view()}
                    </select>
                    <button class="btn sm" on:click=move |_| {
                        let Ok(account_id) = pick.get_untracked().parse::<i64>() else { return };
                        run(st, refresh, "Mitglied hinzugefügt.", async move {
                            api::post_unit(&format!("/api/admin/groups/{id}/members"), &st.csrf(), &MemberInput { account_id }).await
                        });
                    }>{t("Hinzufügen")}</button>
                </div>
            })}
        </section>
    }
}

// ---------------------------------------------------------------- Rights catalogue

fn catalog_tab(st: AppState, data: AdminData) -> impl IntoView {
    let items = RwSignal::new(None::<Vec<CatalogItem>>);
    let conflicts = RwSignal::new(Vec::<ConflictView>::new());
    let version = RwSignal::new(0u32);
    let editing = RwSignal::new(None::<i64>);
    // Collapsed target systems.
    let shut = RwSignal::new(Vec::<&'static str>::new());
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            match api::get::<Vec<CatalogItem>>("/api/catalog").await {
                Ok(list) => {
                    items.try_set(Some(list));
                }
                Err(err) => st.handle(err),
            }
            if let Ok(list) = api::get::<Vec<ConflictView>>("/api/conflicts").await {
                conflicts.try_set(list);
            }
        });
    });
    let refresh = move || version.update(|v| *v += 1);
    let accounts: Vec<(i64, String)> =
        data.accounts.iter().filter(|a| a.active).map(|a| (a.id, a.display_name.clone())).collect();
    let groups: Vec<(i64, String)> = data.groups.iter().map(|g| (g.id, g.name.clone())).collect();
    let table_accounts = accounts.clone();
    let table_groups = groups.clone();
    // Standard package: button, hint in the empty catalogue and link from the setup (...?standard=1).
    let std_open = RwSignal::new(st.param("standard").as_deref() == Some("1"));
    let std_groups = groups.clone();
    Effect::new(move |_| {
        if !std_open.get() {
            st.set_param("standard", "", "");
        }
    });
    let a_pick = RwSignal::new(String::new());
    let b_pick = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let add_conflict = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (Ok(a_id), Ok(b_id)) = (a_pick.get_untracked().parse::<i64>(), b_pick.get_untracked().parse::<i64>())
        else {
            st.fail("Bitte zwei Rechte wählen.");
            return;
        };
        let body = ConflictInput { a_id, b_id, reason: reason.get_untracked() };
        run(st, refresh, "Regel zur Funktionstrennung angelegt.", async move {
            let result = api::post_unit("/api/admin/conflicts", &st.csrf(), &body).await;
            if result.is_ok() {
                reason.set(String::new());
            }
            result
        });
    };
    view! {
        <p class="banner info"><Icon name="clipboard"/>{t("Der Katalog beschreibt jedes vergebbare Recht: Zielsystem, Risiko, Owner und auf Wunsch eine Höchstdauer. Hohes Risiko braucht zwei Freigaben. Stillgelegte Einträge werden nicht mehr neu vergeben.")}</p>
        <div class="list-tools adm-filter">
            <span class="btns">
                <button class="btn sm" on:click=move |_| shut.set(Vec::new())>{t("Alle aufklappen")}</button>
                <button class="btn sm" on:click=move |_| shut.set(System::ALL.iter().map(|s| s.slug()).collect())>{t("Alle zuklappen")}</button>
                <button id="catalog-standard" class="btn sm" on:click=move |_| std_open.set(true)><Icon name="clipboard"/>{t("Standardpaket")}</button>
            </span>
            <ExportMenu list="Rechtekatalog" table=move |_| {
            let mut out = Table::new(&[t("Titel"), t("Art"), t("Abschnitt"), t("System"), t("Stufe"), t("Risiko"), t("Technisch"), t("Ziel"), t("Owner"), t("Höchstdauer (Tage)"), t("Privilegiert"), t("Kosten je Monat"), t("Aktiv"), t("Beschreibung")]);
            for c in items.get().unwrap_or_default() {
                out.row(vec![
                    c.title, t(c.kind.label()).into(), c.section, t(c.system.label()).into(), c.level, t(c.risk.label()).into(), c.tech, c.target, c.owner_name, c.max_days.map(|d| d.to_string()).unwrap_or_default(),
                    if c.privileged { t("ja").into() } else { String::new() }, c.monthly_cost.map(money_input).unwrap_or_default(), if c.active { t("ja").into() } else { t("nein").into() }, c.description,
                ]);
            }
            out
        }/></div>
        <crate::standard::StandardDialog open=std_open version=version groups=std_groups focus="catalog"/>
        {move || items.get().is_some_and(|l| l.is_empty()).then(|| view! {
            <p class="banner info std-empty"><Icon name="key"/>
                <span>{t("Noch keine Rechte. Übernimm Microsoft-Lizenzen, Portale und mehr aus dem Standardpaket.")}</span>
                <button class="btn sm" on:click=move |_| std_open.set(true)>{t("Standardpaket öffnen")}</button>
            </p>
        })}
        {move || match items.get() {
            None => loading(),
            Some(list) => {
                let accounts = table_accounts.clone();
                let groups = table_groups.clone();
                // One expandable section per target system, in the order of the model.
                System::ALL.into_iter().filter_map(|system| {
                    let entries: Vec<CatalogItem> = list.iter().filter(|c| c.system == system).cloned().collect();
                    if entries.is_empty() {
                        return None;
                    }
                    let slug = system.slug();
                    let high = entries.iter().filter(|c| c.risk == Risk::High).count();
                    let stopped = entries.iter().filter(|c| !c.active).count();
                    let accounts = accounts.clone();
                    let groups = groups.clone();
                    let open = move || !shut.with(|s| s.contains(&slug));
                    let mut stats = vec![if entries.len() == 1 { t("1 Recht").to_string() } else { tf!("{} Rechte", entries.len()) }];
                    if high > 0 {
                        stats.push(tf!("{} mit hohem Risiko", high));
                    }
                    if stopped > 0 {
                        stats.push(tf!("{} stillgelegt", stopped));
                    }
                    let label = t(system.label());
                    Some(view! {
                        <section class=move || if open() { "acc open cat-sys" } else { "acc cat-sys" }>
                            <div class="acc-h">
                                <button class="acc-toggle" aria-expanded=move || open().to_string()
                                    aria-label=move || if open() { tf!("{} zuklappen", label) } else { tf!("{} aufklappen", label) }
                                    on:click=move |_| shut.update(|s| if let Some(at) = s.iter().position(|x| *x == slug) { s.remove(at); } else { s.push(slug); })>
                                    <span class="acc-chev"><Icon name="chevron"/></span>
                                    <span class="sys-mark">{label.chars().next().unwrap_or('?').to_string()}</span>
                                    <b>{label}</b>
                                    <span class="acc-stats">{stats.join(", ")}</span>
                                </button>
                            </div>
                            {move || open().then(|| {
                                let accounts = accounts.clone();
                                let groups = groups.clone();
                                view! {
                                    <div class="adm-box"><div class="adm-table flat right-table">
                                        <div class="adm-row right-row adm-head">
                                            <span>{t("Recht")}</span><span>{t("System")}</span><span>{t("Risiko")}</span><span>{t("Owner")}</span><span>{t("Aktionen")}</span>
                                        </div>
                                        {entries.clone().into_iter().map(|item| {
                                            let id = item.id;
                                            let stored = StoredValue::new(item.clone());
                                            let accounts = accounts.clone();
                                            let groups = groups.clone();
                                            view! {
                                                <div class={if item.active { "adm-row right-row" } else { "adm-row right-row off" }}>
                                                    <span class="adm-name">
                                                        <b>{item.title.clone()}</b>
                                                        <small class="mono">{format!("{}, {}", item.section, item.tech)}</small>
                                                        <span class="adm-tags">
                                                            <span class="tag neutral kind-tag"><Icon name={item.kind.icon()}/>{t(item.kind.label())}</span>
                                                            {(!item.target.is_empty()).then(|| view! { <span class="tag info mono" title={t("Technisches Ziel für die Anbindung")}>{tf!("Ziel: {}", item.target)}</span> })}
                                                            {(!item.fulfil_group_name.is_empty()).then(|| view! { <span class="tag neutral">{tf!("setzt um: {}", item.fulfil_group_name)}</span> })}
                                                            {item.max_days.map(|d| view! { <span class="tag info">{tf!("höchstens {} Tage", d)}</span> })}
                                                            {item.monthly_cost.map(|c| view! { <span class="tag neutral">{tf!("{} €/Monat", money_input(c))}</span> })}
                                                            {item.privileged.then(|| view! { <span class="tag warn">{tf!("privilegiert, höchstens {} Std.", item.max_hours.unwrap_or(8))}</span> })}
                                                            {(!item.chain.is_empty()).then(|| view! { <span class="tag neutral">{tf!("Freigabe: {}", item.chain.iter().map(|s| t(s.label())).collect::<Vec<_>>().join(" → "))}</span> })}
                                                            {(!item.active).then(|| view! { <span class="tag neutral">{t("stillgelegt")}</span> })}
                                                        </span>
                                                    </span>
                                                    <span>{t(item.system.label())}</span>
                                                    <span><span class={tag_class(item.risk.tone())}>{t(item.risk.label())}</span></span>
                                                    <span class="muted"><small class="cell-l">{t("Owner")}</small>{if item.owner_name.is_empty() { "–".to_string() } else { item.owner_name.clone() }}</span>
                                                    <span class="btns">
                                                        <button class="btn sm" on:click=move |_| editing.update(|e| *e = if *e == Some(id) { None } else { Some(id) })>{t("Bearbeiten")}</button>
                                                    </span>
                                                    {move || (editing.get() == Some(id)).then(|| catalog_form(st, Some(stored.get_value()), accounts.clone(), groups.clone(), editing, refresh))}
                                                </div>
                                            }
                                        }).collect_view()}
                                    </div></div>
                                }
                            })}
                        </section>
                    })
                }).collect_view().into_any()
            }
        }}
        {catalog_form(st, None, accounts.clone(), groups.clone(), editing, refresh)}
        <section class="card-box">
            <h3>{t("Funktionstrennung")}</h3>
            <p class="muted">{t("Paare von Rechten, die niemand zugleich haben soll. Anträge zeigen den Konflikt; umgesetzt wird nur als bewusste, protokollierte Ausnahme.")}</p>
            <div class="chips">
                {move || conflicts.get().into_iter().map(|c| {
                    let id = c.id;
                    view! {
                        <span class="chip member">
                            {format!("{} ✕ {}", c.a_title, c.b_title)}<small class="muted">{c.reason.clone()}</small>
                            <button class="chip-x" aria-label={t("Regel entfernen")} on:click=move |_| run(st, refresh, "Regel entfernt.", async move {
                                api::delete_unit(&format!("/api/admin/conflicts/{id}"), &st.csrf()).await
                            })><Icon name="x"/></button>
                        </span>
                    }
                }).collect_view()}
            </div>
            <form class="grant-form" on:submit=add_conflict>
                {[a_pick, b_pick].into_iter().map(|pick| view! {
                    <select aria-label={t("Recht")} on:change=move |ev| pick.set(event_target_value(&ev)) prop:value=move || pick.get()>
                        <option value="">{t("Recht …")}</option>
                        {move || items.get().unwrap_or_default().into_iter().map(|c| view! { <option value={c.id.to_string()}>{c.title}</option> }).collect_view()}
                    </select>
                }).collect_view()}
                <input class="note-input wide" required minlength="3" maxlength="300" placeholder={t("Begründung")} aria-label={t("Begründung")}
                    prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))/>
                <button class="btn sm pri" type="submit">{t("Regel anlegen")}</button>
            </form>
        </section>
    }
}

/// Amount for display and input: 12,50
pub fn money_input(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
}

fn catalog_form(
    st: AppState,
    item: Option<CatalogItem>,
    accounts: Vec<(i64, String)>,
    groups: Vec<(i64, String)>,
    editing: RwSignal<Option<i64>>,
    refresh: impl Fn() + Send + Sync + Copy + 'static,
) -> impl IntoView {
    let id = item.as_ref().map(|i| i.id);
    let get = |f: fn(&CatalogItem) -> String| RwSignal::new(item.as_ref().map(f).unwrap_or_default());
    let title = get(|i| i.title.clone());
    let section = get(|i| i.section.clone());
    let name = get(|i| i.name.clone());
    let tech = get(|i| i.tech.clone());
    let level = get(|i| i.level.clone());
    let description = get(|i| i.description.clone());
    let system = RwSignal::new(item.as_ref().map(|i| i.system.slug()).unwrap_or("ad").to_string());
    let risk = RwSignal::new(item.as_ref().map(|i| i.risk.slug()).unwrap_or("low").to_string());
    let owner = RwSignal::new(item.as_ref().and_then(|i| i.owner_id).map(|v| v.to_string()).unwrap_or_default());
    let max_days = RwSignal::new(item.as_ref().and_then(|i| i.max_days).map(|v| v.to_string()).unwrap_or_default());
    let active = RwSignal::new(item.as_ref().map(|i| i.active).unwrap_or(true));
    let privileged = RwSignal::new(item.as_ref().map(|i| i.privileged).unwrap_or(false));
    let max_hours =
        RwSignal::new(item.as_ref().and_then(|i| i.max_hours).map(|v| v.to_string()).unwrap_or_else(|| "8".into()));
    let chain = RwSignal::new(item.as_ref().map(|i| i.chain.clone()).unwrap_or_default());
    let target = get(|i| i.target.clone());
    let fulfil =
        RwSignal::new(item.as_ref().and_then(|i| i.fulfil_group_id).map(|v| v.to_string()).unwrap_or_default());
    let cost = RwSignal::new(item.as_ref().and_then(|i| i.monthly_cost).map(money_input).unwrap_or_default());
    // Type: suggested for new entries from target system, title and costs, until someone chooses by hand.
    let kind_manual = RwSignal::new(item.is_some());
    let kind = RwSignal::new(item.as_ref().map(|i| i.kind.slug()).unwrap_or("app").to_string());
    let kind_now = move || {
        if kind_manual.get() {
            kind.get()
        } else {
            RightKind::suggest(System::parse(&system.get()), &title.get(), !cost.get().trim().is_empty())
                .slug()
                .to_string()
        }
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let cost_text = cost.get_untracked().replace(['€', ' '], "").replace('.', "").replace(',', ".");
        let monthly_cost = if cost_text.is_empty() {
            None
        } else {
            match cost_text.parse::<f64>() {
                Ok(c) => Some(c),
                Err(_) => {
                    st.fail("Die Kosten sind ein Betrag in Euro, z. B. 12,50.");
                    return;
                }
            }
        };
        let days = max_days.get_untracked();
        let max_days = if days.trim().is_empty() {
            None
        } else {
            match days.trim().parse::<i32>() {
                Ok(d) => Some(d),
                Err(_) => {
                    st.fail("Die Höchstdauer ist eine Zahl von Tagen.");
                    return;
                }
            }
        };
        let body = CatalogInput {
            title: title.get_untracked(),
            section: section.get_untracked(),
            system: System::parse(&system.get_untracked()),
            name: name.get_untracked(),
            tech: tech.get_untracked(),
            level: level.get_untracked(),
            risk: Risk::parse(&risk.get_untracked()),
            description: description.get_untracked(),
            owner_id: owner.get_untracked().parse().ok(),
            max_days,
            active: active.get_untracked(),
            privileged: privileged.get_untracked(),
            max_hours: if privileged.get_untracked() { max_hours.get_untracked().trim().parse().ok() } else { None },
            chain: chain.get_untracked(),
            target: target.get_untracked(),
            fulfil_group_id: fulfil.get_untracked().parse().ok(),
            monthly_cost,
            kind: Some(RightKind::parse(&kind_now())),
        };
        run(st, refresh, if id.is_some() { t("Gespeichert.") } else { t("Eintrag angelegt.") }, async move {
            let result = match id {
                Some(id) => api::patch_unit(&format!("/api/admin/catalog/{id}"), &st.csrf(), &body).await,
                None => api::post_unit("/api/admin/catalog", &st.csrf(), &body).await,
            };
            if result.is_ok() {
                editing.set(None);
                if id.is_none() {
                    title.set(String::new());
                    name.set(String::new());
                    tech.set(String::new());
                    kind_manual.set(false);
                }
            }
            result
        });
    };
    let input = |label: &'static str, value: RwSignal<String>, max: &'static str| {
        view! {
            <label class="field"><span>{t(label)}</span>
                <input maxlength=max prop:value=move || value.get() on:input=move |ev| value.set(event_target_value(&ev))/>
            </label>
        }
    };
    view! {
        <form class={if id.is_some() { "card-box form cat-edit" } else { "card-box form" }} on:submit=submit>
            <h3>{if id.is_some() { t("Eintrag bearbeiten") } else { t("Neuer Eintrag") }}</h3>
            <div class="form-grid three">
                {input("Titel", title, "120")}
                {input("Abschnitt (z. B. Ordner)", section, "60")}
                {input("Kurzname", name, "120")}
                {input("Technisch (Gruppe, Pfad)", tech, "200")}
                {input("Stufe (z. B. Lesen)", level, "40")}
                <label class="field"><span>{t("Zielsystem")}</span>
                    <select id="cat-system" on:change=move |ev| system.set(event_target_value(&ev)) prop:value=move || system.get()>
                        {System::ALL.into_iter().map(|s| view! { <option value={s.slug()}>{t(s.label())}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{move || if kind_manual.get() { t("Art") } else { t("Art (vorgeschlagen)") }}</span>
                    <select id="cat-kind" on:change=move |ev| { kind.set(event_target_value(&ev)); kind_manual.set(true); } prop:value=kind_now>
                        {RightKind::ALL.into_iter().map(|k| view! { <option value={k.slug()}>{t(k.label())}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Risiko")}</span>
                    <select on:change=move |ev| risk.set(event_target_value(&ev)) prop:value=move || risk.get()>
                        {Risk::ALL.into_iter().map(|r| view! { <option value={r.slug()}>{t(r.label())}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Owner")}</span>
                    <select on:change=move |ev| owner.set(event_target_value(&ev)) prop:value=move || owner.get()>
                        <option value="">{t("– ohne –")}</option>
                        {accounts.into_iter().map(|(id, name)| view! { <option value={id.to_string()}>{name}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field"><span>{t("Höchstdauer in Tagen (leer = unbegrenzt)")}</span>
                    <input type="number" min="1" max="3650" prop:value=move || max_days.get() on:input=move |ev| max_days.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Kosten je Monat in € (z. B. Lizenz, leer = keine)")}</span>
                    <input id="cat-cost" inputmode="decimal" maxlength="12" placeholder="z. B. 12,50" prop:value=move || cost.get() on:input=move |ev| cost.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{move || match system.get().as_str() {
                    "exchange" => t("Ziel für den Agenten (postfach@domain:SendAs)"),
                    "files" => t("Ziel für den Agenten (AD-Gruppe des Ordners)"),
                    "manual" => t("Ziel für den Agenten (bei Handarbeit leer)"),
                    _ => t("Ziel für den Agenten (Gruppe)"),
                }}</span>
                    <input id="cat-target" maxlength="256" prop:value=move || target.get() on:input=move |ev| target.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Umsetzende (leer = wie Zielsystem)")}</span>
                    <select id="cat-fulfil" on:change=move |ev| fulfil.set(event_target_value(&ev)) prop:value=move || fulfil.get()>
                        <option value="">{t("– wie Zielsystem –")}</option>
                        {groups.into_iter().map(|(id, name)| view! { <option value={id.to_string()}>{name}</option> }).collect_view()}
                    </select>
                </label>
                <label class="field full"><span>{t("Beschreibung")}</span>
                    <input maxlength="500" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))/>
                </label>
                <label class="check"><input type="checkbox" prop:checked=move || active.get() on:change=move |ev| active.set(event_target_checked(&ev))/>{t("aktiv (wird vergeben)")}</label>
                <label class="check"><input id="cat-privileged" type="checkbox" prop:checked=move || privileged.get() on:change=move |ev| privileged.set(event_target_checked(&ev))/>{t("privilegiert: nur stundenweise")}</label>
                {move || privileged.get().then(|| view! {
                    <label class="field"><span>{t("höchstens Stunden (1–72)")}</span>
                        <input id="cat-hours" type="number" min="1" max="72" prop:value=move || max_hours.get() on:input=move |ev| max_hours.set(event_target_value(&ev))/>
                    </label>
                })}
                {chain_picker(chain)}
            </div>
            <div class="btns">
                <button class="btn pri" type="submit">{if id.is_some() { t("Speichern") } else { t("Anlegen") }}</button>
                {id.is_some().then(|| view! { <button class="btn" type="button" on:click=move |_| editing.set(None)>{t("Abbrechen")}</button> })}
            </div>
        </form>
    }
}
