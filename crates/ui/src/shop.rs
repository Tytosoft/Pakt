//! Catalogue with shopping cart: browse for a person (tiles or table, by section, 'like
//! team colleague'), collect and submit as one request. Segregation of duties is resolved
//! before sending: for each conflict one chooses what stays.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::RightKind;
use model::dto::{
    CartCheck, CartConflict, CartCost, CartInput, ConflictSide, NewBatch, RequestView, ShopItem, ShopPage as ShopData,
    ShopState, Status,
};

use crate::api;
use crate::filters::{Filter, FilterBar, Search, all_and, opts};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views};
use crate::pages::loading;
use crate::state::{AppState, Page, use_app};
use crate::widgets::{Icon, tag_class};

/// Contents of the cart; lives in the state so that it survives browsing, and in the sessionStorage
/// of the tab so that it also survives reloading (after closing the tab it is empty).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Cart {
    pub person: Option<i64>,
    pub keys: Vec<String>,
    /// Rights the person gives up in the same request.
    pub give_up: Vec<(i64, String)>,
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
    st.cart.update(|c| match c.keys.iter().position(|k| k == key) {
        Some(i) => {
            c.keys.remove(i);
        }
        None => c.keys.push(key.to_string()),
    });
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
    let layout = RwSignal::new("kacheln".to_string());
    let person = Memo::new(move |_| st.cart.with(|c| c.person));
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
                    // What has meanwhile been granted or requested drops out of the cart.
                    let free: Vec<String> =
                        page.items.iter().filter(|i| i.state == ShopState::Free).map(|i| i.key.clone()).collect();
                    st.cart.update(|c| c.keys.retain(|k| free.contains(k)));
                    data.try_set(Some(page));
                }
                Err(err) => {
                    st.cart.update(|c| *c = Cart::default());
                    st.handle(err);
                }
            }
        });
        current
    });
    let persons = move || {
        let mut list: Vec<(i64, String)> = st
            .persons
            .get()
            .into_iter()
            .filter(|p| p.my_level.can_request() && !matches!(p.status, Status::Left | Status::Suspended))
            .map(|p| (p.id, format!("{} · {}", p.name, p.area_name)))
            .collect();
        list.sort_by_key(|a| a.1.to_lowercase());
        list
    };
    let rows = move || -> Vec<ShopItem> {
        let Some(d) = data.get() else { return Vec::new() };
        let q = query.get().to_lowercase();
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
        st.cart.update(|c| {
            for key in keys {
                if !c.keys.contains(&key) && c.keys.len() < 25 {
                    c.keys.push(key);
                }
            }
        });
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
    view! {
        <div class="pg">
            <header class="pg-head">
                <div>
                    <h1>{t("Neuer Antrag")}</h1>
                    <p class="pg-sub">{t("Rechte und Rollen für eine Person zusammenstellen und als einen Antrag abschicken. Konflikte mit der Funktionstrennung klärst du vor dem Absenden.")}</p>
                </div>
                <label class="flt shop-person">
                    <span>{t("Für wen")}</span>
                    <select id="shop-person" on:change=move |ev| {
                        let id = event_target_value(&ev).parse::<i64>().ok();
                        st.cart.set(Cart { person: id, ..Default::default() });
                        colleague.set(String::new());
                    }>
                        <option value="" selected=move || person.get().is_none()>{t("Person wählen …")}</option>
                        {move || persons().into_iter().map(|(id, text)| view! { <option value={id.to_string()} selected=move || person.get() == Some(id)>{text}</option> }).collect_view()}
                    </select>
                </label>
            </header>
            {move || if person.get().is_none() {
                view! {
                    <p class="pg-empty">{if persons().is_empty() {
                        t("Für Anträge braucht es die Stufe „Anfragen“ in einem Bereich.")
                    } else {
                        t("Wähle zuerst, für wen du etwas beantragst. Du siehst dann, was die Person schon hat und was im Team üblich ist.")
                    }}</p>
                }.into_any()
            } else if data.with(|d| d.is_none()) {
                loading()
            } else {
                let colleagues = data.with(|d| d.as_ref().map(|d| d.colleagues.clone()).unwrap_or_default());
                view! {
                    <div class="shop">
                        <div class="shop-main">
                            <FilterBar
                                search=Search { signal: query, id: "shop-search", placeholder: "Recht, Rolle oder Inhalt", label: "Rechte und Rollen durchsuchen" }
                                filters={
                                    let mut list = vec![
                                        Filter::select("Art", "shop-kind", kind, move || all_and(kinds())),
                                        Filter::select("Risiko", "shop-risk", risk, || opts(&[("", "alle"), ("low", "gering"), ("medium", "mittel"), ("high", "hoch")])),
                                    ];
                                    if !colleagues.is_empty() {
                                        let colleagues = colleagues.clone();
                                        list.push(Filter::select("Wie Teamkollege", "shop-colleague", colleague, move || {
                                            std::iter::once((String::new(), "–".to_string())).chain(colleagues.iter().map(|c| (c.id.to_string(), format!("{} · {}", c.name, c.function)))).collect()
                                        }));
                                    }
                                    list
                                }
                                views=Views::new("katalog", fields.clone(), None)
                                tail=move || view! {
                                    <span class="fbar-count">{move || tf!("{} Treffer", rows().len())}</span>
                                    <div class="seg" role="group" aria-label={t("Darstellung")}>
                                        <button class=move || if layout.get() == "kacheln" { "seg-btn on" } else { "seg-btn" } on:click=move |_| layout.set("kacheln".into())>{t("Kacheln")}</button>
                                        <button class=move || if layout.get() == "kacheln" { "seg-btn" } else { "seg-btn on" } on:click=move |_| layout.set("tabelle".into())>{t("Tabelle")}</button>
                                    </div>
                                    <ExportMenu list="Katalog" table=move |_| table()/>
                                }
                            />
                            <div id="shop-state" class="seg shop-state" role="group" aria-label={t("Zeigen")}>
                                {[("", "Alle"), ("free", "Noch nicht vorhanden"), ("team", "Im Team üblich"), ("held", "Schon vorhanden")].into_iter().map(|(value, label)| view! {
                                    <button type="button" class=move || if state.get() == value { "seg-btn on" } else { "seg-btn" } data-value=value
                                        aria-pressed=move || (state.get() == value).to_string() on:click=move |_| state.set(value.into())>{t(label)}</button>
                                }).collect_view()}
                            </div>
                            {move || (!colleague.get().is_empty()).then(|| view! {
                                <div class="shop-tools">
                                    <button id="shop-add-all" class="btn sm" on:click=add_all><Icon name="plus"/>{t("Alles Fehlende in den Warenkorb")}</button>
                                </div>
                            })}
                            {move || {
                                let list = rows();
                                if list.is_empty() {
                                    return view! { <p class="pg-empty">{t("Nichts gefunden. Suche oder Filter ändern.")}</p> }.into_any();
                                }
                                if layout.get() == "kacheln" {
                                    view! { <div class="shop-grid">{list.into_iter().map(|i| tile(st, i)).collect_view()}</div> }.into_any()
                                } else {
                                    view! { <div class="list shop-table">{list.into_iter().map(|i| line(st, i)).collect_view()}</div> }.into_any()
                                }
                            }}
                        </div>
                        <CartPanel data=data/>
                    </div>
                }.into_any()
            }}
        </div>
    }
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
                <button class=move || if inside.get() { "btn sm shop-pick on" } else { "btn sm shop-pick" } aria-pressed=move || inside.get().to_string()
                    aria-label=move || if inside.get() { tf!("{} aus dem Warenkorb nehmen", title) } else { tf!("{} in den Warenkorb", title) }
                    on:click=move |_| toggle(st, &key2)>
                    {move || if inside.get() { view! { <Icon name="check"/>{t("im Warenkorb")} }.into_any() } else { view! { <Icon name="plus"/>{t("In den Warenkorb")} }.into_any() }}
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

#[component]
fn CartPanel(data: RwSignal<Option<ShopData>>) -> impl IntoView {
    let st = use_app();
    let validation = RwSignal::new(Validation::Empty);
    let retry = RwSignal::new(0u32);
    let accept = RwSignal::new(false);
    let reason = RwSignal::new(String::new());
    let until = RwSignal::new(String::new());
    let hours = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let seq = StoredValue::new(0u32);
    let chosen = move || -> Vec<ShopItem> {
        let keys = st.cart.with(|c| c.keys.clone());
        data.with(|d| {
            d.as_ref()
                .map(|d| keys.iter().filter_map(|k| d.items.iter().find(|i| i.key == *k).cloned()).collect())
                .unwrap_or_default()
        })
    };
    // Check for segregation of duties again on every change.
    Effect::new(move |_| {
        retry.get();
        accept.set(false);
        let cart = st.cart.get();
        let mine = seq.get_value() + 1;
        seq.set_value(mine);
        let items: Vec<ShopItem> = chosen();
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
    let has_privileged = move || chosen().iter().any(|i| i.privileged);
    // Shortest maximum duration in the cart: then the expiry date is mandatory.
    let limit = move || duration_limit(&chosen()).map(|(days, _)| days);
    let has_normal = move || chosen().iter().any(|i| !i.privileged);
    let ready = move || !busy.get() && st.cart.with(|cart| validation.with(|v| v.allows(cart, accept.get())));
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if !ready() {
            return;
        }
        let cart = st.cart.get_untracked();
        let Some(person_id) = cart.person else { return };
        let body = NewBatch {
            person_id,
            items: chosen().iter().map(|i| i.batch()).collect(),
            reason: reason.get_untracked(),
            valid_until: until.get_untracked(),
            hours: hours.get_untracked().parse().ok(),
            give_up: cart.give_up.iter().map(|g| g.0).collect(),
            strict: true,
            accept_conflicts: accept.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, Vec<RequestView>>("/api/requests/batch", &st.csrf(), &body).await {
                Ok(list) => {
                    st.notify(tf!("Antrag gestellt: {} Positionen.", list.len()));
                    st.cart.set(Cart { person: Some(person_id), ..Default::default() });
                    reason.set(String::new());
                    accept.set(false);
                    st.reload();
                    st.go(Page::Requests);
                }
                Err(err) => st.handle(err),
            }
            busy.try_set(false);
        });
    };
    view! {
        <aside id="cart" class="card-box cart" aria-label={t("Warenkorb")}>
            <h3>{move || tf!("Warenkorb ({})", st.cart.with(|c| c.keys.len() + c.give_up.len()))}</h3>
            {move || data.with(|d| d.as_ref().map(|d| view! {
                <p class="cart-who"><crate::widgets::Avatar initials=d.person.initials.clone() id=d.person.id/>
                    <span><b>{d.person.name.clone()}</b><small class="muted">{d.person.area_name.clone()}</small></span></p>
            }))}
            {move || {
                let items = chosen();
                let give_up = st.cart.with(|c| c.give_up.clone());
                if items.is_empty() && give_up.is_empty() {
                    return view! { <p class="muted">{t("Noch leer. Mit „In den Warenkorb“ sammelst du Rechte und Rollen.")}</p> }.into_any();
                }
                view! {
                    <ul class="cart-list">
                        {items.into_iter().map(|i| {
                            let (key, title) = (i.key.clone(), i.title.clone());
                            view! {
                                <li>
                                    <span><b>{i.title.clone()}</b><small class="muted">{meta(&i)}</small></span>
                                    <button class="icon-btn" type="button" aria-label=tf!("{} aus dem Warenkorb nehmen", title) on:click=move |_| toggle(st, &key)><Icon name="x"/></button>
                                </li>
                            }
                        }).collect_view()}
                        {give_up.into_iter().map(|(id, title)| view! {
                            <li class="give-up">
                                <span><b>{tf!("Abgeben: {}", title)}</b><small class="muted">{t("wird im selben Antrag entzogen")}</small></span>
                                <button class="icon-btn" type="button" aria-label={t("Doch behalten")} on:click=move |_| st.cart.update(|c| c.give_up.retain(|g| g.0 != id))><Icon name="x"/></button>
                            </li>
                        }).collect_view()}
                    </ul>
                }.into_any()
            }}
            {move || {
                let list = match validation.get() {
                    Validation::Empty => return ().into_any(),
                    // The summary above the button says that the check is running.
                    Validation::Pending => return ().into_any(),
                    Validation::Failed => return view! {
                        <div class="banner warn" role="alert">
                            {t("Konfliktprüfung fehlgeschlagen.")}
                            <button id="cart-retry" type="button" class="btn sm" on:click=move |_| retry.update(|n| *n += 1)>{t("Erneut versuchen")}</button>
                        </div>
                    }.into_any(),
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
            }}
            <form class="form" on:submit=send>
                <label class="field"><span>{t("Begründung")}</span>
                    <textarea id="cart-reason" rows="2" placeholder={t("Wofür wird der Zugriff gebraucht?")} required minlength="3" maxlength="500" prop:value=move || reason.get() on:input=move |ev| reason.set(event_target_value(&ev))></textarea>
                </label>
                {move || has_normal().then(|| view! {
                    <label class="field"><span>{move || match limit() { Some(days) => tf!("Befristet bis (höchstens {} Tage)", days), None => t("Befristet bis (leer = unbefristet)").to_string() }}</span>
                        <input id="cart-until" type="date" required=move || limit().is_some() min=in_days(1) max=move || in_days(limit().unwrap_or(3650)) prop:value=move || until.get() on:input=move |ev| until.set(event_target_value(&ev))/>
                    </label>
                })}
                {move || has_privileged().then(|| view! {
                    <label class="field"><span>{t("Dauer privilegierter Rechte in Stunden")}</span>
                        <input id="cart-hours" type="number" min="1" max="72" required prop:value=move || hours.get() on:input=move |ev| hours.set(event_target_value(&ev))/>
                    </label>
                })}
                {move || {
                    let items = chosen();
                    let give_up = st.cart.with(|c| c.give_up.len());
                    (!items.is_empty()).then(|| validation.with(|v| summary(&items, give_up, v, accept.get())))
                }}
                <button id="cart-send" class="btn pri wide" type="submit" disabled=move || !ready()>{t("Antrag stellen")}</button>
            </form>
        </aside>
    }
}

/// Everything that matters before submitting, directly above the button.
fn summary(items: &[ShopItem], give_up: usize, validation: &Validation, accepted: bool) -> impl IntoView + use<> {
    let duration = match duration_limit(items) {
        Some((days, title)) => (tf!("höchstens {} Tage", days), Some(tf!("wegen „{}“", title))),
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

/// Shortest maximum duration in the cart and the right that sets it (privileged ones run by the hour).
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
    match give_up {
        0 => {}
        1 => parts.push(t("1 Abgabe").to_string()),
        n => parts.push(tf!("{} Abgaben", n)),
    }
    parts.join(", ")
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

/// Keeping one side means: take the other out of the cart or give it up.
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
            t("kommt mit einer Rolle aus dem Warenkorb").to_string()
        } else {
            t("aus dem Warenkorb").to_string()
        };
        let why = stuck.then(|| {
            tf!("„{}“ kommt aus {} und lässt sich hier nicht abgeben.", other.title, crate::i18n::tr(&other.via))
        });
        view! {
            <div class="conflict-side">
                <span><b>{keep.title.clone()}</b><small class="muted">{origin}</small>{why.map(|w| view! { <small class="warn-text">{w}</small> })}</span>
                <button class="btn sm conflict-keep" type="button" disabled=stuck on:click=move |_| give_way(st, &other)>{t("Das behalten")}</button>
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

/// Open the catalogue for a person (from the person page).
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
}
