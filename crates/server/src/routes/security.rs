//! Security settings for administration: networks from which administration is reachable, verification
//! of the audit log chain against an anchor stored elsewhere, and `/.well-known/security.txt`.

use axum::Json;
use axum::extract::State;
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use model::access::Duty;
use model::dto::{AnchorCheckInput, AnchorCheckResult, SecuritySettings, SecuritySettingsInput};

use crate::auth::{self, Admin, Viewer};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{audit, net};

pub async fn settings(
    State(st): State<AppState>,
    parts: Parts,
    Admin(_admin): Admin,
) -> ApiResult<Json<SecuritySettings>> {
    let admin_networks = auth::admin_networks(&st).await?;
    let client_ip = auth::client_ip(&parts).map(|ip| ip.to_string()).unwrap_or_default();
    Ok(Json(SecuritySettings { admin_networks, client_ip }))
}

pub async fn save_settings(
    State(st): State<AppState>,
    parts: Parts,
    Admin(admin): Admin,
    Json(input): Json<SecuritySettingsInput>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let networks = net::parse_list(&input.admin_networks).map_err(ApiError::invalid)?;
    let ip = auth::client_ip(&parts);
    // Whoever saves must still be able to get in afterwards.
    if !net::allowed(&networks, ip) {
        let ip = ip.map(|ip| ip.to_string()).unwrap_or_else(|| "unbekannt".into());
        return Err(ApiError::conflict(format!(
            "Damit würdest du dich aussperren: deine Adresse {ip} liegt in keinem der Netze."
        )));
    }
    sqlx::query("UPDATE settings SET value = $1 WHERE key = 'admin_networks'")
        .bind(networks.join(","))
        .execute(&st.pool)
        .await?;
    let text = if networks.is_empty() { "von überall".to_string() } else { networks.join(" ") };
    audit::record(&st, admin.name(), "verwaltung_netze", &format!("Verwaltung erreichbar: {text}")).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Verify the chain against an anchor kept elsewhere (SIEM, mail): for anyone allowed to read the audit log.
pub async fn check_anchor(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<AnchorCheckInput>,
) -> ApiResult<Json<AnchorCheckResult>> {
    if !viewer.any_duty(Duty::Audit) {
        return Err(ApiError::forbidden("Das Protokoll sehen Administratoren und wer „Protokoll lesen“ hat."));
    }
    let result = audit::verify_anchor(&st, input.id, &input.hash).await?;
    let (ok, message) = match result {
        Ok(last) => (
            true,
            format!("Der Anker passt: Eintrag {} ist unverändert, die Kette stimmt bis Eintrag {last}.", input.id),
        ),
        Err(message) => (false, message),
    };
    audit::record(
        &st,
        viewer.name(),
        "protokoll_anker_geprueft",
        &format!("Eintrag {}: {}", input.id, if ok { "passt" } else { "passt nicht" }),
    )
    .await?;
    Ok(Json(AnchorCheckResult { ok, message }))
}

/// RFC 9116: contact for security reports, only if `PAKT_SECURITY_CONTACT` is set.
pub async fn security_txt(State(st): State<AppState>) -> Response {
    let Some(contact) = st.config.security_contact.clone() else { return StatusCode::NOT_FOUND.into_response() };
    let contact = if contact.contains(':') { contact } else { format!("mailto:{contact}") };
    let expires: String = sqlx::query_scalar(
        "SELECT to_char((now() + interval '180 days') AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .fetch_one(&st.pool)
    .await
    .unwrap_or_default();
    let mut text = format!("Contact: {contact}\nExpires: {expires}\nPreferred-Languages: de, en\n");
    if !st.config.base_url.is_empty() {
        text.push_str(&format!("Canonical: {}/.well-known/security.txt\n", st.config.base_url.trim_end_matches('/')));
    }
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}
