//! API keys for other systems (Administration → Integrations). A key belongs to an account and acts
//! with its levels, read-only or read-write, optionally with an expiry. It is shown once on creation;
//! only its hash is stored. Revoking takes effect immediately.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::{ApiTokenCreated, ApiTokenInput, ApiTokenView};

use super::clean_text;
use crate::audit;
use crate::auth::{self, API_TOKEN_PREFIX, Admin};
use crate::crypto::{random_token, sha256_hex};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

type TokenRow = (i64, i64, String, String, String, String, String, String, String, bool, bool, Vec<String>);

const TOKEN_SELECT: &str =
    "SELECT t.id, t.account_id, a.display_name, t.name, t.scope, to_char(t.created_at, 'DD.MM.YYYY'), t.created_by,
        COALESCE(to_char(t.expires_at, 'DD.MM.YYYY'), ''), COALESCE(to_char(t.last_used_at, 'DD.MM.YYYY HH24:MI'), ''),
        t.revoked_at IS NOT NULL, t.expires_at IS NOT NULL AND t.expires_at < now(), t.networks
    FROM api_tokens t JOIN accounts a ON a.id = t.account_id";

fn view(row: TokenRow) -> ApiTokenView {
    let (
        id,
        account_id,
        account_name,
        name,
        scope,
        created,
        created_by,
        expires,
        last_used,
        revoked,
        expired,
        networks,
    ) = row;
    ApiTokenView {
        id,
        account_id,
        account_name,
        name,
        scope,
        created,
        created_by,
        expires,
        last_used,
        revoked,
        expired,
        networks,
    }
}

pub async fn list(State(st): State<AppState>, Admin(_admin): Admin) -> ApiResult<Json<Vec<ApiTokenView>>> {
    let rows: Vec<TokenRow> =
        sqlx::query_as(&format!("{TOKEN_SELECT} ORDER BY t.revoked_at IS NOT NULL, t.created_at DESC"))
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(rows.into_iter().map(view).collect()))
}

pub async fn create(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<ApiTokenInput>,
) -> ApiResult<(StatusCode, Json<ApiTokenCreated>)> {
    auth::require_recent(&st, &admin)?;
    let name = clean_text(&input.name, "Der Name", 2, 80)?;
    let networks = crate::net::parse_list(&input.networks).map_err(ApiError::invalid)?;
    if !matches!(input.scope.as_str(), "read" | "write") {
        return Err(ApiError::invalid("Umfang: nur lesen oder lesen und schreiben."));
    }
    if let Some(days) = input.days
        && !(1..=730).contains(&days)
    {
        return Err(ApiError::invalid("Gültigkeit: 1 bis 730 Tage oder unbegrenzt."));
    }
    let account: Option<(bool, bool)> = sqlx::query_as("SELECT active, is_admin FROM accounts WHERE id = $1")
        .bind(input.account_id)
        .fetch_optional(&st.pool)
        .await?;
    match account {
        None => return Err(ApiError::invalid("Das Konto gibt es nicht.")),
        Some((false, _)) => return Err(ApiError::conflict("Das Konto ist gesperrt.")),
        Some((true, true)) if input.scope == "write" => {
            return Err(ApiError::invalid(
                "Der Schlüssel eines Administratorkontos darf nur lesen. Lege für schreibende Anbindungen ein eigenes Konto mit den nötigen Stufen an.",
            ));
        }
        Some(_) => {}
    }
    let token = format!("{API_TOKEN_PREFIX}{}", random_token());
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO api_tokens (account_id, name, token_hash, scope, created_by, expires_at, networks)
         VALUES ($1, $2, $3, $4, $5, CASE WHEN $6::int IS NULL THEN NULL ELSE now() + make_interval(days => $6::int) END, $7) RETURNING id",
    )
    .bind(input.account_id)
    .bind(&name)
    .bind(sha256_hex(token.as_bytes()))
    .bind(&input.scope)
    .bind(admin.name())
    .bind(input.days.map(|d| d as i32))
    .bind(&networks)
    .fetch_one(&st.pool)
    .await?;
    let row: TokenRow = sqlx::query_as(&format!("{TOKEN_SELECT} WHERE t.id = $1")).bind(id).fetch_one(&st.pool).await?;
    let view = view(row);
    let scope = if input.scope == "write" { "lesen und schreiben" } else { "nur lesen" };
    let until = if view.expires.is_empty() { "unbefristet".to_string() } else { format!("bis {}", view.expires) };
    let nets = if networks.is_empty() { String::new() } else { format!(", nur aus {}", networks.join(" ")) };
    audit::record(
        &st,
        admin.name(),
        "api_schluessel_angelegt",
        &format!("„{name}“ für {} ({scope}, {until}{nets})", view.account_name),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(ApiTokenCreated { token, view })))
}

pub async fn revoke(State(st): State<AppState>, Admin(admin): Admin, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let row: Option<(String, String)> = sqlx::query_as(
        "UPDATE api_tokens t SET revoked_at = now() FROM accounts a
         WHERE t.id = $1 AND a.id = t.account_id AND t.revoked_at IS NULL RETURNING t.name, a.display_name",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    let (name, account) = row.ok_or_else(ApiError::not_found)?;
    audit::record(&st, admin.name(), "api_schluessel_widerrufen", &format!("„{name}“ für {account}")).await?;
    Ok(StatusCode::NO_CONTENT)
}
