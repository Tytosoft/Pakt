//! Small building blocks shared by all designs: icons and avatars.

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::i18n::t;
use model::dto::Tone;

/// Line drawings in a 24 grid, without an external icon library.
fn icon_path(name: &str) -> &'static str {
    match name {
        "home" => "M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6h-6v6H4a1 1 0 0 1-1-1z",
        "laptop" => "M5 5h14a1 1 0 0 1 1 1v10H4V6a1 1 0 0 1 1-1M2 19h20",
        "phone" => "M8 2.5h8a1 1 0 0 1 1 1v17a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1v-17a1 1 0 0 1 1-1M11 18h2",
        "card" => "M3 6h18a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1M2 10h20M6 14h4",
        "users" => {
            "M16 20v-1.5a3.5 3.5 0 0 0-3.5-3.5h-5A3.5 3.5 0 0 0 4 18.5V20M10 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7M20 20v-1.5a3.5 3.5 0 0 0-2.5-3.35M15.5 4.2a3.5 3.5 0 0 1 0 6.6"
        }
        "user" => "M19 20v-1.5a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4V20M12 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7",
        "userplus" => {
            "M15 20v-1.5a3.5 3.5 0 0 0-3.5-3.5h-5A3.5 3.5 0 0 0 3 18.5V20M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7M19 8v6M16 11h6"
        }
        "layers" => "M12 3 2.5 8 12 13l9.5-5zM2.5 12.5 12 17.5l9.5-5M2.5 17 12 22l9.5-5",
        "inbox" => "M3 13h5l1.5 3h5l1.5-3h5M5.5 5h13L21 13v6a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-6z",
        "sync" => "M20 11a8 8 0 0 0-14.6-4.5L3 9M3 4v5h5M4 13a8 8 0 0 0 14.6 4.5L21 15M21 20v-5h-5",
        "file" => "M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5M9 13h6M9 17h6",
        "fileplus" => "M14 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8zM14 3v5h5M12 11v6M9 14h6",
        "chart" => "M4 20V11M10 20V5M16 20v-7M21 20H3",
        "search" => "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14M20 20l-4-4",
        "plus" => "M12 5v14M5 12h14",
        "check" => "M5 12.5l4.5 4.5L19 7",
        "x" => "M6 6l12 12M18 6 6 18",
        "folder" => "M3 7a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
        "cloud" => "M7 18a4.5 4.5 0 0 1-.5-9A6 6 0 0 1 18 8.5a4.5 4.5 0 0 1-.5 9.5z",
        "mail" => "M4 6h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1M3.5 7l8.5 6 8.5-6",
        "clipboard" => {
            "M9 3.5h6v3H9zM9 5H6a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-3M9 13l2 2 4-4"
        }
        "shield" => "M12 3 4.5 6v5.5c0 4.5 3.2 8.2 7.5 9.5 4.3-1.3 7.5-5 7.5-9.5V6z",
        "bell" => "M6 16v-5a6 6 0 1 1 12 0v5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0",
        "arrow" => "M5 12h14M13 6l6 6-6 6",
        "arrowleft" => "M19 12H5M11 6l-6 6 6 6",
        "chevron" => "M9 6l6 6-6 6",
        "chevrons" => "M8 9l4-4 4 4M8 15l4 4 4-4",
        "sliders" => "M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1M15 4v4M9 10v4M17 16v4",
        "alert" => "M12 3.5 2.5 20h19zM12 10v4.5M12 17.5v.2",
        "logout" => "M15 4h4a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1h-4M10 16l-4-4 4-4M6 12h10",
        "lock" => "M6 11h12a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1M8 11V7.5a4 4 0 0 1 8 0V11",
        "key" => {
            "M14.5 14a4.5 4.5 0 1 0-4.2-2.9L3 18.4V21h2.6l.9-.9V18h2v-2h2l1.4-1.4A4.5 4.5 0 0 0 14.5 14M16 8.5h.01"
        }
        "trash" => "M4 7h16M9 7V4.5h6V7M6.5 7l1 13h9l1-13M10 11v5M14 11v5",
        "sun" => {
            "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8M12 2.5v2M12 19.5v2M4.6 4.6l1.4 1.4M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4 6 18M18 6l1.4-1.4"
        }
        "moon" => "M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5",
        "grid" => "M4 4h7v7H4zM13 4h7v4h-7zM13 10h7v10h-7zM4 13h7v7H4z",
        "clock" => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M12 7v5l3 2",
        "zoomout" => "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14M20 20l-4-4M8 11h6",
        "eye" => "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6",
        "table" => "M4 5h16v14H4zM4 10h16M4 15h16M10 5v14",
        "sidebar" => "M4 5h16v14H4zM9 5v14",
        "down" => "m6 9 6 6 6-6",
        "help" => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .8-1 1.5v.7M12 17h.01",
        "building" => "M4 21V5a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v16M15 10h4a1 1 0 0 1 1 1v10M3 21h18M8 8h3M8 12h3M8 16h3",
        _ => "M12 12h.01",
    }
}

#[component]
pub fn Icon(name: &'static str, #[prop(optional)] cls: &'static str) -> impl IntoView {
    view! {
        <svg
            class={format!("ico {cls}")}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            <path d={icon_path(name)}/>
        </svg>
    }
}

/// Initials in a circle; the colour depends on the ID so that it stays the same everywhere.
#[component]
pub fn Avatar(#[prop(into)] initials: String, #[prop(optional)] id: i64, #[prop(optional)] big: bool) -> impl IntoView {
    let class = format!("av c{}{}", id.rem_euclid(6), if big { " av-lg" } else { "" });
    view! { <span class={class} aria-hidden="true">{initials}</span> }
}

/// An item in the action menu: label, short explanation, whether it removes something, and what it does.
#[derive(Clone)]
pub struct MenuItem {
    pub label: &'static str,
    pub hint: &'static str,
    pub danger: bool,
    /// Currently not possible: reason instead of explanation, the item stays visible (nothing jumps).
    pub off: Option<&'static str>,
    pub run: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl MenuItem {
    pub fn new(label: &'static str, hint: &'static str, run: impl Fn() + Send + Sync + 'static) -> Self {
        Self { label, hint, danger: false, off: None, run: std::sync::Arc::new(run) }
    }

    pub fn off_if(mut self, condition: bool, reason: &'static str) -> Self {
        if condition {
            self.off = Some(reason);
        }
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// One 'Action' button per row instead of several buttons: expands the possible steps. Each step
/// is a click of its own (a select field would trigger on selecting). Esc or a click
/// outside closes it; items that remove something are set apart at the end.
#[component]
pub fn ActionMenu(items: Vec<MenuItem>, #[prop(optional)] label: &'static str) -> impl IntoView {
    let open = RwSignal::new(false);
    let label = if label.is_empty() { t("Aktion") } else { t(label) };
    let mut items = items;
    items.sort_by_key(|item| item.danger);
    let items = StoredValue::new(items);
    view! {
        <div class="amenu" on:keydown=move |ev| if ev.key() == "Escape" { open.set(false); }>
            <button class="btn sm amenu-btn" aria-haspopup="menu" aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)>
                {label}<Icon name="down"/>
            </button>
            <Show when=move || open.get()>
                <div class="amenu-scrim" on:click=move |_| open.set(false)></div>
                <div class="amenu-list" role="menu" aria-label=label>
                    {items.with_value(|items| items.iter().map(|item| {
                        let run = item.run.clone();
                        view! {
                            <button role="menuitem" class={if item.danger { "amenu-item danger" } else { "amenu-item" }}
                                disabled=item.off.is_some()
                                on:click=move |_| { open.set(false); run(); }>
                                <b>{t(item.label)}</b>
                                <small>{t(item.off.unwrap_or(item.hint))}</small>
                            </button>
                        }
                    }).collect_view())}
                </div>
            </Show>
        </div>
    }
}

pub fn tag_class(tone: Tone) -> String {
    format!("tag {}", tone.class())
}

/// Logo mark: two halves of a step that only form a whole together. Colours come from the design
/// (`.mark-a` text, `.mark-b` accent) so that it suits light and dark.
#[component]
pub fn PaktMark() -> impl IntoView {
    view! {
        <svg class="mark" viewBox="8 8 52 52" aria-hidden="true">
            <path class="mark-a" d="M8 8H56V16H44V28H32V40H20V56H8Z"/>
            <path class="mark-b" d="M60 20V60H24V44H36V32H48V20Z"/>
        </svg>
    }
}

/// Person number (if visible), name and extra of a person group.
pub type PersonKey = (Option<i64>, String, String);

/// Entries per person as collapsible blocks (approvals, IT tasks, checklists): header with name,
/// area and a summary, below it the rows. Order as of first appearance; with only
/// one person the block is open. `key` supplies person number (if visible), name and extra.
/// `opened` belongs to the page: after an action it reloads, the expanded blocks stay open.
pub fn person_groups<T>(
    opened: RwSignal<Vec<String>>,
    section: &'static str,
    items: Vec<T>,
    key: impl Fn(&T) -> PersonKey,
    summary: impl Fn(&[T]) -> AnyView,
    row: impl Fn(T) -> AnyView,
    list_class: &'static str,
) -> AnyView {
    let mut groups: Vec<(PersonKey, Vec<T>)> = Vec::new();
    for item in items {
        let k = key(&item);
        match groups.iter_mut().find(|(g, _)| g.0 == k.0 && g.1 == k.1) {
            Some((_, list)) => list.push(item),
            None => groups.push((k, vec![item])),
        }
    }
    let single = groups.len() == 1;
    let blocks = groups
        .into_iter()
        .map(|((id, name, info), list)| {
            let open_key = format!("{section}|{}|{name}", id.unwrap_or_default());
            let toggle_key = open_key.clone();
            let name = if name.trim().is_empty() { t("Ohne Person").to_string() } else { name };
            let facts = summary(&list);
            view! {
                <details class="pgrp" data-person=id.map(|i| i.to_string()).unwrap_or_default()
                    prop:open=move || single || opened.with(|o| o.contains(&open_key))
                    on:toggle=move |ev| {
                        let open = ev.target().and_then(|el| el.dyn_into::<web_sys::HtmlDetailsElement>().ok()).is_some_and(|d| d.open());
                        opened.update(|o| {
                            o.retain(|k| *k != toggle_key);
                            if open {
                                o.push(toggle_key.clone());
                            }
                        });
                    }>
                    <summary class="pgrp-h">
                        <span class="pgrp-who"><b>{name}</b>{(!info.is_empty()).then(|| view! { <small class="muted">{info}</small> })}</span>
                        <span class="pgrp-facts">{facts}</span>
                    </summary>
                    <div class=list_class>{list.into_iter().map(&row).collect_view()}</div>
                </details>
            }
        })
        .collect_view();
    view! { <div class="pgrps">{blocks}</div> }.into_any()
}

/// 'since today', 'since 1 day', 'since 3 days' for the header of a person group.
pub fn waiting_text(days: u32) -> String {
    match days {
        0 => t("seit heute").to_string(),
        1 => t("seit 1 Tag").to_string(),
        n => tf!("seit {} Tagen", n),
    }
}
