//! Audit log: append-only, every entry carries the hash of its predecessor. The runtime role
//! may neither update nor delete in the database; anyone doing so by other means breaks the chain.

use crate::crypto::sha256_hex;
use crate::state::AppState;

const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Keeps the chain linear, even across multiple instances.
const CHAIN_LOCK: i64 = 7274802;

fn entry_hash(prev: &str, at_micros: i64, actor: &str, action: &str, detail: &str) -> String {
    // Lengths prefixed so that fields cannot be shifted.
    let material =
        format!("{prev}|{at_micros}|{}:{actor}|{}:{action}|{}:{detail}", actor.len(), action.len(), detail.len());
    sha256_hex(material.as_bytes())
}

pub async fn record(st: &AppState, actor: &str, action: &str, detail: &str) -> Result<(), sqlx::Error> {
    record_with(&st.pool, actor, action, detail).await
}

/// Like `record`, with any connection (maintenance uses the owner role).
pub async fn record_with(pool: &sqlx::PgPool, actor: &str, action: &str, detail: &str) -> Result<(), sqlx::Error> {
    // Truncate very long texts so the log stays readable.
    let detail: String = if detail.chars().count() > 2000 {
        detail.chars().take(1999).chain(std::iter::once('…')).collect()
    } else {
        detail.to_string()
    };
    let detail = detail.as_str();
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)").bind(CHAIN_LOCK).execute(&mut *tx).await?;
    let prev: Option<String> =
        sqlx::query_scalar("SELECT hash FROM audit ORDER BY id DESC LIMIT 1").fetch_optional(&mut *tx).await?;
    let prev = prev.unwrap_or_else(|| GENESIS.to_string());
    let at: i64 = sqlx::query_scalar("SELECT (EXTRACT(EPOCH FROM clock_timestamp()) * 1000000)::bigint")
        .fetch_one(&mut *tx)
        .await?;
    let hash = entry_hash(&prev, at, actor, action, detail);
    sqlx::query(
        "INSERT INTO audit (at, actor, action, detail, prev_hash, hash)
         VALUES (TIMESTAMPTZ 'epoch' + $1 * INTERVAL '1 microsecond', $2, $3, $4, $5, $6)",
    )
    .bind(at)
    .bind(actor)
    .bind(action)
    .bind(detail)
    .bind(&prev)
    .bind(&hash)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

/// Anchor after deleted log months: (last deleted number, its hash, timestamp).
pub async fn anchor(st: &AppState) -> Result<Option<(i64, String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT last_id, hash, to_char(at, 'DD.MM.YYYY') FROM audit_anchor WHERE id = 1")
        .fetch_optional(&st.pool)
        .await
}

/// Checks the whole chain, from the anchor onwards after deleted months.
pub async fn chain_ok(st: &AppState) -> Result<bool, sqlx::Error> {
    let anchor = anchor(st).await?;
    let rows: Vec<(i64, String, String, String, String, String)> = sqlx::query_as(
        "SELECT (EXTRACT(EPOCH FROM at) * 1000000)::bigint, actor, action, detail, prev_hash, hash FROM audit
         WHERE id > $1 ORDER BY id",
    )
    .bind(anchor.as_ref().map(|a| a.0).unwrap_or(0))
    .fetch_all(&st.pool)
    .await?;
    let mut prev = anchor.map(|a| a.1).unwrap_or_else(|| GENESIS.to_string());
    for (at, actor, action, detail, stored_prev, hash) in rows {
        if stored_prev != prev || entry_hash(&prev, at, &actor, &action, &detail) != hash {
            return Ok(false);
        }
        prev = hash;
    }
    Ok(true)
}

/// Last entry of the chain: (number, hash, timestamp). Stored externally as an anchor every day.
pub async fn head(pool: &sqlx::PgPool) -> Result<Option<(i64, String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT id, hash, to_char(at, 'YYYY-MM-DD\"T\"HH24:MI:SSOF') FROM audit ORDER BY id DESC LIMIT 1")
        .fetch_optional(pool)
        .await
}

/// Checks the chain against an externally stored anchor (number and hash): the entry must still
/// carry exactly this hash, and the chain must be intact from it to the end. Anyone who
/// rewrites entries and recomputes all following hashes is caught here, because the old hash no longer matches.
pub async fn verify_anchor(st: &AppState, id: i64, hash: &str) -> Result<Result<i64, String>, sqlx::Error> {
    let hash = hash.trim().to_lowercase();
    if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(Err("Der Hash hat 64 Zeichen (0–9, a–f).".into()));
    }
    let stored: Option<String> =
        sqlx::query_scalar("SELECT hash FROM audit WHERE id = $1").bind(id).fetch_optional(&st.pool).await?;
    let Some(stored) = stored else {
        if let Some((last_id, _, at)) = anchor(st).await?
            && id <= last_id
        {
            return Ok(Err(format!(
                "Eintrag {id} ist nach dem Löschkonzept gelöscht (bis Eintrag {last_id}, Stand {at}). Bitte einen neueren Anker nehmen."
            )));
        }
        return Ok(Err(format!(
            "Eintrag {id} fehlt im Protokoll. Die Kette wurde gekürzt oder der Anker stammt aus einer anderen Installation."
        )));
    };
    if stored != hash {
        return Ok(Err(format!(
            "Eintrag {id} trägt einen anderen Hash als im Anker. Das Protokoll wurde bis dahin verändert."
        )));
    }
    let rows: Vec<(i64, i64, String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, (EXTRACT(EPOCH FROM at) * 1000000)::bigint, actor, action, detail, prev_hash, hash FROM audit WHERE id > $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(&st.pool)
    .await?;
    let mut prev = hash;
    let mut last = id;
    for (row_id, at, actor, action, detail, stored_prev, row_hash) in rows {
        if stored_prev != prev || entry_hash(&prev, at, &actor, &action, &detail) != row_hash {
            return Ok(Err(format!("Die Kette bricht nach dem Anker bei Eintrag {row_id}.")));
        }
        prev = row_hash;
        last = row_id;
    }
    Ok(Ok(last))
}
