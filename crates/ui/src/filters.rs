//! Unified filter bar for lists. One row with search, the most important choice (segment), a "Filter" button
//! and, on the right, hit count, views and export. The remaining filters sit in a collapsible panel in
//! equal-width columns; when the panel is closed, active filters appear as chips below the row. That way,
//! someone new to Pakt first sees only search and list, and nothing is filtered out of sight.

use leptos::prelude::*;

use crate::i18n::t;
use crate::lists::{ViewPicker, ViewSave, Views};
use crate::widgets::Icon;

/// A filter in the collapsible panel: select field or date.
#[derive(Clone)]
pub struct Filter {
    label: &'static str,
    id: &'static str,
    signal: RwSignal<String>,
    /// Value at which the filter restricts nothing; "Reset" goes back to it.
    neutral: String,
    /// Value and displayed (already translated) text; `None` for a date field.
    options: Option<Signal<Vec<(String, String)>>>,
    /// Sorting: sits in the panel but does not count as a filter and does not appear as a chip.
    sort: bool,
}

impl Filter {
    pub fn select(
        label: &'static str,
        id: &'static str,
        signal: RwSignal<String>,
        options: impl Fn() -> Vec<(String, String)> + Send + Sync + 'static,
    ) -> Self {
        Self { label, id, signal, neutral: String::new(), options: Some(Signal::derive(options)), sort: false }
    }

    pub fn date(label: &'static str, id: &'static str, signal: RwSignal<String>) -> Self {
        Self { label, id, signal, neutral: String::new(), options: None, sort: false }
    }

    pub fn neutral(mut self, value: &str) -> Self {
        self.neutral = value.to_string();
        self
    }

    pub fn sort(mut self) -> Self {
        self.sort = true;
        self
    }

    fn active(&self) -> bool {
        !self.sort && self.signal.with(|v| *v != self.neutral)
    }

    /// The selected value in words, for the chip.
    fn shown(&self) -> String {
        let value = self.signal.get();
        match &self.options {
            Some(options) => options
                .with(|o| {
                    o.iter().find(|(v, _)| *v == value).map(|(_, text)| text.trim_start_matches("· ").to_string())
                })
                .unwrap_or(value),
            None => crate::pages::german_date(&value),
        }
    }

    fn reset(&self) {
        self.signal.set(self.neutral.clone());
    }
}

/// Fixed options: values with German text, which is translated.
pub fn opts(list: &[(&str, &'static str)]) -> Vec<(String, String)> {
    list.iter().map(|(value, text)| (value.to_string(), t(text).to_string())).collect()
}

/// "all" first, then values whose text equals the value (e.g. area names).
pub fn all_and(values: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    std::iter::once((String::new(), t("alle").to_string())).chain(values).collect()
}

/// Search field of the bar.
#[derive(Clone, Copy)]
pub struct Search {
    pub signal: RwSignal<String>,
    pub id: &'static str,
    pub placeholder: &'static str,
    pub label: &'static str,
}

#[component]
pub fn FilterBar(
    #[prop(optional)] filters: Vec<Filter>,
    #[prop(optional)] search: Option<Search>,
    /// Most important choice directly in the row, e.g. an "Open · Mine · All" segment.
    #[prop(optional, into)]
    lead: Option<ViewFn>,
    /// Right side: hit count, export and the like.
    #[prop(optional, into)]
    tail: Option<ViewFn>,
    #[prop(optional)] views: Option<Views>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let filters = StoredValue::new(filters);
    let has_filters = filters.with_value(|f| !f.is_empty());
    let panel_id = filters.with_value(|f| f.first().map(|f| format!("{}-panel", f.id)).unwrap_or_default());
    let active = move || filters.with_value(|f| f.iter().filter(|f| f.active()).count());
    let searching = move || search.is_some_and(|s| s.signal.with(|v| !v.is_empty()));
    let reset_all = move || {
        filters.with_value(|f| f.iter().for_each(Filter::reset));
        if let Some(s) = search {
            s.signal.set(String::new());
        }
    };
    let field = |f: Filter| {
        let Filter { label, id, signal, options, .. } = f;
        let control = match options {
            Some(options) => view! {
                <select id=id on:change=move |ev| signal.set(event_target_value(&ev))>
                    {move || options.get().into_iter().map(|(value, text)| {
                        let v = value.clone();
                        view! { <option value=value selected=move || signal.get() == v>{text}</option> }
                    }).collect_view()}
                </select>
            }
            .into_any(),
            None => view! {
                <input id=id type="date" prop:value=move || signal.get() on:input=move |ev| signal.set(event_target_value(&ev))/>
            }
            .into_any(),
        };
        view! { <label class="fbar-fld"><span>{t(label)}</span>{control}</label> }
    };
    view! {
        <div class="fbar">
            <div class="fbar-row" role="group" aria-label={t("Filter")}>
                {search.map(|s| view! {
                    <label class="fbar-search">
                        <Icon name="search"/>
                        <input id=s.id type="search" placeholder={t(s.placeholder)} aria-label={t(s.label)}
                            prop:value=move || s.signal.get() on:input=move |ev| s.signal.set(event_target_value(&ev))/>
                        {move || searching().then(|| view! {
                            <button type="button" class="fbar-clear" aria-label={t("Suche leeren")} on:click=move |_| s.signal.set(String::new())><Icon name="x"/></button>
                        })}
                    </label>
                })}
                {lead.map(|lead| lead.run())}
                {has_filters.then(|| {
                    let panel_id = panel_id.clone();
                    view! {
                        <button type="button" class={move || if open.get() || active() > 0 { "btn fbar-toggle on" } else { "btn fbar-toggle" }}
                            aria-expanded=move || open.get().to_string() aria-controls=panel_id
                            on:click=move |_| open.update(|o| *o = !*o)>
                            <Icon name="sliders"/>{t("Filter")}
                            {move || (active() > 0).then(|| view! { <span class="fbar-n">{active()}</span> })}
                        </button>
                    }
                })}
                <span class="fbar-end">
                    {views.map(|v| view! { <ViewPicker views=v/> })}
                    {tail.map(|tail| tail.run())}
                </span>
            </div>
            {has_filters.then(|| view! {
                <div class="fbar-panel" id=panel_id hidden=move || !open.get()>
                    <div class="fbar-grid">
                        {filters.with_value(|f| f.iter().cloned().map(field).collect_view())}
                    </div>
                    <div class="fbar-foot">
                        <button type="button" class="linkbtn small" disabled=move || active() == 0 && !searching() on:click=move |_| reset_all()>{t("Filter zurücksetzen")}</button>
                        {views.map(|v| view! { <ViewSave views=v/> })}
                        <button type="button" class="btn sm fbar-done" on:click=move |_| open.set(false)>{t("Fertig")}</button>
                    </div>
                </div>
            })}
            {move || (!open.get() && active() > 0).then(|| view! {
                <div class="fbar-chips" role="group" aria-label={t("Gesetzte Filter")}>
                    {filters.with_value(|f| f.iter().filter(|f| f.active()).map(|f| {
                        let label = t(f.label);
                        let text = f.shown();
                        let reset = f.clone();
                        view! {
                            <span class="chip fbar-chip">
                                <span class="muted">{label}": "</span><b>{text}</b>
                                <button type="button" class="chip-x" aria-label={tf!("Filter {} entfernen", label)} on:click=move |_| reset.reset()><Icon name="x"/></button>
                            </span>
                        }
                    }).collect_view())}
                    <button type="button" class="linkbtn small" on:click=move |_| reset_all()>{t("Alle zurücksetzen")}</button>
                </div>
            })}
        </div>
    }
}
