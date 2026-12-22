//! Choosing a person by typing: an input field with a list of hits below it (WAI-ARIA "Combobox"). Finds by name,
//! personnel number and area, and shows all three, so that two people with the same name can be told apart.

use leptos::ev;
use leptos::prelude::*;

use crate::i18n::t;

/// Most hits shown at once; whoever has more people narrows the search.
const SHOWN: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: i64,
    pub name: String,
    /// Personnel number, may be empty.
    pub number: String,
    pub area: String,
}

impl Choice {
    /// What the field shows once the person is chosen.
    fn text(&self) -> String {
        format!("{} · {}", self.name, self.area)
    }

    fn hint(&self) -> String {
        [self.number.as_str(), self.area.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Every word must occur somewhere: "weber vert" finds Jonas Weber in Vertrieb.
    fn matches(&self, words: &[String]) -> bool {
        let all = format!("{} {} {}", self.name, self.number, self.area).to_lowercase();
        words.iter().all(|word| all.contains(word.as_str()))
    }
}

/// People matching the search, in the order of `list`.
fn hits(list: &[Choice], query: &str) -> Vec<Choice> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    list.iter().filter(|p| p.matches(&words)).cloned().collect()
}

/// Entry after one step of the arrow keys; at the ends it goes round.
pub fn step(at: Option<usize>, key: &str, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match (key, at) {
        ("ArrowDown", None) | ("Home", _) => Some(0),
        ("ArrowUp", None) | ("End", _) => Some(last),
        ("ArrowDown", Some(i)) => Some(if i >= last { 0 } else { i + 1 }),
        ("ArrowUp", Some(i)) => Some(if i == 0 { last } else { i - 1 }),
        _ => at,
    }
}

/// `id` belongs to the input field; the label refers to it with `for`.
#[component]
pub fn PersonPicker(
    id: &'static str,
    #[prop(into)] people: Signal<Vec<Choice>>,
    #[prop(into)] selected: Signal<Option<i64>>,
    #[prop(into)] on_pick: Callback<i64>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    // What is being typed; `None` as long as nothing was typed since opening: then everyone is listed.
    let query = RwSignal::new(None::<String>);
    let active = RwSignal::new(None::<usize>);
    let input: NodeRef<leptos::html::Input> = NodeRef::new();
    let chosen = move || selected.get().and_then(|id| people.with(|p| p.iter().find(|p| p.id == id).cloned()));
    let found = Memo::new(move |_| people.with(|p| hits(p, &query.get().unwrap_or_default())));
    let count = move || found.with(|f| f.len().min(SHOWN));
    let option_id = move |index: usize| format!("{id}-option-{index}");
    let show = move || {
        if !open.get_untracked() {
            open.set(true);
            active.set(None);
        }
        // Typing replaces the name that is there.
        if let Some(el) = input.get_untracked() {
            el.select();
        }
    };
    let close = move || {
        open.set(false);
        query.set(None);
        active.set(None);
    };
    let pick = move |person: i64| {
        close();
        if selected.get_untracked() != Some(person) {
            on_pick.run(person);
        }
    };
    let keys = move |ev: ev::KeyboardEvent| {
        let key = ev.key();
        match key.as_str() {
            "ArrowDown" | "ArrowUp" => {
                ev.prevent_default();
                if open.get_untracked() {
                    active.update(|at| *at = step(*at, &key, untrack(count)));
                } else {
                    show();
                }
                let id = active.get_untracked().map(option_id);
                request_animation_frame(move || scroll_to_option(id));
            }
            "Enter" if open.get_untracked() => {
                ev.prevent_default();
                // Without a marked entry Enter only decides if there is no doubt.
                let index = active.get_untracked().or_else(|| (untrack(count) == 1).then_some(0));
                if let Some(person) = index.and_then(|i| found.with_untracked(|f| f.get(i).map(|p| p.id))) {
                    pick(person);
                }
            }
            "Escape" if open.get_untracked() => {
                ev.prevent_default();
                close();
            }
            _ => {}
        }
    };
    view! {
        <div class="picker">
            <input id=id node_ref=input type="text" role="combobox" autocomplete="off" spellcheck="false" placeholder={t("Person wählen …")}
                aria-autocomplete="list" aria-expanded=move || open.get().to_string() aria-controls=format!("{id}-list")
                aria-activedescendant=move || active.get().filter(|_| open.get()).map(option_id)
                data-person=move || selected.get().map(|id| id.to_string())
                prop:value=move || query.get().unwrap_or_else(|| chosen().map(|p| p.text()).unwrap_or_default())
                on:focus=move |_| show()
                on:click=move |_| if !open.get_untracked() { show() }
                on:input=move |ev| { query.set(Some(event_target_value(&ev))); active.set(None); open.set(true); }
                on:blur=move |_| close()
                on:keydown=keys/>
            <crate::widgets::Icon name="down"/>
            <Show when=move || open.get()>
                // The field keeps the focus while the list is clicked or scrolled.
                <div id=format!("{id}-list") class="picker-list" role="listbox" aria-label={t("Personen")} on:mousedown=|ev| ev.prevent_default()>
                    {move || found.get().into_iter().take(SHOWN).enumerate().map(|(index, p)| {
                        let person = p.id;
                        view! {
                            <div id=option_id(index) role="option" class="picker-item" class:on=move || active.get() == Some(index)
                                data-person=person.to_string() aria-selected=(selected.get() == Some(person)).to_string()
                                on:click=move |_| pick(person)>
                                <b>{p.name.clone()}</b><small>{p.hint()}</small>
                            </div>
                        }
                    }).collect_view()}
                    {move || {
                        let total = found.with(Vec::len);
                        if total == 0 {
                            Some(view! { <p class="picker-note" role="status">{t("Niemand gefunden. Gesucht wird in Name, Personalnummer und Bereich.").to_string()}</p> })
                        } else {
                            (total > SHOWN).then(|| view! { <p class="picker-note" role="status">{tf!("{} weitere. Bitte die Suche eingrenzen.", total - SHOWN)}</p> })
                        }
                    }}
                </div>
            </Show>
        </div>
    }
}

/// Keep the marked entry visible inside the list; the page itself stays where it is.
fn scroll_to_option(id: Option<String>) {
    use wasm_bindgen::JsCast;
    let find =
        |id: String| web_sys::window()?.document()?.get_element_by_id(&id)?.dyn_into::<web_sys::HtmlElement>().ok();
    let Some(option) = id.and_then(find) else { return };
    let Some(list) = option.parent_element() else { return };
    let (top, height) = (option.offset_top(), option.offset_height());
    if top < list.scroll_top() {
        list.set_scroll_top(top);
    } else if top + height > list.scroll_top() + list.client_height() {
        list.set_scroll_top(top + height - list.client_height());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> Vec<Choice> {
        let one = |id, name: &str, number: &str, area: &str| Choice {
            id,
            name: name.into(),
            number: number.into(),
            area: area.into(),
        };
        vec![
            one(1, "Anna Weber", "P-1001", "Einkauf"),
            one(2, "Jonas Weber", "P-1002", "Vertrieb"),
            one(3, "Übersee Müller", "", "Vertrieb"),
        ]
    }

    #[test]
    fn finds_by_name_number_and_area() {
        let ids = |query: &str| hits(&people(), query).iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(""), [1, 2, 3]);
        assert_eq!(ids("weber"), [1, 2]);
        assert_eq!(ids("  WEBER vert "), [2]);
        assert_eq!(ids("p-1001"), [1]);
        assert_eq!(ids("übersee"), [3]);
        assert_eq!(ids("vertrieb"), [2, 3]);
        assert!(ids("weber produktion").is_empty());
    }

    #[test]
    fn hint_leaves_out_a_missing_number() {
        assert_eq!(people()[1].hint(), "P-1002 · Vertrieb");
        assert_eq!(people()[2].hint(), "Vertrieb");
    }

    #[test]
    fn arrow_keys_go_round() {
        assert_eq!(step(None, "ArrowDown", 3), Some(0));
        assert_eq!(step(None, "ArrowUp", 3), Some(2));
        assert_eq!(step(Some(2), "ArrowDown", 3), Some(0));
        assert_eq!(step(Some(0), "ArrowUp", 3), Some(2));
        assert_eq!(step(Some(1), "Home", 3), Some(0));
        assert_eq!(step(Some(1), "End", 3), Some(2));
        assert_eq!(step(None, "ArrowDown", 0), None);
    }
}
