//! Loads from the database what the access rules in `model::access` need.
//! The same rules live in the database as the function `bt_visible_areas()` (row-level security).

use std::collections::HashMap;

use model::access::{AreaGrant, AreaNode, Duty, DutyGrant, Level, effective_duties, effective_levels};
use sqlx::PgPool;

pub async fn levels_for(pool: &PgPool, account_id: i64, is_admin: bool) -> Result<HashMap<i64, Level>, sqlx::Error> {
    let areas: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT id, parent_id FROM areas").fetch_all(pool).await?;
    let nodes: Vec<AreaNode> = areas.into_iter().map(|(id, parent)| AreaNode { id, parent }).collect();
    let grants: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT area_id, level FROM area_grants
         WHERE account_id = $1
            OR group_id IN (SELECT group_id FROM group_members WHERE account_id = $1)",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    let grants: Vec<AreaGrant> =
        grants.into_iter().map(|(area, level)| AreaGrant { area, level: Level::from_i64(level) }).collect();
    Ok(effective_levels(&nodes, &grants, is_admin))
}

/// Additional levels per area, inherited downwards.
pub async fn duties_for(
    pool: &PgPool,
    account_id: i64,
    is_admin: bool,
) -> Result<HashMap<i64, Vec<Duty>>, sqlx::Error> {
    let areas: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT id, parent_id FROM areas").fetch_all(pool).await?;
    let nodes: Vec<AreaNode> = areas.into_iter().map(|(id, parent)| AreaNode { id, parent }).collect();
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT area_id, duty FROM area_duties
         WHERE account_id = $1
            OR group_id IN (SELECT group_id FROM group_members WHERE account_id = $1)",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    let grants: Vec<DutyGrant> =
        rows.into_iter().filter_map(|(area, duty)| Duty::parse(&duty).map(|duty| DutyGrant { area, duty })).collect();
    Ok(effective_duties(&nodes, &grants, is_admin))
}

/// Is the account in a group that fulfils tasks (per target system or per right)?
pub async fn is_fulfiller(pool: &PgPool, account_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM group_members m WHERE m.account_id = $1 AND m.group_id IN (
             SELECT group_id FROM fulfil_routes WHERE group_id IS NOT NULL
             UNION SELECT fulfil_group_id FROM catalog WHERE fulfil_group_id IS NOT NULL))",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await
}

pub async fn mfa_required(pool: &PgPool, account_id: i64) -> Result<bool, sqlx::Error> {
    let flags: Vec<bool> = sqlx::query_scalar(
        "SELECT g.mfa_required FROM groups g JOIN group_members m ON m.group_id = g.id WHERE m.account_id = $1",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    Ok(model::access::mfa_required(&flags))
}

/// Does one of the account's groups require a passkey as second factor?
pub async fn passkey_required(pool: &PgPool, account_id: i64) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM groups g JOIN group_members m ON m.group_id = g.id WHERE m.account_id = $1 AND g.passkey_required)",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await
}

pub async fn group_names(pool: &PgPool, account_id: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT g.name FROM groups g JOIN group_members m ON m.group_id = g.id WHERE m.account_id = $1 ORDER BY g.name",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await
}
