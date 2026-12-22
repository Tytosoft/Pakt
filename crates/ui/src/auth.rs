//! Sign-in: password, second factor and its setup with a QR code.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{
    CodeInput, LoginNext, LoginRequest, LoginResponse, MfaSetupStart, PasskeyOptions, PasswordChange, RecoveryCodes,
    SessionInfo,
};

use crate::i18n::t;
use crate::state::{AppState, Phase, use_app};
use crate::widgets::{Icon, PaktMark};
use crate::{api, webauthn};

/// Sign-in with a passkey: without a session entirely passwordless, otherwise as the second factor.
pub fn passkey_login(st: AppState, busy: RwSignal<bool>, error: RwSignal<Option<String>>) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    error.set(None);
    spawn_local(async move {
        let result = async {
            let options = api::post::<_, PasskeyOptions>("/api/login/passkey/start", &st.csrf(), &())
                .await
                .map_err(|e| e.message())?;
            let assertion = webauthn::sign_in(&options).await?;
            api::post::<_, LoginResponse>("/api/login/passkey/finish", &st.csrf(), &assertion)
                .await
                .map_err(|e| e.message())
        }
        .await;
        match result {
            Ok(response) => {
                st.csrf.set(response.csrf);
                st.load_me();
            }
            Err(message) => error.set(Some(message)),
        }
        busy.set(false);
    });
}

/// Frame for all sign-in steps.
#[component]
fn AuthFrame(title: &'static str, lead: &'static str, children: Children) -> impl IntoView {
    view! {
        <div class="auth">
            <div class="auth-card">
                <div class="auth-brand">
                    <span class="auth-mark"><PaktMark/></span>
                    <span>{t("Pakt")}</span>
                </div>
                <h1>{t(title)}</h1>
                <p class="auth-lead">{t(lead)}</p>
                {children()}
            </div>
            <p class="auth-foot">{t("Zugang nur mit eigenem Konto, Sitzung endet nach 30 Minuten ohne Aktivität")}</p>
            <p class="auth-foot">
                <button id="auth-lang" type="button" class="linkbtn" on:click=move |_| { crate::i18n::adopt(if crate::i18n::is_english() { "de" } else { "en" }); }>
                    {if crate::i18n::is_english() { "Deutsch" } else { "English" }}
                </button>
            </p>
        </div>
    }
}

/// Initial password: the administrator knows it, so the person sets their own first.
#[component]
pub fn PasswordChangePage() -> impl IntoView {
    let st = use_app();
    let current = RwSignal::new(String::new());
    let new = RwSignal::new(String::new());
    let repeat = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        if new.get_untracked() != repeat.get_untracked() {
            error.set(Some(t("Die beiden neuen Passwörter stimmen nicht überein.").into()));
            return;
        }
        busy.set(true);
        error.set(None);
        let body = PasswordChange { current: current.get_untracked(), new: new.get_untracked() };
        spawn_local(async move {
            match api::post_unit("/api/me/password", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Passwort geändert.");
                    st.boot();
                }
                Err(err) => error.set(Some(err.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <AuthFrame title="Eigenes Passwort festlegen" lead="Dein Startpasswort ist nur für die erste Anmeldung gedacht. Lege jetzt ein eigenes fest, danach geht es weiter.">
            <form class="form" on:submit=submit>
                <label class="field"><span>{t("Bisheriges Passwort")}</span>
                    <input id="pwc-current" type="password" autocomplete="current-password" required prop:value=move || current.get() on:input=move |ev| current.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Neues Passwort (mind. 12 Zeichen)")}</span>
                    <input id="pwc-new" type="password" autocomplete="new-password" required minlength="12" prop:value=move || new.get() on:input=move |ev| new.set(event_target_value(&ev))/>
                </label>
                <label class="field"><span>{t("Neues Passwort wiederholen")}</span>
                    <input id="pwc-repeat" type="password" autocomplete="new-password" required minlength="12" prop:value=move || repeat.get() on:input=move |ev| repeat.set(event_target_value(&ev))/>
                </label>
                {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                <button id="pwc-submit" class="btn pri wide" type="submit" disabled=move || busy.get()>{t("Passwort ändern")}</button>
                <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button>
            </form>
        </AuthFrame>
    }
}

#[component]
pub fn LoginPage() -> impl IntoView {
    let st = use_app();
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Ready to type right away: focus on the username (otherwise, with the Microsoft button before it, the
    // first Tab step would be that button). Not if someone is already in a field: on a slow computer this comes late,
    // and the rest of the password would end up readable in the user name.
    request_animation_frame(|| {
        if !crate::pages::in_field() {
            crate::pages::focus_id("login-user");
        }
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = LoginRequest { username: username.get_untracked(), password: password.get_untracked() };
        spawn_local(async move {
            match api::post::<_, LoginResponse>("/api/login", "", &body).await {
                Ok(response) => {
                    password.set(String::new());
                    st.csrf.set(response.csrf);
                    match response.next {
                        LoginNext::Done => st.load_me(),
                        LoginNext::MfaVerify => st.phase.set(Phase::MfaVerify),
                        LoginNext::MfaSetup => st.phase.set(Phase::MfaSetup),
                    }
                }
                Err(err) => error.set(Some(err.message())),
            }
            busy.set(false);
        });
    };

    let passkeys = webauthn::supported();
    view! {
        <AuthFrame title={t("Anmelden")} lead="Mit deinem Konto für die Rechteverwaltung.">
            {move || (!st.sso_error.get().is_empty()).then(|| view! {
                <p class="banner bad" role="alert"><Icon name="alert"/>{crate::i18n::tr(&st.sso_error.get())}</p>
            })}
            {move || st.sso.get().then(|| view! {
                <a id="login-sso" class="btn wide sso" href="/api/sso/start"><Icon name="cloud"/>{t("Mit Microsoft anmelden")}</a>
                <p class="auth-or"><span>{t("oder mit Benutzername und Passwort")}</span></p>
            })}
            <form class="form" on:submit=submit>
                <label class="field">
                    <span>{t("Benutzername")}</span>
                    <input
                        id="login-user"
                        autocomplete="username"
                        required
                        prop:value=move || username.get()
                        on:input=move |ev| username.set(event_target_value(&ev))
                    />
                </label>
                <label class="field">
                    <span>{t("Passwort")}</span>
                    <input
                        id="login-password"
                        type="password"
                        autocomplete="current-password"
                        required
                        prop:value=move || password.get()
                        on:input=move |ev| password.set(event_target_value(&ev))
                    />
                </label>
                {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                <button class="btn pri wide" type="submit" disabled=move || busy.get()>
                    {move || if busy.get() { t("Prüfe …") } else { t("Anmelden") }}
                </button>
                {passkeys.then(|| view! {
                    <button id="login-passkey" class="btn wide" type="button" disabled=move || busy.get()
                        on:click=move |_| passkey_login(st, busy, error)>
                        <Icon name="key"/>{t("Mit Passkey anmelden")}
                    </button>
                })}
            </form>
        </AuthFrame>
    }
}

#[component]
pub fn MfaVerifyPage() -> impl IntoView {
    let st = use_app();
    let code = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let recovery = RwSignal::new(false);
    // Which methods the account has is only known to the session after the password.
    spawn_local(async move {
        if let Ok(info) = api::get::<SessionInfo>("/api/session").await {
            st.mfa_totp.set(info.mfa_totp);
            st.mfa_passkey.set(info.mfa_passkey);
            st.passkey_only.set(info.passkey_only);
            if !info.mfa_totp && info.mfa_passkey {
                recovery.set(false);
            }
        }
    });
    let passkeys = webauthn::supported();

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = CodeInput { code: code.get_untracked() };
        spawn_local(async move {
            match api::post::<_, LoginResponse>("/api/login/mfa", &st.csrf(), &body).await {
                // With a passkey requirement and no passkey yet, the code leads on to setting one up.
                Ok(response) if response.next == LoginNext::MfaSetup => st.phase.set(Phase::MfaSetup),
                Ok(_) => st.load_me(),
                Err(api::ApiError::Unauthorized) if !body.code.is_empty() => {
                    error.set(Some(t("Die Anmeldung ist abgelaufen. Bitte neu anmelden.").into()));
                    st.phase.set(Phase::Login);
                }
                Err(err) => {
                    code.set(String::new());
                    error.set(Some(err.message()));
                }
            }
            busy.set(false);
        });
    };

    view! {
        <AuthFrame title={t("Zweiter Faktor")} lead="Bestätige die Anmeldung mit deinem Passkey oder dem Code aus der Authenticator-App.">
            {move || (st.mfa_passkey.get() && passkeys).then(|| view! {
                <button id="mfa-passkey" class="btn pri wide" type="button" disabled=move || busy.get()
                    on:click=move |_| passkey_login(st, busy, error)>
                    <Icon name="key"/>{t("Mit Passkey bestätigen")}
                </button>
                {move || (!st.passkey_only.get()).then(|| view! {
                    <p class="auth-or"><span>{move || if st.mfa_totp.get() { t("oder mit Code") } else { t("oder mit Wiederherstellungscode") }}</span></p>
                })}
            })}
            {move || st.passkey_only.get().then(|| view! {
                <p class="muted small-text">{t("Deine Kontogruppe verlangt einen Passkey. Codes aus der App und Wiederherstellungscodes gelten nicht. Passkey verloren? Ein Administrator setzt den zweiten Faktor zurück.")}</p>
                <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button>
            })}
            <form class="form" class:hidden=move || st.passkey_only.get() on:submit=submit>
                <label class="field">
                    <span>{move || if recovery.get() || !st.mfa_totp.get() { t("Wiederherstellungscode") } else { t("Code aus der App") }}</span>
                    <input
                        id="mfa-code"
                        class=move || if recovery.get() || !st.mfa_totp.get() { "code-input wide-code" } else { "code-input" }
                        inputmode=move || if recovery.get() || !st.mfa_totp.get() { "text" } else { "numeric" }
                        autocomplete="one-time-code"
                        maxlength=move || if recovery.get() || !st.mfa_totp.get() { "14" } else { "6" }
                        required
                        prop:value=move || code.get()
                        on:input=move |ev| code.set(event_target_value(&ev))
                    />
                </label>
                {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                <button class=move || if st.mfa_passkey.get() && passkeys { "btn wide" } else { "btn pri wide" } type="submit" disabled=move || busy.get()>{t("Bestätigen")}</button>
                {move || st.mfa_totp.get().then(|| view! {
                    <button class="linklike" type="button" on:click=move |_| {
                        recovery.update(|r| *r = !*r);
                        code.set(String::new());
                    }>
                        {move || if recovery.get() { t("Doch den Code aus der App nutzen") } else { t("Kein Zugriff auf die App? Wiederherstellungscode nutzen") }}
                    </button>
                })}
                <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button>
            </form>
        </AuthFrame>
    }
}

/// QR code from rows of '0' and '1'. One path with all dark modules, without innerHTML.
#[component]
fn QrCode(rows: Vec<String>) -> impl IntoView {
    let size = rows.len();
    let mut d = String::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, cell) in row.chars().enumerate() {
            if cell == '1' {
                d.push_str(&format!("M{x} {y}h1v1h-1z"));
            }
        }
    }
    let view_box = format!("-4 -4 {} {}", size + 8, size + 8);
    view! {
        <svg class="qr" viewBox={view_box} shape-rendering="crispEdges" role="img" aria-label={t("QR-Code für die Authenticator-App")}>
            <rect x="-4" y="-4" width={(size + 8).to_string()} height={(size + 8).to_string()} fill="#ffffff"/>
            <path d={d} fill="#000000"/>
        </svg>
    }
}

/// Setting up the second factor: a passkey if the group requires passkeys, otherwise the authenticator app.
#[component]
pub fn MfaSetupPage() -> impl IntoView {
    let st = use_app();
    let known = RwSignal::new(false);
    spawn_local(async move {
        if let Ok(info) = api::get::<SessionInfo>("/api/session").await {
            st.passkey_only.set(info.passkey_only);
        }
        known.set(true);
    });
    view! {
        {move || match (known.get(), st.passkey_only.get()) {
            (false, _) => view! { <div class="auth"><p class="loading">{t("Lädt …")}</p></div> }.into_any(),
            (true, true) => view! { <PasskeySetupPage/> }.into_any(),
            (true, false) => view! { <TotpSetupPage/> }.into_any(),
        }}
    }
}

/// Mandatory passkey setup (group with "Passkey only").
#[component]
fn PasskeySetupPage() -> impl IntoView {
    let st = use_app();
    let name = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let supported = webauthn::supported();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let label = name.get_untracked();
        spawn_local(async move {
            let result = async {
                let options =
                    api::post::<_, model::dto::PasskeyOptions>("/api/passkeys/register/start", &st.csrf(), &())
                        .await
                        .map_err(|e| e.message())?;
                let registration = webauthn::create(&options, label).await?;
                api::post::<_, RecoveryCodes>("/api/passkeys/register/finish", &st.csrf(), &registration)
                    .await
                    .map_err(|e| e.message())
            }
            .await;
            busy.set(false);
            match result {
                Ok(_) => {
                    st.notify("Passkey eingerichtet.");
                    st.boot();
                }
                Err(message) => error.set(Some(message)),
            }
        });
    };
    view! {
        <AuthFrame title={t("Passkey einrichten")} lead="Deine Kontogruppe verlangt einen Passkey als zweiten Faktor: Windows Hello, Fingerabdruck oder Sicherheitsschlüssel. Codes lassen sich abfischen, ein Passkey nicht.">
            {if supported {
                view! {
                    <form class="form" on:submit=submit>
                        <label class="field"><span>{t("Name des Passkeys")}</span>
                            <input id="setup-passkey-name" required maxlength="60" placeholder={t("Name, z. B. Laptop Büro")}
                                prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                        </label>
                        {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                        <button id="setup-passkey" class="btn pri wide" type="submit" disabled=move || busy.get()><Icon name="key"/>{t("Passkey einrichten")}</button>
                        <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button>
                    </form>
                }.into_any()
            } else {
                view! {
                    <p class="banner warn"><Icon name="alert"/>{t("Dieser Browser kann hier keine Passkeys (nur über HTTPS).")}</p>
                    <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button>
                }.into_any()
            }}
        </AuthFrame>
    }
}

#[component]
fn TotpSetupPage() -> impl IntoView {
    let st = use_app();
    let setup = RwSignal::new(None::<MfaSetupStart>);
    let codes = RwSignal::new(None::<Vec<String>>);
    let code = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let start = move || {
        spawn_local(async move {
            match api::post::<_, MfaSetupStart>("/api/mfa/setup/start", &st.csrf(), &()).await {
                Ok(data) => setup.set(Some(data)),
                Err(err) => {
                    error.set(Some(err.message()));
                    if matches!(err, api::ApiError::Unauthorized) {
                        st.phase.set(Phase::Login);
                    }
                }
            }
        });
    };
    start();

    // Started from "My account" and not mandatory: the user can go back instead of signing out.
    let voluntary = move || st.me.with(|me| me.as_ref().is_some_and(|me| !me.mfa_required));

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let body = CodeInput { code: code.get_untracked() };
        spawn_local(async move {
            match api::post::<_, RecoveryCodes>("/api/mfa/setup/finish", &st.csrf(), &body).await {
                Ok(result) => codes.set(Some(result.codes)),
                Err(err) => {
                    code.set(String::new());
                    error.set(Some(err.message()));
                }
            }
            busy.set(false);
        });
    };

    view! {
        <AuthFrame
            title={t("Zwei-Faktor-Anmeldung einrichten")}
            lead="Für dein Konto ist der zweite Faktor Pflicht oder gewünscht. Das dauert eine Minute."
        >
            {move || match codes.get() {
                Some(list) => view! {
                    <div class="form">
                        <div class="banner ok"><Icon name="check"/>{t("Eingerichtet. Ab jetzt fragt die Anmeldung nach dem Code.")}</div>
                        <p>{t("Wiederherstellungscodes für den Notfall, falls das Handy fehlt. Jeder gilt einmal. Jetzt notieren oder ausdrucken; sie werden nicht wieder angezeigt.")}</p>
                        <ol class="codes">
                            {list.into_iter().map(|c| view! { <li class="mono">{c}</li> }).collect_view()}
                        </ol>
                        <button class="btn pri wide" on:click=move |_| st.load_me()>{t("Notiert, weiter")}</button>
                    </div>
                }
                .into_any(),
                None => view! {
                    <form class="form" on:submit=submit>
                        <ol class="steps-mini">
                            <li>{t("Authenticator-App öffnen (z. B. Microsoft Authenticator, 2FAS, Aegis).")}</li>
                            <li>{t("QR-Code scannen oder den Schlüssel von Hand eingeben.")}</li>
                            <li>{t("Den angezeigten Code hier eintragen.")}</li>
                        </ol>
                        {move || match setup.get() {
                            Some(data) => view! {
                                <div class="qr-box">
                                    <QrCode rows={data.qr.clone()}/>
                                    <div>
                                        <span class="field-label">{t("Schlüssel zum Abtippen")}</span>
                                        <code class="secret">{data.secret.clone()}</code>
                                    </div>
                                </div>
                            }
                            .into_any(),
                            None => view! { <p class="muted">{t("QR-Code wird erzeugt …")}</p> }.into_any(),
                        }}
                        <label class="field">
                            <span>{t("Code aus der App")}</span>
                            <input
                                id="setup-code"
                                class="code-input"
                                inputmode="numeric"
                                autocomplete="one-time-code"
                                maxlength="6"
                                required
                                prop:value=move || code.get()
                                on:input=move |ev| code.set(event_target_value(&ev))
                            />
                        </label>
                        {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                        <button class="btn pri wide" type="submit" disabled=move || busy.get()>{t("Einrichten")}</button>
                        {move || if voluntary() {
                            view! { <button class="linklike" type="button" on:click=move |_| st.phase.set(Phase::Ready)>{t("Später, zurück zum Konto")}</button> }.into_any()
                        } else {
                            view! { <button class="linklike" type="button" on:click=move |_| st.logout()>{t("Abbrechen und abmelden")}</button> }.into_any()
                        }}
                    </form>
                }
                .into_any(),
            }}
        </AuthFrame>
    }
}
