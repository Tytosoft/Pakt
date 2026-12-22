//! New request: choose rights and roles for a person by category (or as tiles or a table) and submit them as one
//! request. The form is in a side window ("Antragsübersicht"); its state lives in the app, so neither closing the window
//! nor looking something up on another page loses it. Segregation of duties is resolved before sending: for each
//! conflict one chooses what stays.
//! Internally the selection is called cart.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::RightKind;
use model::dto::{
    AreaAccess, AreaKind, CartCheck, CartConflict, CartCost, CartInput, ConflictSide, NewBatch, RequestView, ShopItem,
    ShopPage as ShopData, ShopState, Status,
};

use crate::api;
use crate::filters::{Filter, FilterBar, Search, all_and, opts};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views};
use crate::pages::{focus_id, german_date, loading};
use crate::picker::{Choice, PersonPicker};
use crate::state::{AppState, Page, use_app};
use crate::widgets::{Avatar, Icon, menu_click, menu_keys, tag_class};

/// Contents of the cart; lives in the state so that it survives browsing, and in the sessionStorage
/// of the tab so that it also survives reloading (after closing the tab it is empty).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cart {
    pub person: Option<i64>,
    pub keys: Vec<String>,
    /// Rights the person gives up in the same request.
    pub give_up: Vec<(i64, String)>,
}

/// Most rights and roles per request, the same limit as on the server.
const MOST: usize = 25;

impl Cart {
    /// Add an entry (never twice); false if the request is already full.
    fn add(&mut self, key: &str) -> bool {
        if self.keys.iter().any(|k| k == key) {
            return true;
        }
        if self.keys.len() >= MOST {
            return false;
        }
        self.keys.push(key.to_string());
        true
    }

    /// Nothing chosen and nothing to give up.
    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.give_up.is_empty()
    }
}

/// Categories in the order of the page. Roles have no kind and form their own category.
const GROUPS: [Option<RightKind>; 8] = [
    Some(RightKind::Folder),
    Some(RightKind::Mailbox),
    None,
    Some(RightKind::Group),
    Some(RightKind::App),
    Some(RightKind::License),
    Some(RightKind::Remote),
    Some(RightKind::Other),
];

fn group_id(kind: Option<RightKind>) -> &'static str {
    kind.map_or("rollen", RightKind::slug)
}

fn group_label(kind: Option<RightKind>) -> &'static str {
    t(kind.map_or("Rollen", RightKind::label))
}

/// The same symbols as on the entries (`key_icon`), so that category and content match.
fn group_icon(kind: Option<RightKind>) -> &'static str {
    match kind {
        None => "layers",
        Some(RightKind::Group) => "cloud",
        Some(RightKind::App) => "clipboard",
        Some(kind) => kind.icon(),
    }
}

/// Which categories are open. `chosen` is empty until someone opens or closes one: then the first one with hits is
/// open. While searching all are open except those closed since; afterwards the earlier state counts again.
#[derive(Clone, Debug, Default, PartialEq)]
struct Opened {
    chosen: Option<Vec<&'static str>>,
    closed: Vec<&'static str>,
}

impl Opened {
    fn is_open(&self, id: &str, visible: &[&'static str], searching: bool) -> bool {
        if searching {
            return !self.closed.contains(&id);
        }
        match &self.chosen {
            Some(list) if list.is_empty() || list.iter().any(|open| visible.contains(open)) => list.contains(&id),
            // Nobody has chosen yet, or a filter hides everything that was open.
            _ => visible.first() == Some(&id),
        }
    }

    fn toggle(&mut self, id: &'static str, visible: &[&'static str], searching: bool) {
        if searching {
            match self.closed.iter().position(|closed| *closed == id) {
                Some(i) => {
                    self.closed.remove(i);
                }
                None => self.closed.push(id),
            }
            return;
        }
        let open = self.is_open(id, visible, false);
        let mut list: Vec<&'static str> = self.chosen.take().unwrap_or_default();
        list.extend(visible.first().filter(|first| !list.iter().any(|o| visible.contains(o)) && !list.contains(first)));
        if open {
            list.retain(|o| *o != id);
            // The last visible one was closed: without this the first one would open again at once.
            if !list.iter().any(|o| visible.contains(o)) {
                list.clear();
            }
        } else if !list.contains(&id) {
            list.push(id);
        }
        self.chosen = Some(list);
    }
}

fn reason_fault(reason: &str) -> Option<String> {
    (reason.trim().chars().count() < 3)
        .then(|| t("Bitte eine Begründung mit mindestens drei Zeichen angeben.").to_string())
}

/// `first` and `last` as YYYY-MM-DD; without a value only a missing mandatory date is a fault.
fn until_fault(value: &str, required: bool, first: &str, last: &str) -> Option<String> {
    if value.is_empty() {
        return required.then(|| t("Bitte ein Enddatum angeben.").to_string());
    }
    // ISO dates compare like text.
    (value < first || value > last)
        .then(|| tf!("Bitte ein Datum vom {} bis {} wählen.", german_date(first), german_date(last)))
}

fn hours_fault(value: &str, most: i32) -> Option<String> {
    let valid = value.trim().parse::<i32>().is_ok_and(|hours| (1..=most).contains(&hours));
    (!valid).then(|| tf!("Bitte ganze Stunden von 1 bis {} angeben.", most))
}

/// Hours that all selected privileged rights allow; `None` if there is none.
fn hours_limit(items: &[ShopItem]) -> Option<i32> {
    items.iter().filter(|i| i.privileged).map(|i| i.max_hours.unwrap_or(8)).min()
}

/// Company an area belongs to, if the account sees it; an area that is itself a company needs no second name.
fn firm_of(areas: &[AreaAccess], area: i64) -> Option<String> {
    let find = |id: i64| areas.iter().find(|a| a.id == id);
    let mut current = find(area).filter(|a| a.kind == AreaKind::Unit)?;
    // Limited, in case the data ever contains a loop.
    for _ in 0..areas.len() {
        current = find(current.parent?)?;
        if current.kind != AreaKind::Unit {
            return Some(current.name.clone());
        }
    }
    None
}

const CART_KEY: &str = "pakt-warenkorb";

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.session_storage().ok().flatten())
}

/// Cart from the sessionStorage (empty if there is none or it is unreadable).
pub fn stored_cart() -> Cart {
    session_storage()
        .and_then(|s| s.get_item(CART_KEY).ok().flatten())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Keep the cart in the sessionStorage; an empty cart deletes the entry.
pub fn keep_cart(cart: &Cart) {
    let Some(storage) = session_storage() else { return };
    if cart.keys.is_empty() && cart.give_up.is_empty() && cart.person.is_none() {
        let _ = storage.remove_item(CART_KEY);
    } else if let Ok(text) = serde_json::to_string(cart) {
        let _ = storage.set_item(CART_KEY, &text);
    }
}

fn key_icon(item: &ShopItem) -> &'static str {
    if item.role_id.is_some() { "layers" } else { item.system.icon() }
}

fn cost_per_month(item: &ShopItem) -> Option<String> {
    item.monthly_cost.map(|cost| tf!("{} € im Monat", crate::admin::money_input(cost)))
}

fn meta(item: &ShopItem) -> String {
    let mut parts = facts(item);
    parts.extend(cost_per_month(item));
    parts.join(", ")
}

/// System, level and limits: everything about the right itself except the price.
fn facts(item: &ShopItem) -> Vec<String> {
    let mut parts = Vec::new();
    if item.role_id.is_none() {
        parts.push(format!("{}, {}", t(item.system.label()), item.level));
    }
    if let Some(hours) = item.max_hours.filter(|_| item.privileged) {
        parts.push(tf!("privilegiert, höchstens {} Stunden", hours));
    }
    if let Some(days) = item.max_days {
        parts.push(tf!("höchstens {} Tage", days));
    }
    parts
}

fn toggle(st: AppState, key: &str) {
    if st.cart.with_untracked(|c| c.keys.iter().any(|k| k == key)) {
        st.cart.update(|c| c.keys.retain(|k| k != key));
    } else if st.cart.with_untracked(|c| c.keys.len() >= MOST) {
        full(st);
    } else {
        st.cart.update(|c| {
            c.add(key);
        });
    }
}

fn full(st: AppState) {
    st.fail(t("Ein Antrag enthält höchstens 25 Rechte und Rollen. Stelle für weitere einen zweiten Antrag."));
}

/// How the categories are folded; survives choosing, filtering and the side window.
#[derive(Clone, Copy)]
struct Folds {
    groups: RwSignal<Opened>,
    /// Entries whose details are shown.
    details: RwSignal<Vec<String>>,
    searching: Memo<bool>,
}

/// The form of the request. It lives in the state like the selection, so that closing the window or changing the page
/// keeps the input; it is never stored in the browser and belongs to one person.
#[derive(Clone, Copy)]
pub struct Draft {
    person: RwSignal<Option<i64>>,
    open: RwSignal<bool>,
    validation: RwSignal<Validation>,
    retry: RwSignal<u32>,
    accept: RwSignal<bool>,
    reason: RwSignal<String>,
    until: RwSignal<String>,
    hours: RwSignal<String>,
    busy: RwSignal<bool>,
    /// Submitting was tried: from then on faults are shown at the fields.
    tried: RwSignal<bool>,
}

impl Draft {
    pub fn new() -> Self {
        Self {
            person: RwSignal::new(None),
            open: RwSignal::new(false),
            validation: RwSignal::new(Validation::Empty),
            retry: RwSignal::new(0),
            accept: RwSignal::new(false),
            reason: RwSignal::new(String::new()),
            until: RwSignal::new(String::new()),
            hours: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            tried: RwSignal::new(false),
        }
    }

    /// Nothing of one person's request may reach the next.
    pub fn clear(self) {
        for text in [self.reason, self.until, self.hours] {
            text.try_set(String::new());
        }
        for flag in [self.open, self.accept, self.tried] {
            flag.try_set(false);
        }
    }

    /// Use the form for this person: input for someone else is dropped.
    fn bind(self, person: Option<i64>) {
        if self.person.get_untracked() != person {
            self.clear();
            self.person.set(person);
        }
    }

    /// Close the side window; the focus returns to the button that opened it, or to the list if that is disabled.
    fn close(self, st: AppState) {
        self.open.set(false);
        let back = if st.cart.with_untracked(Cart::is_empty) { "shop-search" } else { "cart-open" };
        request_animation_frame(move || focus_id(back));
    }
}

#[component]
pub fn ShopPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<ShopData>);
    let query = RwSignal::new(String::new());
    let kind = RwSignal::new(String::new());
    let risk = RwSignal::new(String::new());
    let colleague = RwSignal::new(String::new());
    let state = RwSignal::new(String::new());
    let layout = RwSignal::new("kategorien".to_string());
    let person = Memo::new(move |_| st.cart.with(|c| c.person));
    let draft = st.draft;
    // The page starts with the list, not with the window that was open when it was left.
    draft.open.set(false);
    let folds = Folds {
        groups: RwSignal::new(Opened::default()),
        details: RwSignal::new(Vec::new()),
        searching: Memo::new(move |_| query.with(|q| !q.trim().is_empty())),
    };
    Effect::new(move |prev: Option<Option<i64>>| {
        let now = person.get();
        draft.bind(now);
        if prev.is_some_and(|before| before != now) {
            folds.groups.set(Opened::default());
            folds.details.set(Vec::new());
        }
        now
    });
    // A new search starts with everything open.
    Effect::new(move |_| {
        if !folds.searching.get() {
            folds.groups.update(|g| g.closed.clear());
        }
    });
    check_selection(st, data, draft);
    let escape = window_event_listener(leptos::ev::keydown, move |event| {
        // Only if no other dialog lies on top (e.g. the notice before the session ends).
        if event.key() == "Escape"
            && draft.open.get_untracked()
            && crate::app::top_dialog().is_some_and(|id| id == "cart")
        {
            draft.close(st);
        }
    });
    on_cleanup(move || escape.remove());
    let seq = StoredValue::new(0u32);
    Effect::new(move |prev: Option<Option<i64>>| {
        st.revision.get();
        let current = person.get();
        let mine = seq.get_value() + 1;
        seq.set_value(mine);
        // Drop the previous person's data so it is never shown under the new one.
        if prev.is_some_and(|p| p != current) {
            data.set(None);
        }
        let Some(id) = current else {
            data.set(None);
            return current;
        };
        spawn_local(async move {
            let result = api::get::<ShopData>(&format!("/api/shop/{id}")).await;
            // Ignore responses for a person or revision that is no longer current.
            if seq.try_get_value() != Some(mine) {
                return;
            }
            match result {
                Ok(page) => {
                    // What has meanwhile been granted or requested drops out of the selection.
                    let free: Vec<String> =
                        page.items.iter().filter(|i| i.state == ShopState::Free).map(|i| i.key.clone()).collect();
                    st.cart.update(|c| c.keys.retain(|k| free.contains(k)));
                    data.try_set(Some(page));
                }
                Err(err) => {
                    // Only if the person is out of reach; after a network error the selection must still be there.
                    if matches!(err.code(), "not_found" | "forbidden") {
                        st.cart.set(Cart::default());
                    }
                    st.handle(err);
                }
            }
        });
        current
    });
    let persons = move || {
        let mut list: Vec<Choice> = st
            .persons
            .get()
            .into_iter()
            .filter(|p| p.my_level.can_request() && !matches!(p.status, Status::Left | Status::Suspended))
            .map(|p| Choice { id: p.id, name: p.name, number: p.personnel_no, area: p.area_name })
            .collect();
        list.sort_by_key(|p| p.name.to_lowercase());
        list
    };
    let people = Memo::new(move |_| persons());
    let rows = move || -> Vec<ShopItem> {
        let Some(d) = data.get() else { return Vec::new() };
        let q = query.get().trim().to_lowercase();
        let like: Option<Vec<String>> = colleague
            .get()
            .parse::<i64>()
            .ok()
            .and_then(|id| d.colleagues.iter().find(|c| c.id == id).map(|c| c.keys.clone()));
        let mut list: Vec<ShopItem> = d
            .items
            .into_iter()
            .filter(|i| {
                kind.with(|k| match (k.as_str(), i.kind) {
                    ("", _) => true,
                    ("rollen", None) => true,
                    (slug, Some(item)) => item.slug() == slug,
                    _ => false,
                })
            })
            .filter(|i| risk.with(|r| r.is_empty() || r == i.risk.slug()))
            .filter(|i| like.as_ref().is_none_or(|keys| keys.contains(&i.key)))
            .filter(|i| match state.get().as_str() {
                "free" => i.state == ShopState::Free,
                "team" => i.peers > 0 && i.state == ShopState::Free,
                "held" => i.state == ShopState::Held,
                _ => true,
            })
            .filter(|i| {
                q.is_empty()
                    || i.title.to_lowercase().contains(&q)
                    || i.description.to_lowercase().contains(&q)
                    || i.section.to_lowercase().contains(&q)
                    || i.contents.iter().any(|c| c.to_lowercase().contains(&q))
            })
            .collect();
        list.sort_by(|a, b| b.peers.cmp(&a.peers).then(a.title.to_lowercase().cmp(&b.title.to_lowercase())));
        list
    };
    // Types with entries, in a fixed order; roles first.
    let kinds = move || {
        data.with(|d| {
            let items = d.as_ref().map(|d| d.items.as_slice()).unwrap_or_default();
            let mut list: Vec<(String, String)> = Vec::new();
            if items.iter().any(|i| i.kind.is_none()) {
                list.push(("rollen".to_string(), t("Rollen").to_string()));
            }
            list.extend(
                RightKind::ALL
                    .into_iter()
                    .filter(|k| items.iter().any(|i| i.kind == Some(*k)))
                    .map(|k| (k.slug().to_string(), t(k.label()).to_string())),
            );
            list
        })
    };
    let add_all = move |_| {
        let keys: Vec<String> = rows().into_iter().filter(|i| i.state == ShopState::Free).map(|i| i.key).collect();
        let mut all = true;
        st.cart.update(|c| all = keys.iter().all(|key| c.add(key)));
        if !all {
            full(st);
        }
    };
    let table = move || {
        let mut out = Table::new(&[
            t("Titel"),
            t("Abschnitt"),
            t("System"),
            t("Stufe"),
            t("Risiko"),
            t("Owner"),
            t("Im Team"),
            t("Stand"),
        ]);
        for i in rows() {
            let status = match i.state {
                ShopState::Free => String::new(),
                ShopState::Held => tf!("hat die Person ({})", i.held_via),
                ShopState::Open => t("beantragt").to_string(),
            };
            let system = if i.role_id.is_some() { t("Rolle") } else { t(i.system.label()) };
            out.row(vec![
                i.title.clone(),
                i.section.clone(),
                system.into(),
                i.level.clone(),
                t(i.risk.label()).into(),
                i.owner_name.clone(),
                i.peers.to_string(),
                status,
            ]);
        }
        out
    };
    let fields = vec![("suche", query), ("art", kind), ("risiko", risk), ("stand", state), ("darstellung", layout)];
    // Only the change between these states redraws the page; reloaded data must not close filters or the window.
    let missing = Memo::new(move |_| data.with(|d| d.is_none()));
    let colleagues = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| {
                    d.colleagues.iter().map(|c| (c.id.to_string(), format!("{} · {}", c.name, c.function))).collect()
                })
                .unwrap_or_else(Vec::<(String, String)>::new)
        })
    });
    let wishes = move || st.cart.with(|c| c.keys.len());
    let leaving = move || st.cart.with(|c| c.give_up.len());
    view! {
        <div class="pg shop-page">
            <header class="pg-head">
                <h1>{t("Neuer Antrag")}</h1>
                <div class="shop-for">
                    <div class="flt shop-person">
                        <label for="shop-person">{t("Für wen")}</label>
                        <PersonPicker id="shop-person" people=people selected=person on_pick=move |id| {
                            st.cart.set(Cart { person: Some(id), ..Default::default() });
                            colleague.set(String::new());
                        }/>
                    </div>
                    {move || person.get().map(|_| view! {
                        <button id="cart-open" type="button" class="btn pri" aria-haspopup="dialog" aria-expanded=move || draft.open.get().to_string()
                            disabled=move || missing.get() || st.cart.with(Cart::is_empty)
                            on:click=move |_| { draft.open.set(true); request_animation_frame(|| focus_id("cart")); }>
                            <Icon name="file"/>{t("Zum Antrag")}
                            <span class="shop-n" aria-label=move || tf!("{} ausgewählt", wishes())>{wishes}</span>
                            {move || (leaving() > 0).then(|| view! { <span class="shop-n">{give_up_text(leaving())}</span> })}
                        </button>
                    })}
                </div>
            </header>
            {move || if person.get().is_none() {
                view! {
                    <p class="pg-empty">{if people.with(Vec::is_empty) {
                        t("Für Anträge braucht es die Stufe „Anfragen“ in einem Bereich.")
                    } else {
                        t("Wähle zuerst, für wen du etwas beantragst. Du siehst dann, was die Person schon hat und was im Team üblich ist.")
                    }}</p>
                }.into_any()
            } else if missing.get() {
                loading()
            } else {
                view! {
                    <div class="shop">
                        <div class="shop-bar">
                            <h2>{t("Rechte und Rollen")}</h2>
                            <span class="shop-count" role="status">{move || match rows().len() { 1 => t("1 Treffer").to_string(), n => tf!("{} Treffer", n) }}</span>
                            <ViewMenu layout=layout/>
                            <ExportMenu list="Katalog" table=move |_| table()/>
                        </div>
                        <FilterBar
                            search=Search { signal: query, id: "shop-search", placeholder: "Rechte und Rollen suchen", label: "Rechte und Rollen durchsuchen" }
                            lead=move || view! {
                                <span class="shop-pop">
                                    <select id="shop-state" aria-label={t("Stand")} on:change=move |ev| state.set(event_target_value(&ev))>
                                        {[("", "Alle"), ("free", "Noch nicht vorhanden"), ("team", "Im Team üblich"), ("held", "Schon vorhanden")].into_iter().map(|(value, label)| view! {
                                            <option value=value selected=move || state.get() == value>{t(label)}</option>
                                        }).collect_view()}
                                    </select>
                                    <Icon name="down"/>
                                </span>
                            }
                            filters={
                                let mut list = vec![
                                    Filter::select("Art", "shop-kind", kind, move || all_and(kinds())),
                                    Filter::select("Risiko", "shop-risk", risk, || opts(&[("", "alle"), ("low", "gering"), ("medium", "mittel"), ("high", "hoch")])),
                                ];
                                if colleagues.with_untracked(|c| !c.is_empty()) {
                                    list.push(Filter::select("Wie Teamkollege", "shop-colleague", colleague, move || {
                                        std::iter::once((String::new(), "–".to_string())).chain(colleagues.get()).collect()
                                    }));
                                }
                                list
                            }
                            views=Views::new("katalog", fields.clone(), None).labelled("Gespeicherte Ansicht")
                        />
                        {move || (!colleague.get().is_empty()).then(|| view! {
                            <div class="shop-all">
                                <button id="shop-add-all" class="btn" on:click=add_all><Icon name="plus"/>{t("Alle fehlenden Berechtigungen hinzufügen")}</button>
                            </div>
                        })}
                        {move || {
                            let list = rows();
                            if list.is_empty() {
                                return view! { <p class="pg-empty">{t("Nichts gefunden. Suche oder Filter ändern.")}</p> }.into_any();
                            }
                            match layout.get().as_str() {
                                "kacheln" => view! { <div class="shop-grid">{list.into_iter().map(|i| tile(st, i)).collect_view()}</div> }.into_any(),
                                "tabelle" => view! { <div class="list shop-table">{list.into_iter().map(|i| line(st, i)).collect_view()}</div> }.into_any(),
                                _ => categories(st, folds, list),
                            }
                        }}
                    </div>
                }.into_any()
            }}
            <Show when=move || draft.open.get() && !missing.get()><CartDialog data=data draft=draft/></Show>
        </div>
    }
}

/// How the entries are shown. A menu instead of three buttons, because most people never change it.
#[component]
fn ViewMenu(layout: RwSignal<String>) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <div class="amenu" on:keydown=move |ev| menu_keys(&ev, open)>
            <button id="shop-view" type="button" class="btn amenu-btn" aria-haspopup="menu" aria-expanded=move || open.get().to_string()
                on:click=move |ev| menu_click(&ev, open)>
                <Icon name="grid"/>{t("Ansicht")}<Icon name="down"/>
            </button>
            <Show when=move || open.get()>
                <div class="amenu-scrim" on:click=move |_| open.set(false)></div>
                <div class="amenu-list" role="menu" aria-label={t("Ansicht")}>
                    {[
                        ("kategorien", "Kategorien", "Nach Art gruppiert zum Aufklappen"),
                        ("kacheln", "Kacheln", "Jeder Eintrag als eigenes Feld"),
                        ("tabelle", "Tabelle", "Alle Einträge untereinander"),
                    ].into_iter().map(|(value, label, hint)| {
                        let on = move || layout.with(|l| l == value);
                        view! {
                            <button type="button" role="menuitemradio" class="amenu-item shop-view" data-value=value aria-checked=move || on().to_string()
                                on:click=move |_| { layout.set(value.into()); open.set(false); focus_id("shop-view"); }>
                                <b>{t(label)}{move || on().then(|| view! { <Icon name="check"/> })}</b><small>{t(hint)}</small>
                            </button>
                        }
                    }).collect_view()}
                </div>
            </Show>
        </div>
    }
}

/// The hits by category. The order within a category is that of `rows`.
fn categories(st: AppState, folds: Folds, list: Vec<ShopItem>) -> AnyView {
    let groups: Vec<(Option<RightKind>, Vec<ShopItem>)> = GROUPS
        .into_iter()
        .map(|kind| (kind, list.iter().filter(|i| i.kind == kind).cloned().collect::<Vec<_>>()))
        .filter(|(_, items)| !items.is_empty())
        .collect();
    let visible: Vec<&'static str> = groups.iter().map(|(kind, _)| group_id(*kind)).collect();
    let visible = StoredValue::new(visible);
    let sections = groups.into_iter().map(|(kind, items)| {
        let id = group_id(kind);
        let open = Memo::new(move |_| {
            visible.with_value(|v| folds.groups.with(|g| g.is_open(id, v, folds.searching.get())))
        });
        let keys: Vec<String> = items.iter().map(|i| i.key.clone()).collect();
        let chosen = Memo::new(move |_| st.cart.with(|c| keys.iter().filter(|k| c.keys.contains(k)).count()));
        let count = items.len();
        let items = StoredValue::new(items);
        view! {
            <section class="cat-group" data-group=id>
                <h3>
                    <button type="button" class="cat-head" aria-expanded=move || open.get().to_string() aria-controls=format!("cat-{id}")
                        on:click=move |_| visible.with_value(|v| folds.groups.update(|g| g.toggle(id, v, folds.searching.get_untracked())))>
                        <span class="cat-ico"><Icon name=group_icon(kind)/></span>
                        <span class="cat-title">{group_label(kind)}</span>
                        <span class="cat-n">{count}</span>
                        <span class="cat-chosen">{move || match chosen.get() { 0 => String::new(), n => tf!("{} ausgewählt", n) }}</span>
                        {move || view! { <Icon name=if open.get() { "down" } else { "chevron" }/> }}
                    </button>
                </h3>
                <ul id=format!("cat-{id}") class="cat-rows" hidden=move || !open.get()>
                    {move || open.get().then(|| items.get_value().into_iter().map(|i| entry(st, folds, i)).collect_view())}
                </ul>
            </section>
        }
    });
    view! { <div class="cat-list">{sections.collect_view()}</div> }.into_any()
}

/// One right or role in its category: the arrow shows the details, the button chooses.
fn entry(st: AppState, folds: Folds, item: ShopItem) -> impl IntoView {
    let (key, key2, key3) = (item.key.clone(), item.key.clone(), item.key.clone());
    let inside = Memo::new(move |_| st.cart.with(|c| c.keys.contains(&key)));
    let open = Memo::new(move |_| folds.details.with(|d| d.contains(&key2)));
    let id = format!("cat-more-{}", item.key);
    let more = StoredValue::new(item.clone());
    view! {
        <li class={if item.state == ShopState::Free { "cat-row" } else { "cat-row off" }} class:on=move || inside.get()>
            <button type="button" class="icon-btn cat-more" aria-expanded=move || open.get().to_string() aria-controls=id.clone()
                aria-label=tf!("Details zu {}", item.title)
                on:click=move |_| folds.details.update(|d| match d.iter().position(|k| *k == key3) {
                    Some(i) => { d.remove(i); }
                    None => d.push(key3.clone()),
                })>
                {move || view! { <Icon name=if open.get() { "down" } else { "chevron" }/> }}
            </button>
            <b class="cat-name">{item.title.clone()}</b>
            <span class="shop-cost">{cost_per_month(&item)}</span>
            <span class={tag_class(item.risk.tone())}>{tf!("Risiko {}", t(item.risk.label()))}</span>
            <span class="cat-pick">{pick(st, &item)}</span>
            <div id=id class="cat-info" hidden=move || !open.get()>
                {move || open.get().then(|| more.with_value(info))}
            </div>
        </li>
    }
}

/// Everything known about an entry, except what its row already shows.
fn info(item: &ShopItem) -> AnyView {
    let facts = facts(item).join(", ");
    let owner = item.owner_name.clone();
    let contents = item.contents.join(", ");
    view! {
        {(!item.description.is_empty()).then(|| view! { <p>{item.description.clone()}</p> })}
        <dl>
            {(!facts.is_empty()).then(|| view! { <dt>{t("System")}</dt><dd>{facts}</dd> })}
            {(!contents.is_empty()).then(|| view! { <dt>{t("Enthält")}</dt><dd>{contents}</dd> })}
            {(!owner.is_empty()).then(|| view! { <dt>{t("Owner")}</dt><dd>{owner}</dd> })}
            {peers_text(item).map(|text| view! { <dt>{t("Im Team")}</dt><dd>{text}</dd> })}
            <dt>{t("Freigabeweg")}</dt><dd>{crate::chain::approval_chain_plan(&item.steps)}</dd>
        </dl>
    }
    .into_any()
}

/// Button or status of an entry.
fn pick(st: AppState, item: &ShopItem) -> AnyView {
    match item.state {
        ShopState::Held => view! { <span class="tag neutral">{if item.held_via == "direkt" { t("vorhanden").to_string() } else { tf!("vorhanden, {}", crate::i18n::tr(&item.held_via)) }}</span> }.into_any(),
        ShopState::Open => view! { <span class="tag info">{t("beantragt")}</span> }.into_any(),
        ShopState::Free => {
            let (key, key2, title) = (item.key.clone(), item.key.clone(), item.title.clone());
            let inside = Memo::new(move |_| st.cart.with(|c| c.keys.contains(&key)));
            view! {
                <button type="button" class=move || if inside.get() { "btn shop-pick on" } else { "btn shop-pick" } aria-pressed=move || inside.get().to_string()
                    aria-label=move || if inside.get() { tf!("Ausgewählt: {}", title) } else { tf!("Hinzufügen: {}", title) }
                    aria-description=move || inside.get().then(|| t("Aus der Auswahl entfernen"))
                    data-hint=move || inside.get().then(|| t("Aus der Auswahl entfernen"))
                    on:click=move |_| toggle(st, &key2)>
                    {move || if inside.get() { view! { <Icon name="check"/>{t("Ausgewählt")} }.into_any() } else { view! { <Icon name="plus"/>{t("Hinzufügen")} }.into_any() }}
                </button>
            }
            .into_any()
        }
    }
}

/// Second level of a tile: what only matters once one is interested in the entry.
fn details(item: &ShopItem) -> impl IntoView + use<> {
    let facts = facts(item).join(", ");
    let contents = item.contents.join(", ");
    let owner = item.owner_name.clone();
    view! {
        <details class="shop-more">
        <summary aria-label=tf!("Details zu {}", item.title)>{t("Details")}</summary>
        {(!facts.is_empty()).then(|| view! { <small class="muted">{facts}</small> })}
        {crate::chain::approval_chain_plan(&item.steps)}
        {(!owner.is_empty()).then(|| view! { <small class="muted">{tf!("Owner: {}", owner)}</small> })}
        {(!contents.is_empty()).then(|| view! { <small class="muted">{tf!("Enthält: {}", contents)}</small> })}
        </details>
    }
}

/// Today plus `days` days as YYYY-MM-DD.
fn in_days(days: i32) -> String {
    let now = js_sys::Date::new_0();
    let start = js_sys::Date::utc(now.get_full_year() as f64, now.get_month() as f64)
        + (now.get_date() as f64 - 1.0 + days as f64) * 86_400_000.0;
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(start));
    format!("{:04}-{:02}-{:02}", date.get_utc_full_year(), date.get_utc_month() + 1, date.get_utc_date())
}

fn peers_text(item: &ShopItem) -> Option<String> {
    (item.peers > 0).then(|| {
        if item.peers == 1 { t("1 im Team hat es").to_string() } else { tf!("{} im Team haben es", item.peers) }
    })
}

fn tile(st: AppState, item: ShopItem) -> impl IntoView {
    let key = item.key.clone();
    let inside = Memo::new(move |_| st.cart.with(|c| c.keys.contains(&key)));
    view! {
        <article class={if item.state == ShopState::Free { "shop-tile" } else { "shop-tile off" }} class:on=move || inside.get()>
            <header>
                <span class={format!("gr-ico s-{}", item.system.slug())}><Icon name=key_icon(&item)/></span>
                <span class={tag_class(item.risk.tone())}>{tf!("Risiko {}", t(item.risk.label()))}</span>
            </header>
            <h3>{item.title.clone()}</h3>
            {(!item.description.is_empty()).then(|| view! { <p>{item.description.clone()}</p> })}
            {cost_per_month(&item).map(|cost| view! { <b class="shop-cost">{cost}</b> })}
            {details(&item)}
            <footer>
                {peers_text(&item).map(|text| view! { <small class="shop-peers"><Icon name="users"/>{text}</small> })}
                {pick(st, &item)}
            </footer>
        </article>
    }
}

fn line(st: AppState, item: ShopItem) -> impl IntoView {
    view! {
        <div class={if item.state == ShopState::Free { "list-row" } else { "list-row off" }}>
            <span><b>{item.title.clone()}</b><small>{item.description.clone()}</small></span>
            <span>{meta(&item)}<small>{peers_text(&item).unwrap_or_default()}</small></span>
            <span class={tag_class(item.risk.tone())}>{tf!("Risiko {}", t(item.risk.label()))}</span>
            <span>{pick(st, &item)}</span>
        </div>
    }
}

/// Only the exact selection returned by a successful check can be submitted.
#[derive(Clone)]
enum Validation {
    Empty,
    Pending,
    Failed,
    Checked(Cart, CartCheck),
}

impl Validation {
    fn allows(&self, cart: &Cart, accepted: bool) -> bool {
        matches!(self, Self::Checked(checked, CartCheck { conflicts, .. })
            if checked == cart && (conflicts.is_empty() || (accepted && conflicts.iter().all(|c| c.exception_allowed))))
    }
}

/// The chosen entries, in the order in which they were chosen.
fn chosen(st: AppState, data: RwSignal<Option<ShopData>>) -> Vec<ShopItem> {
    let keys = st.cart.with(|c| c.keys.clone());
    data.with(|d| {
        d.as_ref()
            .map(|d| keys.iter().filter_map(|k| d.items.iter().find(|i| i.key == *k).cloned()).collect())
            .unwrap_or_default()
    })
}

/// Check for segregation of duties again on every change, also while the side window is closed.
fn check_selection(st: AppState, data: RwSignal<Option<ShopData>>, draft: Draft) {
    let Draft { validation, retry, accept, .. } = draft;
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        retry.get();
        accept.set(false);
        let cart = st.cart.get();
        let mine = seq.get_value() + 1;
        seq.set_value(mine);
        let items = chosen(st, data);
        let Some(person_id) = cart.person.filter(|_| !items.is_empty()) else {
            validation.set(Validation::Empty);
            return;
        };
        validation.set(Validation::Pending);
        let body = CartInput {
            person_id,
            items: items.iter().map(|i| i.batch()).collect(),
            give_up: cart.give_up.iter().map(|g| g.0).collect(),
        };
        spawn_local(async move {
            let result = api::post::<_, CartCheck>("/api/shop/check", &st.csrf(), &body).await;
            // A newer selection has its own check.
            if seq.try_get_value() != Some(mine) {
                return;
            }
            match result {
                Ok(check) => {
                    validation.try_set(Validation::Checked(cart, check));
                }
                Err(err) => {
                    validation.try_set(Validation::Failed);
                    st.handle(err);
                }
            }
        });
    });
}

/// A date the browser could not read counts as empty in the value; without this it would pass for "no end date".
fn unreadable_date() -> bool {
    use wasm_bindgen::JsCast;
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("cart-until"))
        .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| input.validity().bad_input())
}

/// The request in a side window: what was chosen, what it means, and the form.
#[component]
fn CartDialog(data: RwSignal<Option<ShopData>>, draft: Draft) -> impl IntoView {
    let st = use_app();
    let Draft { validation, retry, accept, reason, until, hours, busy, tried, .. } = draft;
    let chosen = move || chosen(st, data);
    let has_normal = Memo::new(move |_| chosen().iter().any(|i| !i.privileged));
    // Shortest maximum duration in the selection: then the expiry date is mandatory.
    let limit = Memo::new(move |_| duration_limit(&chosen()));
    let hours_most = Memo::new(move |_| hours_limit(&chosen()));
    let count = move || st.cart.with(|c| c.keys.len());
    let ready = move || !busy.get() && st.cart.with(|cart| validation.with(|v| v.allows(cart, accept.get())));
    let last_day = move || in_days(limit.with(|l| l.as_ref().map_or(3650, |l| l.0)));
    let bad_date = RwSignal::new(false);
    let reason_error = Memo::new(move |_| tried.get().then(|| reason.with(|r| reason_fault(r))).flatten());
    let until_error = Memo::new(move |_| {
        let value = until.get();
        if !tried.get() || !has_normal.get() {
            None
        } else if value.is_empty() && bad_date.get() {
            Some(t("Bitte ein vollständiges Datum angeben.").to_string())
        } else {
            until_fault(&value, limit.with(Option::is_some), &in_days(1), &last_day())
        }
    });
    let hours_error = Memo::new(move |_| {
        hours_most.get().filter(|_| tried.get()).and_then(|most| hours.with(|h| hours_fault(h, most)))
    });
    // After an entry disappears its button is gone: keep the focus in the window.
    let refocus = || request_animation_frame(|| focus_id("cart-items"));
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if !ready() {
            return;
        }
        bad_date.set(unreadable_date());
        tried.set(true);
        let faulty = [
            (reason_error.get_untracked().is_some(), "cart-reason"),
            (until_error.get_untracked().is_some(), "cart-until"),
            (hours_error.get_untracked().is_some(), "cart-hours"),
        ];
        if let Some((_, field)) = faulty.into_iter().find(|(wrong, _)| *wrong) {
            focus_id(field);
            return;
        }
        let cart = st.cart.get_untracked();
        let Some(person_id) = cart.person else { return };
        let body = NewBatch {
            person_id,
            items: untrack(chosen).iter().map(|i| i.batch()).collect(),
            reason: reason.get_untracked(),
            valid_until: if has_normal.get_untracked() { until.get_untracked() } else { String::new() },
            hours: hours_most.get_untracked().and_then(|_| hours.get_untracked().trim().parse().ok()),
            give_up: cart.give_up.iter().map(|g| g.0).collect(),
            strict: true,
            accept_conflicts: accept.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, Vec<RequestView>>("/api/requests/batch", &st.csrf(), &body).await {
                Ok(list) => {
                    st.notify(tf!("Antrag gestellt: {} Positionen.", list.len()));
                    // Meanwhile someone else may have been chosen: their selection stays.
                    if st.cart.with_untracked(|c| *c == cart) {
                        st.cart.set(Cart { person: Some(person_id), ..Default::default() });
                        draft.clear();
                    }
                    st.reload();
                    st.go(Page::Requests);
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    let person = move || {
        data.with(|d| {
            d.as_ref().map(|d| {
                let p = &d.person;
                let firm = st.me.with(|me| me.as_ref().and_then(|me| firm_of(&me.areas, p.area_id)));
                let place = std::iter::once(p.area_name.clone()).chain(firm).collect::<Vec<_>>().join(" · ");
                view! {
                    <div class="cart-who">
                        <Avatar initials=p.initials.clone() id=p.id/>
                        <span><b>{p.name.clone()}</b><small class="muted">{place}</small></span>
                    </div>
                }
            })
        })
    };
    let entries = move || {
        let items = chosen();
        let give_up = st.cart.with(|c| c.give_up.clone());
        if items.is_empty() && give_up.is_empty() {
            return view! {
                <p class="cart-none">{t("Nichts ausgewählt. Geh zurück zur Auswahl und füge Rechte oder Rollen hinzu.")}</p>
            }
            .into_any();
        }
        view! {
            <ul class="cart-list">
                {items.into_iter().map(|i| {
                    let key = i.key.clone();
                    view! {
                        <li>
                            <span class="cart-ico"><Icon name=key_icon(&i)/></span>
                            <span><b>{i.title.clone()}</b><small class="muted">{origin(&i)}</small></span>
                            <button class="icon-btn" type="button" title={t("Aus der Auswahl entfernen")} aria-label=tf!("{} aus der Auswahl entfernen", i.title)
                                on:click=move |_| { toggle(st, &key); refocus(); }><Icon name="x"/></button>
                        </li>
                    }
                }).collect_view()}
                {give_up.into_iter().map(|(id, title)| view! {
                    <li class="give-up">
                        <span class="cart-ico"><Icon name="trash"/></span>
                        <span><b>{tf!("Abgeben: {}", title)}</b><small class="muted">{t("wird im selben Antrag entzogen")}</small></span>
                        <button class="icon-btn" type="button" title={t("Doch behalten")} aria-label=tf!("{} doch behalten", title)
                            on:click=move |_| { st.cart.update(|c| c.give_up.retain(|g| g.0 != id)); refocus(); }><Icon name="x"/></button>
                    </li>
                }).collect_view()}
            </ul>
        }
        .into_any()
    };
    let conflicts = move || {
        let list = match validation.get() {
            // The summary says that the check is running.
            Validation::Empty | Validation::Pending => return ().into_any(),
            Validation::Failed => {
                return view! {
                    <div class="banner warn" role="alert">
                        {t("Konfliktprüfung fehlgeschlagen.")}
                        <button id="cart-retry" type="button" class="btn sm" on:click=move |_| { retry.update(|n| *n += 1); refocus(); }>{t("Erneut versuchen")}</button>
                    </div>
                }
                .into_any();
            }
            Validation::Checked(_, check) => check.conflicts,
        };
        let can_accept = list.iter().all(|c| c.exception_allowed);
        (!list.is_empty()).then(|| view! {
            <div class="cart-conflicts" role="alert">
                <p class="banner warn"><Icon name="alert"/>{t("Funktionstrennung: Diese Rechte soll niemand zugleich haben. Was soll bleiben?")}</p>
                {list.into_iter().map(|c| conflict(st, c)).collect_view()}
                {can_accept.then(|| view! { <label class="check"><input id="cart-accept" type="checkbox" prop:checked=move || accept.get() on:change=move |ev| accept.set(event_target_checked(&ev))/>{t("Beides beantragen: als Ausnahme, die Freigabe entscheidet")}</label> })}
            </div>
        }).into_any()
    };
    let fault = |id: &'static str, error: Memo<Option<String>>| {
        move || {
            error
                .get()
                .map(|text| view! { <small id=id class="field-fault" role="alert"><Icon name="alert"/>{text}</small> })
        }
    };
    let wrong = |error: Memo<Option<String>>| move || error.with(Option::is_some).then_some("true");
    view! {
        <div class="drawer-back" on:click=move |_| draft.close(st)>
            <form id="cart" class="drawer cart-drawer" role="dialog" aria-modal="true" aria-labelledby="cart-title" tabindex="-1" novalidate
                on:click=|ev| ev.stop_propagation() on:submit=send>
                <header class="cart-h">
                    <h2 id="cart-title">{t("Antragsübersicht")}</h2>
                    <button id="cart-close" class="btn cart-x" type="button" aria-label={t("Schließen")} on:click=move |_| draft.close(st)><Icon name="x"/></button>
                </header>
                <div class="drawer-b cart-b">
                    {person}
                    <section id="cart-items" class="cart-items" tabindex="-1" aria-labelledby="cart-items-title">
                        <h3 id="cart-items-title">{t("Ausgewählte Berechtigungen")}<span class="cat-n on">{count}</span></h3>
                        {entries}
                    </section>
                    {conflicts}
                    {move || {
                        let items = chosen();
                        let give_up = st.cart.with(|c| c.give_up.len());
                        (!items.is_empty()).then(|| validation.with(|v| summary(&items, give_up, v, accept.get())))
                    }}
                    <Show when=move || { count() > 0 }>
                        <section class="form cart-form">
                            <h3>{t("Angaben zum Antrag")}</h3>
                            <div class="field"><span><label for="cart-reason">{t("Begründung")}</label></span>
                                <textarea id="cart-reason" rows="3" placeholder={t("Wofür wird der Zugriff benötigt?")} required minlength="3" maxlength="500"
                                    aria-invalid=wrong(reason_error) aria-describedby="cart-reason-fault"
                                    prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
                                {fault("cart-reason-fault", reason_error)}
                            </div>
                            {move || has_normal.get().then(|| view! {
                                <div class="field"><span><label for="cart-until">{t("Befristet bis")}</label></span>
                                    <input id="cart-until" type="date" required=move || limit.with(Option::is_some) min=in_days(1) max=last_day
                                        aria-invalid=wrong(until_error) aria-describedby="cart-until-hint cart-until-fault"
                                        prop:value=move || until.get() on:input=move |ev| { until.set(event_target_value(&ev)); bad_date.set(unreadable_date()); }/>
                                    <small id="cart-until-hint" class="muted">{move || until_hint(&chosen())}</small>
                                    {fault("cart-until-fault", until_error)}
                                </div>
                            })}
                            {move || hours_most.get().map(|most| view! {
                                <div class="field"><span><label for="cart-hours">{t("Dauer privilegierter Rechte in Stunden")}</label></span>
                                    <input id="cart-hours" type="number" inputmode="numeric" min="1" max=most required
                                        aria-invalid=wrong(hours_error) aria-describedby="cart-hours-hint cart-hours-fault"
                                        prop:value=move || hours.get() on:input=move |ev| hours.set(event_target_value(&ev))/>
                                    <small id="cart-hours-hint" class="muted">{tf!("Privilegierte Rechte gelten nur stundenweise, hier höchstens {} Stunden.", most)}</small>
                                    {fault("cart-hours-fault", hours_error)}
                                </div>
                            })}
                        </section>
                    </Show>
                </div>
                <footer class="cart-f">
                    <button id="cart-back" class="btn" type="button" on:click=move |_| draft.close(st)>{t("Zurück zur Auswahl")}</button>
                    <button id="cart-send" class="btn pri" type="submit" disabled=move || !ready()>{t("Antrag stellen")}</button>
                </footer>
            </form>
        </div>
    }
}

/// Where a chosen entry comes from: "Dateiserver · Lesen", with its price if there is one.
fn origin(item: &ShopItem) -> String {
    let mut parts = match item.role_id {
        Some(_) => vec![t("Rolle").to_string()],
        None => vec![t(item.system.label()).to_string(), item.level.clone()],
    };
    parts.extend(cost_per_month(item));
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

/// Which limit applies to the end date, and which right sets it.
fn until_hint(items: &[ShopItem]) -> String {
    match duration_limit(items) {
        Some((days, _)) if items.len() == 1 => tf!("Das Recht gilt höchstens {} Tage.", days),
        Some((days, title)) => tf!("„{}“ gilt höchstens {} Tage.", title, days),
        None => t("Leer = unbefristet, sonst höchstens zehn Jahre.").to_string(),
    }
}

/// Everything that matters before submitting.
fn summary(items: &[ShopItem], give_up: usize, validation: &Validation, accepted: bool) -> impl IntoView + use<> {
    let duration = match duration_limit(items) {
        // With a single entry it is clear which one sets the limit.
        Some((days, title)) => (tf!("höchstens {} Tage", days), (items.len() > 1).then(|| tf!("wegen „{}“", title))),
        None if items.iter().all(|i| i.privileged) => (t("nur stundenweise").to_string(), None),
        None => (t("unbefristet möglich").to_string(), None),
    };
    let (cost, unpriced, class, conflicts) = match validation {
        Validation::Checked(_, check) => {
            let (class, text) = match check.conflicts.len() {
                0 => ("tag ok", t("keine Konflikte").to_string()),
                n if accepted => ("tag warn", tf!("{} als Ausnahme", n)),
                n => ("tag bad", tf!("{} offen", n)),
            };
            // Without any price the sentence already says so.
            let unpriced = if check.cost.monthly == 0.0 { 0 } else { check.cost.unpriced };
            (cost_text(&check.cost), unpriced, class, text)
        }
        Validation::Failed => (t("nicht geprüft").to_string(), 0, "tag neutral", t("nicht geprüft").to_string()),
        Validation::Empty | Validation::Pending => {
            (t("wird geprüft …").to_string(), 0, "tag neutral", t("wird geprüft …").to_string())
        }
    };
    let unpriced = match unpriced {
        0 => None,
        1 => Some(t("1 Recht ohne hinterlegten Preis").to_string()),
        n => Some(tf!("{} Rechte ohne hinterlegten Preis", n)),
    };
    let (duration, why) = duration;
    view! {
        <dl id="cart-sum" class="cart-sum" aria-label={t("Zusammenfassung")}>
            <dt>{t("Umfang")}</dt>
            <dd>{scope_text(items, give_up)}</dd>
            <dt>{t("Kosten")}</dt>
            <dd>{cost}{unpriced.map(|text| view! { <small class="muted">{text}</small> })}</dd>
            <dt>{t("Laufzeit")}</dt>
            <dd>{duration}{why.map(|why| view! { <small class="muted">{why}</small> })}</dd>
            <dt>{t("Funktionstrennung")}</dt>
            <dd id="cart-sum-conflicts"><span role="status"><span class=class>{conflicts}</span></span></dd>
        </dl>
    }
}

/// Shortest maximum duration in the selection and the right that sets it (privileged ones run by the hour).
fn duration_limit(items: &[ShopItem]) -> Option<(i32, String)> {
    items
        .iter()
        .filter(|i| !i.privileged)
        .filter_map(|i| i.max_days.map(|days| (days, i.title.clone())))
        .min_by_key(|(days, _)| *days)
}

/// "2 rights, 1 role, 1 given up"
fn scope_text(items: &[ShopItem], give_up: usize) -> String {
    let roles = items.iter().filter(|i| i.role_id.is_some()).count();
    let mut parts = Vec::new();
    match items.len() - roles {
        0 => {}
        1 => parts.push(t("1 Recht").to_string()),
        n => parts.push(tf!("{} Rechte", n)),
    }
    match roles {
        0 => {}
        1 => parts.push(t("1 Rolle").to_string()),
        n => parts.push(tf!("{} Rollen", n)),
    }
    if give_up > 0 {
        parts.push(give_up_text(give_up));
    }
    parts.join(", ")
}

fn give_up_text(count: usize) -> String {
    if count == 1 { t("1 Abgabe").to_string() } else { tf!("{} Abgaben", count) }
}

/// Cost per month and year; unknown prices are never shown as zero.
fn cost_text(cost: &CartCost) -> String {
    if cost.monthly == 0.0 {
        return t(if cost.unpriced > 0 { "kein Preis hinterlegt" } else { "keine zusätzlichen Kosten" }).to_string();
    }
    let sign = if cost.monthly < 0.0 { "−" } else { "+" };
    let amount = |value: f64| crate::admin::money_input(value.abs());
    tf!("{}{} € im Monat ({}{} € im Jahr)", sign, amount(cost.monthly), sign, amount(cost.monthly * 12.0))
}

/// Keeping one side means: take the other out of the selection or give it up.
fn give_way(st: AppState, other: &ConflictSide) {
    if other.held {
        let entry = (other.catalog_id, other.title.clone());
        st.cart.update(|c| {
            if !c.give_up.iter().any(|g| g.0 == entry.0) {
                c.give_up.push(entry);
            }
        });
    } else {
        let key = other.key.clone();
        st.cart.update(|c| c.keys.retain(|k| *k != key));
    }
}

fn conflict(st: AppState, c: CartConflict) -> impl IntoView {
    let side = |keep: ConflictSide, other: ConflictSide| {
        // A single right cannot be given up from a role.
        let stuck = other.held && !other.removable;
        let origin = if keep.held {
            tf!("hat die Person ({})", crate::i18n::tr(&keep.via))
        } else if keep.key.starts_with('r') {
            t("kommt mit einer ausgewählten Rolle").to_string()
        } else {
            t("neu ausgewählt").to_string()
        };
        let why = stuck.then(|| {
            tf!("„{}“ kommt aus {} und lässt sich hier nicht abgeben.", other.title, crate::i18n::tr(&other.via))
        });
        view! {
            <div class="conflict-side">
                <span><b>{keep.title.clone()}</b><small class="muted">{origin}</small>{why.map(|w| view! { <small class="warn-text">{w}</small> })}</span>
                <button class="btn sm conflict-keep" type="button" disabled=stuck on:click=move |_| { give_way(st, &other); request_animation_frame(|| focus_id("cart-items")); }>{t("Das behalten")}</button>
            </div>
        }
    };
    view! {
        <div class="conflict">
            <small class="muted">{c.reason.clone()}</small>
            {(!c.exception_allowed).then(|| view! {
                <p class="warn-text">{t("Diese Rechte können nicht gemeinsam beantragt werden. Wähle eines aus.")}</p>
            })}
            {side(c.a.clone(), c.b.clone())}
            {side(c.b.clone(), c.a.clone())}
        </div>
    }
}

/// Start a request for a person (from the person page).
pub fn open_for(st: AppState, person: i64) {
    if st.cart.with_untracked(|c| c.person) != Some(person) {
        st.cart.set(Cart { person: Some(person), ..Default::default() });
    }
    st.go(Page::Shop);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conflict(exception_allowed: bool) -> CartConflict {
        let side = |catalog_id| ConflictSide {
            catalog_id,
            title: String::new(),
            key: format!("c{catalog_id}"),
            held: false,
            removable: false,
            via: String::new(),
        };
        CartConflict { exception_allowed, reason: String::new(), a: side(1), b: side(2) }
    }

    fn check(conflicts: Vec<CartConflict>) -> CartCheck {
        CartCheck { conflicts, ..Default::default() }
    }

    #[test]
    fn only_a_successful_check_allows_submission() {
        let cart = Cart { person: Some(1), keys: vec!["c1".into()], ..Default::default() };
        for state in [Validation::Empty, Validation::Pending, Validation::Failed] {
            assert!(!state.allows(&cart, true));
        }
        assert!(Validation::Checked(cart.clone(), CartCheck::default()).allows(&cart, false));
    }

    #[test]
    fn consent_applies_only_to_the_checked_cart() {
        let mut cart = Cart { person: Some(1), keys: vec!["c1".into()], ..Default::default() };
        let checked = Validation::Checked(cart.clone(), check(vec![conflict(true)]));
        assert!(!checked.allows(&cart, false));
        assert!(checked.allows(&cart, true));
        cart.keys.push("c2".into());
        assert!(!checked.allows(&cart, true));
        cart.keys.pop();
        cart.person = Some(2);
        assert!(!checked.allows(&cart, true));
        cart.person = Some(1);
        cart.give_up.push((3, "CRM".into()));
        assert!(!checked.allows(&cart, true));
    }

    fn item(title: &str, role: bool, privileged: bool, max_days: Option<i32>) -> ShopItem {
        ShopItem {
            key: title.into(),
            catalog_id: (!role).then_some(1),
            role_id: role.then_some(1),
            title: title.into(),
            section: String::new(),
            system: model::dto::System::Manual,
            level: String::new(),
            risk: model::dto::Risk::Low,
            description: String::new(),
            owner_name: String::new(),
            privileged,
            max_hours: None,
            max_days,
            monthly_cost: None,
            steps: vec![],
            contents: vec![],
            state: ShopState::Free,
            held_via: String::new(),
            peers: 0,
            kind: None,
        }
    }

    #[test]
    fn the_shortest_duration_names_its_right() {
        let items = [
            item("A", false, false, Some(365)),
            item("B", false, false, Some(90)),
            item("Admin", false, true, Some(1)),
            item("C", false, false, None),
        ];
        assert_eq!(duration_limit(&items), Some((90, "B".to_string())));
        assert_eq!(duration_limit(&items[2..]), None);
    }

    #[test]
    fn the_scope_counts_rights_roles_and_what_is_given_up() {
        let items = [item("A", false, false, None), item("B", false, false, None), item("R", true, false, None)];
        assert_eq!(scope_text(&items, 0), "2 Rechte, 1 Rolle");
        assert_eq!(scope_text(&items[..1], 2), "1 Recht, 2 Abgaben");
    }

    #[test]
    fn the_cost_never_passes_off_an_unknown_price_as_zero() {
        let text = |monthly, unpriced| cost_text(&CartCost { monthly, unpriced });
        assert_eq!(text(58.7, 0), "+58,70 € im Monat (+704,40 € im Jahr)");
        assert_eq!(text(-25.0, 0), "−25,00 € im Monat (−300,00 € im Jahr)");
        assert_eq!(text(0.0, 0), "keine zusätzlichen Kosten");
        assert_eq!(text(0.0, 2), "kein Preis hinterlegt");
    }

    #[test]
    fn a_blocking_conflict_prevents_mixed_exceptions() {
        let cart = Cart { person: Some(1), keys: vec!["c1".into(), "c2".into()], ..Default::default() };
        let checked = Validation::Checked(cart.clone(), check(vec![conflict(true), conflict(false)]));
        assert!(!checked.allows(&cart, true));
    }

    #[test]
    fn an_entry_is_added_once_and_only_up_to_the_limit() {
        let mut cart = Cart::default();
        for n in 0..MOST {
            assert!(cart.add(&format!("c{n}")));
        }
        assert!(cart.add("c3"));
        assert!(!cart.add("r1"));
        assert_eq!(cart.keys.len(), MOST);
        assert!(!cart.is_empty());
    }

    #[test]
    fn every_kind_has_a_category() {
        for kind in RightKind::ALL {
            assert!(GROUPS.contains(&Some(kind)), "{kind:?}");
        }
        assert!(GROUPS.contains(&None));
        assert_eq!(GROUPS.len(), RightKind::ALL.len() + 1);
    }

    #[test]
    fn the_first_category_with_hits_is_open_at_first() {
        let opened = Opened::default();
        assert!(opened.is_open("folder", &["folder", "app"], false));
        assert!(!opened.is_open("app", &["folder", "app"], false));
        assert!(opened.is_open("app", &["app"], false));
    }

    #[test]
    fn categories_open_and_close_independently() {
        let visible = ["folder", "mailbox", "app"];
        let mut opened = Opened::default();
        opened.toggle("app", &visible, false);
        assert!(opened.is_open("folder", &visible, false) && opened.is_open("app", &visible, false));
        opened.toggle("folder", &visible, false);
        assert!(!opened.is_open("folder", &visible, false) && opened.is_open("app", &visible, false));
        opened.toggle("app", &visible, false);
        assert!(visible.iter().all(|id| !opened.is_open(id, &visible, false)));
    }

    #[test]
    fn closing_the_only_visible_category_keeps_it_closed() {
        let mut opened = Opened::default();
        opened.toggle("app", &["folder", "app"], false);
        // A filter leaves only the mailboxes: they open, and can be closed.
        assert!(opened.is_open("mailbox", &["mailbox"], false));
        opened.toggle("mailbox", &["mailbox"], false);
        assert!(!opened.is_open("mailbox", &["mailbox"], false));
    }

    #[test]
    fn a_search_opens_everything_and_leaves_the_earlier_state() {
        let visible = ["folder", "app"];
        let mut opened = Opened::default();
        assert!(visible.iter().all(|id| opened.is_open(id, &visible, true)));
        opened.toggle("folder", &visible, true);
        assert!(!opened.is_open("folder", &visible, true) && opened.is_open("app", &visible, true));
        assert!(opened.is_open("folder", &visible, false) && !opened.is_open("app", &visible, false));
    }

    #[test]
    fn faults_name_what_is_missing_at_the_field() {
        assert!(reason_fault(" a ").is_some());
        assert_eq!(reason_fault("Messe"), None);
        let (first, last) = ("2026-12-23", "2027-06-20");
        assert_eq!(until_fault("", false, first, last), None);
        assert_eq!(until_fault("", true, first, last).as_deref(), Some("Bitte ein Enddatum angeben."));
        assert_eq!(
            until_fault("2027-06-21", true, first, last).as_deref(),
            Some("Bitte ein Datum vom 23.12.2026 bis 20.06.2027 wählen.")
        );
        assert!(until_fault("2026-12-22", false, first, last).is_some());
        assert_eq!(until_fault("2027-06-20", true, first, last), None);
        for wrong in ["", "0", "5", "2,5"] {
            assert_eq!(hours_fault(wrong, 4).as_deref(), Some("Bitte ganze Stunden von 1 bis 4 angeben."), "{wrong}");
        }
        assert_eq!(hours_fault("4", 4), None);
    }

    #[test]
    fn the_strictest_privileged_right_limits_the_hours() {
        let hours = |title, max_hours| ShopItem { max_hours, ..item(title, false, true, None) };
        assert_eq!(hours_limit(&[item("A", false, false, None)]), None);
        assert_eq!(hours_limit(&[hours("A", Some(12)), hours("B", Some(4))]), Some(4));
        // The server allows eight hours if nothing is set.
        assert_eq!(hours_limit(&[hours("A", None)]), Some(8));
    }

    #[test]
    fn the_company_is_the_one_the_area_belongs_to() {
        let area = |id, parent, kind, name: &str| AreaAccess {
            id,
            parent,
            kind,
            name: name.into(),
            level: model::access::Level::Request,
        };
        let areas = [
            area(1, None, AreaKind::Company, "Holding"),
            area(2, Some(1), AreaKind::Subsidiary, "Handel GmbH"),
            area(3, Some(2), AreaKind::Unit, "Vertrieb"),
            area(4, Some(3), AreaKind::Unit, "Innendienst"),
            area(5, Some(9), AreaKind::Unit, "Einkauf"),
        ];
        assert_eq!(firm_of(&areas, 4).as_deref(), Some("Handel GmbH"));
        assert_eq!(firm_of(&areas, 2), None);
        // The parent is not visible: better no company than a wrong one.
        assert_eq!(firm_of(&areas, 5), None);
        assert_eq!(firm_of(&areas, 77), None);
    }
}
