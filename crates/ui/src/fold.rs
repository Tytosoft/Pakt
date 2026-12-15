//! Collapse and expand sections on every page. Instead of rebuilding each page, `install()` finds all cards
//! (`.card-box`) and panels (`.pn`) that start with a heading and adds a button at the end of the heading.
//! Clicking the button or the heading toggles the section; the browser remembers this per page and heading.
//!
//! The UI manages classes itself; this module only sets `data-*` attributes and its own button so nothing
//! gets overwritten. When a section is redrawn, the MutationObserver brings the button back.

use leptos::ev;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::i18n::t;
use crate::state::{store, stored};

const KEY: &str = "pakt-zu";
/// Sections that become collapsible: cards and panels in the content, not in dialogs and windows.
const SECTIONS: &str = ".rg-content .card-box, .rg-content .pn";
const SKIP: &str = ".drawer, .dialog, .db-insp, .pal, .notes-panel, .db-tune";
const CHEVRON: &str = r#"<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><path d="M6 9l6 6 6-6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square"/></svg>"#;

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

/// Page from the address, without filters: `#personen?q=…` → `personen`.
fn page_key() -> String {
    let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
    hash.trim_start_matches('#').split('?').next().unwrap_or("").to_string()
}

/// Key of a section: page and heading without numbers (counters change).
fn section_key(header: &web_sys::Element) -> String {
    let heading = header
        .query_selector("h2, h3")
        .ok()
        .flatten()
        .map(|h| h.text_content().unwrap_or_default())
        .unwrap_or_else(|| header.text_content().unwrap_or_default());
    let text: String = heading
        .chars()
        .filter(|c| !c.is_ascii_digit())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!("{}|{}", page_key(), text.chars().take(60).collect::<String>().replace(';', ","))
}

fn closed() -> Vec<String> {
    stored(KEY).map(|v| v.split(';').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default()
}

fn remember(key: &str, shut: bool) {
    let mut list = closed();
    list.retain(|k| k != key);
    if shut {
        list.push(key.to_string());
    }
    // Do not grow without bound: the latest 300 are enough.
    let start = list.len().saturating_sub(300);
    store(KEY, &list[start..].join(";"));
}

/// Heading of a section: the first child, if it is a heading or contains one.
fn header_of(section: &web_sys::Element) -> Option<web_sys::Element> {
    let first = section.first_element_child()?;
    let tag = first.tag_name();
    let is_heading = matches!(tag.as_str(), "H2" | "H3") || first.matches(".pn-h, .group-head").unwrap_or(false);
    let has_title = matches!(tag.as_str(), "H2" | "H3") || first.query_selector("h2, h3").ok().flatten().is_some();
    (is_heading && has_title).then_some(first)
}

fn apply(section: &web_sys::Element, button: &web_sys::Element, shut: bool) {
    let _ = if shut { section.set_attribute("data-folded", "") } else { section.remove_attribute("data-folded") };
    let title = section.query_selector("h2, h3").ok().flatten().and_then(|h| h.text_content()).unwrap_or_default();
    let label = if shut { tf!("{} aufklappen", title.trim()) } else { tf!("{} zuklappen", title.trim()) };
    let _ = button.set_attribute("aria-expanded", if shut { "false" } else { "true" });
    let _ = button.set_attribute("aria-label", &label);
    let _ = button.set_attribute("title", if shut { t("Aufklappen") } else { t("Einklappen") });
}

/// Give new sections a button; only check those that already have one.
fn scan() {
    let Some(doc) = document() else { return };
    let Ok(list) = doc.query_selector_all(SECTIONS) else { return };
    let shut_keys = closed();
    for i in 0..list.length() {
        let Some(section) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) else { continue };
        if section.closest(SKIP).ok().flatten().is_some() {
            continue;
        }
        let Some(header) = header_of(&section) else { continue };
        if header.query_selector(":scope > .fold-btn").ok().flatten().is_some() {
            continue;
        }
        let Ok(button) = doc.create_element("button") else { continue };
        let _ = button.set_attribute("type", "button");
        let _ = button.set_attribute("class", "fold-btn");
        button.set_inner_html(CHEVRON);
        let _ = header.set_attribute("data-fold-h", "");
        let key = section_key(&header);
        let _ = section.set_attribute("data-fold", &key);
        apply(&section, &button, shut_keys.contains(&key));
        let _ = header.append_child(&button);
    }
}

fn toggle(section: &web_sys::Element) {
    let Some(header) = header_of(section) else { return };
    let Some(button) = header.query_selector(":scope > .fold-btn").ok().flatten() else { return };
    let shut = !section.has_attribute("data-folded");
    apply(section, &button, shut);
    remember(&section_key(&header), shut);
}

pub fn install() {
    // Click on the button or on the free area of the heading (not on buttons, links or fields inside it).
    let clicks = window_event_listener(ev::click, |event| {
        let Some(target) = event.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Some(header) = target.closest("[data-fold-h]").ok().flatten() else { return };
        let on_fold = target.closest(".fold-btn").ok().flatten().is_some();
        let on_control = target
            .closest("button, a, input, select, textarea, label, summary, [role=menu], .amenu")
            .ok()
            .flatten()
            .is_some_and(|control| header.contains(Some(&control)) && !control.matches(".fold-btn").unwrap_or(false));
        if on_control && !on_fold {
            return;
        }
        if let Some(section) = header.parent_element() {
            toggle(&section);
        }
    });
    std::mem::forget(clicks);

    // Any change in the content: check once per frame.
    let pending = StoredValue::new(false);
    let observer_cb = Closure::<dyn Fn()>::new(move || {
        if pending.get_value() {
            return;
        }
        pending.set_value(true);
        request_animation_frame(move || {
            pending.set_value(false);
            scan();
        });
    });
    if let (Ok(observer), Some(body)) =
        (web_sys::MutationObserver::new(observer_cb.as_ref().unchecked_ref()), document().and_then(|d| d.body()))
    {
        let options = web_sys::MutationObserverInit::new();
        options.set_child_list(true);
        options.set_subtree(true);
        let _ = observer.observe_with_options(&body, &options);
        // Lives as long as the page.
        std::mem::forget(observer);
    }
    observer_cb.forget();
}
