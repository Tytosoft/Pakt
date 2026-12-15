//! Database: PostgreSQL. Two connections with separate roles: the owner role for
//! migrations and maintenance, the runtime role with data privileges only. Personal data sits behind
//! row-level security; every transaction that touches it names the account first (`scoped`).

use std::time::Duration;

use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{PgConnection, Postgres, Transaction};

use crate::config::Config;

/// Connects, waiting up to 60 seconds in case the database is just starting.
/// With a time zone it applies to every connection; `current_date` is then the local date.
pub async fn connect(url: &str, max: u32, timezone: Option<&str>) -> Result<PgPool, sqlx::Error> {
    let mut attempt = 0;
    let timezone = timezone.map(str::to_string);
    loop {
        let zone = timezone.clone();
        let result = PgPoolOptions::new()
            .max_connections(max)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(move |conn, _meta| {
                let zone = zone.clone();
                Box::pin(async move {
                    if let Some(zone) = zone {
                        sqlx::query("SELECT set_config('TimeZone', $1, false)").bind(zone).execute(conn).await?;
                    }
                    Ok(())
                })
            })
            .connect(url)
            .await;
        match result {
            Ok(pool) => return Ok(pool),
            Err(err) if attempt < 30 => {
                attempt += 1;
                tracing::info!("Database not reachable yet ({err}), retrying in 2 s");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Apply migrations. If the database already knows newer migrations (rollback to the previous
/// version after a failed update), the service still runs: migrations from 0008 on may
/// only add (see test `migrations_only_expand`), so the older version copes with the newer
/// schema.
pub async fn migrate(owner: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    let mut migrator = sqlx::migrate!("./migrations");
    migrator.set_ignore_missing(true);
    let known = migrator.iter().map(|m| m.version).max().unwrap_or(0);
    let applied: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations WHERE success")
        .fetch_optional(owner)
        .await
        .ok()
        .flatten();
    if let Some(applied) = applied
        && applied > known
    {
        tracing::warn!(
            "The database is newer than this version (migration {applied}, this version knows up to {known}). Rollback after an update: keeps running, new features are missing."
        );
    }
    migrator.run(owner).await
}

/// Privileges of the runtime role: only the necessary tables, the audit log read and append only.
/// The audit log chain anchor and retention periods are set only by maintenance (owner role).
const APP_GRANTS: [(&str, &str); 57] = [
    ("config_sections", "SELECT, INSERT, UPDATE, DELETE"),
    ("connector_enrollments", "SELECT, INSERT, UPDATE"),
    ("directory_groups", "SELECT, INSERT, DELETE"),
    ("directory_nesting", "SELECT, INSERT, DELETE"),
    ("saved_views", "SELECT, INSERT, UPDATE, DELETE"),
    ("demo_objects", "SELECT, INSERT"),
    ("settings", "SELECT, UPDATE"),
    ("area_duties", "SELECT, INSERT, DELETE"),
    ("oidc_states", "SELECT, INSERT, DELETE"),
    ("passkeys", "SELECT, INSERT, UPDATE, DELETE"),
    ("webauthn_challenges", "SELECT, INSERT, DELETE"),
    ("fulfil_routes", "SELECT, UPDATE"),
    ("grant_effective", "SELECT, INSERT, DELETE"),
    ("tasks", "SELECT, INSERT, UPDATE"),
    ("connectors", "SELECT, INSERT, UPDATE"),
    ("snapshot_systems", "SELECT, INSERT, UPDATE, DELETE"),
    ("connector_runs", "SELECT, INSERT, DELETE"),
    ("assets", "SELECT, INSERT, UPDATE, DELETE"),
    ("asset_issues", "SELECT, INSERT, UPDATE"),
    ("checklist_templates", "SELECT, INSERT, UPDATE, DELETE"),
    ("checklist_items", "SELECT, INSERT, UPDATE, DELETE"),
    ("api_tokens", "SELECT, INSERT, UPDATE"),
    ("maintenance_runs", "SELECT, INSERT, UPDATE"),
    ("admin_changes", "SELECT, INSERT, UPDATE"),
    ("siem_targets", "SELECT, INSERT, UPDATE"),
    ("directory_accounts", "SELECT, INSERT, UPDATE, DELETE"),
    ("directory_links", "SELECT, INSERT, UPDATE, DELETE"),
    ("directory_members", "SELECT, INSERT, DELETE"),
    ("file_acls", "SELECT, INSERT, DELETE"),
    ("mailbox_perms", "SELECT, INSERT, DELETE"),
    ("review_schedules", "SELECT, INSERT, UPDATE, DELETE"),
    ("audit_anchor", "SELECT"),
    ("accounts", "SELECT, INSERT, UPDATE, DELETE"),
    ("recovery_codes", "SELECT, INSERT, UPDATE, DELETE"),
    ("sessions", "SELECT, INSERT, UPDATE, DELETE"),
    ("login_failures", "SELECT, INSERT, DELETE"),
    ("groups", "SELECT, INSERT, UPDATE, DELETE"),
    ("group_members", "SELECT, INSERT, DELETE"),
    ("areas", "SELECT, INSERT, UPDATE, DELETE"),
    ("area_grants", "SELECT, INSERT, UPDATE, DELETE"),
    ("persons", "SELECT, INSERT, UPDATE"),
    ("catalog", "SELECT, INSERT, UPDATE"),
    ("catalog_conflicts", "SELECT, INSERT, DELETE"),
    ("roles", "SELECT, INSERT, UPDATE, DELETE"),
    ("role_items", "SELECT, INSERT, DELETE"),
    ("person_roles", "SELECT, INSERT, UPDATE, DELETE"),
    ("person_grants", "SELECT, INSERT, UPDATE, DELETE"),
    ("requests", "SELECT, INSERT, UPDATE"),
    ("request_approvals", "SELECT, INSERT"),
    ("drifts", "SELECT, INSERT, UPDATE"),
    ("reviews", "SELECT, INSERT, UPDATE"),
    ("review_items", "SELECT, INSERT, UPDATE"),
    ("audit", "SELECT, INSERT"),
    ("request_comments", "SELECT, INSERT"),
    ("delegations", "SELECT, INSERT, UPDATE, DELETE"),
    ("notifications", "SELECT, INSERT, UPDATE"),
    ("notification_keys", "SELECT, INSERT"),
];

pub async fn grant_app_role(owner: &PgPool, role: &str) -> Result<(), sqlx::Error> {
    // `role` is validated in Config (only a–z, 0–9, _), so it can be used as an identifier.
    for (table, privileges) in APP_GRANTS {
        sqlx::query(&format!("REVOKE ALL ON {table} FROM {role}")).execute(owner).await?;
        sqlx::query(&format!("GRANT {privileges} ON {table} TO {role}")).execute(owner).await?;
    }
    sqlx::query(&format!("GRANT USAGE ON ALL SEQUENCES IN SCHEMA public TO {role}")).execute(owner).await?;
    // Removes only what is listed in demo_objects (Administration → Setup).
    sqlx::query(&format!("GRANT EXECUTE ON FUNCTION bt_remove_demo(BIGINT) TO {role}")).execute(owner).await?;
    Ok(())
}

/// Refuses to work with a role that can bypass row-level security.
pub async fn check_app_role(pool: &PgPool, config: &Config) -> Result<(), String> {
    let (role, privileged, owns_tables): (String, bool, i64) = sqlx::query_as(
        "SELECT current_user::text,
                (SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user),
                (SELECT COUNT(*) FROM pg_tables WHERE schemaname = 'public' AND tableowner = current_user)",
    )
    .fetch_one(pool)
    .await
    .map_err(|err| err.to_string())?;
    if privileged && !config.allow_privileged {
        return Err(format!(
            "Die Rolle {role} ist Superuser oder darf Row-Level Security umgehen. Bitte eine eingeschränkte Rolle nutzen \
             (oder für Tests PAKT_ALLOW_PRIVILEGED_DB=1 setzen)."
        ));
    }
    if owns_tables > 0 {
        tracing::warn!(
            "The runtime role {role} owns the tables. Recommended: a separate role for migrations (PAKT_MIGRATION_URL)."
        );
    }
    Ok(())
}

pub async fn check_timezone(pool: &PgPool, timezone: &str) -> Result<(), String> {
    sqlx::query("SELECT now() AT TIME ZONE $1")
        .bind(timezone)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|_| format!("Unbekannte Zeitzone in PAKT_TIMEZONE: {timezone}"))
}

tokio::task_local! {
    /// Per API request: does it come from outside the administration networks? Then no account counts as admin.
    pub static ADMIN_OFF: bool;
}

pub fn admin_off() -> bool {
    ADMIN_OFF.try_with(|off| *off).unwrap_or(false)
}

/// Transaction on behalf of an account; row-level security then filters the personal data.
pub async fn scoped(pool: &PgPool, account_id: i64) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('bt.account_id', $1, true), set_config('bt.no_admin', $2, true)")
        .bind(account_id.to_string())
        .bind(if admin_off() { "1" } else { "" })
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// Like `scoped`, additionally with the account's own staff (policy `persons_team`). Only for "My team".
pub async fn scoped_team(pool: &PgPool, account_id: i64) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = scoped(pool, account_id).await?;
    sqlx::query("SELECT set_config('bt.team', '1', true)").execute(&mut *tx).await?;
    Ok(tx)
}

/// Like `scoped`, additionally fulfillers see persons with an exit (policy `persons_offboarding`). Only for the exit file.
pub async fn scoped_offboarding(pool: &PgPool, account_id: i64) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = scoped(pool, account_id).await?;
    sqlx::query("SELECT set_config('bt.offboarding', '1', true)").execute(&mut *tx).await?;
    Ok(tx)
}

/// Like `scoped`, additionally with the areas of an additional level. Only for the pages this
/// additional level opens (reports, recertification, data subject access).
pub async fn scoped_duty(
    pool: &PgPool,
    account_id: i64,
    duties: &[model::access::Duty],
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = scoped(pool, account_id).await?;
    let list: Vec<&str> = duties.iter().map(|d| d.slug()).collect();
    sqlx::query("SELECT set_config('bt.duty', $1, true)").bind(list.join(",")).execute(&mut *tx).await?;
    Ok(tx)
}

/// Setting from the `settings` table as a number, otherwise the default.
pub async fn setting(conn: &mut PgConnection, key: &str, default: i64) -> Result<i64, sqlx::Error> {
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = $1").bind(key).fetch_optional(conn).await?;
    Ok(value.and_then(|v| v.parse().ok()).unwrap_or(default))
}

/// Today's date in the configured time zone, for texts like "approved on …".
pub async fn today(conn: &mut PgConnection, timezone: &str) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT to_char(now() AT TIME ZONE $1, 'DD.MM.YYYY')").bind(timezone).fetch_one(conn).await
}

fn add_months(year: i32, month: i32, offset: i32) -> (i32, i32) {
    let index = year * 12 + (month - 1) + offset;
    (index / 12, index % 12 + 1)
}

/// Creates the audit log partitions for this and the next two months, cleans up
/// expired sessions and old failed attempts, and applies time limits and exits.
/// With several instances, only one does the work.
pub async fn maintenance(owner: &PgPool, config: &Config, live: &crate::live::Live) -> Result<(), sqlx::Error> {
    let timezone = config.timezone.as_str();
    let mut tx = owner.begin().await?;
    let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(7274801)").fetch_one(&mut *tx).await?;
    if !locked {
        return Ok(());
    }
    let (year, month): (i32, i32) = sqlx::query_as(
        "SELECT EXTRACT(YEAR FROM now() AT TIME ZONE 'UTC')::int, EXTRACT(MONTH FROM now() AT TIME ZONE 'UTC')::int",
    )
    .fetch_one(&mut *tx)
    .await?;
    for offset in 0..3 {
        let (y, m) = add_months(year, month, offset);
        let (ny, nm) = add_months(year, month, offset + 1);
        sqlx::query(&format!(
            "CREATE TABLE IF NOT EXISTS audit_{y:04}_{m:02} PARTITION OF audit \
             FOR VALUES FROM ('{y:04}-{m:02}-01 00:00:00+00') TO ('{ny:04}-{nm:02}-01 00:00:00+00')"
        ))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM sessions WHERE last_seen_at < now() - interval '1 day'").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM login_failures WHERE at < now() - interval '1 day'").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM oidc_states WHERE created_at < now() - interval '1 hour'").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM webauthn_challenges WHERE created_at < now() - interval '1 hour'")
        .execute(&mut *tx)
        .await?;

    // Time limits and exits: in maintenance mode the owner role sees all persons.
    sqlx::query("SELECT set_config('bt.maintenance', 'on', true), set_config('TimeZone', $1, true)")
        .bind(timezone)
        .execute(&mut *tx)
        .await?;
    let mut entries = crate::rights::run_expiry(&mut tx).await?;
    entries.extend(crate::schedules::start_due(&mut tx, config).await?);
    entries.extend(crate::notify::reminders(&mut tx, config, live).await?);
    entries.extend(crate::retention::run(&mut tx).await?);
    let added = crate::checklists::sync(&mut tx, None).await?;
    if added > 0 {
        entries.push(("checklisten_erzeugt", format!("{added} Punkte für anstehende Ein- und Austritte")));
    }
    entries.extend(crate::offboarding::completion_notices(&mut tx, config).await?);
    sqlx::query("SELECT set_config('bt.maintenance', '', true)").execute(&mut *tx).await?;
    tx.commit().await?;
    for (action, detail) in entries {
        crate::audit::record_with(owner, "System", action, &detail).await?;
    }
    // Delete old audit log months only after the new entries, so that the anchor is correct.
    if let Some(detail) = crate::retention::prune_audit(owner).await? {
        crate::audit::record_with(owner, "System", "protokoll_geloescht", &detail).await?;
    }
    Ok(())
}

pub fn spawn_maintenance(owner: PgPool, st: crate::state::AppState) {
    let jit_owner = owner.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60 * 60)).await;
            match maintenance(&owner, &st.config, &st.live()).await {
                Ok(()) => crate::routes::health::record_run(&owner, "wartung", None).await,
                Err(err) => {
                    tracing::error!("Maintenance failed: {err}");
                    crate::routes::health::record_run(&owner, "wartung", Some(&err.to_string())).await;
                }
            }
            crate::routes::health::warn_admins(&st).await;
        }
    });
    // Privileged rights expire after hours: check every five minutes.
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5 * 60)).await;
            match expire_privileged(&jit_owner).await {
                Ok(()) => crate::routes::health::record_run(&jit_owner, "ablauf", None).await,
                Err(err) => {
                    tracing::error!("Expiry of privileged rights failed: {err}");
                    crate::routes::health::record_run(&jit_owner, "ablauf", Some(&err.to_string())).await;
                }
            }
        }
    });
}

/// Revokes privileged rights whose hours have expired.
pub async fn expire_privileged(owner: &PgPool) -> Result<(), sqlx::Error> {
    let mut tx = owner.begin().await?;
    sqlx::query("SELECT set_config('bt.maintenance', 'on', true)").execute(&mut *tx).await?;
    let entries = crate::rights::expire_hours(&mut tx).await?;
    sqlx::query("SELECT set_config('bt.maintenance', '', true)").execute(&mut *tx).await?;
    tx.commit().await?;
    for (action, detail) in entries {
        crate::audit::record_with(owner, "System", action, &detail).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::add_months;

    #[test]
    fn months_roll_over() {
        assert_eq!(add_months(2026, 11, 0), (2026, 11));
        assert_eq!(add_months(2026, 11, 2), (2027, 1));
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
    }
}

#[cfg(test)]
mod migration_rules {
    /// From migration 0008 on only expand, so that the previous version runs with the newer schema after a
    /// rollback. Removing or renaming (contract) only one release later and only
    /// with the marker `-- contract:` plus a justification on the same line.
    #[test]
    fn migrations_only_expand() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let forbidden = ["DROP TABLE", "DROP COLUMN", "RENAME", "ALTER COLUMN", "DROP VIEW", "DROP TYPE", "TRUNCATE"];
        let mut problems = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let number: u32 = name.split('_').next().unwrap_or("0").parse().unwrap_or(0);
            if number < 8 {
                continue;
            }
            for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                let code = line.split("--").next().unwrap_or("").to_uppercase();
                if forbidden.iter().any(|f| code.contains(f)) && !line.contains("-- contract:") {
                    problems.push(format!("{name}:{}: {}", i + 1, line.trim()));
                }
            }
        }
        assert!(problems.is_empty(), "migrations may only expand:\n{}", problems.join("\n"));
    }
}
