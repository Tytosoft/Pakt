//! Dashboard: the start page made of panels in a 12-column grid. Variables (area, system,
//! risk) and period apply to all panels and are part of the address. Requests can be viewed
//! large and edited in the inspector on the right, all also by keyboard.
//!
//! Charts are inline SVG with geometry attributes, without `style` attributes (strict CSP) and
//! without a library. Colours come from the stylesheet: series in a fixed order, states
//! always with a word or legend.

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{Dashboard, EventView, RequestStatus, RequestView, Risk, RunLane, RunState, System};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::api::{self, ApiError};
use crate::app::typing;
use crate::i18n::t;
use crate::pages::{comments_view, loading};
use crate::state::{AppState, DashPanel, DashVars, Page, Phase, store, stored, use_app};
use crate::widgets::{Icon, tag_class};

/// Coordinates with one decimal place for SVG attributes.
fn n(v: f64) -> String {
    format!("{v:.1}")
}

fn waiting(days: u32) -> String {
    match days {
        0 => t("heute").into(),
        1 => t("1 Tag").into(),
        d => tf!("{} Tage", d),
    }
}

/// Day `iso` (YYYY-MM-DD) shifted by `delta` days; if the result is not before today, empty (= today).
fn shift_end(iso: &str, delta: i64) -> String {
    let mut parts = iso.split('-').filter_map(|p| p.parse::<i32>().ok());
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else { return String::new() };
    let day = 86_400_000.0;
    let base = js_sys::Date::utc(y as f64, (m - 1) as f64) + (d - 1) as f64 * day;
    let target = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(base + delta as f64 * day));
    let now = js_sys::Date::new_0();
    let today =
        js_sys::Date::utc(now.get_full_year() as f64, now.get_month() as f64) + (now.get_date() as f64 - 1.0) * day;
    if target.get_time() >= today {
        return String::new();
    }
    format!("{:04}-{:02}-{:02}", target.get_utc_full_year(), target.get_utc_month() + 1, target.get_utc_date())
}

#[derive(Debug, PartialEq)]
enum Refresh {
    NewQuery,
    Manual,
    Timer,
}

fn refresh_kind(previous: Option<&(String, u32)>, query: &str, revision: u32) -> Refresh {
    match previous {
        Some((old, rev)) if old == query && *rev == revision => Refresh::Timer,
        Some((old, _)) if old == query => Refresh::Manual,
        _ => Refresh::NewQuery,
    }
}

#[component]
pub fn DashboardPage() -> impl IntoView {
    let st = use_app();
    let data = RwSignal::new(None::<Dashboard>);
    let failed = RwSignal::new(String::new());
    let query = Memo::new(move |_| st.dash.with(|d| d.api_query()));
    let seq = StoredValue::new(0u32);
    // A timer tick refreshes only this page, never the global foreground revision.
    let tick = RwSignal::new(0u32);
    Effect::new(move |previous: Option<(String, u32)>| {
        tick.get();
        let q = query.get();
        let revision = st.revision.get();
        let refresh = refresh_kind(previous.as_ref(), &q, revision);
        if refresh == Refresh::NewQuery {
            data.set(None);
            failed.set(String::new());
        }
        let path = format!("/api/dashboard?{q}");
        let mine = seq.get_value() + 1;
        seq.set_value(mine);
        spawn_local(async move {
            let result = if refresh == Refresh::Timer {
                // The schedule tile uses the overview, the "my work" tile the task counts. Refresh them
                // without the foreground reload, which would count as activity and extend the session.
                match api::get_background::<model::dto::Overview>("/api/overview").await {
                    Ok(overview) => {
                        if seq.try_get_value() != Some(mine) {
                            return;
                        }
                        st.overview.set(Some(overview));
                        if let Ok(tasks) = api::get_background::<model::dto::TasksPage>("/api/tasks").await {
                            st.tasks_mine.set(tasks.mine);
                        }
                        if let Ok(work) = api::get_background::<model::dto::MyWork>("/api/my/work").await {
                            st.work_total.set(work.total);
                        }
                        if seq.try_get_value() != Some(mine) {
                            return;
                        }
                        api::get_background::<Dashboard>(&path).await
                    }
                    Err(err) => Err(err),
                }
            } else {
                api::get::<Dashboard>(&path).await
            };
            if seq.try_get_value() != Some(mine) {
                return;
            }
            match result {
                Ok(d) => {
                    data.try_set(Some(d));
                    failed.try_set(String::new());
                }
                Err(
                    err @ (ApiError::Unauthorized
                    | ApiError::MfaPending
                    | ApiError::MfaSetup
                    | ApiError::PasswordChange),
                ) => st.handle(err),
                Err(err) => {
                    failed.try_set(err.message());
                }
            }
        });
        (q, revision)
    });

    // Refresh automatically as long as the dashboard is open.
    let timer = StoredValue::new(None::<IntervalHandle>);
    Effect::new(move |_| {
        let secs = st.refresh.get();
        if let Some(handle) = timer.get_value() {
            handle.clear();
        }
        let handle = (secs > 0)
            .then(|| {
                set_interval_with_handle(
                    move || {
                        // Do not redraw in the middle of an input or a dialog: that would discard what is being typed.
                        let busy = typing()
                            || st.palette.get_untracked()
                            || st.reject.get_untracked().is_some()
                            || st.confirm.with_untracked(|c| c.is_some());
                        if !busy {
                            tick.update(|n| *n = n.wrapping_add(1));
                        }
                    },
                    std::time::Duration::from_secs(secs as u64),
                )
                .ok()
            })
            .flatten();
        timer.set_value(handle);
    });
    on_cleanup(move || {
        if let Some(handle) = timer.try_get_value().flatten() {
            handle.clear();
        }
    });

    let technical = st.is_technical();
    let layout = RwSignal::new(load_layout(technical));
    let editing = RwSignal::new(false);
    // Set filters stay visible: after reloading the filter bar is open.
    let filter =
        RwSignal::new(st.dash.with_untracked(|d| d.area.is_some() || !d.system.is_empty() || !d.risk.is_empty()));
    let hover_panel = RwSignal::new(None::<DashPanel>);
    keyboard(st, data, hover_panel);
    // Only a change of view redraws, not every selection of a row.
    let mode = Memo::new(move |_| st.dash.with(|d| d.view));

    view! {
        <div class="db">
            {st.is_admin().then(|| view! { <crate::setup::SetupCard/> })}
            <Toolbar data=data editing=editing filter=filter/>
            <Show when=move || filter.get()><Variables/></Show>
            {move || (!failed.get().is_empty()).then(|| view! {
                <div class="banner warn db-fail" role="alert">
                    <Icon name="alert"/>{failed.get()}
                    {data.with(|d| d.is_some()).then(|| t("Angezeigt wird der letzte erfolgreiche Stand."))}
                    <button id="db-retry" class="btn sm" on:click=move |_| st.reload()>{t("Erneut versuchen")}</button>
                </div>
            })}
            {move || match (data.get(), mode.get()) {
                (None, _) if !failed.get().is_empty() => ().into_any(),
                (None, _) => loading(),
                (Some(d), None) => grid(st, d, layout, editing, hover_panel).into_any(),
                (Some(d), Some(DashPanel::Requests)) => requests_view(st, d).into_any(),
                (Some(d), Some(DashPanel::Series)) => series_view(st, d).into_any(),
            }}
        </div>
    }
}

/// Keyboard shortcuts of the dashboard. Two-key sequences as usual for dashboards: `d r`, `t ←`, `t →`.
fn keyboard(st: AppState, data: RwSignal<Option<Dashboard>>, hover_panel: RwSignal<Option<DashPanel>>) {
    let chord = StoredValue::new(None::<char>);
    let handle = window_event_listener(ev::keydown, move |event| {
        if st.phase.get_untracked() != Phase::Ready
            || st.page.get_untracked() != Page::Overview
            || st.palette.get_untracked()
            || st.reject.get_untracked().is_some()
            || st.confirm.with_untracked(|c| c.is_some())
            || st.session_left.get_untracked().is_some()
            || event.ctrl_key()
            || event.meta_key()
            || event.alt_key()
            || typing()
        {
            return;
        }
        let key = event.key();
        let pending = chord.get_value();
        chord.set_value(None);
        let requests = || data.with_untracked(|d| d.as_ref().map(|d| d.requests.clone()).unwrap_or_default());
        let selected = |list: &[RequestView]| {
            let id = st.dash.with_untracked(|d| d.request);
            list.iter().position(|r| Some(r.id) == id)
        };
        match (pending, key.as_str()) {
            (Some('d'), "r") => {
                st.reload();
                st.notify("Übersicht aktualisiert.");
            }
            (Some('t'), "ArrowLeft" | "ArrowRight") => {
                event.prevent_default();
                shift(st, data, if key == "ArrowLeft" { -1 } else { 1 });
            }
            (_, "d") => chord.set_value(Some('d')),
            (_, "t") => chord.set_value(Some('t')),
            (_, "j" | "k") => {
                let list = requests();
                if list.is_empty() {
                    return;
                }
                let next = match (selected(&list), key.as_str()) {
                    (None, _) => 0,
                    (Some(i), "j") => (i + 1).min(list.len() - 1),
                    (Some(i), _) => i.saturating_sub(1),
                };
                let id = list[next].id;
                st.dash.update(|d| d.request = Some(id));
            }
            // On a button or link, Enter belongs to the button.
            (_, "Enter") if crate::app::on_control() => {}
            (_, "Enter") => {
                let list = requests();
                if let Some(first) = list.first() {
                    let id = st
                        .dash
                        .with_untracked(|d| d.request)
                        .filter(|id| list.iter().any(|r| r.id == *id))
                        .unwrap_or(first.id);
                    st.dash.update(|d| {
                        d.view = Some(DashPanel::Requests);
                        d.request = Some(id);
                    });
                }
            }
            (_, "a" | "r") => {
                let list = requests();
                let Some(r) = selected(&list).map(|i| list[i].clone()) else { return };
                if st.approving(r.id) {
                    return;
                }
                if !r.can_decide {
                    st.fail("Diesen Antrag kannst du nicht entscheiden.");
                } else if key == "r" {
                    st.decide(r.id, false);
                } else if r.needs_review() {
                    // Critical: decided only on the request's own page.
                    st.go(Page::Request(r.id));
                } else {
                    st.decide(r.id, true);
                }
            }
            (_, "v") => {
                let panel = hover_panel.get_untracked().unwrap_or(DashPanel::Requests);
                st.dash.update(|d| d.view = if d.view.is_some() { None } else { Some(panel) });
            }
            (_, "c") if st.dash.with_untracked(|d| d.view) == Some(DashPanel::Requests) => {
                event.prevent_default();
                focus_comment();
            }
            (_, "Escape") => st.dash.update(|d| d.view = None),
            _ => {}
        }
    });
    on_cleanup(move || handle.remove());
}

fn focus_comment() {
    if let Some(element) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|doc| doc.query_selector(".db-insp .comments .note-input").ok().flatten())
        .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
    {
        let _ = element.focus();
    }
}

/// Shift the period by its length; forward at most up to today.
fn shift(st: AppState, data: RwSignal<Option<Dashboard>>, direction: i64) {
    let Some((end, today)) = data.with_untracked(|d| d.as_ref().map(|d| (d.end.clone(), d.is_today))) else { return };
    if direction > 0 && today {
        return;
    }
    let days = st.dash.with_untracked(|d| d.days) as i64;
    let next = shift_end(&end, direction * days);
    st.dash.update(|d| d.end = next);
}

#[component]
fn Toolbar(data: RwSignal<Option<Dashboard>>, editing: RwSignal<bool>, filter: RwSignal<bool>) -> impl IntoView {
    let st = use_app();
    let picker = RwSignal::new(false);
    // The period menu closes on a click outside and with Esc.
    let outside = window_event_listener(ev::click, move |event| {
        if !picker.get_untracked() {
            return;
        }
        let inside = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest(".db-pick-wrap").ok().flatten())
            .is_some();
        if !inside {
            picker.set(false);
        }
    });
    let escape = window_event_listener(ev::keydown, move |event| {
        if event.key() == "Escape" && picker.get_untracked() {
            picker.set(false);
        }
    });
    on_cleanup(move || {
        outside.remove();
        escape.remove();
    });
    // Set values of area, system and risk; period does not count.
    let set = move || {
        st.dash.with(|d| {
            usize::from(d.area.is_some()) + usize::from(!d.system.is_empty()) + usize::from(!d.risk.is_empty())
        })
    };
    view! {
        <div class="db-bar">
            <h1>{t("Übersicht")}</h1>
            <span class="db-updated">{move || data.with(|d| d.as_ref().map(|d| tf!("Stand {}", d.updated)).unwrap_or_default())}</span>
            <div class="db-bar-r">
                <button id="db-filter" class=move || { if filter.get() || set() > 0 { "db-btn on" } else { "db-btn" } } aria-expanded=move || filter.get().to_string()
                    on:click=move |_| filter.update(|open| *open = !*open)>
                    {t("Filter")}
                    {move || (set() > 0).then(|| view! { <small>{set().to_string()}</small> })}
                </button>
                <div class="db-pick-wrap">
                    <button id="db-range" class="db-btn db-range" aria-expanded=move || picker.get().to_string()
                        on:click=move |_| picker.update(|open| *open = !*open)>
                        <Icon name="clock"/>
                        <span>{move || {
                            let days = st.dash.with(|d| d.days);
                            let label = data.with(|d| d.as_ref().filter(|d| !d.is_today).map(|d| d.range_label.clone()));
                            label.unwrap_or_else(|| tf!("Letzte {} Tage", days))
                        }}</span>
                        <Icon name="down"/>
                    </button>
                    <Show when=move || picker.get()>
                        <div class="db-pick">
                            {model::dto::DASHBOARD_RANGES.into_iter().map(|days| view! {
                                <button class=move || if st.dash.with(|d| d.days == days && d.end.is_empty()) { "on" } else { "" }
                                    on:click=move |_| { st.dash.update(|d| { d.days = days; d.end = String::new(); }); picker.set(false); }>
                                    {tf!("Letzte {} Tage", days)}
                                </button>
                            }).collect_view()}
                            <hr/>
                            <button id="db-earlier" title={t("Zeitraum zurück (t ←)")}
                                on:click=move |_| { shift(st, data, -1); picker.set(false); }>{t("Früher")}</button>
                            <button id="db-later" title={t("Zeitraum vor (t →)")}
                                disabled=move || data.with(|d| d.as_ref().is_none_or(|d| d.is_today))
                                on:click=move |_| { shift(st, data, 1); picker.set(false); }>{t("Später")}</button>
                            <hr/>
                            <label class="db-pick-auto">
                                <span>{t("Automatisch aktualisieren")}</span>
                                <select id="db-interval" on:change=move |ev| {
                                    let secs = event_target_value(&ev).parse().unwrap_or(0);
                                    store("pakt-refresh", &secs.to_string());
                                    st.refresh.set(secs);
                                    picker.set(false);
                                }>
                                    {[(0u32, t("Aus")), (60, t("1 min")), (300, t("5 min"))].into_iter().map(|(secs, label)| view! {
                                        <option value=secs.to_string() selected=move || st.refresh.get() == secs>{t(label)}</option>
                                    }).collect_view()}
                                </select>
                            </label>
                        </div>
                    </Show>
                </div>
                <button id="db-refresh" class="db-btn" title={t("Aktualisieren (d r)")} aria-label={t("Aktualisieren")} on:click=move |_| st.reload()>
                    <Icon name="sync"/>
                </button>
                <button id="db-edit" class=move || if editing.get() { "db-btn on" } else { "db-btn" } aria-pressed=move || editing.get().to_string()
                    title={t("Kacheln hinzufügen, entfernen, verschieben und in der Breite ändern")}
                    on:click=move |_| { editing.update(|e| *e = !*e); st.dash.update(|d| d.view = None); }>
                    <Icon name="grid"/>{move || if editing.get() { t("Fertig") } else { t("Anpassen") }}
                </button>
            </div>
        </div>
    }
}

/// Variable bar: applies to all panels.
#[component]
fn Variables() -> impl IntoView {
    let st = use_app();
    let areas = move || {
        st.me.with(|me| {
            let Some(me) = me else { return Vec::new() };
            let visible: Vec<_> = me.areas.iter().filter(|a| a.level.can_view()).cloned().collect();
            let depth = |id: i64| {
                let mut depth = 0;
                let mut current = visible.iter().find(|a| a.id == id).and_then(|a| a.parent);
                while let Some(parent) = current {
                    depth += 1;
                    current = visible.iter().find(|a| a.id == parent).and_then(|a| a.parent);
                    if depth > 8 {
                        break;
                    }
                }
                depth
            };
            // Tree order: parents before children.
            let mut ordered = Vec::new();
            fn walk(list: &[model::dto::AreaAccess], parent: Option<i64>, out: &mut Vec<model::dto::AreaAccess>) {
                for area in list.iter().filter(|a| {
                    a.parent == parent || (parent.is_none() && !list.iter().any(|o| Some(o.id) == a.parent))
                }) {
                    if out.iter().any(|o: &model::dto::AreaAccess| o.id == area.id) {
                        continue;
                    }
                    out.push(area.clone());
                    walk(list, Some(area.id), out);
                }
            }
            walk(&visible, None, &mut ordered);
            ordered
                .into_iter()
                .map(|a| (a.id, format!("{}{}", "\u{a0}\u{a0}\u{a0}".repeat(depth(a.id)), a.name)))
                .collect::<Vec<_>>()
        })
    };
    view! {
        <div class="db-vars" role="group" aria-label={t("Variablen")}>
            <label class="db-var">
                <span>{t("Bereich")}</span>
                <select id="var-area" on:change=move |ev| {
                    let value = event_target_value(&ev);
                    st.dash.update(|d| { d.area = value.parse().ok(); d.request = None; });
                }>
                    <option value="" selected=move || st.dash.with(|d| d.area.is_none())>{t("Alle")}</option>
                    {move || areas().into_iter().map(|(id, label)| view! {
                        <option value=id.to_string() selected=move || st.dash.with(|d| d.area == Some(id))>{label}</option>
                    }).collect_view()}
                </select>
            </label>
            <label class="db-var">
                <span>{t("System")}</span>
                <select id="var-system" on:change=move |ev| {
                    let value = event_target_value(&ev);
                    st.dash.update(|d| { d.system = value; d.request = None; });
                }>
                    <option value="" selected=move || st.dash.with(|d| d.system.is_empty())>{t("Alle")}</option>
                    {System::ALL.into_iter().map(|system| view! {
                        <option value=system.slug() selected=move || st.dash.with(|d| d.system == system.slug())>{t(system.label())}</option>
                    }).collect_view()}
                </select>
            </label>
            <label class="db-var">
                <span>{t("Risiko")}</span>
                <select id="var-risk" on:change=move |ev| {
                    let value = event_target_value(&ev);
                    st.dash.update(|d| { d.risk = value; d.request = None; });
                }>
                    <option value="" selected=move || st.dash.with(|d| d.risk.is_empty())>{t("Alle")}</option>
                    {Risk::ALL.into_iter().rev().map(|risk| view! {
                        <option value=risk.slug() selected=move || st.dash.with(|d| d.risk == risk.slug())>{t(risk.label())}</option>
                    }).collect_view()}
                </select>
            </label>
            <Show when=move || st.dash.with(|d| d.filtered())>
                <button class="db-btn db-reset" on:click=move |_| st.dash.update(|d| {
                    *d = DashVars { days: d.days, end: d.end.clone(), ..DashVars::default() };
                })>{t("Variablen zurücksetzen")}</button>
            </Show>
        </div>
    }
}

/// Button on the right of the panel header: view large or back to the small view.
#[derive(Clone, Copy)]
enum Zoom {
    None,
    Big(DashPanel),
    Small,
}

/// Panel header: title, subtitle, 'view large' or 'shrink' where possible.
fn panel_head(title: &'static str, sub: String, zoom: Zoom) -> impl IntoView {
    panel_head_text(t(title).to_string(), sub, zoom)
}

fn panel_head_text(title: String, sub: String, zoom: Zoom) -> impl IntoView {
    let st = use_app();
    view! {
        <div class="pn-h">
            <h2>{title.clone()}</h2>
            <span class="pn-sub">{sub}</span>
            {match zoom {
                Zoom::Big(panel) => view! {
                    <button class="pn-btn" title={t("Groß ansehen (v)")} aria-label=tf!("{} groß ansehen", title.clone())
                        on:click=move |_| st.dash.update(|d| d.view = Some(panel))>
                        <Icon name="eye"/>
                    </button>
                }.into_any(),
                Zoom::Small => view! {
                    <button class="pn-btn pn-small" title={t("Zurück zur kleinen Ansicht (Esc)")} aria-label={t("Zurück zur kleinen Ansicht")}
                        on:click=move |_| st.dash.update(|d| d.view = None)>
                        <Icon name="zoomout"/><span>{t("Verkleinern")}</span>
                    </button>
                }.into_any(),
                Zoom::None => ().into_any(),
            }}
        </div>
    }
}

// ---------------------------------------------------------------- Tiles

/// What can appear on the dashboard as a tile. Each person chooses order and width themselves
/// ('Customise'); the browser remembers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tile {
    Open,
    Overdue,
    Tasks,
    Drifts,
    Orphans,
    Review,
    MyWork,
    Series,
    DriftBars,
    Lanes,
    Requests,
    Schedule,
    Log,
    Shortcuts,
}

impl Tile {
    const ALL: [Tile; 14] = [
        Tile::Open,
        Tile::Overdue,
        Tile::Tasks,
        Tile::Drifts,
        Tile::Orphans,
        Tile::Review,
        Tile::MyWork,
        Tile::Series,
        Tile::DriftBars,
        Tile::Lanes,
        Tile::Requests,
        Tile::Schedule,
        Tile::Log,
        Tile::Shortcuts,
    ];

    fn slug(self) -> &'static str {
        match self {
            Tile::Open => "offen",
            Tile::Overdue => "ueberfaellig",
            Tile::Tasks => "umsetzung",
            Tile::Drifts => "abweichungen",
            Tile::Orphans => "verwaist",
            Tile::Review => "rezertifizierung",
            Tile::MyWork => "aufgaben",
            Tile::Series => "verlauf",
            Tile::DriftBars => "systeme",
            Tile::Lanes => "laeufe",
            Tile::Requests => "antraege",
            Tile::Schedule => "zeitplan",
            Tile::Log => "ereignisse",
            Tile::Shortcuts => "schnellzugriff",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tile::Open => "Offene Anträge (Zahl)",
            Tile::Overdue => "Älter als 3 Tage",
            Tile::Tasks => "IT-Aufgaben offen",
            Tile::Drifts => "Abweichungen (Zahl)",
            Tile::Orphans => "Verwaiste Konten",
            Tile::Review => "Rezertifizierung",
            Tile::MyWork => "Meine Aufgaben",
            Tile::Series => "Anträge pro Tag",
            Tile::DriftBars => "Abweichungen je System",
            Tile::Lanes => "Läufe der Anbindungen",
            Tile::Requests => "Offene Anträge (Tabelle)",
            Tile::Schedule => "Eintritte, Austritte, Wechsel",
            Tile::Log => "Ereignisse",
            Tile::Shortcuts => "Schnellzugriff",
        }
    }

    fn default_width(self) -> u8 {
        match self {
            Tile::Drifts | Tile::Orphans | Tile::Review | Tile::MyWork => 2,
            Tile::Series => 8,
            Tile::Open | Tile::Overdue | Tile::Tasks | Tile::DriftBars | Tile::Shortcuts => 4,
            Tile::Lanes => 7,
            Tile::Requests => 5,
            Tile::Schedule | Tile::Log => 12,
        }
    }

    /// Narrower becomes unreadable.
    fn min_width(self) -> u8 {
        match self {
            Tile::Open | Tile::Overdue | Tile::Tasks | Tile::Drifts | Tile::Orphans | Tile::Review | Tile::MyWork => 2,
            Tile::DriftBars | Tile::Shortcuts => 3,
            _ => 4,
        }
    }

    fn parse(value: &str) -> Option<Tile> {
        Tile::ALL.into_iter().find(|tile| tile.slug() == value)
    }
}

/// Possible widths in the 12-column grid.
const WIDTHS: [u8; 9] = [2, 3, 4, 5, 6, 7, 8, 9, 12];
const LAYOUT_KEY: &str = "pakt-kacheln";

/// Default per role: administrators and IT operations see the technical picture (IT tasks, deviations,
/// runs, events); everyone else sees what matters for approvals and their people.
fn default_layout(technical: bool) -> Vec<(Tile, u8)> {
    // First what needs a decision; below it the figures that need action, twice as wide as the others.
    let mut list = vec![(Tile::Requests, 12)];
    let rest: &[(Tile, u8)] = if technical {
        &[
            (Tile::Open, 4),
            (Tile::Overdue, 4),
            (Tile::Tasks, 4),
            (Tile::Drifts, 2),
            (Tile::Orphans, 2),
            (Tile::Review, 2),
            (Tile::DriftBars, 6),
            (Tile::Series, 7),
            (Tile::Schedule, 5),
            (Tile::Lanes, 12),
            (Tile::Log, 12),
        ]
    } else {
        &[
            (Tile::Open, 4),
            (Tile::Overdue, 4),
            (Tile::MyWork, 2),
            (Tile::Review, 2),
            (Tile::Series, 8),
            (Tile::Shortcuts, 4),
            (Tile::Schedule, 12),
        ]
    };
    list.extend_from_slice(rest);
    list
}

/// Stored arrangement ('open:2,trend:8,...'); without an entry the default arrangement.
fn load_layout(technical: bool) -> Vec<(Tile, u8)> {
    let Some(saved) = stored(LAYOUT_KEY) else { return default_layout(technical) };
    let mut out: Vec<(Tile, u8)> = Vec::new();
    for part in saved.split(',').filter(|p| !p.is_empty()) {
        let (slug, width) = part.split_once(':').unwrap_or((part, ""));
        let Some(tile) = Tile::parse(slug) else { continue };
        if out.iter().any(|(t, _)| *t == tile) {
            continue;
        }
        let width = width
            .parse::<u8>()
            .ok()
            .filter(|w| WIDTHS.contains(w) && *w >= tile.min_width())
            .unwrap_or(tile.default_width());
        out.push((tile, width));
    }
    out
}

fn save_layout(layout: &[(Tile, u8)]) {
    store(
        LAYOUT_KEY,
        &layout.iter().map(|(tile, width)| format!("{}:{width}", tile.slug())).collect::<Vec<_>>().join(","),
    );
}

fn change_layout(layout: RwSignal<Vec<(Tile, u8)>>, change: impl FnOnce(&mut Vec<(Tile, u8)>)) {
    layout.update(change);
    layout.with_untracked(|l| save_layout(l));
}

/// Move tile `from` to the position of `to` (drag and drop).
fn move_tile(layout: RwSignal<Vec<(Tile, u8)>>, from: Tile, to: Tile) {
    if from == to {
        return;
    }
    change_layout(layout, |list| {
        let (Some(fi), Some(ti)) = (list.iter().position(|x| x.0 == from), list.iter().position(|x| x.0 == to)) else {
            return;
        };
        let item = list.remove(fi);
        list.insert(ti, item);
    });
}

fn step_width(layout: RwSignal<Vec<(Tile, u8)>>, tile: Tile, wider: bool) {
    change_layout(layout, |list| {
        if let Some(entry) = list.iter_mut().find(|x| x.0 == tile) {
            let at = WIDTHS.iter().position(|w| *w >= entry.1).unwrap_or(WIDTHS.len() - 1);
            let next = if wider { WIDTHS.get(at + 1).copied() } else { at.checked_sub(1).map(|i| WIDTHS[i]) };
            if let Some(width) = next.filter(|w| *w >= tile.min_width()) {
                entry.1 = width;
            }
        }
    });
}

fn shift_tile(layout: RwSignal<Vec<(Tile, u8)>>, tile: Tile, by: isize) {
    change_layout(layout, |list| {
        if let Some(at) = list.iter().position(|x| x.0 == tile) {
            let to = at as isize + by;
            if to >= 0 && (to as usize) < list.len() {
                list.swap(at, to as usize);
            }
        }
    });
}

fn grid(
    st: AppState,
    d: Dashboard,
    layout: RwSignal<Vec<(Tile, u8)>>,
    editing: RwSignal<bool>,
    hover_panel: RwSignal<Option<DashPanel>>,
) -> impl IntoView {
    let d = StoredValue::new(d);
    let events =
        StoredValue::new(st.overview.with_untracked(|o| o.as_ref().map(|o| o.events.clone()).unwrap_or_default()));
    let dragging = RwSignal::new(None::<Tile>);
    let over = RwSignal::new(None::<Tile>);
    let width_of =
        move |tile: Tile| layout.with(|l| l.iter().find(|x| x.0 == tile).map(|x| x.1).unwrap_or(tile.default_width()));
    view! {
        {move || editing.get().then(|| view! {
            <div class="db-tune" role="region" aria-label={t("Übersicht anpassen")}>
                <p class="db-tune-h">
                    <Icon name="grid"/>
                    <span>{t("Kacheln ziehen, um sie zu verschieben. Mit − und + ändert sich die Breite, mit ✕ verschwindet eine Kachel. Die Anordnung merkt sich dieser Browser.")}</span>
                </p>
                <div class="db-tune-add">
                    <span class="dim">{t("Hinzufügen:")}</span>
                    {move || {
                        let shown = layout.get();
                        let hidden: Vec<Tile> = Tile::ALL.into_iter().filter(|tile| !shown.iter().any(|x| x.0 == *tile)).collect();
                        if hidden.is_empty() {
                            return view! { <span class="dim">{t("alle Kacheln sind sichtbar")}</span> }.into_any();
                        }
                        hidden.into_iter().map(|tile| view! {
                            <button class="db-btn db-add" on:click=move |_| change_layout(layout, |list| list.push((tile, tile.default_width())))>
                                <Icon name="plus"/>{t(tile.label())}
                            </button>
                        }).collect_view().into_any()
                    }}
                </div>
                <div class="db-tune-f">
                    <button id="db-reset-layout" class="db-btn" on:click=move |_| change_layout(layout, |list| *list = default_layout(st.is_technical()))>{t("Standard wiederherstellen")}</button>
                    <button id="db-done" class="btn sm pri" on:click=move |_| editing.set(false)>{t("Fertig")}</button>
                </div>
            </div>
        })}
        <div class=move || if editing.get() { "db-grid editing" } else { "db-grid" }>
            {move || (layout.with(|l| l.is_empty()) && !editing.get()).then(|| view! {
                <div class="pn db-empty">
                    <p class="pn-empty">{t("Keine Kacheln gewählt.")}</p>
                    <button class="btn sm" on:click=move |_| editing.set(true)><Icon name="grid"/>{t("Übersicht anpassen")}</button>
                </div>
            })}
            <For each=move || layout.get() key=|(tile, _)| *tile let:entry>
                {
                    let tile = entry.0;
                    let panel = match tile {
                        Tile::Series => Some(DashPanel::Series),
                        Tile::Requests => Some(DashPanel::Requests),
                        _ => None,
                    };
                    let class = move || {
                        let mut class = format!("tile w{}", width_of(tile));
                        if dragging.get() == Some(tile) {
                            class.push_str(" dragging");
                        }
                        if over.get() == Some(tile) && dragging.get().is_some_and(|d| d != tile) {
                            class.push_str(" drop");
                        }
                        class
                    };
                    view! {
                        <div class=class data-tile=tile.slug()
                            draggable=move || if editing.get() { "true" } else { "false" }
                            on:dragstart=move |ev: ev::DragEvent| {
                                if !editing.get_untracked() {
                                    return;
                                }
                                if let Some(transfer) = ev.data_transfer() {
                                    let _ = transfer.set_data("text/plain", tile.slug());
                                    transfer.set_effect_allowed("move");
                                }
                                dragging.set(Some(tile));
                            }
                            on:dragover=move |ev: ev::DragEvent| {
                                if dragging.get_untracked().is_some() {
                                    ev.prevent_default();
                                    if over.get_untracked() != Some(tile) {
                                        over.set(Some(tile));
                                    }
                                }
                            }
                            on:drop=move |ev: ev::DragEvent| {
                                ev.prevent_default();
                                if let Some(from) = dragging.get_untracked() {
                                    move_tile(layout, from, tile);
                                }
                                dragging.set(None);
                                over.set(None);
                            }
                            on:dragend=move |_| { dragging.set(None); over.set(None); }
                            on:mouseenter=move |_| if panel.is_some() { hover_panel.set(panel); }
                            on:mouseleave=move |_| if panel.is_some() { hover_panel.set(None); }>
                            {move || editing.get().then(|| {
                                let at_min = move || width_of(tile) <= tile.min_width();
                                let at_max = move || width_of(tile) >= 12;
                                view! {
                                <div class="tile-edit">
                                    <span class="tile-grip" aria-hidden="true">"⠿"</span>
                                    <b>{t(tile.label())}</b>
                                    <span class="tile-w mono">{move || format!("{}/12", width_of(tile))}</span>
                                    <span class="tile-acts">
                                        <button title={t("Nach vorn")} aria-label=tf!("{} nach vorn", t(tile.label())) on:click=move |_| shift_tile(layout, tile, -1)><Icon name="arrowleft"/></button>
                                        <button title={t("Nach hinten")} aria-label=tf!("{} nach hinten", t(tile.label())) on:click=move |_| shift_tile(layout, tile, 1)><Icon name="arrow"/></button>
                                        <button title={t("Schmaler")} aria-label=tf!("{} schmaler", t(tile.label())) disabled=at_min on:click=move |_| step_width(layout, tile, false)>"−"</button>
                                        <button title={t("Breiter")} aria-label=tf!("{} breiter", t(tile.label())) disabled=at_max on:click=move |_| step_width(layout, tile, true)>"+"</button>
                                        <button class="tile-x" title={t("Ausblenden")} aria-label=tf!("{} ausblenden", t(tile.label())) on:click=move |_| change_layout(layout, |list| list.retain(|x| x.0 != tile))><Icon name="x"/></button>
                                    </span>
                                </div>
                                }
                            })}
                            <div class="tile-body" inert=move || editing.get()>
                                {move || d.with_value(|d| tile_content(st, tile, d, events.get_value(), width_of(tile)))}
                            </div>
                        </div>
                    }
                }
            </For>
        </div>
    }
}

fn tile_content(st: AppState, tile: Tile, d: &Dashboard, events: Vec<EventView>, width: u8) -> AnyView {
    match tile {
        Tile::Series => view! {
            <section class="pn">
                {panel_head("Anträge pro Tag", t("gestellt und entschieden").into(), Zoom::Big(DashPanel::Series))}
                <TimeSeries d=d.clone() tall=false/>
            </section>
        }
        .into_any(),
        Tile::Requests => {
            // Wide and at the start this is the decision surface: one sentence as heading, the chain in every row.
            let wide = width >= 9;
            let title = match d.open_mine {
                0 if wide => t("Keine Entscheidung wartet auf dich").to_string(),
                1 if wide => t("1 Entscheidung wartet auf dich").to_string(),
                n if wide => tf!("{} Entscheidungen warten auf dich", n),
                _ => t("Offene Anträge").to_string(),
            };
            let extra = if wide { tf!("{} offene Anträge insgesamt", d.requests.len()) } else { tf!("{} offen, {} für dich", d.requests.len(), d.open_mine) };
            view! {
                <section class={if wide { "pn hero" } else { "pn" }}>
                    {panel_head_text(title, extra, Zoom::Big(DashPanel::Requests))}
                    {requests_table(st, d.clone(), false, wide)}
                </section>
            }
            .into_any()
        }
        Tile::DriftBars => drift_bars(st, d.clone()).into_any(),
        Tile::Lanes => lanes_panel(d.clone()).into_any(),
        Tile::Schedule => schedule(st, events).into_any(),
        Tile::Log => log_panel(st, d.clone()).into_any(),
        Tile::Shortcuts => view! {
            <section class="pn">
                {panel_head("Schnellzugriff", t("Seiten mit einem Klick").into(), Zoom::None)}
                <div class="db-short">
                    {st.nav_items().into_iter().filter(|item| item.0 != Page::Overview).map(|(page, label, icon, _)| view! {
                        <button class="db-short-b" on:click=move |_| st.go(page)>
                            <Icon name={icon}/><span>{t(label)}</span>
                            {move || st.badge(page).map(|n| view! { <em class="mono">{n}</em> })}
                        </button>
                    }).collect_view()}
                </div>
            </section>
        }
        .into_any(),
        _ => stat_tile(st, d, tile),
    }
}

// ---------------------------------------------------------------- Key metrics

fn sparkline(values: &[u32]) -> AnyView {
    if values.len() < 2 {
        return ().into_any();
    }
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f64;
    let step = 120.0 / (values.len() - 1) as f64;
    let points: Vec<(f64, f64)> =
        values.iter().enumerate().map(|(i, v)| (i as f64 * step, 30.0 - *v as f64 / max * 26.0)).collect();
    let line: String = points
        .iter()
        .enumerate()
        .map(|(i, (x, y))| format!("{}{} {}", if i == 0 { "M" } else { "L" }, n(*x), n(*y)))
        .collect::<Vec<_>>()
        .join(" ");
    let area = format!("{line} L120 32 L0 32 Z");
    view! {
        <svg class="spark" viewBox="0 0 120 32" preserveAspectRatio="none" aria-hidden="true">
            <path class="spark-a" d=area/>
            <path class="spark-l" d=line vector-effect="non-scaling-stroke"/>
        </svg>
    }
    .into_any()
}

/// Display a metric as a dashboard tile.
fn stat_tile(st: AppState, d: &Dashboard, tile: Tile) -> AnyView {
    match tile {
        Tile::Open => view! {
            <button class="pn stat" on:click=move |_| st.dash.update(|d| d.view = Some(DashPanel::Requests))>
                <span class="stat-l">{t("Offene Anträge")}</span>
                <b class="stat-v">{d.requests.len()}</b>
                <span class="stat-s">{tf!("{} für dich", d.open_mine)}</span>
                {sparkline(&d.open_series)}
            </button>
        }
        .into_any(),
        Tile::Overdue => {
            let overdue_first = d.overdue_first;
            view! {
                <button class={if d.overdue > 0 { "pn stat crit" } else { "pn stat" }}
                    on:click=move |_| st.dash.update(|d| { d.view = Some(DashPanel::Requests); if overdue_first.is_some() { d.request = overdue_first; } })>
                    <span class="stat-l">{t("Älter als 3 Tage")}</span>
                    <b class="stat-v">{d.overdue}</b>
                    <span class="stat-s">
                        {if d.overdue > 0 {
                            view! { <Icon name="alert"/>{t("über Schwelle 0")} }.into_any()
                        } else {
                            view! { <Icon name="check"/>{t("alles im Zeitplan")} }.into_any()
                        }}
                    </span>
                </button>
            }
            .into_any()
        }
        Tile::Tasks => view! {
            <button class="pn stat" on:click=move |_| st.go(Page::Tasks)>
                <span class="stat-l">{t("IT-Aufgaben offen")}</span>
                <b class="stat-v">{d.tasks_open}</b>
                <span class="stat-s">{if d.tasks_detail.is_empty() { t("nichts offen").to_string() } else { crate::i18n::calm(&d.tasks_detail) }}</span>
                {sparkline(&d.task_series)}
            </button>
        }
        .into_any(),
        Tile::Drifts => view! {
            <button class="pn stat" on:click=move |_| st.go(Page::Sync)>
                <span class="stat-l">{t("Abweichungen")}</span>
                <b class="stat-v">{d.drifts}</b>
                <span class="stat-s">{tf!("{} neu seit gestern", d.drifts_new)}</span>
                {sparkline(&d.drift_series)}
            </button>
        }
        .into_any(),
        Tile::Orphans => view! {
            <button class="pn stat" on:click=move |_| st.go(Page::Sync)>
                <span class="stat-l">{t("Verwaiste Konten")}</span>
                <b class="stat-v">{d.orphans.map(|n| n.to_string()).unwrap_or_else(|| "–".into())}</b>
                <span class="stat-s">{if d.orphans_detail.is_empty() { t("keine").to_string() } else { crate::i18n::calm(&d.orphans_detail) }}</span>
            </button>
        }
        .into_any(),
        Tile::Review => {
            let review_id = d.review.as_ref().map(|r| r.review_id);
            let gauge = d.review.as_ref().map(|r| {
                let share = if r.total == 0 { 0.0 } else { r.done as f64 / r.total as f64 };
                // Semicircle from left to right, centre (60, 60), radius 50.
                let angle = std::f64::consts::PI * (1.0 - share);
                let (x, y) = (60.0 + 50.0 * angle.cos(), 60.0 - 50.0 * angle.sin());
                let arc = if share <= 0.0 { String::new() } else { format!("M10 60 A50 50 0 0 1 {} {}", n(x), n(y)) };
                (format!("{} %", (share * 100.0).round()), arc, tf!("{} von {}, Frist {}", r.done, r.total, r.due), r.title.clone(), r.count)
            });
            view! {
                <button class="pn stat gauge" on:click=move |_| st.go(review_id.map(Page::Review).unwrap_or(Page::Reports))>
                    <span class="stat-l">{t("Rezertifizierung")}</span>
                    {match gauge {
                        Some((pct, arc, detail, title, count)) => view! {
                            <svg class="gauge-svg" viewBox="0 0 120 66" role="img" aria-label=tf!("{} bestätigt", pct)>
                                <path class="gauge-bg" d="M10 60 A50 50 0 0 1 110 60"/>
                                <path class="gauge-fg" d=arc/>
                                <text x="60" y="58" text-anchor="middle" class="gauge-t">{pct.clone()}</text>
                            </svg>
                            <span class="stat-s" title=title>{if count > 1 { tf!("{}, {} laufen", detail, count) } else { detail }}</span>
                        }.into_any(),
                        None => view! {
                            <b class="stat-v dim">"–"</b>
                            <span class="stat-s">{t("keine laufende")}</span>
                        }.into_any(),
                    }}
                </button>
            }
            .into_any()
        }
        Tile::MyWork => view! {
            <button class="pn stat" on:click=move |_| st.go(Page::Work)>
                <span class="stat-l">{t("Meine Aufgaben")}</span>
                <b class="stat-v">{move || st.work_total.get()}</b>
                <span class="stat-s">{move || tf!("{} zum Umsetzen", st.tasks_mine.get())}</span>
            </button>
        }
        .into_any(),
        _ => ().into_any(),
    }
}

// ---------------------------------------------------------------- Time series

/// Width of the drawing area until the real width is measured.
const W: f64 = 800.0;
const PAD_L: f64 = 34.0;
const PAD_R: f64 = 10.0;
const PAD_T: f64 = 10.0;
const PAD_B: f64 = 24.0;

/// Axis: step such that three ticks cover the maximum.
fn axis(max: u32) -> u32 {
    max.max(1).div_ceil(3)
}

#[component]
fn TimeSeries(d: Dashboard, tall: bool) -> impl IntoView {
    let h: f64 = if tall { 300.0 } else { 220.0 };
    let count = d.requested.len().max(2);
    let step = axis(d.requested.iter().chain(d.decided.iter()).copied().max().unwrap_or(0));
    let top = (step * 3) as f64;
    let y = move |v: u32| PAD_T + (1.0 - v as f64 / top) * (h - PAD_T - PAD_B);
    // Short periods: every day with weekday; otherwise about six labels.
    let short = d.labels.len() <= 8;
    let every = if short { 1 } else { d.labels.len().div_ceil(6).max(1) };
    let hover = RwSignal::new(None::<usize>);
    let data = StoredValue::new(d.clone());
    // Width of the drawing area in SVG units. The height is in rem in the stylesheet, one unit corresponds to
    // one px of the base size. The width follows the available space (window, tile, collapsed navigation) so that text
    // and height do not grow along on wide screens.
    let width = RwSignal::new(W);
    let svg_ref = NodeRef::<leptos::svg::Svg>::new();
    let observer = StoredValue::new_local(None::<(web_sys::ResizeObserver, Closure<dyn FnMut()>)>);
    Effect::new(move |_| {
        let Some(svg) = svg_ref.get() else { return };
        let el: web_sys::Element = svg.unchecked_into();
        let target = el.clone();
        let measure = move || {
            let rect = el.get_bounding_client_rect();
            if rect.width() > 0.0 && rect.height() > 0.0 {
                width.set(rect.width() * h / rect.height());
            }
        };
        measure();
        let callback = Closure::<dyn FnMut()>::new(measure);
        if let Ok(resize) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) {
            resize.observe(&target);
            observer.update_value(|slot| {
                if let Some((old, _)) = slot.replace((resize, callback)) {
                    old.disconnect();
                }
            });
        }
    });
    on_cleanup(move || {
        observer.try_update_value(|slot| {
            if let Some((resize, _)) = slot.take() {
                resize.disconnect();
            }
        });
    });
    let sum = |v: &[u32]| v.iter().sum::<u32>();
    let workday_avg = |v: &[u32], weekend: &[bool]| {
        let days: Vec<u32> = v.iter().zip(weekend).filter(|(_, w)| !**w).map(|(v, _)| *v).collect();
        if days.is_empty() {
            "–".to_string()
        } else {
            format!("{:.1}", days.iter().sum::<u32>() as f64 / days.len() as f64).replace('.', ",")
        }
    };
    let legend = [
        (
            "s1",
            t("gestellt"),
            sum(&d.requested),
            d.requested.iter().max().copied().unwrap_or(0),
            workday_avg(&d.requested, &d.weekend),
        ),
        (
            "s2",
            t("entschieden"),
            sum(&d.decided),
            d.decided.iter().max().copied().unwrap_or(0),
            workday_avg(&d.decided, &d.weekend),
        ),
    ];
    let label = tf!(
        "Anträge pro Tag: {} gestellt, {} entschieden im Zeitraum. Pfeiltasten zeigen einzelne Tage.",
        legend[0].2,
        legend[1].2
    );
    let pick = move |client_x: i32, target: Option<web_sys::EventTarget>| {
        let Some(el) = target.and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let rect = el.get_bounding_client_rect();
        if rect.width() <= 0.0 {
            return;
        }
        let w = width.get_untracked();
        let dx = (w - PAD_L - PAD_R) / (count - 1) as f64;
        let vx = (client_x as f64 - rect.left()) / rect.width() * w;
        let index = ((vx - PAD_L) / dx).round().clamp(0.0, (count - 1) as f64) as usize;
        hover.set(Some(index));
    };
    view! {
        <div class="ts">
            <svg node_ref=svg_ref class=if tall { "ts-svg tall" } else { "ts-svg" } viewBox=move || format!("0 0 {} {h}", n(width.get()))
                tabindex="0" role="img"
                aria-label=label
                on:mousemove=move |ev| pick(ev.client_x(), ev.current_target())
                on:mouseleave=move |_| hover.set(None)
                on:blur=move |_| hover.set(None)
                on:keydown=move |ev| {
                    let current = hover.get_untracked();
                    let next = match ev.key().as_str() {
                        "ArrowLeft" => Some(current.map(|i| i.saturating_sub(1)).unwrap_or(count - 1)),
                        "ArrowRight" => Some(current.map(|i| (i + 1).min(count - 1)).unwrap_or(0)),
                        _ => None,
                    };
                    if next.is_some() {
                        ev.prevent_default();
                        ev.stop_propagation();
                        hover.set(next);
                    }
                }
            >
                {move || {
                    let w = width.get();
                    let dx = (w - PAD_L - PAD_R) / (count - 1) as f64;
                    let x = move |i: usize| PAD_L + i as f64 * dx;
                    let line = |values: &[u32]| values.iter().enumerate().map(|(i, v)| format!("{}{} {}", if i == 0 { "M" } else { "L" }, n(x(i)), n(y(*v)))).collect::<Vec<_>>().join(" ");
                    data.with_value(|d| view! {
                        {d.weekend.iter().enumerate().filter(|(_, w)| **w).map(|(i, _)| view! {
                            <rect class="ts-wk" x=n(x(i) - dx / 2.0) y=n(PAD_T) width=n(dx) height=n(h - PAD_T - PAD_B)/>
                        }).collect_view()}
                        {(0..=3).map(|t| {
                            let value = t * step;
                            let yy = y(value);
                            view! {
                                <line class={if t == 0 { "ts-base" } else { "ts-grid" }} x1=n(PAD_L) x2=n(w - PAD_R) y1=n(yy) y2=n(yy)/>
                                <text class="ts-y" x=n(PAD_L - 8.0) y=n(yy + 4.0) text-anchor="end">{value.to_string()}</text>
                            }
                        }).collect_view()}
                        {d.labels.iter().enumerate().filter(|(i, _)| i % every == 0 || *i == count - 1).map(|(i, label)| {
                            let anchor = if i == 0 { "start" } else if i == count - 1 { "end" } else { "middle" };
                            let text = if short { format!("{} {label}", d.weekdays.get(i).cloned().unwrap_or_default()) } else { label.clone() };
                            view! { <text class="ts-x" x=n(x(i)) y=n(h - 6.0) text-anchor=anchor>{text}</text> }
                        }).collect_view()}
                        <path class="ts-l s1" d=line(&d.requested)/>
                        <path class="ts-l s2" d=line(&d.decided)/>
                        {move || hover.get().map(|i| {
                            let (label, weekday, a, b) = data.with_value(|d| (
                                d.labels.get(i).cloned().unwrap_or_default(),
                                d.weekdays.get(i).cloned().unwrap_or_default(),
                                d.requested.get(i).copied().unwrap_or(0),
                                d.decided.get(i).copied().unwrap_or(0),
                            ));
                            let xx = x(i);
                            let left = xx > w * 0.66;
                            let bx = if left { xx - 166.0 } else { xx + 12.0 };
                            view! {
                                <line class="ts-cross" x1=n(xx) x2=n(xx) y1=n(PAD_T) y2=n(h - PAD_B)/>
                                <rect class="ts-dot s1" x=n(xx - 5.0) y=n(y(a) - 5.0) width="10" height="10"/>
                                <rect class="ts-dot s2" x=n(xx - 5.0) y=n(y(b) - 5.0) width="10" height="10"/>
                                <g class="ts-tip">
                                    <rect x=n(bx) y=n(PAD_T + 4.0) width="154" height="66"/>
                                    <text x=n(bx + 10.0) y=n(PAD_T + 22.0) class="ts-tip-h">{format!("{weekday} {label}")}</text>
                                    <rect class="ts-key s1" x=n(bx + 10.0) y=n(PAD_T + 35.0) width="12" height="3"/>
                                    <text x=n(bx + 28.0) y=n(PAD_T + 40.0)>{t("gestellt")}</text>
                                    <text x=n(bx + 144.0) y=n(PAD_T + 40.0) text-anchor="end" class="ts-tip-v">{a.to_string()}</text>
                                    <rect class="ts-key s2" x=n(bx + 10.0) y=n(PAD_T + 53.0) width="12" height="3"/>
                                    <text x=n(bx + 28.0) y=n(PAD_T + 58.0)>{t("entschieden")}</text>
                                    <text x=n(bx + 144.0) y=n(PAD_T + 58.0) text-anchor="end" class="ts-tip-v">{b.to_string()}</text>
                                </g>
                            }
                        })}
                    }.into_any())
                }}
            </svg>
            <table class="ts-legend">
                <thead><tr><th>{t("Reihe")}</th><th>{t("Summe")}</th><th>{t("Max")}</th><th>{t("Ø Werktag")}</th></tr></thead>
                <tbody>
                    {legend.into_iter().map(|(class, name, sum, max, avg)| view! {
                        <tr>
                            <td><span class=format!("ts-key-h {class}")></span>{name}</td>
                            <td>{sum.to_string()}</td>
                            <td>{max.to_string()}</td>
                            <td>{avg}</td>
                        </tr>
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
}

// ---------------------------------------------------------------- Bars and timeline

fn drift_bars(st: AppState, d: Dashboard) -> impl IntoView {
    let max = d.drift_systems.iter().map(|s| s.count).max().unwrap_or(0).max(1) as f64;
    view! {
        <section class="pn">
            {panel_head("Abweichungen je System", tf!("{} offen", d.drifts), Zoom::None)}
            {if d.drift_systems.is_empty() {
                view! { <p class="pn-empty">{t("Keine offenen Abweichungen.")}</p> }.into_any()
            } else {
                view! {
                    <div class="bars">
                        {d.drift_systems.iter().map(|s| {
                            let width = n(s.count as f64 / max * 100.0);
                            view! {
                                <div class="bar">
                                    <span class="bar-l">{t(s.system.label())}</span>
                                    <span class="bar-v">{s.count.to_string()}</span>
                                    <svg class="bar-svg" viewBox="0 0 100 10" preserveAspectRatio="none" aria-hidden="true">
                                        <rect class="bar-bg" x="0" y="0" width="100" height="10"/>
                                        <rect class="bar-fg" x="0" y="0" width=width height="10"/>
                                    </svg>
                                </div>
                            }
                        }).collect_view()}
                    </div>
                }.into_any()
            }}
            <button class="pn-link" on:click=move |_| st.go(Page::Sync)>{t("Zum Abgleich")}<Icon name="arrow"/></button>
        </section>
    }
}

fn lane_view(lane: RunLane) -> impl IntoView {
    let total: u32 = lane.segments.iter().map(|s| s.size).sum::<u32>().max(1);
    let mut offset = 0u32;
    let rects: Vec<_> = lane
        .segments
        .iter()
        .map(|s| {
            let x = offset as f64 / total as f64 * 480.0;
            offset += s.size;
            let w = (s.size as f64 / total as f64 * 480.0 - 2.0).max(1.0);
            // `title` is never translated by tr_json (mostly data); here it is a text from the service.
            (n(x), n(w), format!("st-{}", s.state.slug()), crate::i18n::tr(&s.title))
        })
        .collect();
    view! {
        <div class="lane">
            <span class="lane-n">{lane.label.clone()}<small>{lane.source.clone()}</small></span>
            <svg class="lane-svg" viewBox="0 0 480 20" preserveAspectRatio="none" role="img" aria-label=format!("{}: {}", lane.label, lane.last)>
                {rects.into_iter().map(|(x, w, class, title)| view! {
                    <rect class=class x=x y="0" width=w height="20"><title>{title}</title></rect>
                }).collect_view()}
            </svg>
            <span class="lane-last"><span class=format!("lamp st-{}", lane.state.slug()) role="img" aria-label={t(lane.state.label())} title={t(lane.state.label())}></span>{lane.last.clone()}</span>
        </div>
    }
}

fn lanes_panel(d: Dashboard) -> impl IntoView {
    let axis = d.lane_axis.clone();
    view! {
        <section class="pn">
            {panel_head("Läufe der Anbindungen", t("letzte 24 Stunden").into(), Zoom::None)}
            {if d.lanes.is_empty() {
                view! { <p class="pn-empty">{t("Noch keine Läufe. Sobald der Agent liefert oder das Ticketsystem arbeitet, erscheint hier der Verlauf.")}</p> }.into_any()
            } else {
                view! {
                    <div class="lanes">
                        {d.lanes.into_iter().map(lane_view).collect_view()}
                        <div class="lane lane-axis" aria-hidden="true">
                            <span></span>
                            <span class="lane-ticks">{axis.into_iter().map(|t| view! { <span>{t}</span> }).collect_view()}</span>
                            <span></span>
                        </div>
                    </div>
                    <div class="legend">
                        {[RunState::Ok, RunState::Warn, RunState::Error, RunState::None].into_iter().map(|s| view! {
                            <span><span class=format!("lamp st-{}", s.slug())></span>{t(s.label())}</span>
                        }).collect_view()}
                    </div>
                }.into_any()
            }}
        </section>
    }
}

// ---------------------------------------------------------------- Requests

fn risk_tag(risk: Risk) -> impl IntoView {
    view! { <span class={tag_class(risk.tone())}>{t(risk.label())}</span> }
}

/// Table of open requests; `full` with more columns for the large view.
fn requests_table(st: AppState, d: Dashboard, full: bool, wide: bool) -> impl IntoView {
    let mut list = d.requests.clone();
    if !full {
        // What is waiting for you is at the top; then those waiting longest.
        list.sort_by(|a, b| {
            b.can_decide.cmp(&a.can_decide).then(b.waiting_days.cmp(&a.waiting_days)).then(b.id.cmp(&a.id))
        });
        list.truncate(if wide { 12 } else { 8 });
    }
    let chain = full || wide;
    if list.is_empty() {
        let text = if st.dash.with_untracked(|d| d.filtered()) {
            t("Keine offenen Anträge für diese Variablen.")
        } else {
            t("Keine offenen Anträge.")
        };
        return view! { <p class="pn-empty">{text}</p> }.into_any();
    }
    view! {
        <div class="pn-scroll">
            <table class={if full { "pt full" } else { "pt" }}>
                <thead>
                    <tr>
                        {full.then(|| view! { <th>{t("Nr.")}</th> })}
                        <th>{t("Antrag")}</th>
                        <th>{t("Person")}</th>
                        {full.then(|| view! { <th>{t("Bereich")}</th> })}
                        <th class="num">{t("Wartet")}</th>
                        {chain.then(|| view! { <th>{t("Kette")}</th> })}
                        <th>{t("Risiko")}</th>
                        <th class="sr">{t("Aktionen")}</th>
                    </tr>
                </thead>
                <tbody>
                    {list.into_iter().map(|r| {
                        let id = r.id;
                        let can = r.can_decide && !r.needs_review();
                        let review = r.can_decide && r.needs_review();
                        view! {
                            <tr class=move || if st.dash.with(|d| d.request == Some(id)) { "on" } else { "" }
                                on:click=move |_| st.dash.update(|d| { d.request = Some(id); d.view = Some(DashPanel::Requests); })>
                                {full.then(|| view! { <td class="mono">{format!("#{id}")}</td> })}
                                <td>
                                    <button class="pt-open" on:click=move |ev| { ev.stop_propagation(); st.dash.update(|d| { d.request = Some(id); d.view = Some(DashPanel::Requests); }); }>
                                        {format!("{} „{}“", t(r.change.label()), r.what)}
                                    </button>
                                    {(!r.conflict.is_empty()).then(|| view! { <small class="warn-text">{t("Funktionstrennung")}</small> })}
                                </td>
                                <td class="pt-who">{r.person_name.clone()}</td>
                                {full.then(|| view! { <td class="dim">{r.area_name.clone()}</td> })}
                                <td class={if r.escalated { "num mono warn-text" } else { "num mono" }}>{waiting(r.waiting_days)}</td>
                                {chain.then(|| view! {
                                    <td>
                                        <span title=r.waiting_for.clone()>{if wide && !full { crate::chain::approval_chain(&r) } else { crate::chain::approval_chain_compact(&r) }}</span>
                                    </td>
                                })}
                                <td>{risk_tag(r.risk)}</td>
                                <td class="pt-act">
                                    {review.then(|| view! {
                                        <button class="btn sm pri rq-review" aria-label=tf!("Prüfen: {}", r.what)
                                            on:click=move |ev| { ev.stop_propagation(); st.go(Page::Request(id)); }>{t("Prüfen")}</button>
                                    })}
                                    {can.then(|| {
                                        let what = r.what.clone();
                                        move || if st.approving(id) {
                                            view! { <span class="tag info">{t("wird genehmigt …")}</span> }.into_any()
                                        } else {
                                            view! {
                                                <button class="rg-sq no" aria-label=tf!("Ablehnen: {}", what) title={t("Ablehnen (r)")}
                                                    on:click=move |ev| { ev.stop_propagation(); st.decide(id, false); }><Icon name="x"/></button>
                                                <button class="rg-sq yes" aria-label=tf!("Genehmigen: {}", what) title={t("Genehmigen (a)")}
                                                    on:click=move |ev| { ev.stop_propagation(); st.decide(id, true); }><Icon name="check"/></button>
                                            }.into_any()
                                        }
                                    })}
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
    .into_any()
}

fn back_bar(st: AppState, title: &'static str) -> impl IntoView {
    view! {
        <div class="db-view-h">
            <button id="db-back" class="db-btn" on:click=move |_| st.dash.update(|d| d.view = None)>
                <Icon name="arrowleft"/>{t("Übersicht")}<kbd>{t("Esc")}</kbd>
            </button>
            <h2>{t(title)}</h2>
        </div>
    }
}

fn requests_view(st: AppState, d: Dashboard) -> impl IntoView {
    let chosen = st
        .dash
        .with_untracked(|v| v.request)
        .and_then(|id| d.requests.iter().find(|r| r.id == id).cloned())
        .or_else(|| d.requests.first().cloned());
    // Remember the selection so that j/k, a and r know what is meant.
    if let Some(r) = &chosen
        && st.dash.with_untracked(|v| v.request) != Some(r.id)
    {
        let id = r.id;
        request_animation_frame(move || st.dash.update(|v| v.request = Some(id)));
    }
    let count = d.requests.len();
    let sub = tf!("{} Zeilen, {} für dich", count, d.open_mine);
    let table = requests_table(st, d.clone(), true, true);
    let all = d.requests;
    view! {
        {back_bar(st, "Offene Anträge")}
        <div class="db-split-view">
            <section class="pn db-list">
                {panel_head("Offene Anträge", sub, Zoom::Small)}
                {table}
                <p class="pn-keys"><kbd>"j"</kbd><kbd>"k"</kbd>{t(" blättern · ")}<kbd>"a"</kbd>{t(" genehmigen · ")}<kbd>"r"</kbd>{t(" ablehnen · ")}<kbd>"c"</kbd>{t(" Rückfrage")}</p>
            </section>
            {move || {
                let id = st.dash.with(|v| v.request);
                let r = id.and_then(|id| all.iter().find(|r| r.id == id).cloned()).or_else(|| chosen.clone());
                match r {
                    Some(r) => inspector(st, r).into_any(),
                    None => view! { <aside class="db-insp"><p class="pn-empty">{t("Kein Antrag gewählt.")}</p></aside> }.into_any(),
                }
            }}
        </div>
    }
}

fn inspector(st: AppState, r: RequestView) -> impl IntoView {
    let id = r.id;
    let person = r.person_id;
    let conflict = !r.conflict.is_empty();
    let until = r.hours.map(|h| tf!("{} Stunden", h)).unwrap_or_else(|| {
        if r.valid_until.is_empty() { t("unbefristet").into() } else { tf!("bis {}", r.valid_until) }
    });
    let target = if r.role_id.is_some() { t("Rolle").to_string() } else { t(r.system.label()).to_string() };
    view! {
        <aside class="db-insp" aria-label={t("Inspektor")}>
            <div class="insp-h">
                <span class="dim">{t("Inspektor")}</span>
                <span class="mono">{format!("#{id}")}</span>
            </div>
            <div class="insp-b">
                <div class="insp-tags">
                    {risk_tag(r.risk)}
                    {conflict.then(|| view! { <span class="tag warn">{t("Funktionstrennung")}</span> })}
                    {r.escalated.then(|| view! { <span class="tag bad">{t("eskaliert")}</span> })}
                </div>
                <h3>{tf!("{} „{}“ für {}", t(r.change.label()), r.what, r.person_name)}</h3>
                <p class="dim">{tf!("„{}“, beantragt von {} am {}", r.reason, r.requested_by, r.created)}</p>
                {conflict.then(|| view! {
                    <p class="banner warn"><Icon name="alert"/>{tf!("Funktionstrennung: {}. Genehmigen geht nur als bewusste Ausnahme; sie wird bei der nächsten Rezertifizierung geprüft.", r.conflict)}</p>
                })}
                <dl class="insp-kv">
                    <dt>{t("Bereich")}</dt><dd>{r.area_name.clone()}</dd>
                    <dt>{t("Ziel")}</dt><dd>{target}</dd>
                    <dt>{t("Befristung")}</dt><dd>{until}</dd>
                    <dt>{t("Wartet")}</dt><dd>{waiting(r.waiting_days)}</dd>
                    <dt>{t("Rückfragen")}</dt><dd>{r.comments.to_string()}</dd>
                </dl>
                <h4>{t("Freigabekette")}</h4>
                <ol class="insp-chain">
                    {r.steps.iter().map(|s| {
                        let done = !s.done_by.is_empty();
                        view! {
                            <li class={if done { "done" } else { "" }}>
                                <span class="insp-mark">{if done { "✓" } else { "" }}</span>
                                <span>{t(s.step.label())}<small>{if done { tf!("freigegeben von {}", s.done_by) } else { crate::i18n::tr(&s.label) }}</small></span>
                            </li>
                        }
                    }).collect_view()}
                </ol>
                {(!r.waiting_for.is_empty()).then(|| view! { <p class="dim">{tf!("Es fehlt: {}", r.waiting_for)}</p> })}
                <h4>{t("Rückfragen")}</h4>
                {comments_view(st, id)}
            </div>
            <div class="insp-f">
                <button class="btn sm" on:click=move |_| st.go(Page::Person(person))>{t("Zur Person")}</button>
                <button class="btn sm" on:click=move |_| st.go(Page::Request(id))>{t("Ausführlich prüfen")}</button>
                {if r.can_decide && r.needs_review() {
                    view! { <button class="btn sm pri rq-review" on:click=move |_| st.go(Page::Request(id))>{t("Prüfen")}</button> }.into_any()
                } else if r.can_decide {
                    (move || if st.approving(id) {
                        crate::pages::pending_approval(st).into_any()
                    } else {
                        view! {
                            <button class="btn sm danger" on:click=move |_| st.decide(id, false)>{t("Ablehnen ")}<kbd>"r"</kbd></button>
                            <button class="btn sm pri" on:click=move |_| st.decide(id, true)>{t("Genehmigen ")}<kbd>"a"</kbd></button>
                        }.into_any()
                    }).into_any()
                } else if r.can_withdraw {
                    view! { <button class="btn sm" on:click=move |_| st.withdraw(id)>{t("Zurückziehen")}</button> }.into_any()
                } else {
                    let label = if r.status != RequestStatus::Open { t(r.status.label()) } else if r.own { t("dein Antrag") } else { t("wartet auf andere") };
                    view! { <span class="tag info">{label}</span> }.into_any()
                }}
            </div>
        </aside>
    }
}

fn series_view(st: AppState, d: Dashboard) -> impl IntoView {
    let rows: Vec<_> = d
        .labels
        .iter()
        .enumerate()
        .rev()
        .map(|(i, label)| {
            (
                format!("{} {label}", d.weekdays.get(i).cloned().unwrap_or_default()),
                d.requested.get(i).copied().unwrap_or(0),
                d.decided.get(i).copied().unwrap_or(0),
                d.open_series.get(i).copied().unwrap_or(0),
                d.weekend.get(i).copied().unwrap_or(false),
            )
        })
        .collect();
    view! {
        {back_bar(st, "Anträge pro Tag")}
        <section class="pn">
            {panel_head("Anträge pro Tag", d.range_label.clone(), Zoom::Small)}
            <TimeSeries d=d.clone() tall=true/>
        </section>
        <section class="pn">
            {panel_head("Als Tabelle", t("neueste zuerst").into(), Zoom::None)}
            <div class="pn-scroll">
                <table class="pt full">
                    <thead><tr><th>{t("Tag")}</th><th class="num">{t("gestellt")}</th><th class="num">{t("entschieden")}</th><th class="num">{t("offen am Abend")}</th></tr></thead>
                    <tbody>
                        {rows.into_iter().map(|(day, a, b, open, weekend)| view! {
                            <tr class={if weekend { "wk" } else { "" }}>
                                <td class="mono">{day}</td>
                                <td class="num mono">{a.to_string()}</td>
                                <td class="num mono">{b.to_string()}</td>
                                <td class="num mono">{open.to_string()}</td>
                            </tr>
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
        </section>
    }
}

// ---------------------------------------------------------------- Schedule and events

fn schedule(st: AppState, events: Vec<EventView>) -> impl IntoView {
    view! {
        <section class="pn">
            {panel_head("Eintritte, Austritte, Wechsel", t("nächste 14 Tage").into(), Zoom::None)}
            {if events.is_empty() {
                view! { <p class="pn-empty">{t("Nichts geplant in deinen Bereichen.")}</p> }.into_any()
            } else {
                view! {
                    <ol class="rg-tl">
                        {events.into_iter().map(|event| {
                            let id = event.person_id;
                            view! {
                                <li class={format!("rg-tl-item k-{}", event.kind.slug())}>
                                    <span class="rg-tl-date"><b>{event.weekday.clone()}</b>{event.date.clone()}</span>
                                    <span class="rg-tl-dot"></span>
                                    <button class="rg-tl-body" on:click=move |_| st.go(Page::Person(id))>
                                        <span class="rg-tl-kind">{t(event.kind.label())}" "{event.time.clone()}</span>
                                        <b>{event.person_name.clone()}</b>
                                        <small>{crate::i18n::calm(&event.detail)}</small>
                                    </button>
                                    <span class={tag_class(event.tone)}>{crate::i18n::tr(&event.state)}</span>
                                </li>
                            }
                        }).collect_view()}
                    </ol>
                }.into_any()
            }}
        </section>
    }
}

fn log_panel(st: AppState, d: Dashboard) -> impl IntoView {
    let filter = RwSignal::new(String::new());
    let lines = StoredValue::new(d.log.clone());
    let sub = if d.log_audit {
        t("Protokoll und Anbindungen, neueste zuerst")
    } else {
        t("Warnungen der Anbindungen; das Protokoll sehen Administratoren und wer „Protokoll lesen“ hat")
    };
    let audit = d.log_audit;
    view! {
        <section class="pn">
            <div class="pn-h">
                <h2>{t("Ereignisse")}</h2>
                <span class="pn-sub">{sub}</span>
                <label class="pn-filter">
                    <span class="sr">{t("Ereignisse filtern")}</span>
                    <input id="log-filter" placeholder={t("Filtern …")} prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev))/>
                </label>
            </div>
            {move || {
                let q = filter.get().to_lowercase();
                let shown: Vec<_> = lines.with_value(|l| l.iter().filter(|l| q.is_empty() || l.text.to_lowercase().contains(&q) || l.actor.to_lowercase().contains(&q)).cloned().collect());
                if shown.is_empty() {
                    return view! { <p class="pn-empty">{t("Keine Ereignisse.")}</p> }.into_any();
                }
                view! {
                    <ul class="logs">
                        {shown.into_iter().map(|l| {
                            let level = match l.level.as_str() { "error" => t("Fehler"), "warn" => t("Warnung"), _ => t("Protokoll") };
                            view! {
                                <li class=format!("log lv-{}", l.level)>
                                    <span class="mono dim">{l.at}</span>
                                    <span class="log-lv"><i></i>{level}</span>
                                    <span class="log-a">{l.actor}</span>
                                    {
                                        let (label, details, key) = crate::protocol::plain_text(&l.text);
                                        view! {
                                            <span class="log-l" title=key>{label}</span>
                                            <span class="log-d">{details}</span>
                                        }
                                    }
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                }.into_any()
            }}
            {audit.then(|| view! { <button class="pn-link" on:click=move |_| st.go(Page::Reports)>{t("Im Protokoll suchen")}<Icon name="arrow"/></button> })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::{Refresh, Tile, default_layout, refresh_kind};

    #[test]
    fn figures_that_need_action_are_twice_as_wide() {
        for technical in [true, false] {
            let layout = default_layout(technical);
            let width = |tile| layout.iter().find(|x| x.0 == tile).map(|x| x.1);
            assert_eq!(width(Tile::Open), Some(4));
            assert_eq!(width(Tile::Overdue), Some(4));
            assert_eq!(width(Tile::Tasks), technical.then_some(4));
            assert_eq!(width(Tile::Review), Some(2));
        }
    }

    #[test]
    fn the_default_arrangement_leaves_no_gaps() {
        for technical in [true, false] {
            let mut row = 0;
            for (tile, width) in default_layout(technical) {
                row += width;
                assert!(row <= 12, "{} does not fit into its row", tile.slug());
                row %= 12;
            }
            assert_eq!(row, 0);
        }
    }

    #[test]
    fn only_a_timer_refresh_preserves_idle_time() {
        let prior = ("days=7".to_string(), 3);
        assert_eq!(refresh_kind(None, "days=7", 3), Refresh::NewQuery);
        assert_eq!(refresh_kind(Some(&prior), "days=7", 3), Refresh::Timer);
        assert_eq!(refresh_kind(Some(&prior), "days=7", 4), Refresh::Manual);
    }

    #[test]
    fn a_changed_filter_always_discards_the_old_view() {
        let prior = ("days=7".to_string(), 3);
        for revision in [3, 4] {
            assert_eq!(refresh_kind(Some(&prior), "days=7&risk=high", revision), Refresh::NewQuery);
        }
    }
}
