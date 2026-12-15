//! Own account: email and notifications, delegations, reading notifications.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::{
    DelegationInput, DelegationView, DelegationsPage, LanguageInput, MySettings, NamedId, NotificationView,
    NotificationsPage, SessionView, ThemeInput,
};

use super::clean_text;
use crate::auth::Viewer;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, notify, rights};

pub async fn settings(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<MySettings>,
) -> ApiResult<StatusCode> {
    let email = clean_text(&input.email, "Die E-Mail-Adresse", 0, 200)?.to_lowercase();
    if !email.is_empty() && !(email.contains('@') && email.split('@').nth(1).is_some_and(|d| d.contains('.'))) {
        return Err(ApiError::invalid("Die E-Mail-Adresse sieht nicht gültig aus."));
    }
    // The address also decides which Microsoft account gets linked on first login (sso.rs).
    // With a stolen session a foreign Microsoft account could be slipped in this way: new address only freshly confirmed.
    if email != viewer.account.email.to_lowercase() {
        crate::auth::require_recent(&st, &viewer)?;
    }
    sqlx::query("UPDATE accounts SET email = $1, notify_email = $2 WHERE id = $3")
        .bind(&email)
        .bind(input.notify_email)
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    let mail = if email.is_empty() { "ohne E-Mail".into() } else { email };
    let on = if input.notify_email { "Benachrichtigungen per E-Mail an" } else { "Benachrichtigungen per E-Mail aus" };
    audit::record(&st, viewer.name(), "konto_einstellungen", &format!("{mail}, {on}")).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Delegation

pub async fn delegations(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<DelegationsPage>> {
    let rows: Vec<(i64, i64, String, i64, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT d.id, d.account_id, a.display_name, d.delegate_id, b.display_name, to_char(d.starts, 'DD.MM.YYYY'),
                to_char(d.ends, 'DD.MM.YYYY'), d.reason, current_date BETWEEN d.starts AND d.ends
         FROM delegations d JOIN accounts a ON a.id = d.account_id JOIN accounts b ON b.id = d.delegate_id
         WHERE (d.account_id = $1 OR d.delegate_id = $1) AND d.ends >= current_date
         ORDER BY d.starts",
    )
    .bind(viewer.account.id)
    .fetch_all(&st.pool)
    .await?;
    let mut mine = Vec::new();
    let mut to_me = Vec::new();
    for (id, account_id, account_name, _, delegate_name, starts, ends, reason, active) in rows {
        let view = DelegationView { id, account_name, delegate_name, starts, ends, reason, active };
        if account_id == viewer.account.id { mine.push(view) } else { to_me.push(view) }
    }
    let accounts: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, display_name FROM accounts WHERE active AND id <> $1 ORDER BY display_name")
            .bind(viewer.account.id)
            .fetch_all(&st.pool)
            .await?;
    Ok(Json(DelegationsPage {
        mine,
        to_me,
        accounts: accounts.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
    }))
}

pub async fn add_delegation(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<DelegationInput>,
) -> ApiResult<StatusCode> {
    if input.delegate_id == viewer.account.id {
        return Err(ApiError::invalid("Bitte ein anderes Konto als Vertretung wählen."));
    }
    let delegate: Option<String> = sqlx::query_scalar("SELECT display_name FROM accounts WHERE id = $1 AND active")
        .bind(input.delegate_id)
        .fetch_optional(&st.pool)
        .await?;
    let delegate = delegate.ok_or_else(|| ApiError::invalid("Dieses Konto gibt es nicht oder es ist gesperrt."))?;
    let starts =
        rights::parse_date(&input.starts, "Von")?.ok_or_else(|| ApiError::invalid("Bitte den Beginn angeben."))?;
    let ends = rights::parse_date(&input.ends, "Bis")?.ok_or_else(|| ApiError::invalid("Bitte das Ende angeben."))?;
    let reason = clean_text(&input.reason, "Der Anlass", 0, 200)?;
    let (start_ok, end_ok, short): (bool, bool, bool) =
        sqlx::query_as("SELECT $1::date >= current_date, $2::date >= $1::date, $2::date <= $1::date + 92")
            .bind(&starts)
            .bind(&ends)
            .fetch_one(&st.pool)
            .await?;
    if !start_ok || !end_ok {
        return Err(ApiError::invalid("Die Vertretung beginnt frühestens heute und endet nicht vor dem Beginn."));
    }
    if !short {
        return Err(ApiError::invalid("Eine Vertretung dauert höchstens drei Monate."));
    }
    sqlx::query("INSERT INTO delegations (account_id, delegate_id, starts, ends, reason) VALUES ($1, $2, $3::date, $4::date, $5)")
        .bind(viewer.account.id)
        .bind(input.delegate_id)
        .bind(&starts)
        .bind(&ends)
        .bind(&reason)
        .execute(&st.pool)
        .await?;
    let mut conn = st.pool.acquire().await?;
    notify::queue(
        &mut conn,
        &[input.delegate_id],
        &format!("Du vertrittst {} vom {starts} bis {ends}", viewer.name()),
        &format!("In dieser Zeit kannst du Anträge an Stelle von {} freigeben. {reason}", viewer.name()),
        &notify::link(&st.config, "antraege"),
    )
    .await?;
    audit::record(&st, viewer.name(), "vertretung_angelegt", &format!("{delegate} vom {starts} bis {ends} {reason}"))
        .await?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_delegation(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let row: Option<String> = sqlx::query_scalar(
        "SELECT b.display_name FROM delegations d JOIN accounts b ON b.id = d.delegate_id WHERE d.id = $1 AND d.account_id = $2",
    )
    .bind(id)
    .bind(viewer.account.id)
    .fetch_optional(&st.pool)
    .await?;
    let delegate = row.ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM delegations WHERE id = $1").bind(id).execute(&st.pool).await?;
    audit::record(&st, viewer.name(), "vertretung_beendet", &delegate).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Notifications

pub async fn notifications(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<NotificationsPage>> {
    let rows: Vec<(i64, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, subject, body, link, to_char(created_at, 'DD.MM. HH24:MI'), read_at IS NOT NULL
         FROM notifications WHERE account_id = $1 ORDER BY created_at DESC, id DESC LIMIT 50",
    )
    .bind(viewer.account.id)
    .fetch_all(&st.pool)
    .await?;
    let unread: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM notifications WHERE account_id = $1 AND read_at IS NULL")
            .bind(viewer.account.id)
            .fetch_one(&st.pool)
            .await?;
    // Pass on links only as jump targets within the UI.
    let items = rows
        .into_iter()
        .map(|(id, subject, body, link, at, read)| NotificationView {
            id,
            subject,
            body,
            link: link.rsplit_once('#').map(|(_, page)| page.to_string()).unwrap_or_default(),
            at,
            read,
        })
        .collect();
    Ok(Json(NotificationsPage { unread: unread as u32, items }))
}

pub async fn read_notifications(State(st): State<AppState>, viewer: Viewer) -> ApiResult<StatusCode> {
    sqlx::query("UPDATE notifications SET read_at = now() WHERE account_id = $1 AND read_at IS NULL")
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Sessions and appearance

/// Rough description from the user agent, e.g. "Edge on Windows".
pub fn device(agent: &str) -> String {
    if agent.is_empty() {
        return "unbekanntes Gerät".into();
    }
    let browser = if agent.contains("Edg/") {
        "Edge"
    } else if agent.contains("Firefox/") {
        "Firefox"
    } else if agent.contains("Chrome/") || agent.contains("Chromium/") {
        "Chrome"
    } else if agent.contains("Safari/") {
        "Safari"
    } else if agent.starts_with("python") || agent.contains("curl/") {
        "Skript"
    } else {
        "Browser"
    };
    let system = if agent.contains("Windows") {
        " unter Windows"
    } else if agent.contains("iPhone") || agent.contains("iPad") {
        " auf iOS"
    } else if agent.contains("Android") {
        " auf Android"
    } else if agent.contains("Mac OS X") || agent.contains("Macintosh") {
        " unter macOS"
    } else if agent.contains("Linux") {
        " unter Linux"
    } else {
        ""
    };
    format!("{browser}{system}")
}

pub async fn sessions(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<Vec<SessionView>>> {
    let rows: Vec<(i64, String, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, to_char(created_at, 'DD.MM.YYYY HH24:MI'), to_char(last_seen_at, 'DD.MM.YYYY HH24:MI'), ip, user_agent, method,
                token_hash = $2
         FROM sessions WHERE account_id = $1 AND stage = 'full' ORDER BY last_seen_at DESC",
    )
    .bind(viewer.account.id)
    .bind(&viewer.session.token_hash)
    .fetch_all(&st.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, created, last_seen, ip, agent, method, current)| SessionView {
                id,
                created,
                last_seen,
                ip,
                device: device(&agent),
                method,
                current,
            })
            .collect(),
    ))
}

pub async fn end_session(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let ended = sqlx::query("DELETE FROM sessions WHERE id = $1 AND account_id = $2 AND token_hash <> $3")
        .bind(id)
        .bind(viewer.account.id)
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?
        .rows_affected();
    if ended == 0 {
        return Err(ApiError::not_found());
    }
    audit::record(&st, viewer.name(), "sitzung_beendet", "eine andere Sitzung").await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn end_other_sessions(State(st): State<AppState>, viewer: Viewer) -> ApiResult<StatusCode> {
    let ended = sqlx::query("DELETE FROM sessions WHERE account_id = $1 AND token_hash <> $2")
        .bind(viewer.account.id)
        .bind(&viewer.session.token_hash)
        .execute(&st.pool)
        .await?
        .rows_affected();
    audit::record(&st, viewer.name(), "sitzung_beendet", &format!("alle anderen ({ended})")).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn theme(State(st): State<AppState>, viewer: Viewer, Json(input): Json<ThemeInput>) -> ApiResult<StatusCode> {
    if !matches!(input.theme.as_str(), "system" | "light" | "dark") {
        return Err(ApiError::invalid("Unbekannte Darstellung."));
    }
    sqlx::query("UPDATE accounts SET theme = $1 WHERE id = $2")
        .bind(&input.theme)
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// UI language on the account: then applies on every machine.
pub async fn language(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<LanguageInput>,
) -> ApiResult<StatusCode> {
    if !matches!(input.language.as_str(), "de" | "en") {
        return Err(ApiError::invalid("Unbekannte Sprache."));
    }
    sqlx::query("UPDATE accounts SET language = $1 WHERE id = $2")
        .bind(&input.language)
        .bind(viewer.account.id)
        .execute(&st.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn devices_read_like_words() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 Edg/131.0";
        assert_eq!(super::device(edge), "Edge unter Windows");
        assert_eq!(
            super::device("Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0"),
            "Firefox unter Linux"
        );
        assert_eq!(super::device(""), "unbekanntes Gerät");
    }
}
