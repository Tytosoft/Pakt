//! Adopt the standard package (Administration → Rights catalogue, checklists, setup): groups with ticks,
//! search and 'existing'. What is adopted becomes a normal entry; what already exists is locked.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{StandardApply, StandardGroup, StandardItem, StandardPackage, StandardResult};
use wasm_bindgen::JsCast;

use crate::api;
use crate::i18n::{t, tr};
use crate::pages::loading;
use crate::state::use_app;
use crate::widgets::Icon;

fn group_icon(key: &str) -> &'static str {
    match key {
        "security" => "shield",
        "apps" => "grid",
        "remote" => "lock",
        "equipment" => "laptop",
        "checklist" => "clipboard",
        _ => "key",
    }
}

fn hit(query: &str, item: &StandardItem) -> bool {
    query.is_empty()
        || item.title.to_lowercase().contains(query)
        || item.detail.to_lowercase().contains(query)
        || item.description.to_lowercase().contains(query)
}

fn shown(visible: bool) -> &'static str {
    if visible { "" } else { "none" }
}

/// Dialog for adopting. `focus`: 'checklist' opens equipment and checklist items, otherwise everything is closed.
/// After adopting, `version` is increased (the page reloads); the dialog stays open.
#[component]
pub fn StandardDialog(
    open: RwSignal<bool>,
    version: RwSignal<u32>,
    groups: Vec<(i64, String)>,
    focus: &'static str,
) -> impl IntoView {
    let st = use_app();
    let package = RwSignal::new(None::<StandardPackage>);
    let chosen = RwSignal::new(Vec::<String>::new());
    let query = RwSignal::new(String::new());
    let q = Memo::new(move |_| query.get().trim().to_lowercase());
    let device_group = RwSignal::new(String::new());
    let checklist_group = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let loaded = RwSignal::new(0u32);
    let groups = StoredValue::new(groups);
    Effect::new(move |_| {
        loaded.get();
        if !open.get() {
            return;
        }
        spawn_local(async move {
            match api::get::<StandardPackage>("/api/admin/standard").await {
                Ok(p) => {
                    package.try_set(Some(p));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    let close = move || {
        open.set(false);
        chosen.set(Vec::new());
        query.set(String::new());
        device_group.set(String::new());
        checklist_group.set(String::new());
    };
    let escape = window_event_listener(ev::keydown, move |event| {
        if event.key() == "Escape" && open.get_untracked() {
            close();
        }
    });
    on_cleanup(move || escape.remove());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() || chosen.with_untracked(|c| c.is_empty()) {
            return;
        }
        busy.set(true);
        let body = StandardApply {
            keys: chosen.get_untracked(),
            device_group_id: device_group.get_untracked().parse().ok(),
            checklist_group_id: checklist_group.get_untracked().parse().ok(),
        };
        spawn_local(async move {
            let result = api::post::<_, StandardResult>("/api/admin/standard", &st.csrf(), &body).await;
            busy.set(false);
            match result {
                Ok(r) => {
                    st.notify(match (r.created, r.skipped) {
                        (1, 0) => t("1 Eintrag übernommen").to_string(),
                        (n, 0) => tf!("{} Einträge übernommen", n),
                        (n, m) => tf!("{} übernommen, {} schon vorhanden", n, m),
                    });
                    chosen.set(Vec::new());
                    loaded.update(|n| *n += 1);
                    version.update(|n| *n += 1);
                    st.reload();
                }
                Err(err) => st.handle(err),
            }
        });
    };
    view! {
        <Show when=move || open.get()>
            <div class="pal-backdrop" on:click=move |_| close()>
                <form id="standard-dialog" class="dialog wide std-dialog" role="dialog" aria-modal="true" aria-labelledby="std-title"
                    on:click=|ev| ev.stop_propagation() on:submit=submit>
                    <h3 id="std-title"><Icon name="clipboard"/>{t("Standardpaket übernehmen")}</h3>
                    <p class="muted">{t("Wähle, was deine Firma nutzt. Alles wird ein normaler Eintrag und bleibt änderbar.")}</p>
                    <div class="kind-tools">
                        <label class="field">
                            <span>{t("Suchen")}</span>
                            <input id="std-search" type="search" autocomplete="off" placeholder={t("z. B. Business Premium, Laptop, VPN")}
                                prop:value=move || query.get() on:input=move |ev| query.set(event_target_value(&ev))/>
                        </label>
                    </div>
                    {move || match package.get() {
                        None => loading(),
                        Some(p) => view! {
                            <div class="kind-groups">
                                {p.groups.into_iter().map(|g| group_view(g, chosen, q, focus, device_group, checklist_group, groups.get_value())).collect_view()}
                            </div>
                        }.into_any(),
                    }}
                    <div class="std-foot">
                        <span class="std-count kind-count" aria-live="polite">{move || match chosen.with(|c| c.len()) {
                            0 => t("Noch nichts gewählt").to_string(),
                            n => tf!("{} gewählt", n),
                        }}</span>
                        <div class="btns">
                            <button class="btn" type="button" on:click=move |_| close()>{t("Abbrechen")}</button>
                            <button id="std-submit" class="btn pri" type="submit" disabled=move || busy.get() || chosen.with(|c| c.is_empty())>
                                {move || tf!("{} übernehmen", chosen.with(|c| c.len()))}
                            </button>
                        </div>
                    </div>
                </form>
            </div>
        </Show>
    }
}

fn group_view(
    g: StandardGroup,
    chosen: RwSignal<Vec<String>>,
    q: Memo<String>,
    focus: &'static str,
    device_group: RwSignal<String>,
    checklist_group: RwSignal<String>,
    groups: Vec<(i64, String)>,
) -> impl IntoView {
    let open_first = focus == "checklist" && g.templates;
    let opened = RwSignal::new(open_first);
    let free: Vec<String> = g.items.iter().filter(|i| !i.present).map(|i| i.key.clone()).collect();
    let total = g.items.len();
    let picked = {
        let keys: Vec<String> = g.items.iter().map(|i| i.key.clone()).collect();
        move || chosen.with(|c| keys.iter().filter(|k| c.contains(k)).count())
    };
    let hits = {
        let items = g.items.clone();
        Memo::new(move |_| q.with(|q| items.iter().filter(|i| hit(q, i)).count()))
    };
    let select = g.templates.then(|| {
        let (id, signal) = if g.key == "equipment" { ("std-device-group", device_group) } else { ("std-checklist-group", checklist_group) };
        view! {
            <label class="field std-group">
                <span>{t("zuständig")}</span>
                <select id=id prop:value=move || signal.get() on:change=move |ev| signal.set(event_target_value(&ev))>
                    <option value="">{t("– keine –")}</option>
                    {groups.iter().map(|(gid, name)| view! { <option value=gid.to_string()>{name.clone()}</option> }).collect_view()}
                </select>
            </label>
        }
    });
    let all = {
        let free = free.clone();
        move |ev: leptos::ev::MouseEvent| {
            ev.prevent_default();
            chosen.update(|c| {
                for k in &free {
                    if !c.contains(k) {
                        c.push(k.clone());
                    }
                }
            });
        }
    };
    let none_free = free.is_empty();
    view! {
        <details class="kind-grp" data-group=g.key.clone() style:display=move || shown(hits.get() > 0)
            prop:open=move || if q.get().is_empty() { opened.get() } else { hits.get() > 0 }
            on:toggle=move |ev| {
                if q.get_untracked().is_empty() {
                    let open = ev.target().and_then(|el| el.dyn_into::<web_sys::HtmlDetailsElement>().ok()).is_some_and(|d| d.open());
                    opened.set(open);
                }
            }>
            <summary class="kind-h">
                <span class="kind-ico"><Icon name=group_icon(&g.key)/></span>
                <b>{tr(&g.title)}</b>
                <small class="muted">{move || tf!("{} von {} gewählt", picked(), total)}</small>
            </summary>
            <div class="kind-body">
                <div class="std-tools">
                    <small class="muted">{tr(&g.hint)}</small>
                    {select}
                    {(!none_free).then(|| view! { <button class="btn sm" type="button" on:click=all>{t("Alle wählen")}</button> })}
                </div>
                {g.items.into_iter().map(|i| item_view(i, chosen, q, !g.templates)).collect_view()}
            </div>
        </details>
    }
}

/// `code`: the value is an identifier (mono), otherwise a hint.
fn item_view(i: StandardItem, chosen: RwSignal<Vec<String>>, q: Memo<String>, code: bool) -> impl IntoView {
    let key = i.key.clone();
    let probe = i.clone();
    let present = i.present;
    let tip = if i.description.is_empty() { i.detail.clone() } else { i.description.clone() };
    view! {
        <label class="check kind-item std-item" title=tip style:display=move || shown(q.with(|q| hit(q, &probe)))>
            <input type="checkbox" class="kind-pick" disabled=present
                prop:checked={
                    let key = key.clone();
                    move || present || chosen.with(|c| c.contains(&key))
                }
                on:change=move |ev| {
                    let on = event_target_checked(&ev);
                    chosen.update(|c| {
                        c.retain(|k| *k != key);
                        if on {
                            c.push(key.clone());
                        }
                    });
                }/>
            <span>{i.title.clone()}</span>
            <small class=if code { "mono muted std-detail" } else { "muted std-detail" }>{i.detail.clone()}</small>
            {present.then(|| view! { <span class="tag neutral std-present">{t("bereits angelegt")}</span> })}
        </label>
    }
}
