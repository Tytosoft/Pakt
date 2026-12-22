//! Saved views and export for lists. A view remembers a page's filters and can be shared
//! with an own account group or everyone; exactly the displayed rows are exported.

use std::collections::BTreeMap;

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{ExportInput, SavedView, SavedViewInput, SavedViewsPage};
use wasm_bindgen::JsCast;

use crate::api;
use crate::i18n::t;
use crate::state::{AppState, use_app};
use crate::widgets::{ActionMenu, Icon, MenuItem};

// ---------------------------------------------------------------- Export

/// Columns and rows of a list, as currently displayed.
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(columns: &[&str]) -> Self {
        Self { columns: columns.iter().map(|c| c.to_string()).collect(), rows: Vec::new() }
    }

    pub fn row(&mut self, cells: Vec<String>) {
        self.rows.push(cells);
    }
}

/// Save file in the browser.
fn save_file(name: &str, bytes: &[u8]) -> Option<()> {
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::of1(&array);
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).ok()?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
    let link =
        web_sys::window()?.document()?.create_element("a").ok()?.dyn_into::<web_sys::HtmlAnchorElement>().ok()?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Some(())
}

fn run(st: AppState, list: &'static str, format: &'static str, filters: String, table: Table) {
    if table.rows.is_empty() {
        st.fail("Die Liste ist leer, es gibt nichts zu exportieren.");
        return;
    }
    let count = table.rows.len();
    let body =
        ExportInput { list: list.into(), format: format.into(), filters, columns: table.columns, rows: table.rows };
    spawn_local(async move {
        match api::download("/api/export", &st.csrf(), &body).await {
            Ok((name, bytes)) => {
                if save_file(&name, &bytes).is_some() {
                    st.notify(tf!("{} Zeilen exportiert.", count));
                } else {
                    st.fail("Der Browser hat das Speichern verhindert.");
                }
            }
            Err(err) => st.handle(err),
        }
    });
}

/// 'Export' button with CSV and Excel. `list` is the German name of the list (file name, log).
#[component]
pub fn ExportMenu(
    list: &'static str,
    #[prop(into)] table: Callback<(), Table>,
    #[prop(optional, into)] filters: Option<Callback<(), String>>,
) -> impl IntoView {
    let st = use_app();
    let filters = move || filters.map(|f| f.run(())).unwrap_or_default();
    view! {
        <ActionMenu label="Export" items=vec![
            MenuItem::new("Excel", "Die angezeigten Zeilen als .xlsx", move || run(st, list, "xlsx", filters(), table.run(()))),
            MenuItem::new("CSV", "Die angezeigten Zeilen als .csv (Semikolon, UTF-8)", move || run(st, list, "csv", filters(), table.run(()))),
        ]/>
    }
}

// ---------------------------------------------------------------- Views

/// A page's filters as named values.
pub type Fields = Vec<(&'static str, RwSignal<String>)>;

/// Set filters in words, for the log on export.
pub fn filter_text(fields: &Fields) -> String {
    fields
        .iter()
        .filter_map(|(key, signal)| {
            let value = signal.get_untracked();
            (!value.is_empty()).then(|| format!("{key}: {value}"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Saved views of a page. The selection is in the filter bar (only if there are any),
/// Saving is in the expandable filter box.
#[derive(Clone, Copy)]
pub struct Views {
    page: &'static str,
    label: &'static str,
    data: RwSignal<Option<SavedViewsPage>>,
    version: RwSignal<u32>,
    chosen: RwSignal<String>,
    saving: RwSignal<bool>,
    name: RwSignal<String>,
    shared: RwSignal<String>,
    fields: StoredValue<Fields>,
    /// Default values of the page: apply to filters that a view does not mention.
    defaults: StoredValue<Vec<String>>,
}

impl Views {
    /// `defaults`: default values of the page, in case the filters already come from the address (`AppState::bind_params`).
    pub fn new(page: &'static str, fields: Fields, defaults: Option<Vec<String>>) -> Self {
        let defaults: Vec<String> = defaults.unwrap_or_else(|| fields.iter().map(|(_, s)| s.get_untracked()).collect());
        let views = Self {
            page,
            label: "Ansicht",
            data: RwSignal::new(None),
            version: RwSignal::new(0),
            chosen: RwSignal::new(String::new()),
            saving: RwSignal::new(false),
            name: RwSignal::new(String::new()),
            shared: RwSignal::new("private".to_string()),
            fields: StoredValue::new(fields),
            defaults: StoredValue::new(defaults),
        };
        Effect::new(move |_| {
            views.version.get();
            spawn_local(async move {
                if let Ok(result) = api::get::<SavedViewsPage>(&format!("/api/views?page={page}")).await {
                    views.data.try_set(Some(result));
                }
            });
        });
        views
    }

    /// Another name for the select field, where "Ansicht" already means something else.
    pub fn labelled(mut self, label: &'static str) -> Self {
        self.label = label;
        self
    }

    fn current(self) -> Option<SavedView> {
        let id: i64 = self.chosen.get().parse().ok()?;
        self.data.with(|d| d.as_ref().and_then(|d| d.views.iter().find(|v| v.id == id).cloned()))
    }

    fn apply(self, value: String) {
        self.chosen.set(value);
        let view = self.current();
        self.fields.with_value(|fields| {
            self.defaults.with_value(|defaults| {
                for ((key, signal), default) in fields.iter().zip(defaults) {
                    let value =
                        view.as_ref().and_then(|v| v.filters.get(*key).cloned()).unwrap_or_else(|| default.clone());
                    signal.set(value);
                }
            })
        });
    }

    fn save(self) {
        let st = use_app();
        let filters: BTreeMap<String, String> = self.fields.with_value(|fields| {
            self.defaults.with_value(|defaults| {
                fields
                    .iter()
                    .zip(defaults)
                    .filter_map(|((key, signal), default)| {
                        let value = signal.get_untracked();
                        (value != *default).then(|| (key.to_string(), value))
                    })
                    .collect()
            })
        });
        let target = self.shared.get_untracked();
        let (kind, group_id) = match target.strip_prefix('g').and_then(|id| id.parse::<i64>().ok()) {
            Some(id) => ("group".to_string(), Some(id)),
            None => (target, None),
        };
        let body =
            SavedViewInput { page: self.page.into(), name: self.name.get_untracked(), filters, shared: kind, group_id };
        spawn_local(async move {
            match api::post_unit("/api/views", &st.csrf(), &body).await {
                Ok(()) => {
                    st.notify("Ansicht gespeichert.");
                    self.saving.set(false);
                    self.name.set(String::new());
                    self.version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    }

    fn remove(self, id: i64) {
        let st = use_app();
        spawn_local(async move {
            match api::delete_unit(&format!("/api/views/{id}"), &st.csrf()).await {
                Ok(()) => {
                    st.notify("Ansicht gelöscht.");
                    self.chosen.set(String::new());
                    self.version.update(|v| *v += 1);
                }
                Err(err) => st.handle(err),
            }
        });
    }
}

fn view_label(v: &SavedView) -> String {
    match v.shared.as_str() {
        "all" => tf!("{} (alle)", v.name),
        "group" => format!("{} ({})", v.name, v.group_name),
        _ => v.name.clone(),
    }
}

/// Selection of saved views in the filter bar; only appears once there is one.
#[component]
pub fn ViewPicker(views: Views) -> impl IntoView {
    let st = use_app();
    let page = views.page;
    let any = move || views.data.with(|d| d.as_ref().is_some_and(|d| !d.views.is_empty()));
    view! {
        <Show when=any>
            <span class="view-bar">
                <label class="fbar-view">
                    <span>{t(views.label)}</span>
                    <select id=format!("view-{page}") on:change=move |ev| views.apply(event_target_value(&ev))>
                        <option value="" selected=move || views.chosen.get().is_empty()>{t("Standard")}</option>
                        {move || views.data.get().map(|d| d.views.into_iter().map(|v| {
                            let id = v.id.to_string();
                            let id2 = id.clone();
                            let text = if v.own { view_label(&v) } else { tf!("{} · von {}", view_label(&v), v.by) };
                            view! { <option value=id selected=move || views.chosen.get() == id2>{text}</option> }
                        }).collect_view())}
                    </select>
                </label>
                {move || views.current().filter(|v| v.own || (st.is_admin() && v.shared != "private")).map(|v| {
                    let id = v.id;
                    let name = v.name.clone();
                    let shared = v.shared != "private";
                    view! { <button id=format!("view-delete-{page}") class="icon-btn" type="button" aria-label={t("Ansicht löschen")} title={t("Ansicht löschen")} on:click=move |_| {
                        let text = if shared { t("Die Ansicht ist geteilt und verschwindet auch für alle anderen.") } else { t("Die gespeicherten Filter gehen verloren; die Daten selbst bleiben.") };
                        st.ask(tf!("Ansicht „{}“ löschen?", name), text, t("Ansicht löschen"), move || views.remove(id));
                    }><Icon name="trash"/></button> }
                })}
            </span>
        </Show>
    }
}

/// 'Save as view' in the filter box, with name and audience.
#[component]
pub fn ViewSave(views: Views) -> impl IntoView {
    let page = views.page;
    let Views { saving, name, shared, data, .. } = views;
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        views.save();
    };
    view! {
        <Show when=move || !saving.get()>
            <button id=format!("view-save-{page}") class="linkbtn small" type="button" on:click=move |_| {
                if let Some(v) = views.current().filter(|v| v.own) { name.set(v.name); }
                saving.set(true);
            }>{t("Als Ansicht speichern")}</button>
        </Show>
        {move || saving.get().then(|| view! {
            <form class="view-form" on:submit=save>
                <input class="note-input" required minlength="2" maxlength="60" placeholder={t("Name, z. B. Austritte im Vertrieb")} aria-label={t("Name der Ansicht")}
                    prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev))/>
                <select aria-label={t("Für wen")} on:change=move |ev| shared.set(event_target_value(&ev)) prop:value=move || shared.get()>
                    <option value="private">{t("nur für mich")}</option>
                    {data.get().map(|d| d.groups.into_iter().map(|g| view! { <option value={format!("g{}", g.id)}>{tf!("Gruppe {}", g.name)}</option> }).collect_view())}
                    <option value="all">{t("für alle")}</option>
                </select>
                <button class="btn sm pri" type="submit"><Icon name="check"/>{t("Speichern")}</button>
                <button class="btn sm" type="button" on:click=move |_| saving.set(false)>{t("Abbrechen")}</button>
            </form>
        })}
    }
}
