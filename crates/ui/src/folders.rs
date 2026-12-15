//! Reconciliation → Folders: file server as a tree with the number of authorised users; on the right, who has
//! which level and through which groups. With "What can … access?" the tree shows only one person's folders.

use leptos::prelude::*;
use leptos::task::spawn_local;
use model::dto::{FolderAccess, FolderDetail, FolderNode, FolderTree};

use crate::api;
use crate::filters::{Filter, FilterBar, Search, all_and, opts};
use crate::i18n::t;
use crate::lists::{ExportMenu, Table, Views};
use crate::pages::loading;
use crate::state::{Page, use_app};
use crate::widgets::Icon;

fn level_tone(level: &str) -> &'static str {
    match level {
        "Vollzugriff" | "Full control" => "tag bad",
        "Ändern" | "Modify" | "Schreiben" | "Write" => "tag warn",
        "Verweigert" | "Denied" => "tag neutral",
        _ => "tag info",
    }
}

fn path_text(p: &model::dto::AccessPath) -> String {
    let mut text = p.steps.join(" → ");
    if p.inherited {
        text.push_str(&format!(" ({})", t("geerbt")));
    }
    text
}

#[component]
pub fn FoldersTab() -> impl IntoView {
    let st = use_app();
    let tree = RwSignal::new(None::<FolderTree>);
    let detail = RwSignal::new(None::<FolderDetail>);
    let selected = RwSignal::new(String::new());
    let closed = RwSignal::new(Vec::<String>::new());
    let query = RwSignal::new(String::new());
    let person = RwSignal::new(String::new());
    let only = RwSignal::new(String::new());
    let allowed = st
        .me
        .with_untracked(|me| me.as_ref().is_some_and(|me| me.is_admin || me.areas.iter().any(|a| a.parent.is_none())));
    Effect::new(move |_| {
        st.revision.get();
        let who = person.get();
        if !allowed {
            return;
        }
        spawn_local(async move {
            let path = if who.is_empty() {
                "/api/sync/folders".to_string()
            } else {
                format!("/api/sync/folders?person={who}")
            };
            match api::get::<FolderTree>(&path).await {
                Ok(t) => {
                    tree.try_set(Some(t));
                }
                Err(err) => st.handle(err),
            }
        });
    });
    Effect::new(move |_| {
        let path = selected.get();
        detail.set(None);
        if path.is_empty() {
            return;
        }
        spawn_local(async move {
            let url = format!("/api/sync/folder?path={}", String::from(js_sys::encode_uri_component(&path)));
            match api::get::<FolderDetail>(&url).await {
                Ok(d) if selected.try_get_untracked().as_deref() == Some(path.as_str()) => {
                    detail.try_set(Some(d));
                }
                Ok(_) => {}
                Err(err) => st.handle(err),
            }
        });
    });
    // Matching folders; with a search or filter including their parents, otherwise without collapsed ones.
    let visible = move || -> Vec<FolderNode> {
        let Some(d) = tree.get() else { return Vec::new() };
        let q = query.get().to_lowercase();
        let filter = only.get();
        let searching = !q.is_empty() || !filter.is_empty();
        if searching {
            let hit = |n: &FolderNode| {
                (q.is_empty() || n.path.to_lowercase().contains(&q))
                    && match filter.as_str() {
                        "findings" => n.findings > 0,
                        "everyone" => n.everyone,
                        "uncovered" => n.listed && n.catalog.is_empty(),
                        _ => true,
                    }
            };
            let hits: Vec<String> = d.folders.iter().filter(|n| hit(n)).map(|n| n.path.to_lowercase()).collect();
            return d
                .folders
                .into_iter()
                .filter(|n| {
                    let key = n.path.to_lowercase();
                    hits.iter().any(|h| *h == key || h.starts_with(&format!("{key}\\")))
                })
                .collect();
        }
        let shut = closed.get();
        d.folders
            .into_iter()
            .filter(|n| {
                let key = n.path.to_lowercase();
                !shut.iter().any(|s| key.starts_with(&format!("{s}\\")))
            })
            .collect()
    };
    let has_children = move |path: &str| {
        let prefix = format!("{}\\", path.to_lowercase());
        tree.with_untracked(|t| {
            t.as_ref().is_some_and(|t| t.folders.iter().any(|n| n.path.to_lowercase().starts_with(&prefix)))
        })
    };
    let tree_table = move || {
        let mut out = Table::new(&[
            t("Ordner"),
            t("Konten mit Zugriff"),
            t("Weite Gruppe"),
            t("Direkt gesetzt"),
            t("Auffällig"),
            t("Katalog"),
        ]);
        for n in visible().into_iter().filter(|n| n.listed) {
            out.row(vec![
                n.path,
                n.people.to_string(),
                if n.everyone { t("ja").into() } else { String::new() },
                n.direct.to_string(),
                n.findings.to_string(),
                n.catalog.join(", "),
            ]);
        }
        out
    };
    let people_table = move || {
        let mut out = Table::new(&[
            t("Ordner"),
            t("Person"),
            t("Konto"),
            t("Bereich"),
            t("Stufe"),
            t("Gedeckt"),
            t("Zugriffspfade"),
        ]);
        if let Some(d) = detail.get() {
            for p in d.people {
                let paths = p.paths.iter().map(path_text).collect::<Vec<_>>().join("; ");
                out.row(vec![
                    d.path.clone(),
                    p.name,
                    p.login,
                    p.area_name,
                    t_level(&p.level),
                    if p.covered { t("ja").into() } else { t("nein").into() },
                    paths,
                ]);
            }
        }
        out
    };
    let loaded = Memo::new(move |_| tree.with(|d| d.is_some()));
    if !allowed {
        return view! { <p class="banner"><Icon name="lock"/>{t("Ordner- und Postfachrechte sehen Administratoren und wer die oberste Firma sieht.")}</p> }.into_any();
    }
    view! {
        {move || match loaded.get() {
            false => loading(),
            true => view! {
                <FilterBar
                    search=Search { signal: query, id: "folder-search", placeholder: "Ordner suchen", label: "Ordner suchen" }
                    filters=vec![
                        Filter::select("Worauf hat Zugriff", "folder-person", person, move || all_and(
                            tree.with_untracked(|d| d.as_ref().map(|d| d.persons.clone()).unwrap_or_default()).into_iter().map(|p| (p.id.to_string(), p.name)),
                        )),
                        Filter::select("Zeigen", "folder-only", only, || opts(&[("", "alle Ordner"), ("findings", "auffällige"), ("everyone", "„Jeder“ und weite Gruppen"), ("uncovered", "nicht im Katalog")])),
                    ]
                    views=Views::new("ordner", vec![("suche", query), ("person", person), ("zeigen", only)], None)
                    tail=move || view! {
                        <span class="fbar-count">{move || tf!("{} Ordner", visible().iter().filter(|n| n.listed).count())}</span>
                        <ExportMenu list="Ordnerrechte" table=move |_| tree_table()/>
                    }
                />
                <div class="folders">
                    <div class="ftree" role="list" aria-label={t("Dateiserver")}>
                        {move || {
                            let list = visible();
                            if list.is_empty() {
                                return view! { <p class="pg-empty">{t("Keine Ordner. Der Agent meldet sie, wenn Dateiserver in seiner Konfiguration stehen.")}</p> }.into_any();
                            }
                            list.into_iter().map(|n| {
                                let (path, path2, path3) = (n.path.clone(), n.path.clone(), n.path.to_lowercase());
                                let path4 = path3.clone();
                                let parent = has_children(&n.path);
                                let depth = n.depth.min(8);
                                let is_closed = Memo::new(move |_| closed.with(|c| c.contains(&path4)));
                                view! {
                                    <div class=move || format!("ft-row ind-{depth}{}", if selected.get() == path { " on" } else { "" }) role="listitem">
                                        {if parent {
                                            view! {
                                                <button class="icon-btn ft-open" aria-label={t("Unterordner ein- oder ausklappen")} aria-expanded=move || (!is_closed.get()).to_string()
                                                    on:click=move |_| { let key = path3.clone(); closed.update(|c| match c.iter().position(|x| *x == key) { Some(i) => { c.remove(i); } None => c.push(key) }); }>
                                                    {move || if is_closed.get() { view! { <Icon name="chevron"/> }.into_any() } else { view! { <Icon name="down"/> }.into_any() }}
                                                </button>
                                            }.into_any()
                                        } else {
                                            view! { <span class="ft-open"></span> }.into_any()
                                        }}
                                        <button class="ft-name" disabled=!n.listed on:click=move |_| selected.set(path2.clone())>
                                            <Icon name="folder"/><span class="mono">{n.name.clone()}</span>
                                        </button>
                                        {n.everyone.then(|| view! { <span class="tag bad">{t("alle")}</span> })}
                                        {(n.findings > 0).then(|| view! { <span class="tag warn">{tf!("{} auffällig", n.findings)}</span> })}
                                        {n.listed.then(|| view! { <span class="ft-count" title={t("Konten mit Zugriff")}><Icon name="users"/>{n.people}</span> })}
                                    </div>
                                }
                            }).collect_view().into_any()
                        }}
                    </div>
                    <div class="fdetail">
                        {move || match (selected.get().is_empty(), detail.get()) {
                            (true, _) => view! { <p class="pg-empty">{t("Ordner wählen: Dann siehst du, wer welche Stufe hat und über welche Gruppen.")}</p> }.into_any(),
                            (false, None) => loading(),
                            (false, Some(d)) => view! {
                                <section class="card-box">
                                    <div class="row-head">
                                        <h3 class="mono">{d.path.clone()}</h3>
                                        <ExportMenu list="Zugriffspfade" table=move |_| people_table()/>
                                    </div>
                                    <p class="muted small-text">{if d.catalog.is_empty() { t("Nicht im Katalog.").to_string() } else { tf!("Im Katalog: {}", d.catalog.join(", ")) }}</p>
                                    {(!d.everyone.is_empty()).then(|| view! { <p class="banner bad"><Icon name="alert"/>{tf!("Für alle offen: {}", d.everyone.join(", "))}</p> })}
                                    {if d.people.is_empty() {
                                        view! { <p class="muted">{t("Keine einzelnen Konten mit Zugriff.")}</p> }.into_any()
                                    } else {
                                        view! { <div class="list fpeople">{d.people.into_iter().map(|p| person_row(st, p)).collect_view()}</div> }.into_any()
                                    }}
                                    <details class="anchor-check">
                                        <summary>{tf!("Einträge der ACL ({})", d.entries.len())}</summary>
                                        <div class="list">
                                            {d.entries.into_iter().map(|e| view! {
                                                <div class={if e.inherited { "list-row off" } else { "list-row" }}>
                                                    <span class="mono">{e.identity}</span>
                                                    <span>{e.rights}<small>{if e.inherited { t("geerbt") } else { t("direkt gesetzt") }}{if e.deny { t(", verweigert") } else { "" }}</small></span>
                                                    <span>{(!e.catalog.is_empty()).then(|| view! { <span class="tag ok">{e.catalog.clone()}</span> })}</span>
                                                    <span>{(!e.finding.is_empty()).then(|| view! { <span class="tag bad">{e.finding.clone()}</span> })}</span>
                                                </div>
                                            }).collect_view()}
                                        </div>
                                    </details>
                                </section>
                            }.into_any(),
                        }}
                    </div>
                </div>
            }.into_any(),
        }}
    }
    .into_any()
}

fn t_level(level: &str) -> String {
    crate::i18n::tr(level)
}

fn person_row(st: crate::state::AppState, p: FolderAccess) -> impl IntoView {
    let pid = p.person_id;
    view! {
        <div class={if p.enabled { "list-row" } else { "list-row off" }}>
            <span>
                {match pid {
                    Some(id) => view! { <button class="linkbtn" on:click=move |_| st.go(Page::Person(id))>{p.name.clone()}</button> }.into_any(),
                    None => view! { <b>{p.name.clone()}</b> }.into_any(),
                }}
                <small>{if pid.is_some() { format!("{}, {}", p.area_name, p.login) } else { tf!("{}, ohne Person in Pakt", p.login) }}{(!p.enabled).then(|| t(", gesperrt"))}</small>
            </span>
            <span class="fpaths">{p.paths.iter().map(|path| {
                let account = if p.login.is_empty() { p.name.clone() } else { p.login.clone() };
                crate::chain::path(&path.steps, &account, &t_level(&path.rights), path.inherited, path.deny)
            }).collect_view()}</span>
            <span class=level_tone(&p.level)>{t_level(&p.level)}</span>
            <span class={if p.covered { "tag ok" } else { "tag warn" }}>{if p.covered { t("gedeckt") } else { t("ohne Recht") }}</span>
        </div>
    }
}
