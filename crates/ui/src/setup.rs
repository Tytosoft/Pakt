//! Commissioning: wizard on first start, progress on the dashboard, self-check before
//! go-live and removing sample data (Administration → Setup).

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    DEMO_CONFIRM, DemoInfo, DemoRemoveInput, DemoResult, DismissInput, LanguageInput, LoginResponse, Me,
    SelfCheckReport, SettingsPage, SetupInfo, SetupInput, SetupProgress, SetupStep,
};

use crate::account::PasskeyBox;
use crate::api;
use crate::i18n::t;
use crate::pages::loading;
use crate::settings::{SettingsForm, load_settings};
use crate::state::{AdminTab, Page, use_app};
use crate::widgets::{Icon, PaktMark};

const STEPS: usize = 5;

/// Before login: there is no account yet.
#[component]
pub fn SetupPage() -> impl IntoView {
    let st = use_app();
    let step = RwSignal::new(0usize);
    let labels = [t("Firma und Konto"), t("Zweiter Faktor"), t("Mailserver"), t("Microsoft"), t("Fertig")];
    view! {
        <div class="setup">
            <div class="auth-brand"><span class="auth-mark"><PaktMark/></span><span>{t("Pakt")}</span></div>
            <ol class="setup-steps" aria-label={t("Schritte")}>
                {labels.into_iter().enumerate().map(|(i, label)| view! {
                    <li class=move || step_class(step.get(), i) aria-current=move || (step.get() == i).then_some("step")>
                        <span class="mono">{i + 1}</span>{label}
                    </li>
                }).collect_view()}
            </ol>
            {move || match step.get() {
                0 => view! { <FirstStep step=step/> }.into_any(),
                1 => view! {
                    <section class="setup-card">
                        <h1>{t("Konto absichern")}</h1>
                        <p class="muted">{t("Richte einen Passkey ein (Windows Hello, Fingerabdruck oder Sicherheitsschlüssel). Alternativ geht später die Authenticator-App unter Mein Konto.")}</p>
                        <PasskeyBox/>
                        {nav(step)}
                    </section>
                }.into_any(),
                2 => view! { <SettingsStep key="mail" step=step/> }.into_any(),
                3 => view! { <SettingsStep key="microsoft" step=step/> }.into_any(),
                _ => view! {
                    <section class="setup-card">
                        <h1>{t("Pakt ist bereit")}</h1>
                        <p class="muted">{t("Auf der Übersicht steht, was noch fehlt: zweiter Administrator, Agent im Firmennetz, Personen und Rechte. Vor dem Go-live hilft die Selbstprüfung unter Verwaltung → Einrichtung.")}</p>
                        <div class="btns">
                            <button id="setup-finish" class="btn pri" on:click=move |_| st.load_me()>{t("Zur Übersicht")}</button>
                        </div>
                    </section>
                }.into_any(),
            }}
            <p class="auth-foot">
                <button type="button" class="linkbtn" on:click=move |_| { crate::i18n::adopt(if crate::i18n::is_english() { "de" } else { "en" }); }>
                    {if crate::i18n::is_english() { "Deutsch" } else { "English" }}
                </button>
            </p>
        </div>
    }
}

fn nav(step: RwSignal<usize>) -> impl IntoView {
    view! {
        <div class="btns setup-nav">
            <button class="btn pri setup-next" on:click=move |_| step.update(|s| *s = (*s + 1).min(STEPS - 1))>{t("Weiter")}</button>
            <button class="linkbtn" on:click=move |_| step.update(|s| *s = (*s + 1).min(STEPS - 1))>{t("Später einrichten")}</button>
        </div>
    }
}

#[component]
fn FirstStep(step: RwSignal<usize>) -> impl IntoView {
    let st = use_app();
    let info = RwSignal::new(SetupInfo::default());
    let code = RwSignal::new(String::new());
    let company = RwSignal::new(String::new());
    let display = RwSignal::new(String::new());
    let username = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let repeat = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    spawn_local(async move {
        if let Ok(value) = api::get::<SetupInfo>("/api/setup").await {
            info.try_set(value);
        }
    });
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if password.get_untracked() != repeat.get_untracked() {
            error.set(Some(t("Die Passwörter stimmen nicht überein.").into()));
            return;
        }
        busy.set(true);
        error.set(None);
        let body = SetupInput {
            code: code.get_untracked(),
            company: company.get_untracked(),
            username: username.get_untracked(),
            display_name: display.get_untracked(),
            email: email.get_untracked(),
            password: password.get_untracked(),
            language: crate::i18n::lang().to_string(),
        };
        spawn_local(async move {
            match api::post::<_, LoginResponse>("/api/setup", "", &body).await {
                Ok(reply) => {
                    st.csrf.set(reply.csrf);
                    // Load the account without leaving the wizard.
                    if let Ok(me) = api::get::<Me>("/api/me").await {
                        st.csrf.set(me.csrf.clone());
                        st.me.set(Some(me));
                    }
                    // The wizard's language also applies to the account.
                    if crate::i18n::is_english() {
                        let _ =
                            api::post_unit("/api/me/language", &st.csrf(), &LanguageInput { language: "en".into() })
                                .await;
                    }
                    step.set(1);
                }
                Err(err) => error.set(Some(err.message())),
            }
            busy.try_set(false);
        });
    };
    let text = |label: &'static str,
                id: &'static str,
                kind: &'static str,
                auto: &'static str,
                signal: RwSignal<String>,
                required: bool| {
        view! {
            <label class="field"><span>{label}</span>
                <input id=id type=kind autocomplete=auto required=required maxlength="200" prop:value=move || signal.get() on:input=move |ev| signal.set(event_target_value(&ev))/>
            </label>
        }
    };
    view! {
        <section class="setup-card">
            <h1>{t("Willkommen bei Pakt")}</h1>
            <p class="muted">{t("Noch gibt es kein Konto. Der Einrichtungscode steht im Log des Dienstes und in der Datei setup-code.txt im Datenordner; so richtet nur ein, wer Zugriff auf den Server hat.")}</p>
            {move || {
                let i = info.get();
                (i.open && !i.address_ok).then(|| view! { <p class="banner warn"><Icon name="alert"/>{tf!("Eingerichtet ist die Adresse {}. Bitte Pakt darüber öffnen, sonst funktionieren Passkeys, Links in E-Mails und Microsoft nicht (PAKT_BASE_URL).", i.base_url)}</p> })
            }}
            {move || {
                let i = info.get();
                (i.open && !i.https).then(|| view! { <p class="banner warn"><Icon name="lock"/>{t("Die Verbindung ist nicht verschlüsselt. Für den Echtbetrieb bitte HTTPS einrichten (deploy/compose.yaml mit Caddy).")}</p> })
            }}
            <form class="form" on:submit=submit>
                <div class="form-grid">
                    {text(t("Einrichtungscode"), "setup-code", "text", "off", code, true)}
                    {text(t("Firma"), "setup-company", "text", "organization", company, true)}
                    {text(t("Dein Name"), "setup-name", "text", "name", display, true)}
                    {text(t("E-Mail (für Benachrichtigungen)"), "setup-email", "email", "email", email, false)}
                    {text(t("Benutzername"), "setup-user", "text", "username", username, true)}
                    <span></span>
                    {text(t("Passwort (mindestens 12 Zeichen)"), "setup-password", "password", "new-password", password, true)}
                    {text(t("Passwort wiederholen"), "setup-repeat", "password", "new-password", repeat, true)}
                </div>
                {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                <div class="btns"><button id="setup-start" class="btn pri" type="submit" disabled=move || busy.get()>{t("Konto anlegen und weiter")}</button></div>
            </form>
        </section>
    }
}

#[component]
fn SettingsStep(key: &'static str, step: RwSignal<usize>) -> impl IntoView {
    let data = RwSignal::new(None::<SettingsPage>);
    let version = RwSignal::new(0u32);
    load_settings(version, data);
    view! {
        <section class="setup-card">
            <h1>{if key == "mail" { t("E-Mails verschicken") } else { t("Anmeldung mit Microsoft (freiwillig)") }}</h1>
            {move || match data.get() {
                None => loading(),
                Some(page) => page.sections.into_iter().find(|s| s.key == key).map(|s| view! {
                    <SettingsForm section=s locked=page.locked test_to=page.test_to.clone() redirect_uri=page.redirect_uri.clone() done=move |_| step.update(|s| *s += 1)/>
                }).into_any(),
            }}
            <div class="btns setup-nav"><button class="linkbtn" on:click=move |_| step.update(|s| *s = (*s + 1).min(STEPS - 1))>{t("Später einrichten")}</button></div>
        </section>
    }
}

// ---------------------------------------------------------------- Progress

fn load_progress(version: RwSignal<u32>, data: RwSignal<Option<SetupProgress>>) {
    let st = use_app();
    Effect::new(move |_| {
        version.get();
        st.revision.get();
        if !st.is_admin() {
            return;
        }
        spawn_local(async move {
            if let Ok(value) = api::get::<SetupProgress>("/api/admin/setup").await {
                data.try_set(Some(value));
            }
        });
    });
}

/// Opens a step's link; `page?key=value` additionally sets a value in the address
/// (e.g. `verwaltung-katalog?standard=1` opens the standard package dialog).
fn go(st: crate::state::AppState, link: &str) {
    let (slug, param) = link.split_once('?').map_or((link, None), |(s, p)| (s, p.split_once('=')));
    if let Some(page) = Page::from_slug(slug) {
        st.go(page);
        if let Some((key, value)) = param {
            st.set_param(key, value, "");
        }
    }
}

/// Steps that protect the installation, with a short name; as long as one is open, the dashboard names it.
fn protects(step: &SetupStep) -> Option<&'static str> {
    Some(match step.key.as_str() {
        "mfa" => "Zwei-Faktor",
        "second" => "Zweiter Admin",
        "https" => "HTTPS",
        "backup" => "Datensicherung",
        _ => return None,
    })
}

/// The first setup is over: there is a company with people and rights, own ones or the sample data. From then on the
/// card is only a slim bar.
fn settled(steps: &[SetupStep]) -> bool {
    let sample = steps.iter().any(|s| s.key == "demo");
    sample || ["company", "persons", "catalog"].iter().all(|key| steps.iter().any(|s| s.key == *key && s.done))
}

/// Card 'Setup at ... %' on the dashboard, only for administrators and until it is done or hidden.
#[component]
pub fn SetupCard() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<SetupProgress>);
    let version = RwSignal::new(0u32);
    load_progress(version, data);
    let unfolded = RwSignal::new(false);
    let dismiss = move |_| {
        spawn_local(async move {
            match api::post_unit("/api/admin/setup", &st.csrf(), &DismissInput { dismissed: true }).await {
                Ok(()) => {
                    st.notify("Ausgeblendet. Der Stand bleibt unter Verwaltung → Einrichtung.");
                    version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    };
    move || {
        data.get().filter(|p| !p.dismissed && p.percent < 100).map(|p| {
            let open: Vec<_> = p.steps.iter().filter(|s| !s.done && !s.optional).cloned().collect();
            let slim = settled(&p.steps);
            let urgent: Vec<_> = open.iter().filter(|_| slim).filter_map(|s| Some((protects(s)?, s.clone()))).collect();
            let count = open.len();
            // Before the first setup is over three steps are enough to begin with.
            let open: Vec<_> = open.into_iter().take(if slim { usize::MAX } else { 3 }).collect();
            view! {
                <section id="setup-card" class=if slim { "setup-progress slim" } else { "setup-progress" } aria-label={t("Einrichtung")}>
                    <div class="setup-percent">
                        <b>{tf!("Einrichtung zu {} %", p.percent)}</b>
                        <progress class="bar" max="100" value=p.percent.to_string() aria-label={t("Fortschritt der Einrichtung")}></progress>
                    </div>
                    {slim.then(|| view! {
                        <span class="setup-urgent">
                            {urgent.into_iter().map(|(short, s)| {
                                let link = s.link.clone();
                                view! { <button class="tag warn setup-sec" title=tf!("{}: {}", crate::i18n::tr(&s.title), crate::i18n::tr(&s.detail)) on:click=move |_| go(st, &link)><span class="sr">{t("Sicherheit, noch offen: ")}</span>{t(short)}</button> }
                            }).collect_view()}
                        </span>
                    })}
                    <ul id="setup-open" hidden=move || slim && !unfolded.get()>
                        {open.into_iter().map(|s| {
                            let link = s.link.clone();
                            view! { <li><button class="linkbtn" on:click=move |_| go(st, &link)>{crate::i18n::tr(&s.title)}</button><small class="muted">{crate::i18n::tr(&s.detail)}</small></li> }
                        }).collect_view()}
                        {slim.then(|| view! { <li><button class="btn sm" on:click=move |_| st.go(Page::Admin(AdminTab::Setup))>{t("Alle Schritte")}</button></li> })}
                    </ul>
                    <span class="btns">
                        {if slim {
                            view! {
                                <button id="setup-more" class="btn sm" aria-expanded=move || unfolded.get().to_string() aria-controls="setup-open" on:click=move |_| unfolded.update(|u| *u = !*u)>
                                    {if count == 1 { t("1 offener Schritt").to_string() } else { tf!("{} offene Schritte", count) }}
                                    {move || view! { <Icon name=if unfolded.get() { "down" } else { "chevron" }/> }}
                                </button>
                            }.into_any()
                        } else {
                            view! { <button class="btn sm" on:click=move |_| st.go(Page::Admin(AdminTab::Setup))>{t("Alle Schritte")}</button> }.into_any()
                        }}
                        <button class="icon-btn" aria-label={t("Einrichtung ausblenden")} on:click=dismiss><Icon name="x"/></button>
                    </span>
                </section>
            }
        })
    }
}

// ---------------------------------------------------------------- Administration → Setup

#[component]
pub fn SetupTab() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<SetupProgress>);
    let version = RwSignal::new(0u32);
    load_progress(version, data);
    let show_again = move |_| {
        spawn_local(async move {
            match api::post_unit("/api/admin/setup", &st.csrf(), &DismissInput { dismissed: false }).await {
                Ok(()) => version.update(|v| *v += 1),
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        {move || match data.get() {
            None => loading(),
            Some(p) => view! {
                <section id="setup-steps" class="card-box">
                    <div class="row-head">
                        <h3>{tf!("Einrichtung zu {} %", p.percent)}</h3>
                        <progress class="bar" max="100" value=p.percent.to_string() aria-label={t("Fortschritt der Einrichtung")}></progress>
                    </div>
                    <div class="list">
                        {p.steps.into_iter().map(|s| {
                            let link = s.link.clone();
                            let state = match (s.done, s.optional) {
                                (true, _) => ("tag ok", t("erledigt")),
                                (false, true) => ("tag neutral", t("freiwillig")),
                                (false, false) => ("tag warn", t("offen")),
                            };
                            view! {
                                <div class="list-row">
                                    <span><b>{crate::i18n::tr(&s.title)}</b></span>
                                    <span class="muted">{crate::i18n::tr(&s.detail)}</span>
                                    <span class=state.0>{state.1}</span>
                                    <button class="btn sm" on:click=move |_| go(st, &link)>{t("Öffnen")}</button>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                    {p.dismissed.then(|| view! { <p class="muted small-text">{t("Auf der Übersicht ausgeblendet. ")}<button class="linkbtn small" on:click=show_again>{t("Wieder einblenden")}</button></p> })}
                </section>
            }.into_any(),
        }}
        <SelfCheckCard/>
        <DemoCard refresh=version/>
    }
}

#[component]
fn SelfCheckCard() -> impl IntoView {
    let st = use_app();
    let report = RwSignal::new(None::<SelfCheckReport>);
    let busy = RwSignal::new(false);
    let run = move |_| {
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, SelfCheckReport>("/api/admin/selfcheck", &st.csrf(), &()).await {
                Ok(r) => {
                    report.try_set(Some(r));
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    view! {
        <section id="selfcheck" class="card-box">
            <div class="row-head">
                <h3>{t("Selbstprüfung vor dem Go-live")}</h3>
                <button id="selfcheck-run" class="btn sm pri" disabled=move || busy.get() on:click=run><Icon name="sync"/>{move || if busy.get() { t("Prüfe …") } else { t("Jetzt prüfen") }}</button>
            </div>
            <p class="muted">{t("Uhrzeit, DNS und Zertifikat, Mail, Ticketsystem und Microsoft, Rechte der Datenbankrollen, Sicherung und Wiederherstellung, Konten mit Startpasswort. Auf dem Server geht dasselbe mit „server selbstpruefung“.")}</p>
            <div aria-live="polite">
            {move || report.get().map(|r| {
                let (class, text) = match r.status.as_str() {
                    "fail" => ("banner bad", t("Noch nicht bereit: Mindestens eine Prüfung schlägt fehl.")),
                    "warn" => ("banner warn", t("Fast bereit: Bitte die Hinweise durchgehen.")),
                    _ => ("banner ok", t("Bereit für den Echtbetrieb.")),
                };
                let mut group = String::new();
                view! {
                    <p class=class><Icon name={if r.status == "ok" { "check" } else { "alert" }}/>{text}" "{tf!("Geprüft {}.", r.at)}</p>
                    <div class="list health">
                        {r.checks.into_iter().map(|c| {
                            let head = (group != c.group).then(|| { group = c.group.clone(); crate::i18n::tr(&c.group) });
                            let (tone, label) = match c.state.as_str() { "fail" => ("tag bad", t("Fehler")), "warn" => ("tag warn", t("Hinweis")), _ => ("tag ok", "ok") };
                            view! {
                                {head.map(|h| view! { <h4 class="check-group">{h}</h4> })}
                                <div class="list-row">
                                    <span><b>{crate::i18n::tr(&c.name)}</b></span>
                                    <span class="muted">{crate::i18n::tr(&c.detail)}{(!c.hint.is_empty()).then(|| view! { <small>{crate::i18n::tr(&c.hint)}</small> })}</span>
                                    <span></span>
                                    <span class=tone>{label}</span>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }
            })}
            </div>
        </section>
    }
}

#[component]
fn DemoCard(refresh: RwSignal<u32>) -> impl IntoView {
    let st = use_app();
    let info = RwSignal::new(None::<DemoInfo>);
    let version = RwSignal::new(0u32);
    let confirm = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let result = RwSignal::new(None::<DemoResult>);
    Effect::new(move |_| {
        version.get();
        spawn_local(async move {
            if let Ok(value) = api::get::<DemoInfo>("/api/admin/demo").await {
                info.try_set(Some(value));
            }
        });
    });
    let remove = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let body = DemoRemoveInput { confirm: confirm.get_untracked() };
        spawn_local(async move {
            match api::post::<_, DemoResult>("/api/admin/demo", &st.csrf(), &body).await {
                Ok(r) => {
                    st.notify("Beispieldaten entfernt.");
                    confirm.try_set(String::new());
                    result.try_set(Some(r));
                    version.update(|v| *v += 1);
                    refresh.update(|v| *v += 1);
                    st.reload();
                    st.refresh_me();
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    view! {
        {move || {
            let present = info.get().is_some_and(|i| i.present);
            (present || result.with(|r| r.is_some())).then(|| view! {
                <section id="demo-card" class="card-box">
                    <h3>{t("Beispieldaten")}</h3>
                    {move || result.get().map(|r| view! {
                        <p class="banner ok"><Icon name="check"/>{tf!("Entfernt: {}.", r.removed.iter().map(|l| format!("{}: {}", crate::i18n::tr(&l.label), l.count)).collect::<Vec<_>>().join(", "))}</p>
                        {(!r.kept.is_empty()).then(|| view! { <p class="banner warn"><Icon name="alert"/>{tf!("Bleibt, weil echte Daten daran hängen: {}.", r.kept.join(", "))}</p> })}
                    })}
                    {move || info.get().filter(|i| i.present).map(|i| view! {
                        <p class="muted">{t("Entfernt alles, was die Beispieldaten angelegt haben, samt Anträgen und Rechten der Beispielpersonen. Echte Daten, das Protokoll und deine Einstellungen bleiben. Vorher am besten eine Datensicherung laufen lassen.")}</p>
                        <div class="chips">{i.counts.iter().map(|c| view! { <span class="chip">{format!("{}: {}", crate::i18n::tr(&c.label), c.count)}</span> }).collect_view()}</div>
                        <form class="grant-form" on:submit=remove>
                            <input id="demo-confirm" class="note-input wide" autocomplete="off" aria-label={t("Zur Bestätigung eintippen")} placeholder=tf!("Zur Bestätigung: {}", DEMO_CONFIRM)
                                prop:value=move || confirm.get() on:input=move |ev| confirm.set(event_target_value(&ev))/>
                            <button id="demo-remove" class="btn sm danger" type="submit" disabled=move || busy.get() || confirm.get().trim() != DEMO_CONFIRM><Icon name="trash"/>{t("Beispieldaten entfernen")}</button>
                        </form>
                    })}
                </section>
            })
        }}
    }
}

fn step_class(now: usize, index: usize) -> &'static str {
    match now.cmp(&index) {
        std::cmp::Ordering::Equal => "on",
        std::cmp::Ordering::Greater => "done",
        std::cmp::Ordering::Less => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(done: &[&str]) -> Vec<SetupStep> {
        ["company", "mfa", "second", "https", "mail", "backup", "agent", "persons", "catalog"]
            .into_iter()
            .map(|key| SetupStep { key: key.into(), done: done.contains(&key), ..Default::default() })
            .collect()
    }

    #[test]
    fn slim_only_after_company_people_and_rights() {
        assert!(!settled(&[]));
        assert!(!settled(&steps(&["company", "persons"])));
        assert!(settled(&steps(&["company", "persons", "catalog"])));
        let sample = SetupStep { key: "demo".into(), ..Default::default() };
        assert!(settled(&[steps(&[]), vec![sample]].concat()));
    }

    #[test]
    fn four_steps_protect_the_installation() {
        let keys: Vec<String> = steps(&[]).into_iter().filter(|s| protects(s).is_some()).map(|s| s.key).collect();
        assert_eq!(keys, ["mfa", "second", "https", "backup"]);
    }
}
