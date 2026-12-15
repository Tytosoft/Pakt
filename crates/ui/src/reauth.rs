//! Re-confirmation before critical steps. If the service answers with `reauth_required`,
//! `api.rs` opens this dialog via `prompt()` and waits; after confirmation (passkey, code from the app
//! or, for accounts without a second factor, password) it repeats the request by itself.

use std::cell::RefCell;

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{PasskeyOptions, ReauthInput, ReauthOptions};
use wasm_bindgen::JsValue;

use crate::i18n::t;
use crate::state::use_app;
use crate::widgets::Icon;
use crate::{api, webauthn};

thread_local! {
    static OPEN: RefCell<Option<RwSignal<bool>>> = const { RefCell::new(None) };
    static RESOLVE: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

/// Opens the dialog and waits: `true` if confirmed, `false` on abort (or without a dialog).
pub async fn prompt() -> bool {
    let Some(open) = OPEN.with(|o| *o.borrow()) else { return false };
    // A second call while the dialog is open does not wait for the same result: abort.
    if open.get_untracked() {
        return false;
    }
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        RESOLVE.with(|r| *r.borrow_mut() = Some(resolve));
    });
    open.set(true);
    wasm_bindgen_futures::JsFuture::from(promise).await.ok().and_then(|v| v.as_bool()).unwrap_or(false)
}

fn finish(ok: bool) {
    if let Some(open) = OPEN.with(|o| *o.borrow()) {
        open.set(false);
    }
    if let Some(resolve) = RESOLVE.with(|r| r.borrow_mut().take()) {
        let _ = resolve.call1(&JsValue::NULL, &JsValue::from_bool(ok));
    }
}

#[component]
pub fn ReauthDialog() -> impl IntoView {
    let st = use_app();
    let open = RwSignal::new(false);
    OPEN.with(|o| *o.borrow_mut() = Some(open));
    let options = RwSignal::new(None::<ReauthOptions>);
    let code = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    Effect::new(move |_| {
        if open.get() {
            options.set(None);
            code.set(String::new());
            password.set(String::new());
            error.set(None);
            spawn_local(async move {
                match api::get::<ReauthOptions>("/api/me/reauth").await {
                    Ok(o) => options.set(Some(o)),
                    Err(err) => error.set(Some(err.message())),
                }
            });
        }
    });

    let with_passkey = move || {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let result = async {
                let opts = api::post::<_, PasskeyOptions>("/api/me/reauth/passkey/start", &st.csrf(), &())
                    .await
                    .map_err(|e| e.message())?;
                let assertion = webauthn::sign_in(&opts).await?;
                api::post_unit("/api/me/reauth/passkey", &st.csrf(), &assertion).await.map_err(|e| e.message())
            }
            .await;
            busy.set(false);
            match result {
                Ok(()) => finish(true),
                Err(message) => error.set(Some(message)),
            }
        });
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        error.set(None);
        let body = ReauthInput { code: code.get_untracked(), password: password.get_untracked() };
        spawn_local(async move {
            let result = api::post_unit("/api/me/reauth", &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(()) => finish(true),
                Err(err) => {
                    code.set(String::new());
                    password.set(String::new());
                    error.set(Some(err.message()));
                }
            }
        });
    };

    view! {
        <Show when=move || open.get()>
            <div class="pal-backdrop" on:click=move |_| finish(false)>
                <form id="reauth" class="dialog" role="dialog" aria-modal="true" aria-label={t("Erneut bestätigen")} on:click=|ev| ev.stop_propagation() on:submit=submit
                    on:keydown=|ev| if ev.key() == "Escape" { finish(false); }>
                    <h3><Icon name="lock"/>{t("Erneut bestätigen")}</h3>
                    <p class="muted">{t("Dieser Schritt ändert Zugänge oder Sicherheitseinstellungen. Bitte bestätige, dass du es bist; danach geht es von selbst weiter.")}</p>
                    {move || match options.get() {
                        None => view! { <p class="muted">{t("Lädt …")}</p> }.into_any(),
                        Some(o) => {
                            let any = o.passkey || o.totp || o.password;
                            view! {
                                {(o.passkey && webauthn::supported()).then(|| view! {
                                    <button id="reauth-passkey" autofocus class="btn pri wide" type="button" disabled=move || busy.get() on:click=move |_| with_passkey()>
                                        <Icon name="key"/>{t("Mit Passkey bestätigen")}
                                    </button>
                                })}
                                {o.totp.then(|| view! {
                                    <label class="field"><span>{t("Code aus der App")}</span>
                                        <input id="reauth-code" autofocus class="code-input" inputmode="numeric" autocomplete="one-time-code" maxlength="6"
                                            prop:value=move || code.get() on:input=move |ev| code.set(event_target_value(&ev))/>
                                    </label>
                                })}
                                {o.password.then(|| view! {
                                    <label class="field"><span>{t("Passwort")}</span>
                                        <input id="reauth-password" autofocus type="password" autocomplete="current-password"
                                            prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev))/>
                                    </label>
                                })}
                                {(!any).then(|| view! {
                                    <p class="banner warn"><Icon name="alert"/>{t("Bitte zur Bestätigung einmal abmelden und neu mit Microsoft anmelden; danach geht dieser Schritt zehn Minuten lang ohne Rückfrage. Mit einem Passkey oder der Authenticator-App bestätigst du künftig direkt.")}</p>
                                })}
                                <div class="btns">
                                    {(o.totp || o.password).then(|| view! {
                                        <button id="reauth-submit" class="btn pri" type="submit" disabled=move || busy.get()>{t("Bestätigen")}</button>
                                    })}
                                    <button class="btn" type="button" on:click=move |_| finish(false)>{t("Abbrechen")}</button>
                                </div>
                            }.into_any()
                        }
                    }}
                    {move || error.get().map(|message| view! { <p class="form-error" role="alert">{message}</p> })}
                </form>
            </div>
        </Show>
    }
}
