//! Settings in the app (Administration → Settings): read, save, reset to the
//! environment variables and 'check connection'. Secrets never leave the service again; whoever changes the
//! target (server, address, application) must re-enter the secret so that a
//! stored password cannot be sent to a foreign server. Login with Microsoft
//! only changes with two administrators.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use data_encoding::BASE64;
use model::dto::{SETTINGS, SettingsInput, SettingsPage, SettingsSection, TestResult};
use sqlx::PgConnection;

use super::changes::{self, Target};
use super::clean_text;
use crate::auth::{self, Admin};
use crate::error::{ApiError, ApiResult};
use crate::live::{self, Live, Section};
use crate::state::AppState;
use crate::{audit, notify, ticket};

pub async fn page(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<SettingsPage>> {
    let live = st.live();
    let sections = SETTINGS
        .iter()
        .map(|key| {
            let empty = Section::default();
            let s = live.sections.get(*key).unwrap_or(&empty);
            SettingsSection {
                key: key.to_string(),
                source: if s.source.is_empty() { "none".into() } else { s.source.into() },
                values: s.values.clone(),
                secrets: s.secrets.iter().map(|(k, v)| (k.clone(), !v.is_empty())).collect(),
                updated_by: s.updated_by.clone(),
                updated_at: s.updated_at.clone(),
            }
        })
        .collect();
    Ok(Json(SettingsPage {
        locked: st.config.settings_locked,
        sections,
        test_to: admin.account.email.clone(),
        redirect_uri: super::sso::redirect_uri(&st),
    }))
}

// ---------------------------------------------------------------- Validating input

/// https, or http only to addresses on the own network (localhost, names without a dot as in Docker networks).
fn check_url(value: &str, label: &str) -> ApiResult<String> {
    let value = value.trim().trim_end_matches('/').to_string();
    let url = reqwest::Url::parse(&value)
        .map_err(|_| ApiError::invalid(format!("{label}: bitte eine vollständige Adresse mit https:// angeben.")))?;
    let host = url.host_str().unwrap_or("");
    let internal = host == "localhost" || host.starts_with("127.") || !host.contains('.');
    match url.scheme() {
        "https" => Ok(value),
        "http" if internal => Ok(value),
        _ => Err(ApiError::invalid(format!("{label} muss mit https:// beginnen."))),
    }
}

/// Tenant as GUID or domain is enough; the issuer is derived from it.
fn issuer(value: &str) -> ApiResult<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ApiError::invalid("Bitte die Mandanten-ID (Tenant) oder den Aussteller angeben."));
    }
    if !value.contains("://") {
        if !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
            return Err(ApiError::invalid("Die Mandanten-ID ist eine GUID oder eine Domäne."));
        }
        return Ok(format!("https://login.microsoftonline.com/{value}/v2.0"));
    }
    check_url(value, "Der Aussteller")
}

/// Which values determine the target: if they change, the secret must be re-entered.
fn target_keys(section: &str) -> &'static [&'static str] {
    match section {
        "mail" => &["host"],
        "ticket" => &["url"],
        "microsoft" => &["issuer", "client_id"],
        _ => &[],
    }
}

fn secret_keys(section: &str) -> &'static [&'static str] {
    match section {
        "mail" => &["password"],
        "teams" => &["webhook"],
        "ticket" => &["token"],
        "microsoft" => &["client_secret"],
        _ => &[],
    }
}

/// Validated values including secrets; empty secrets come from the previous state.
fn clean(key: &str, input: &SettingsInput, current: &Section) -> ApiResult<Section> {
    let raw = |k: &str| input.values.get(k).map(String::as_str).unwrap_or("").trim();
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    let mut set = |k: &str, v: String| {
        values.insert(k.to_string(), v);
    };
    match key {
        "mail" => {
            let host = clean_text(raw("host"), "Der Mailserver", 1, 200)?;
            if !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
                return Err(ApiError::invalid(
                    "Der Mailserver ist ein Name oder eine Adresse ohne Schema, z. B. mail.example.com.",
                ));
            }
            set("host", host);
            let port = raw("port");
            if !port.is_empty() && !port.parse::<u16>().is_ok_and(|p| p > 0) {
                return Err(ApiError::invalid("Der Port liegt zwischen 1 und 65535."));
            }
            set("port", port.into());
            let security = match raw("security") {
                "tls" => "tls",
                "none" => "none",
                _ => "starttls",
            };
            set("security", security.into());
            set("user", clean_text(raw("user"), "Der Benutzername", 0, 200)?);
            let from = clean_text(raw("from"), "Der Absender", 3, 200)?;
            from.parse::<lettre::message::Mailbox>()
                .map_err(|_| ApiError::invalid("Der Absender ist keine gültige E-Mail-Adresse."))?;
            set("from", from);
        }
        "teams" => {}
        "ticket" => {
            let kind =
                live::parse_kind(raw("kind")).ok_or_else(|| ApiError::invalid("Bitte das Ticketsystem wählen."))?;
            set("kind", live::kind_slug(kind).into());
            set("url", check_url(raw("url"), "Die Adresse des Ticketsystems")?);
            set("user", clean_text(raw("user"), "Der Benutzername", 0, 200)?);
            set("queue", clean_text(raw("queue"), "Projekt, Gruppe oder Queue", 1, 120)?);
            let table = raw("table");
            if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(ApiError::invalid("Die Tabelle enthält nur Buchstaben, Ziffern und _."));
            }
            set("table", table.into());
        }
        "microsoft" => {
            set("issuer", issuer(raw("issuer"))?);
            set("client_id", clean_text(raw("client_id"), "Die Anwendungs-ID", 3, 200)?);
            set("trust_mfa", if raw("trust_mfa") == "1" { "1" } else { "0" }.into());
            set("link_email", if raw("link_email") == "0" { "0" } else { "1" }.into());
        }
        "fristen" => {
            let number = |k: &str, label: &str, min: i32, max: i32| -> ApiResult<i32> {
                raw(k)
                    .parse::<i32>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| ApiError::invalid(format!("{label} liegt zwischen {min} und {max} Tagen.")))
            };
            let remind = number("remind_days", "Die Erinnerung", 1, 90)?;
            let escalate = number("escalate_days", "Die Eskalation", 1, 90)?;
            if escalate <= remind {
                return Err(ApiError::invalid("Eskaliert wird nach der Erinnerung: bitte mehr Tage angeben."));
            }
            set("remind_days", remind.to_string());
            set("escalate_days", escalate.to_string());
            set("unused_days", number("unused_days", "Ungenutzt ab", 14, 730)?.to_string());
        }
        _ => return Err(ApiError::not_found()),
    }

    let moved = target_keys(key).iter().any(|k| current.value(k) != values.get(*k).map(String::as_str).unwrap_or(""));
    let mut secrets: BTreeMap<String, String> = BTreeMap::new();
    for secret in secret_keys(key) {
        let new = input.secrets.get(*secret).map(|v| v.trim().to_string()).unwrap_or_default();
        if new.chars().count() > 2000 || new.chars().any(char::is_control) {
            return Err(ApiError::invalid("Das Geheimnis ist zu lang oder enthält Steuerzeichen."));
        }
        if !new.is_empty() {
            secrets.insert(secret.to_string(), new);
        } else if !current.secret(secret).is_empty() {
            if moved {
                return Err(ApiError::invalid(
                    "Das Ziel hat sich geändert: bitte Passwort bzw. Schlüssel neu eingeben.",
                ));
            }
            secrets.insert(secret.to_string(), current.secret(secret).to_string());
        }
    }
    // What does not work without a secret.
    match key {
        "teams" => {
            let webhook = secrets.get("webhook").map(String::as_str).unwrap_or("");
            check_url(webhook, "Der Webhook")?;
        }
        "ticket" if !secrets.contains_key("token") => {
            return Err(ApiError::invalid("Bitte das Token (bzw. Passwort) angeben."));
        }
        "microsoft" if !secrets.contains_key("client_secret") => {
            return Err(ApiError::invalid("Bitte den geheimen Clientschlüssel angeben."));
        }
        "mail" if values.get("user").is_some_and(|u| u.is_empty()) => {
            secrets.remove("password");
        }
        _ => {}
    }
    Ok(Section { values, secrets, source: "db", ..Default::default() })
}

fn current(st: &AppState, key: &str) -> ApiResult<Section> {
    if !SETTINGS.contains(&key) {
        return Err(ApiError::not_found());
    }
    Ok(st.live().sections.get(key).cloned().unwrap_or_default())
}

fn unlocked(st: &AppState) -> ApiResult<()> {
    if st.config.settings_locked {
        return Err(ApiError::forbidden(
            "Die Einstellungen sind gesperrt (PAKT_SETTINGS_LOCKED) und kommen nur aus der Umgebung.",
        ));
    }
    Ok(())
}

/// For humans and the log, never with secrets.
fn summary(key: &str, s: &Section) -> String {
    match key {
        "mail" => format!(
            "Mailserver {}:{} ({}), Absender {}",
            s.value("host"),
            s.value("port"),
            s.value("security"),
            s.value("from")
        ),
        "teams" => "Teams-Kanal (Webhook)".into(),
        "ticket" => format!("Ticketsystem {} {}, {}", s.value("kind"), s.value("url"), s.value("queue")),
        "microsoft" => format!(
            "Anmeldung mit Microsoft: {} · Anwendung {} · MFA von Entra {} · Verknüpfen über E-Mail {}",
            s.value("issuer"),
            s.value("client_id"),
            if s.value("trust_mfa") == "1" { "gilt immer" } else { "nur bestätigt" },
            if s.value("link_email") == "0" { "aus" } else { "an" }
        ),
        "fristen" => format!(
            "Erinnerung nach {}, Eskalation nach {} Tagen, ungenutzt ab {} Tagen",
            s.value("remind_days"),
            s.value("escalate_days"),
            s.value("unused_days")
        ),
        _ => key.to_string(),
    }
}

// ---------------------------------------------------------------- Save changes

fn sealed(st: &AppState, key: &str, s: &Section) -> Option<Vec<u8>> {
    (!s.secrets.is_empty())
        .then(|| st.keys.encrypt(&live::aad(key), &serde_json::to_vec(&s.secrets).unwrap_or_default()))
}

/// Writes a section; `values` missing = back to the environment variables.
pub async fn store(
    conn: &mut PgConnection,
    key: &str,
    values: Option<&serde_json::Value>,
    secrets: Option<Vec<u8>>,
    by: &str,
) -> Result<(), sqlx::Error> {
    match values {
        None => {
            sqlx::query("DELETE FROM config_sections WHERE section = $1").bind(key).execute(&mut *conn).await?;
        }
        Some(values) => {
            sqlx::query(
                "INSERT INTO config_sections (section, data, secrets, updated_by) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (section) DO UPDATE SET data = EXCLUDED.data, secrets = EXCLUDED.secrets, updated_by = EXCLUDED.updated_by, updated_at = now()",
            )
            .bind(key)
            .bind(values)
            .bind(secrets)
            .bind(by)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// From a confirmed change (four-eyes principle): the content is stored encrypted in `payload`.
pub async fn apply_sso(conn: &mut PgConnection, payload: &serde_json::Value) -> ApiResult<()> {
    let by = payload.get("by").and_then(|v| v.as_str()).unwrap_or("");
    let values = payload.get("values").filter(|v| v.is_object());
    let secrets = payload.get("secrets").and_then(|v| v.as_str()).and_then(|s| BASE64.decode(s.as_bytes()).ok());
    store(conn, "microsoft", values, secrets, by).await?;
    Ok(())
}

pub async fn save(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(key): Path<String>,
    Json(input): Json<SettingsInput>,
) -> ApiResult<Response> {
    auth::require_recent(&st, &admin)?;
    unlocked(&st)?;
    let before = current(&st, &key)?;
    let section = clean(&key, &input, &before)?;
    let secrets = sealed(&st, &key, &section);
    let mut values = section.values.clone();
    let unused = values.remove("unused_days");
    let values = serde_json::to_value(&values).map_err(|_| ApiError::internal())?;
    if key == "microsoft" {
        let payload =
            serde_json::json!({ "values": values, "secrets": secrets.map(|s| BASE64.encode(&s)), "by": admin.name() });
        let outcome =
            changes::propose(&st, &admin, "sso", Target::default(), payload, &summary(&key, &section)).await?;
        return Ok(changes::reply(Some(outcome)));
    }
    let mut tx = st.pool.begin().await?;
    store(&mut tx, &key, Some(&values), secrets, admin.name()).await?;
    if let Some(days) = unused {
        sqlx::query("UPDATE settings SET value = $1 WHERE key = 'unused_days'").bind(days).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    st.reload_live().await;
    audit::record(&st, admin.name(), "einstellung_geaendert", &summary(&key, &section)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Back to the environment variables (or off).
pub async fn reset(State(st): State<AppState>, Admin(admin): Admin, Path(key): Path<String>) -> ApiResult<Response> {
    auth::require_recent(&st, &admin)?;
    unlocked(&st)?;
    let before = current(&st, &key)?;
    if before.source != "db" {
        return Err(ApiError::conflict("Dieser Abschnitt ist nicht im Programm gespeichert."));
    }
    let text = format!("{}: zurück auf die Umgebungsvariablen", summary(&key, &before));
    if key == "microsoft" {
        let payload = serde_json::json!({ "by": admin.name() });
        let outcome = changes::propose(&st, &admin, "sso", Target::default(), payload, &text).await?;
        return Ok(changes::reply(Some(outcome)));
    }
    let mut tx = st.pool.begin().await?;
    store(&mut tx, &key, None, None, admin.name()).await?;
    tx.commit().await?;
    st.reload_live().await;
    audit::record(&st, admin.name(), "einstellung_zurueckgesetzt", &text).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---------------------------------------------------------------- Check connection

pub async fn test(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(key): Path<String>,
    Json(input): Json<SettingsInput>,
) -> ApiResult<Json<TestResult>> {
    auth::require_recent(&st, &admin)?;
    let before = current(&st, &key)?;
    // Locked settings can also be checked, then with the current state.
    let section = if st.config.settings_locked { before } else { clean(&key, &input, &before)? };
    let mut sections = st.live().sections.clone();
    sections.insert(key.clone(), section.clone());
    let candidate = live::build(sections);
    let result = run_test(&st, &key, &candidate, input.to.trim()).await;
    let (ok, message) = match result {
        Ok(message) => (true, message),
        Err(message) => (false, message),
    };
    audit::record(
        &st,
        admin.name(),
        "einstellung_geprueft",
        &format!("{}: {}", summary(&key, &section), if ok { "erreichbar" } else { "fehlgeschlagen" }),
    )
    .await?;
    Ok(Json(TestResult { ok, message }))
}

/// Checks a connection. Error messages contain no secrets.
pub async fn run_test(st: &AppState, key: &str, live: &Live, to: &str) -> Result<String, String> {
    match key {
        "mail" => {
            if to.is_empty() {
                return notify::check_mail(live)
                    .await
                    .map(|()| "Der Mailserver nimmt die Verbindung an (keine Testmail verschickt).".to_string());
            }
            notify::send_plain(live, to, "Testmail", "Diese Testmail bestätigt, dass Pakt E-Mails verschicken kann.")
                .await?;
            Ok(format!("Testmail an {to} verschickt."))
        }
        "teams" => {
            let webhook = live.teams_webhook.as_deref().ok_or("kein Webhook hinterlegt")?;
            notify::test_teams(&st.http, webhook).await?;
            Ok("Nachricht im Kanal veröffentlicht.".into())
        }
        "ticket" => {
            let config = live.ticket.as_ref().ok_or("das Ticketsystem ist nicht vollständig eingerichtet")?;
            ticket::check(&st.http, config).await
        }
        "microsoft" => {
            let config = live.oidc.as_ref().ok_or("die Anmeldung mit Microsoft ist nicht vollständig eingerichtet")?;
            crate::oidc::check(&st.http, config).await
        }
        "fristen" => Ok("Die Werte sind gültig.".into()),
        _ => Err("unbekannter Abschnitt".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(values: &[(&str, &str)], secrets: &[(&str, &str)]) -> SettingsInput {
        SettingsInput {
            values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            secrets: secrets.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            to: String::new(),
        }
    }

    #[test]
    fn moved_target_needs_the_secret_again() {
        let before = clean(
            "mail",
            &input(
                &[("host", "mail.example.com"), ("user", "pakt"), ("from", "pakt@example.com")],
                &[("password", "geheim")],
            ),
            &Section::default(),
        )
        .unwrap();
        // Same server, empty password: stays.
        let same = clean(
            "mail",
            &input(
                &[("host", "mail.example.com"), ("port", "25"), ("user", "pakt"), ("from", "pakt@example.com")],
                &[],
            ),
            &before,
        )
        .unwrap();
        assert_eq!(same.secret("password"), "geheim");
        // Different server: new password.
        assert!(
            clean(
                "mail",
                &input(&[("host", "boese.example.net"), ("user", "pakt"), ("from", "pakt@example.com")], &[]),
                &before
            )
            .is_err()
        );
    }

    #[test]
    fn addresses() {
        assert!(check_url("https://jira.example.com/", "x").is_ok_and(|u| u == "https://jira.example.com"));
        assert!(check_url("http://bt-test-tickets:8080", "x").is_ok());
        assert!(check_url("http://jira.example.com", "x").is_err());
        assert!(check_url("ftp://x", "x").is_err());
        assert_eq!(
            issuer("contoso.onmicrosoft.com").unwrap(),
            "https://login.microsoftonline.com/contoso.onmicrosoft.com/v2.0"
        );
        assert!(issuer("a b").is_err());
    }

    #[test]
    fn deadlines_in_order() {
        assert!(
            clean(
                "fristen",
                &input(&[("remind_days", "5"), ("escalate_days", "5"), ("unused_days", "90")], &[]),
                &Section::default()
            )
            .is_err()
        );
        assert!(
            clean(
                "fristen",
                &input(&[("remind_days", "3"), ("escalate_days", "7"), ("unused_days", "90")], &[]),
                &Section::default()
            )
            .is_ok()
        );
    }
}
