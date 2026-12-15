//! Settings that can be changed at runtime: mail server, Teams channel, ticket system,
//! sign-in with Microsoft and periods. Maintained under Administration → Settings (table
//! `config_sections`); anything not stored there comes from the environment variables. Secrets
//! are stored encrypted in the database, the key only in the data directory.
//!
//! All instances re-read every 30 seconds, the saving one immediately.

use std::collections::BTreeMap;

use sqlx::PgPool;

use crate::config::{Config, OidcConfig, TicketConfig, TicketKind};
use crate::crypto::Keys;

/// Values and secrets of a section.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub values: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
    /// none, env or db
    pub source: &'static str,
    pub updated_by: String,
    pub updated_at: String,
}

impl Section {
    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map(String::as_str).unwrap_or("")
    }

    pub fn secret(&self, key: &str) -> &str {
        self.secrets.get(key).map(String::as_str).unwrap_or("")
    }
}

/// Effective settings.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub smtp_url: Option<String>,
    pub mail_from: String,
    pub teams_webhook: Option<String>,
    pub remind_days: i32,
    pub escalate_days: i32,
    pub oidc: Option<OidcConfig>,
    pub ticket: Option<TicketConfig>,
    pub sections: BTreeMap<String, Section>,
}

pub fn aad(section: &str) -> String {
    format!("config:{section}")
}

pub fn kind_slug(kind: TicketKind) -> &'static str {
    match kind {
        TicketKind::Jira => "jira",
        TicketKind::Zammad => "zammad",
        TicketKind::ServiceNow => "servicenow",
        TicketKind::Otrs => "otrs",
    }
}

pub fn parse_kind(value: &str) -> Option<TicketKind> {
    match value {
        "jira" => Some(TicketKind::Jira),
        "zammad" => Some(TicketKind::Zammad),
        "servicenow" => Some(TicketKind::ServiceNow),
        "otrs" | "znuny" => Some(TicketKind::Otrs),
        _ => None,
    }
}

/// Percent-encoding for user name and password in the SMTP URL.
pub fn percent(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn unpercent(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = value.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// URL for sending mail from the individual fields.
pub fn smtp_url(section: &Section) -> Option<String> {
    let host = section.value("host");
    if host.is_empty() {
        return None;
    }
    let (user, password) = (section.value("user"), section.secret("password"));
    let login = if user.is_empty() { String::new() } else { format!("{}:{}@", percent(user), percent(password)) };
    let port = section.value("port");
    Some(match section.value("security") {
        "tls" => format!("smtps://{login}{host}:{}", if port.is_empty() { "465" } else { port }),
        "none" => format!("smtp://{login}{host}:{}", if port.is_empty() { "25" } else { port }),
        _ => format!("smtp://{login}{host}:{}?tls=required", if port.is_empty() { "587" } else { port }),
    })
}

fn section(source: &'static str, values: &[(&str, String)], secrets: &[(&str, String)]) -> Section {
    Section {
        values: values.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        secrets: secrets.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), v.clone())).collect(),
        source,
        ..Default::default()
    }
}

/// Sections from the environment variables.
fn from_env(config: &Config) -> BTreeMap<String, Section> {
    let mut out = BTreeMap::new();
    let mail = match config.smtp_url.as_deref().and_then(|url| reqwest::Url::parse(url).ok()) {
        None => section("none", &[("from", config.mail_from.clone())], &[]),
        Some(url) => {
            let security = match url.scheme() {
                "smtps" => "tls",
                _ if url.query().is_some_and(|q| q.contains("tls=")) => "starttls",
                _ => "none",
            };
            section(
                "env",
                &[
                    ("host", url.host_str().unwrap_or("").to_string()),
                    ("port", url.port().map(|p| p.to_string()).unwrap_or_default()),
                    ("security", security.into()),
                    ("user", unpercent(url.username())),
                    ("from", config.mail_from.clone()),
                ],
                &[("password", unpercent(url.password().unwrap_or("")))],
            )
        }
    };
    out.insert("mail".into(), mail);
    let webhook = config.teams_webhook.clone().unwrap_or_default();
    out.insert("teams".into(), section(if webhook.is_empty() { "none" } else { "env" }, &[], &[("webhook", webhook)]));
    out.insert(
        "ticket".into(),
        match &config.ticket {
            None => section("none", &[], &[]),
            Some(t) => section(
                "env",
                &[
                    ("kind", kind_slug(t.kind).into()),
                    ("url", t.url.clone()),
                    ("user", t.user.clone()),
                    ("queue", t.queue.clone()),
                    ("table", t.table.clone()),
                ],
                &[("token", t.token.clone())],
            ),
        },
    );
    let flag = |on: bool| if on { "1".to_string() } else { "0".to_string() };
    out.insert(
        "microsoft".into(),
        match &config.oidc {
            None => section("none", &[("link_email", "1".into())], &[]),
            Some(o) => section(
                "env",
                &[
                    ("issuer", o.issuer.clone()),
                    ("client_id", o.client_id.clone()),
                    ("trust_mfa", flag(o.trust_mfa)),
                    ("link_email", flag(o.link_email)),
                ],
                &[("client_secret", o.client_secret.clone())],
            ),
        },
    );
    out.insert(
        "fristen".into(),
        section(
            "env",
            &[("remind_days", config.remind_days.to_string()), ("escalate_days", config.escalate_days.to_string())],
            &[],
        ),
    );
    out
}

/// The effective settings from the sections.
pub fn build(sections: BTreeMap<String, Section>) -> Live {
    let empty = Section::default();
    let get = |key: &str| sections.get(key).unwrap_or(&empty);
    let days = |key: &str, default: i32| {
        get("fristen").value(key).parse::<i32>().ok().filter(|d| (1..=90).contains(d)).unwrap_or(default)
    };
    let mail = get("mail");
    let ticket = get("ticket");
    let microsoft = get("microsoft");
    let filled = |values: &[&str]| values.iter().all(|v| !v.is_empty());
    Live {
        smtp_url: smtp_url(mail),
        mail_from: if mail.value("from").is_empty() { "pakt@localhost".into() } else { mail.value("from").into() },
        teams_webhook: Some(get("teams").secret("webhook").to_string()).filter(|w| !w.is_empty()),
        remind_days: days("remind_days", 3),
        escalate_days: days("escalate_days", 7),
        oidc: filled(&[microsoft.value("issuer"), microsoft.value("client_id"), microsoft.secret("client_secret")])
            .then(|| OidcConfig {
                issuer: microsoft.value("issuer").trim_end_matches('/').to_string(),
                client_id: microsoft.value("client_id").into(),
                client_secret: microsoft.secret("client_secret").into(),
                trust_mfa: microsoft.value("trust_mfa") == "1",
                link_email: microsoft.value("link_email") != "0",
            }),
        ticket: match parse_kind(ticket.value("kind")) {
            Some(kind) if filled(&[ticket.value("url"), ticket.secret("token"), ticket.value("queue")]) => {
                Some(TicketConfig {
                    kind,
                    url: ticket.value("url").trim_end_matches('/').to_string(),
                    user: ticket.value("user").into(),
                    token: ticket.secret("token").into(),
                    queue: ticket.value("queue").into(),
                    table: if ticket.value("table").is_empty() {
                        "sc_task".into()
                    } else {
                        ticket.value("table").into()
                    },
                })
            }
            _ => None,
        },
        sections,
    }
}

/// Environment variables plus what is stored in the application.
pub async fn load(pool: &PgPool, keys: &Keys, config: &Config) -> Result<Live, sqlx::Error> {
    let mut sections = from_env(config);
    let unused: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'unused_days'").fetch_optional(pool).await?;
    if !config.settings_locked {
        let rows: Vec<(String, serde_json::Value, Option<Vec<u8>>, String, String)> = sqlx::query_as(
            "SELECT section, data, secrets, updated_by, to_char(updated_at AT TIME ZONE $1, 'DD.MM.YYYY HH24:MI') FROM config_sections",
        )
        .bind(&config.timezone)
        .fetch_all(pool)
        .await?;
        for (key, data, secrets, updated_by, updated_at) in rows {
            let values: BTreeMap<String, String> = serde_json::from_value(data).unwrap_or_default();
            let secrets: BTreeMap<String, String> = match secrets {
                None => BTreeMap::new(),
                Some(blob) => {
                    match keys.decrypt(&aad(&key), &blob).and_then(|plain| serde_json::from_slice(&plain).ok()) {
                        Some(map) => map,
                        None => {
                            tracing::error!(
                                "Settings \"{key}\": secrets not readable (does secret.key match the database?)"
                            );
                            continue;
                        }
                    }
                }
            };
            sections.insert(key, Section { values, secrets, source: "db", updated_by, updated_at });
        }
    }
    if let Some(section) = sections.get_mut("fristen") {
        section.values.insert("unused_days".into(), unused.unwrap_or_else(|| "90".into()));
    }
    Ok(build(sections))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smtp_addresses() {
        let mut s = section(
            "db",
            &[
                ("host", "mail.example.com".into()),
                ("security", "starttls".into()),
                ("user", "pakt@example.com".into()),
            ],
            &[("password", "ge:heim/1".into())],
        );
        assert_eq!(smtp_url(&s).unwrap(), "smtp://pakt%40example.com:ge%3Aheim%2F1@mail.example.com:587?tls=required");
        s.values.insert("security".into(), "tls".into());
        assert!(smtp_url(&s).unwrap().starts_with("smtps://") && smtp_url(&s).unwrap().ends_with(":465"));
        s.values.insert("host".into(), String::new());
        assert!(smtp_url(&s).is_none());
        assert_eq!(unpercent(&percent("ä b%c")), "ä b%c");
    }

    #[test]
    fn incomplete_sections_stay_off() {
        let mut sections = BTreeMap::new();
        sections.insert(
            "ticket".to_string(),
            section("db", &[("kind", "jira".into()), ("url", "https://jira.example.com".into())], &[]),
        );
        sections.insert(
            "microsoft".to_string(),
            section("db", &[("issuer", "https://login.example.com/".into())], &[("client_secret", "x".into())]),
        );
        let live = build(sections);
        assert!(live.ticket.is_none() && live.oidc.is_none() && live.smtp_url.is_none());
        assert_eq!((live.remind_days, live.escalate_days), (3, 7));
    }
}
