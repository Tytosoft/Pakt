//! Retention periods under GDPR (retention policy: docs/retention.md).
//!
//! - Persons: a configurable period after the exit (default 24 months), name, address,
//!   identifiers and free text are removed. The placeholder retains the
//!   area, department and dates, so that reports and the audit log stay consistent.
//! - Linked accounts are anonymised the same way and stay locked.
//! - Notifications after 12 months.
//! - Audit log: whole months after the period (default 120 months). To keep the hash chain
//!   verifiable, an anchor remembers the last deleted entry; verification starts there.
//!
//! Runs in the hourly maintenance as the owner role.

use sqlx::{PgConnection, PgPool};

use crate::db::setting;

/// Anonymises persons after the period expires. Returns audit log entries without names.
pub async fn run(conn: &mut PgConnection) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let months = setting(&mut *conn, "retention_months", 24).await?.clamp(6, 120) as i32;
    let notifications = setting(&mut *conn, "notification_retention_months", 12).await?.clamp(1, 60) as i32;
    let due: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, to_char(left_at, 'MM/YYYY') FROM persons
         WHERE left_at IS NOT NULL AND anonymized_at IS NULL AND left_at < now() - make_interval(months => $1)
         ORDER BY id",
    )
    .bind(months)
    .fetch_all(&mut *conn)
    .await?;
    let mut entries = Vec::new();
    for (id, left) in due {
        anonymize(&mut *conn, id).await?;
        entries.push((
            "person_anonymisiert",
            format!("Person #{id} (Austritt {left}) nach {months} Monaten anonymisiert"),
        ));
    }
    let removed = sqlx::query("DELETE FROM notifications WHERE created_at < now() - make_interval(months => $1)")
        .bind(notifications)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    if removed > 0 {
        entries.push((
            "benachrichtigungen_geloescht",
            format!("{removed} Benachrichtigungen älter als {notifications} Monate"),
        ));
    }
    Ok(entries)
}

/// Removes personal data of a departed person wherever it is stored.
pub async fn anonymize(conn: &mut PgConnection, id: i64) -> Result<(), sqlx::Error> {
    let placeholder = format!("Gelöschte Person {id}");
    sqlx::query(
        "UPDATE persons SET name = $2, initials = '–', email = '', manager = '', personnel_no = '', cost_center = '',
                location = '', function = '', contract = '', suspend_reason = '', manager_id = NULL, sponsor_id = NULL,
                exit_reason = '', exit_urgent = false, exit_planned_by = NULL, anonymized_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&placeholder)
    .execute(&mut *conn)
    .await?;
    sqlx::query("UPDATE requests SET reason = '(gelöscht)', decision_reason = CASE WHEN decision_reason = '' THEN '' ELSE '(gelöscht)' END WHERE person_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE request_comments SET text = '(gelöscht)' WHERE request_id IN (SELECT id FROM requests WHERE person_id = $1)")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE review_items SET note = '' WHERE person_id = $1").bind(id).execute(&mut *conn).await?;
    sqlx::query("UPDATE tasks SET person_name = $2, person_info = '', note = '', login = '' WHERE person_id = $1")
        .bind(id)
        .bind(&placeholder)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE drifts SET who = $2 WHERE person_id = $1")
        .bind(id)
        .bind(&placeholder)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE checklist_items SET person_name = $2, person_info = '', note = '' WHERE person_id = $1")
        .bind(id)
        .bind(&placeholder)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE asset_issues SET note = '' WHERE person_id = $1").bind(id).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM directory_links WHERE person_id = $1").bind(id).execute(&mut *conn).await?;
    sqlx::query("UPDATE directory_accounts SET person_id = NULL, match = '' WHERE person_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    // Accounts of the person: anonymised, locked, without login methods.
    let accounts: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM accounts WHERE person_id = $1").bind(id).fetch_all(&mut *conn).await?;
    for account in accounts {
        sqlx::query(
            "UPDATE accounts SET username = 'geloescht-' || id, display_name = 'Gelöschtes Konto ' || id, email = '',
                    active = false, person_id = NULL, sso_subject = NULL, totp_secret = NULL, totp_pending = NULL
             WHERE id = $1",
        )
        .bind(account)
        .execute(&mut *conn)
        .await?;
        for table in ["sessions", "passkeys", "recovery_codes", "notifications"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE account_id = $1"))
                .bind(account)
                .execute(&mut *conn)
                .await?;
        }
        sqlx::query("DELETE FROM delegations WHERE account_id = $1 OR delegate_id = $1")
            .bind(account)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Deletes audit log months older than the period and sets the chain anchor.
/// Returns a sentence for the audit log if anything was deleted.
pub async fn prune_audit(owner: &PgPool) -> Result<Option<String>, sqlx::Error> {
    let mut tx = owner.begin().await?;
    let months = setting(&mut tx, "audit_retention_months", 120).await?.clamp(12, 240) as i32;
    // Boundary: start of month (UTC) before which everything is deleted.
    let boundary: (i32, i32) = sqlx::query_as(
        "SELECT EXTRACT(YEAR FROM d)::int, EXTRACT(MONTH FROM d)::int
         FROM (SELECT date_trunc('month', (now() AT TIME ZONE 'UTC') - make_interval(months => $1)) AS d) x",
    )
    .bind(months)
    .fetch_one(&mut *tx)
    .await?;
    let cutoff = format!("{:04}-{:02}-01 00:00:00+00", boundary.0, boundary.1);
    sqlx::query("SELECT pg_advisory_xact_lock(7274802)").execute(&mut *tx).await?;
    let last: Option<(i64, String, i64)> = sqlx::query_as(
        "SELECT id, hash, (SELECT COUNT(*) FROM audit WHERE at < $1::timestamptz) FROM audit WHERE at < $1::timestamptz ORDER BY id DESC LIMIT 1",
    )
    .bind(&cutoff)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((last_id, hash, count)) = last else { return Ok(None) };
    sqlx::query(
        "INSERT INTO audit_anchor (id, last_id, hash) VALUES (1, $1, $2)
         ON CONFLICT (id) DO UPDATE SET last_id = EXCLUDED.last_id, hash = EXCLUDED.hash, at = now()
         WHERE audit_anchor.last_id < EXCLUDED.last_id",
    )
    .bind(last_id)
    .bind(&hash)
    .execute(&mut *tx)
    .await?;
    // Whole monthly partitions before the boundary are dropped, remainders in the default partition are deleted.
    let partitions: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
         WHERE i.inhparent = 'audit'::regclass AND c.relname ~ '^audit_[0-9]{4}_[0-9]{2}$'
           AND to_date(substring(c.relname FROM 7), 'YYYY_MM') + interval '1 month' <= $1::timestamptz",
    )
    .bind(&cutoff)
    .fetch_all(&mut *tx)
    .await?;
    for partition in &partitions {
        // The name is checked by the pattern above.
        sqlx::query(&format!("DROP TABLE {partition}")).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM audit WHERE at < $1::timestamptz").bind(&cutoff).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(format!(
        "{count} Einträge vor {:02}/{:04} nach {months} Monaten gelöscht; Prüfung der Kette beginnt nach Eintrag {last_id}",
        boundary.1, boundary.0
    )))
}
