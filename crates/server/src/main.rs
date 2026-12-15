//! Pakt service, the access rights management tool.
//!
//! Serves the UI and provides the API. Login with password (Argon2id) and
//! two-factor (TOTP per RFC 6238, recovery codes). The second factor is mandatory for
//! members of account groups that require it; everyone else sets it up voluntarily. Every request checks
//! server-side which areas the account may see, request or manage.

// Rows from SQL queries are read as tuples; dedicated types would add nothing.
#![allow(clippy::type_complexity)]

mod access;
mod approvals;
mod audit;
mod auth;
mod checklists;
mod config;
mod crypto;
mod db;
mod error;
mod fulfil;
mod limiter;
mod live;
mod net;
mod notify;
mod offboarding;
mod oidc;
mod pdf;
mod retention;
mod rights;
mod routes;
mod runs;
mod schedules;
mod seed;
mod selfcheck;
mod siem;
mod standard;
mod state;
mod team;
mod ticket;
mod totp;
mod updates;
mod web;
mod webauthn;
mod zip;

use std::net::SocketAddr;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use crate::config::Config;
use crate::crypto::Keys;
use crate::state::AppState;

#[tokio::main]
async fn main() {
    // `server healthcheck`: HEALTHCHECK in the container (without curl); exit 0 on "ok" or "warn".
    // `--ready`: only "is the service responding?" (also on "fail"), plus the version of this image. The
    // update script uses it to wait for the new version without, say, a missing backup triggering a rollback.
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let ready = std::env::args().nth(2).as_deref() == Some("--ready");
        // Same address rules as the service itself (`PAKT_BIND`, otherwise the default port).
        let port = config::bind_from_env().port();
        let response = reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/health"))
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;
        let ok = match response {
            Ok(response) if ready => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                response.status().is_success() || response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
            }
            Ok(response) => response.status().is_success(),
            Err(_) => false,
        };
        std::process::exit(if ok { 0 } else { 1 });
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    if let Err(err) = run().await {
        tracing::error!("Startup failed: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    std::fs::create_dir_all(&config.data_dir)?;
    let master = crypto::load_or_create_key(&config.data_dir.join("secret.key"))?;

    // Owner role: schema, privileges of the runtime role, partitions.
    let owner = db::connect(config.migration_url.as_deref().unwrap_or(&config.database_url), 2, None).await?;
    db::check_timezone(&owner, &config.timezone).await?;
    db::migrate(&owner).await?;
    if config.migration_url.is_some() {
        db::grant_app_role(&owner, &config.app_role).await?;
    }
    // `server migrate-only`: only migrations and privileges, then exit. The update script uses this to test a
    // new version against a copy of the database before switching the service over.
    if std::env::args().nth(1).as_deref() == Some("migrate-only") {
        println!("Migrations applied successfully.");
        return Ok(());
    }
    // `server admin-networks --clear`: emergency exit if administration has locked itself out via the networks
    // (in the container: docker exec <name> /app/server admin-networks --clear).
    if std::env::args().nth(1).as_deref() == Some("admin-networks") {
        if std::env::args().nth(2).as_deref() != Some("--clear") {
            return Err("Aufruf: server admin-networks --clear".into());
        }
        sqlx::query("UPDATE settings SET value = '' WHERE key = 'admin_networks'").execute(&owner).await?;
        audit::record_with(
            &owner,
            "System",
            "verwaltung_netze",
            "Beschränkung auf Netze über die Kommandozeile aufgehoben",
        )
        .await?;
        println!("Administration is reachable from anywhere again.");
        return Ok(());
    }
    let keys = Keys::derive(&master);
    let live = live::load(&owner, &keys, &config).await?;
    db::maintenance(&owner, &config, &live).await?;
    db::expire_privileged(&owner).await?;
    routes::health::record_run(&owner, "wartung", None).await;
    routes::health::record_run(&owner, "ablauf", None).await;

    // Runtime role: data only, under row-level security, in the configured time zone.
    let pool = db::connect(&config.database_url, 16, Some(&config.timezone)).await?;
    db::check_app_role(&pool, &config).await?;

    let csp = web::content_security_policy(&config.dist_dir);
    let state = AppState::new(config, pool, keys, csp, live);
    // `server self-check`: pre-go-live check on the command line, exit 1 on errors
    // (in the container: docker exec <name> /app/server self-check).
    if std::env::args().nth(1).as_deref() == Some("self-check") {
        let report = selfcheck::run(&state, None).await;
        let mut group = String::new();
        for c in &report.checks {
            if c.group != group {
                group = c.group.clone();
                println!("\n{group}");
            }
            let mark = match c.state.as_str() {
                "ok" => "ok    ",
                "warn" => "Hinweis",
                _ => "FEHLER",
            };
            println!(
                "  {mark:<8} {}: {}{}",
                c.name,
                c.detail,
                if c.hint.is_empty() { String::new() } else { format!("  → {}", c.hint) }
            );
        }
        println!("\nErgebnis: {}", report.status);
        std::process::exit(if report.status == "fail" { 1 } else { 0 });
    }
    // `server latest-version [stable|preview|security]`: newest version from the update feed, for deploy/update.sh.
    if std::env::args().nth(1).as_deref() == Some("latest-version") {
        let which = std::env::args().nth(2).unwrap_or_else(|| "stable".into());
        println!("{}", updates::latest_for(&which).await?);
        return Ok(());
    }
    seed::bootstrap(&state, &owner).await?;
    db::spawn_maintenance(owner, state.clone());
    notify::spawn_worker(state.clone());
    ticket::spawn_worker(state.clone());
    siem::spawn(state.clone());
    updates::spawn(state.clone());
    state.spawn_live_reload();
    let live = state.live();
    if live.smtp_url.is_none() {
        tracing::info!("No mail server configured (Administration → Settings): notifications only appear in Pakt.");
    }
    if let Some(ticket) = &live.ticket {
        tracing::info!("Fulfilment tasks go to {} ({})", ticket.kind.label(), ticket.url);
    }
    if let Some(oidc) = &live.oidc {
        tracing::info!("Sign-in with Microsoft via {}", oidc.issuer);
    }

    let app = routes::router(state.clone());
    let listener = TcpListener::bind(state.config.bind).await?;
    // Keep this startup message in sync with tools/test-stack.sh.
    tracing::info!("Pakt hört auf {}", state.config.bind);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    tracing::info!("Shutting down the service");
}
