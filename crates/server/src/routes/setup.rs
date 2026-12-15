//! Commissioning: setup wizard on first start, setup progress, self-check
//! and removal of the sample data.
//!
//! As long as there is no account, the UI shows the wizard. Whoever wants to use it needs the
//! one-time code from the log or from the file `setup-code.txt` in the data folder; so nobody can hijack a freshly
//! started installation just by being the first to open the address.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::Response;
use model::dto::{
    CountLine, DEMO_CONFIRM, DemoInfo, DemoRemoveInput, DemoResult, DismissInput, LoginNext, LoginResponse,
    SelfCheckReport, SetupInfo, SetupInput, SetupProgress, SetupStep,
};

use super::{admin, clean_text, session};
use crate::auth::{self, Admin, Client, Stage};
use crate::crypto::constant_time_eq;
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, limiter, selfcheck};

pub const CODE_FILE: &str = "setup-code.txt";

/// Is there no account yet?
pub async fn open(st: &AppState) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM accounts)").fetch_one(&st.pool).await
}

// ---------------------------------------------------------------- Setup wizard

pub async fn info(State(st): State<AppState>, parts: Parts) -> ApiResult<Json<SetupInfo>> {
    if !open(&st).await? {
        return Ok(Json(SetupInfo::default()));
    }
    let host = parts.headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let expected = st.config.base_url.split_once("://").map(|(_, rest)| rest.trim_end_matches('/')).unwrap_or("");
    Ok(Json(SetupInfo {
        open: true,
        base_url: st.config.base_url.clone(),
        address_ok: host.eq_ignore_ascii_case(expected),
        https: st.config.secure,
        version: env!("CARGO_PKG_VERSION").into(),
    }))
}

pub async fn run(
    State(st): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    client: Client,
    Json(input): Json<SetupInput>,
) -> ApiResult<Response> {
    if !open(&st).await? {
        return Err(ApiError::not_found());
    }
    if limiter::blocked(&st.pool, "setup", addr.ip()).await? {
        return Err(ApiError::too_many());
    }
    let stored: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'setup_code'")
        .fetch_optional(&st.pool)
        .await?
        .unwrap_or_default();
    if stored.is_empty() || !constant_time_eq(&super::agent::code_hash(&input.code), &stored) {
        limiter::fail(&st.pool, "setup", addr.ip()).await?;
        audit::record(&st, "System", "einrichtung_abgelehnt", &format!("falscher Einrichtungscode von {}", addr.ip()))
            .await?;
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "bad_code",
            "Der Einrichtungscode stimmt nicht. Er steht im Log und in setup-code.txt im Datenordner.",
        ));
    }
    let company = clean_text(&input.company, "Der Firmenname", 2, 80)?;
    let username = admin::check_username(&input.username)?;
    let display_name = clean_text(&input.display_name, "Der Name", 2, 80)?;
    let email = clean_text(&input.email, "Die E-Mail-Adresse", 0, 200)?;
    if !email.is_empty() && email.parse::<lettre::Address>().is_err() {
        return Err(ApiError::invalid("Die E-Mail-Adresse ist ungültig."));
    }
    session::check_new_password(&input.password, &username)?;
    let password = input.password;
    let language = if input.language == "de" { "de" } else { "en" };
    let hash = crate::crypto::hash_password_limited(password).await?;

    let mut tx = st.pool.begin().await?;
    // Two simultaneous setups: only the first one creates.
    sqlx::query("SELECT pg_advisory_xact_lock(7274803)").execute(&mut *tx).await?;
    let taken: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM accounts)").fetch_one(&mut *tx).await?;
    if taken {
        return Err(ApiError::conflict("Die Einrichtung ist schon erfolgt."));
    }
    let account: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (username, display_name, password_hash, is_admin, email, language) VALUES ($1, $2, $3, true, $4, $5) RETURNING id",
    )
    .bind(&username)
    .bind(&display_name)
    .bind(hash)
    .bind(&email)
    .bind(language)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO areas (parent_id, kind, name) SELECT NULL, 'company', $1 WHERE NOT EXISTS (SELECT 1 FROM areas WHERE parent_id IS NULL)")
        .bind(&company)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE settings SET value = '' WHERE key = 'setup_code'").execute(&mut *tx).await?;
    tx.commit().await?;
    limiter::clear(&st.pool, "setup").await?;
    let _ = std::fs::remove_file(st.config.data_dir.join(CODE_FILE));
    audit::record(
        &st,
        &display_name,
        "einrichtung",
        &format!("Firma „{company}“, Administrator {display_name} ({username}), von {}", addr.ip()),
    )
    .await?;
    let row = auth::load_account(&st, account).await?.ok_or_else(ApiError::internal)?;
    session::mark_login(&st, &row, "nach der Einrichtung").await?;
    let (token, csrf) = auth::create_session(&st, account, Stage::Full, &client, "Passwort").await?;
    Ok(session::with_cookie(&st, &token, Json(LoginResponse { next: LoginNext::Done, csrf })))
}

// ---------------------------------------------------------------- Progress

fn step(key: &str, title: &str, done: bool, detail: impl Into<String>, link: &str) -> SetupStep {
    SetupStep { key: key.into(), title: title.into(), detail: detail.into(), done, optional: false, link: link.into() }
}

pub async fn progress(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<SetupProgress>> {
    let live = st.live();
    let (areas, admins, agents, catalog, demo): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM areas a WHERE NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'area' AND d.object_id = a.id)),
                (SELECT COUNT(*) FROM accounts WHERE is_admin AND active),
                (SELECT COUNT(*) FROM connectors c WHERE c.active AND c.last_seen_at IS NOT NULL
                    AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'connector' AND d.object_id = c.id)),
                (SELECT COUNT(*) FROM catalog c WHERE c.active AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'catalog' AND d.object_id = c.id)),
                (SELECT COUNT(*) FROM demo_objects)",
    )
    .fetch_one(&st.pool)
    .await?;
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let persons: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM persons p WHERE p.left_at IS NULL AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'person' AND d.object_id = p.id)",
    )
    .fetch_one(&mut *tx)
    .await?;
    drop(tx);
    let health = super::health::report(&st).await;
    let backup = health.checks.iter().find(|c| c.name == "Datensicherung").is_some_and(|c| c.state == "ok");
    let encrypted =
        health.checks.iter().find(|c| c.name == "Verschlüsselung der Sicherung").is_some_and(|c| c.state == "ok");
    let mut steps = vec![
        step(
            "company",
            "Firma und Bereiche anlegen",
            areas > 0,
            "Firma, Tochterfirmen und Bereiche; aus dem AD oder von Hand",
            "verwaltung-bereiche",
        ),
        step(
            "mfa",
            "Eigenes Konto mit zweitem Faktor",
            admin.account.mfa_enabled(),
            "Passkey oder Authenticator-App unter Mein Konto",
            "konto",
        ),
        step(
            "second",
            "Zweiter Administrator",
            admins >= 2,
            "Erst dann greift das Vier-Augen-Prinzip in der Verwaltung",
            "verwaltung-konten",
        ),
        step(
            "https",
            "Adresse mit HTTPS",
            st.config.secure,
            format!("Pakt ist unter {} eingerichtet", st.config.base_url),
            "verwaltung-einrichtung",
        ),
        step(
            "mail",
            "Mailserver",
            live.smtp_url.is_some(),
            "Für Benachrichtigungen, Erinnerungen und Eskalationen",
            "verwaltung-einstellungen",
        ),
        step(
            "backup",
            "Verschlüsselte Datensicherung",
            backup && encrypted,
            "Container „backup“ mit age-Schlüssel (docs/de/operations.md)",
            "verwaltung-betrieb",
        ),
    ];
    steps.push(step(
        "agent",
        "Agent im Firmennetz",
        agents > 0,
        "Liest AD, Entra ID, Dateiserver und Exchange; Anmeldung mit Einmal-Code",
        "verwaltung-anbindungen",
    ));
    steps.push(step(
        "persons",
        "Personen",
        persons > 0,
        "Aus dem AD übernehmen, importieren oder anlegen",
        "verwaltung-uebernahme",
    ));
    steps.push(step(
        "catalog",
        "Rechtekatalog",
        catalog > 0,
        "Gruppen aus dem AD als Rechte übernehmen oder importieren",
        "verwaltung-uebernahme",
    ));
    if demo > 0 {
        steps.push(step(
            "demo",
            "Beispieldaten entfernen",
            false,
            "Vor dem Echtbetrieb in einem Schritt",
            "verwaltung-einrichtung",
        ));
    }
    // Standard package: done as soon as one entry from it has been adopted (sample data does not count).
    let (mut right_titles, mut template_titles) = (Vec::new(), Vec::new());
    for g in crate::standard::GROUPS {
        match &g.items {
            crate::standard::Items::Rights { items, .. } => {
                right_titles.extend(items.iter().map(|r| r.title.to_lowercase()))
            }
            crate::standard::Items::Templates(items) => {
                template_titles.extend(items.iter().map(|t| t.title.to_lowercase()))
            }
        }
    }
    let standard_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM catalog c WHERE lower(c.title) = ANY ($1)
                          AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'catalog' AND d.object_id = c.id))
             OR EXISTS (SELECT 1 FROM checklist_templates t WHERE lower(t.title) = ANY ($2)
                          AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'template' AND d.object_id = t.id))",
    )
    .bind(&right_titles)
    .bind(&template_titles)
    .fetch_one(&st.pool)
    .await?;
    let mut standard = step(
        "standard",
        "Standardpaket",
        standard_taken,
        "Microsoft-Lizenzen, Portale und Ausstattung zum Übernehmen",
        "verwaltung-katalog?standard=1",
    );
    standard.optional = true;
    steps.push(standard);
    let mut sso = step(
        "microsoft",
        "Anmeldung mit Microsoft",
        live.oidc.is_some(),
        "Entra ID über OpenID Connect",
        "verwaltung-einstellungen",
    );
    sso.optional = true;
    let mut ticket = step(
        "ticket",
        "Ticketsystem",
        live.ticket.is_some(),
        "Jira, Zammad, ServiceNow oder OTRS",
        "verwaltung-einstellungen",
    );
    ticket.optional = true;
    steps.push(sso);
    steps.push(ticket);
    let counted: Vec<&SetupStep> = steps.iter().filter(|s| !s.optional).collect();
    let done = counted.iter().filter(|s| s.done).count();
    let percent = (done * 100 / counted.len().max(1)) as u32;
    let dismissed: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'setup_dismissed'").fetch_optional(&st.pool).await?;
    Ok(Json(SetupProgress { percent, steps, dismissed: dismissed.as_deref() == Some("1") }))
}

/// Hide the card on the dashboard (for all administrators).
pub async fn dismiss(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<DismissInput>,
) -> ApiResult<StatusCode> {
    sqlx::query("UPDATE settings SET value = $1 WHERE key = 'setup_dismissed'")
        .bind(if input.dismissed { "1" } else { "0" })
        .execute(&st.pool)
        .await?;
    audit::record(
        &st,
        admin.name(),
        "einrichtung_hinweis",
        if input.dismissed { "ausgeblendet" } else { "wieder eingeblendet" },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Self-check

pub async fn check(State(st): State<AppState>, Admin(admin): Admin, parts: Parts) -> ApiResult<Json<SelfCheckReport>> {
    let host = parts.headers.get(header::HOST).and_then(|v| v.to_str().ok()).map(String::from);
    let report = selfcheck::run(&st, host.as_deref()).await;
    let count = |state: &str| report.checks.iter().filter(|c| c.state == state).count();
    audit::record(
        &st,
        admin.name(),
        "selbstpruefung",
        &format!("{} in Ordnung, {} Hinweise, {} Fehler", count("ok"), count("warn"), count("fail")),
    )
    .await?;
    Ok(Json(report))
}

// ---------------------------------------------------------------- Sample data

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "person" => "Personen",
        "account" => "Konten",
        "group" => "Kontogruppen",
        "area" => "Bereiche",
        "catalog" => "Rechte im Katalog",
        "role" => "Rollen",
        "connector" => "Agenten",
        "asset" => "Ausstattung",
        "template" => "Checklisten-Vorlagen",
        "review" => "Rezertifizierungen",
        "schedule" => "Zeitpläne",
        _ => "Sonstiges",
    }
}

pub async fn demo(State(st): State<AppState>, Admin(_admin): Admin) -> ApiResult<Json<DemoInfo>> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT kind, COUNT(*) FROM demo_objects GROUP BY kind ORDER BY kind")
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(DemoInfo {
        present: !rows.is_empty(),
        counts: rows
            .into_iter()
            .map(|(kind, count)| CountLine { label: kind_label(&kind).into(), count: count as u32 })
            .collect(),
    }))
}

pub async fn remove_demo(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<DemoRemoveInput>,
) -> ApiResult<Json<DemoResult>> {
    auth::require_recent(&st, &admin)?;
    if input.confirm.trim() != DEMO_CONFIRM {
        return Err(ApiError::invalid(format!("Bitte zur Bestätigung „{DEMO_CONFIRM}“ eingeben.")));
    }
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let own_demo: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM demo_objects WHERE kind = 'account' AND object_id = $1)")
            .bind(admin.account.id)
            .fetch_one(&mut *tx)
            .await?;
    if own_demo {
        return Err(ApiError::conflict(
            "Dein Konto gehört selbst zu den Beispieldaten. Bitte mit einem eigenen Administratorkonto entfernen.",
        ));
    }
    let result: serde_json::Value =
        sqlx::query_scalar("SELECT bt_remove_demo($1)").bind(admin.account.id).fetch_one(&mut *tx).await?;
    // How much remains, in words: names of the things real data is attached to.
    let mut kept = Vec::new();
    for entry in result.get("kept").and_then(|k| k.as_array()).into_iter().flatten() {
        let (kind, id) = (entry["kind"].as_str().unwrap_or(""), entry["id"].as_i64().unwrap_or(0));
        let sql = match kind {
            "role" => "SELECT name FROM roles WHERE id = $1",
            "asset" => "SELECT label FROM assets WHERE id = $1",
            "template" => "SELECT title FROM checklist_templates WHERE id = $1",
            "catalog" => "SELECT title FROM catalog WHERE id = $1",
            "account" => "SELECT display_name FROM accounts WHERE id = $1",
            "group" => "SELECT name FROM groups WHERE id = $1",
            "area" => "SELECT name FROM areas WHERE id = $1",
            _ => continue,
        };
        let name: Option<String> = sqlx::query_scalar(sql).bind(id).fetch_optional(&mut *tx).await?;
        if let Some(name) = name {
            kept.push(format!("{}: {name}", kind_label(kind)));
        }
    }
    sqlx::query("SELECT bt_refresh_drifts()").execute(&mut *tx).await?;
    tx.commit().await?;
    let removed: Vec<CountLine> = result
        .get("removed")
        .and_then(|r| r.as_object())
        .into_iter()
        .flatten()
        .filter_map(|(kind, n)| {
            n.as_i64().filter(|n| *n > 0).map(|n| CountLine { label: kind_label(kind).into(), count: n as u32 })
        })
        .collect();
    let text: Vec<String> = removed.iter().map(|l| format!("{} {}", l.count, l.label)).collect();
    let kept_text =
        if kept.is_empty() { String::new() } else { format!(" · behalten (echte Daten): {}", kept.join(", ")) };
    audit::record(&st, admin.name(), "beispieldaten_entfernt", &format!("{}{kept_text}", text.join(", "))).await?;
    // The file with the sample accounts' credentials is now superfluous.
    let _ = std::fs::remove_file(st.config.data_dir.join("initial-credentials.txt"));
    Ok(Json(DemoResult { removed, kept }))
}
