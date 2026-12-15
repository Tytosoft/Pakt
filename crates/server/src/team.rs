//! "My team": managers see their staff (field "manager" on the person).
//! An account is a **pure manager** if that is the only way it sees anything: no area level, no
//! additional level, not a fulfiller, not an admin. For such accounts an allowlist applies: the server
//! only answers the account's own endpoints and `/api/team/…`, everything else with 403.

use std::collections::HashMap;

use model::access::{Duty, Level};
use sqlx::PgPool;

use crate::auth::AccountRow;

/// What a pure manager may call (path without `/api`, including everything below it).
const TEAM_ALLOWED: [&str; 8] = ["/session", "/logout", "/me", "/passkeys", "/notifications", "/team", "/mfa", "/sso"];

/// Is the path on the allowlist? Never for paths with `.`/`..` as a segment.
pub fn allowed(path: &str) -> bool {
    if path.split('/').any(|segment| segment == "." || segment == "..") {
        return false;
    }
    TEAM_ALLOWED
        .iter()
        .any(|prefix| path == *prefix || path.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')))
}

/// Number of persons whose manager the account is (via the policy `persons_team`): not departed or
/// departed at most 30 days ago, as long as "My team" shows them.
pub async fn team_size(pool: &PgPool, account_id: i64) -> Result<i64, sqlx::Error> {
    let mut tx = crate::db::scoped_team(pool, account_id).await?;
    let count = sqlx::query_scalar(
        "SELECT COUNT(*) FROM persons WHERE manager_id = bt_my_person() AND anonymized_at IS NULL
           AND (left_at IS NULL OR left_at > now() - interval '30 days')",
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(count)
}

/// Pure manager: has a team and no other rights in Pakt.
pub async fn team_only(
    pool: &PgPool,
    account: &AccountRow,
    levels: &HashMap<i64, Level>,
    duties: &HashMap<i64, Vec<Duty>>,
) -> Result<bool, sqlx::Error> {
    if account.is_admin
        || account.person_id.is_none()
        || levels.values().any(|level| *level != Level::None)
        || duties.values().any(|list| !list.is_empty())
    {
        return Ok(false);
    }
    if team_size(pool, account.id).await? == 0 {
        return Ok(false);
    }
    Ok(!crate::access::is_fulfiller(pool, account.id).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist() {
        for ok in [
            "/session",
            "/logout",
            "/me",
            "/me/password",
            "/me/reauth",
            "/passkeys",
            "/passkeys/3",
            "/notifications",
            "/notifications/read",
            "/team",
            "/team/persons/4",
            "/mfa/setup/start",
            "/sso/link",
        ] {
            assert!(allowed(ok), "{ok}");
        }
        for no in [
            "/persons",
            "/requests",
            "/teams",
            "/teamx/1",
            "/team/../persons",
            "/me/../persons",
            "/admin/settings",
            "/overview",
            "/my/work",
            "/tasks",
            "/catalog",
            "/audit",
        ] {
            assert!(!allowed(no), "{no}");
        }
    }
}
