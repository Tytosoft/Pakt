//! Root of the UI: sign-in state, keyboard shortcuts, address and the frame.

use leptos::ev;
use leptos::prelude::*;

use crate::auth::{LoginPage, MfaSetupPage, MfaVerifyPage, PasswordChangePage};
use crate::i18n::t;
use crate::pages::{ConfirmDialog, Palette, RejectDialog, SessionWarning, Toast};
use crate::shell::PaktShell;
use crate::state::{AppState, Phase};

#[component]
pub fn App() -> impl IntoView {
    let st = AppState::from_location();
    provide_context(st);
    st.boot();
    crate::fold::install();
    // The selection for a new request survives a reload (the tab's sessionStorage).
    Effect::new(move |_| st.cart.with(crate::shop::keep_cart));

    // Keep the address current so that reloads and bookmarks show the same view. Changing the page adds a
    // history entry (the browser's back button returns there); filters, tabs and selection only change the
    // current entry. The enlarged view of a dashboard panel counts as a page of its own: "Back" returns to
    // the small view.
    let shown = StoredValue::new((st.page.get_untracked(), st.dash.with_untracked(|d| d.view)));
    Effect::new(move |_| {
        let hash = st.hash();
        let page = st.page.get_untracked();
        let view = if page == crate::state::Page::Overview { st.dash.with_untracked(|d| d.view) } else { None };
        let Some(window) = web_sys::window() else { return };
        let current = window.location().hash().unwrap_or_default();
        let changed_page = shown.get_value() != (page, view);
        shown.set_value((page, view));
        if current == hash {
            return;
        }
        if let Ok(history) = window.history() {
            let _ = if changed_page {
                history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&hash))
            } else {
                history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&hash))
            };
        }
    });
    let back = window_event_listener(ev::popstate, move |_| st.follow_location());
    std::mem::forget(back);
    // Address changed by hand (only the part after #): treat it like "Back".
    let edited = window_event_listener(ev::hashchange, move |_| st.follow_location());
    std::mem::forget(edited);
    // Marked approvals and unsaved input would be lost on closing: the browser asks for confirmation then.
    let leaving = window_event_listener(ev::beforeunload, move |event| {
        if !st.approvals.with_untracked(|list| list.is_empty()) || st.unsaved.get_untracked() {
            event.prevent_default();
            event.set_return_value("");
        }
    });
    std::mem::forget(leaving);

    // Focus trap: while a dialog is open (aria-modal), Tab stays inside that dialog.
    let trap = window_event_listener(ev::keydown, |event| match event.key().as_str() {
        "Tab" => trap_focus(&event),
        "ArrowLeft" | "ArrowRight" | "Home" | "End" => move_between_tabs(&event),
        _ => {}
    });
    std::mem::forget(trap);
    let keys = window_event_listener(ev::keydown, move |event| {
        if st.phase.get_untracked() != Phase::Ready {
            return;
        }
        let key = event.key();
        let modifier = event.ctrl_key() || event.meta_key();
        if modifier && key.eq_ignore_ascii_case("k") {
            event.prevent_default();
            // Search and help belong to the page behind an open side window.
            if !drawer_open() {
                st.palette.update(|open| *open = !*open);
            }
        } else if key == "Escape" {
            st.palette.set(false);
            st.help.set(false);
            st.notes_open.set(false);
            st.confirm.set(None);
        } else if key == "?" && !typing() && !drawer_open() {
            event.prevent_default();
            st.help.update(|open| *open = !*open);
        } else if !modifier
            && !event.alt_key()
            && !typing()
            && !st.palette.get_untracked()
            && st.confirm.with_untracked(|c| c.is_none())
            && st.session_left.get_untracked().is_none()
            && st.reject.get_untracked().is_none()
            && top_dialog().is_none()
            && let Ok(n) = key.parse::<usize>()
        {
            // 1–9 for the areas, 0 for administration (if available).
            let items = st.nav_items();
            if let Some(item) = items.iter().find(|item| item.3 == n.to_string()) {
                st.go(item.0);
            }
        }
    });
    // The root lives as long as the page; the listener is intentionally kept.
    std::mem::forget(keys);

    view! {
        <div class=move || if st.is_light() { "app light" } else { "app" }>
            {move || match st.phase.get() {
                Phase::Loading => view! { <div class="auth"><p class="loading">{t("Lädt …")}</p></div> }.into_any(),
                Phase::SigningOut => view! { <div class="auth"><p role="status">{t("Abmeldung läuft …")}</p></div> }.into_any(),
                Phase::LogoutFailed => view! {
                    <div class="auth"><div class="auth-card">
                        <h1 role="alert">{t("Abmeldung nicht bestätigt")}</h1>
                        <p class="auth-lead">{t("Die Sitzung kann noch aktiv sein. Bitte versuche erneut, dich abzumelden.")}</p>
                        <button id="logout-retry" class="btn pri wide" on:click=move |_| st.logout()>{t("Erneut abmelden")}</button>
                    </div></div>
                }.into_any(),
                Phase::Setup => view! { <crate::setup::SetupPage/> }.into_any(),
                Phase::Login => view! { <LoginPage/> }.into_any(),
                Phase::MfaVerify => view! { <MfaVerifyPage/> }.into_any(),
                Phase::MfaSetup => view! { <MfaSetupPage/> }.into_any(),
                Phase::PasswordChange => view! { <PasswordChangePage/> }.into_any(),
                Phase::Ready => view! { <PaktShell/> }.into_any(),
            }}
            <Palette/>
            <RejectDialog/>
            <ConfirmDialog/>
            <SessionWarning/>
            <crate::reauth::ReauthDialog/>
            <crate::help::Glossary/>
            <Toast/>
        </div>
    }
}

/// ID of the topmost open dialog (last in the document); without an ID it is empty.
pub fn top_dialog() -> Option<String> {
    use wasm_bindgen::JsCast;
    let dialogs = web_sys::window()?.document()?.query_selector_all("[aria-modal='true']").ok()?;
    let last = dialogs.item(dialogs.length().checked_sub(1)?)?;
    Some(last.dyn_into::<web_sys::Element>().ok()?.id())
}

/// Is a side window open?
fn drawer_open() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.query_selector(".drawer[aria-modal='true']").ok().flatten())
        .is_some()
}

/// Is the focus on a button or link? Then Enter belongs to it, not to a keyboard shortcut.
pub fn on_control() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.active_element())
        .map(|element| {
            matches!(element.tag_name().as_str(), "BUTTON" | "A" | "SUMMARY")
                || element.closest("[role=dialog]").ok().flatten().is_some()
        })
        .unwrap_or(false)
}

/// Is the focus in an input field? Then the digit keys count as text.
pub fn typing() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.active_element())
        .map(|element| matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"))
        .unwrap_or(false)
}

/// Keeps Tab and Shift+Tab inside the topmost open dialog (`[aria-modal=true]`, last in the document).
fn trap_focus(event: &web_sys::KeyboardEvent) {
    use wasm_bindgen::JsCast;
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(dialogs) = document.query_selector_all("[aria-modal='true']") else { return };
    if dialogs.length() == 0 {
        return;
    }
    let Some(dialog) = dialogs.item(dialogs.length() - 1).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else {
        return;
    };
    let selector = "a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";
    let Ok(nodes) = dialog.query_selector_all(selector) else { return };
    let items: Vec<web_sys::HtmlElement> = (0..nodes.length())
        .filter_map(|i| nodes.item(i))
        .filter_map(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        // Invisible elements (hidden, display: none) have no offsetParent.
        .filter(|el| el.offset_parent().is_some())
        .collect();
    let (Some(first), Some(last)) = (items.first(), items.last()) else {
        event.prevent_default();
        return;
    };
    let active = document.active_element();
    let inside = active.as_ref().is_some_and(|a| dialog.contains(Some(a)));
    let at = |el: &web_sys::HtmlElement| active.as_ref().is_some_and(|a| a == el.unchecked_ref::<web_sys::Element>());
    if !inside || (event.shift_key() && at(first)) {
        if event.shift_key() || !inside {
            event.prevent_default();
            let _ = if event.shift_key() && inside { last.focus() } else { first.focus() };
        }
    } else if !event.shift_key() && at(last) {
        event.prevent_default();
        let _ = first.focus();
    }
}

/// Tabs with arrow keys (WAI-ARIA "Tabs"): ←/→ move to the previous/next tab of the same bar, Home/End to the
/// first/last; the new tab gets focus and is selected.
fn move_between_tabs(event: &web_sys::KeyboardEvent) {
    use wasm_bindgen::JsCast;
    let Some(current) = event.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
    if current.get_attribute("role").as_deref() != Some("tab") {
        return;
    }
    let Some(list) = current.closest("[role='tablist']").ok().flatten() else { return };
    let Ok(nodes) = list.query_selector_all("[role='tab']") else { return };
    let tabs: Vec<web_sys::HtmlElement> = (0..nodes.length())
        .filter_map(|i| nodes.item(i))
        .filter_map(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        .collect();
    let Some(index) = tabs.iter().position(|t| t == &current) else { return };
    let last = tabs.len() - 1;
    let next = match event.key().as_str() {
        "ArrowLeft" => {
            if index == 0 {
                last
            } else {
                index - 1
            }
        }
        "ArrowRight" => {
            if index == last {
                0
            } else {
                index + 1
            }
        }
        "Home" => 0,
        _ => last,
    };
    event.prevent_default();
    let _ = tabs[next].focus();
    tabs[next].click();
}
