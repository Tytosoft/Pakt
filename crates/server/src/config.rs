//! Settings from environment variables.

use std::net::SocketAddr;
use std::path::PathBuf;

/// Port the service listens on without `PAKT_BIND`. The container image sets `PAKT_BIND=0.0.0.0:8080`;
/// Caddy (`deploy/Caddyfile`) and `server healthcheck` use the same port.
pub const DEFAULT_PORT: u16 = 8080;

/// Public address without `PAKT_BASE_URL`: the local development instance, which `build.sh` publishes
/// on host port 8090 (container port [`DEFAULT_PORT`]). Production sets `PAKT_BASE_URL` (deploy/compose.yaml).
const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8090";

/// Listening address from `PAKT_BIND`; missing or invalid values fall back to `127.0.0.1:` [`DEFAULT_PORT`].
pub fn bind_from_env() -> SocketAddr {
    std::env::var("PAKT_BIND")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT)))
}

pub struct Config {
    /// Address the service listens on (`PAKT_BIND`).
    pub bind: SocketAddr,
    /// Directory for the master key and the initial logins (`PAKT_DATA`). Deliberately not in the database:
    /// a database backup alone is not enough to read the TOTP secrets.
    pub data_dir: PathBuf,
    /// Built UI (`PAKT_DIST`).
    pub dist_dir: PathBuf,
    /// Connection for normal operation, role with data privileges only (`PAKT_DATABASE_URL`).
    pub database_url: String,
    /// Connection of the owner role for migrations and maintenance (`PAKT_MIGRATION_URL`).
    /// If missing, `PAKT_DATABASE_URL` is used for both; this is only intended for tests.
    pub migration_url: Option<String>,
    /// Name of the runtime role that receives the data privileges (`PAKT_DB_APP_ROLE`, default `bt_app`).
    pub app_role: String,
    /// Time zone for display (`PAKT_TIMEZONE`, default Europe/Berlin).
    pub timezone: String,
    /// Reachable only via HTTPS: cookies with `Secure` and `__Host-`, HSTS (`PAKT_BASE_URL`).
    pub secure: bool,
    /// Create sample data if the database is empty (`PAKT_DEMO=1`).
    pub demo: bool,
    /// Create the first administrator with a random password instead of starting the setup wizard (`PAKT_ADMIN_BOOTSTRAP=1`).
    pub bootstrap_admin: bool,
    /// Settings only from the environment, not changeable in the application (`PAKT_SETTINGS_LOCKED=1`).
    pub settings_locked: bool,
    /// Explicitly allow operation with a superuser or BYPASSRLS (`PAKT_ALLOW_PRIVILEGED_DB=1`).
    pub allow_privileged: bool,
    /// Address of the UI for links in notifications (`PAKT_BASE_URL`).
    pub base_url: String,
    /// Mail server, e.g. `smtp://user:password@mail.example.com:587?tls=required` (`PAKT_SMTP_URL`).
    pub smtp_url: Option<String>,
    /// Sender of the emails (`PAKT_MAIL_FROM`).
    pub mail_from: String,
    /// Workflow webhook of a Teams channel for escalations and new requests (`PAKT_TEAMS_WEBHOOK`).
    pub teams_webhook: Option<String>,
    /// After how many days open requests trigger a reminder or escalation (`PAKT_REMIND_DAYS`, `PAKT_ESCALATE_DAYS`).
    pub remind_days: i32,
    pub escalate_days: i32,
    /// Sign-in with Microsoft (Entra ID) via OpenID Connect, if configured.
    pub oidc: Option<OidcConfig>,
    /// Ticket system for fulfilment tasks, if configured.
    pub ticket: Option<TicketConfig>,
    /// How often the ticket status is fetched (`PAKT_TICKET_POLL_SECS`, default 300).
    pub ticket_poll_secs: u64,
    /// Passkeys: domain (from `PAKT_BASE_URL` or `PAKT_WEBAUTHN_RP_ID`) and allowed origin(s), plus `PAKT_WEBAUTHN_ORIGINS`.
    pub rp_id: String,
    pub origins: Vec<String>,
    /// Backup directory (`PAKT_BACKUP_DIR`, mounted read-only): status and files for the
    /// health check. Empty = no backup configured.
    pub backup_dir: Option<PathBuf>,
    /// Key for the detailed view of `/health` in monitoring (`PAKT_HEALTH_TOKEN`).
    pub health_token: Option<String>,
    /// Behind a reverse proxy: client address from `X-Forwarded-For` (`PAKT_TRUST_PROXY=1`). Only set this
    /// if the service is reachable exclusively via the proxy, otherwise the address could be forged.
    pub trust_proxy: bool,
    /// How long a login or re-confirmation is valid for critical steps (`PAKT_REAUTH_SECS`,
    /// default 600 seconds, 60 to 86400).
    pub reauth_secs: i64,
    /// Audit log to a SIEM: `PAKT_SIEM_SYSLOG` (tls://, tcp:// or udp://host:port, RFC 5424) and/or
    /// `PAKT_SIEM_WEBHOOK` (https://…), plus `PAKT_SIEM_WEBHOOK_HEADER` ("Authorization: Splunk …") and
    /// `PAKT_SIEM_FORMAT` (json or hec for the Splunk HTTP Event Collector).
    pub siem: SiemConfig,
    /// Daily anchor of the audit log chain additionally by email (`PAKT_ANCHOR_MAIL`, comma-separated addresses).
    pub anchor_mail: Vec<String>,
    /// Contact for security reports, published at /.well-known/security.txt
    /// (`PAKT_SECURITY_CONTACT`, e.g. mailto:security@example.com).
    pub security_contact: Option<String>,
    /// Agent package for self-updating (`PAKT_AGENT_DIR`; default /app/agent in the image,
    /// /src/tools/agent in development).
    pub agent_dir: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct SiemConfig {
    pub syslog: Option<String>,
    pub webhook: Option<String>,
    pub webhook_header: Option<(String, String)>,
    pub hec: bool,
}

impl SiemConfig {
    pub fn enabled(&self) -> bool {
        self.syslog.is_some() || self.webhook.is_some()
    }
}

/// `PAKT_OIDC_ISSUER` (e.g. `https://login.microsoftonline.com/<tenant>/v2.0`), `PAKT_OIDC_CLIENT_ID`,
/// `PAKT_OIDC_CLIENT_SECRET`. `PAKT_OIDC_TRUST_MFA=1`: the two-factor requirement counts as fulfilled if Entra
/// confirms it (`amr` contains `mfa`) or in general if conditional access enforces it.
#[derive(Clone, Debug)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub trust_mfa: bool,
    /// Link accounts via email address if no object ID is stored yet (`PAKT_OIDC_LINK_EMAIL`, default on).
    pub link_email: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketKind {
    Jira,
    Zammad,
    ServiceNow,
    Otrs,
}

impl TicketKind {
    pub fn label(self) -> &'static str {
        match self {
            TicketKind::Jira => "Jira",
            TicketKind::Zammad => "Zammad",
            TicketKind::ServiceNow => "ServiceNow",
            TicketKind::Otrs => "OTRS/Znuny",
        }
    }
}

/// `PAKT_TICKET_SYSTEM` (jira, zammad, servicenow, otrs), `PAKT_TICKET_URL`, `PAKT_TICKET_USER`, `PAKT_TICKET_TOKEN`,
/// `PAKT_TICKET_QUEUE` (Jira: project key, Zammad: group, ServiceNow: assignment group, OTRS: queue),
/// `PAKT_TICKET_TABLE` (ServiceNow only, default `sc_task`).
#[derive(Clone, Debug)]
pub struct TicketConfig {
    pub kind: TicketKind,
    pub url: String,
    pub user: String,
    pub token: String,
    pub queue: String,
    pub table: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let bind = bind_from_env();
        let database_url = std::env::var("PAKT_DATABASE_URL")
            .map_err(|_| "PAKT_DATABASE_URL fehlt, z. B. postgres://bt_app:…@localhost/pakt".to_string())?;
        let app_role = std::env::var("PAKT_DB_APP_ROLE").unwrap_or_else(|_| "bt_app".into());
        let valid_role = !app_role.is_empty()
            && app_role.len() <= 63
            && app_role.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            && !app_role.starts_with(|c: char| c.is_ascii_digit());
        if !valid_role {
            return Err("PAKT_DB_APP_ROLE darf nur a–z, 0–9 und _ enthalten".into());
        }
        let base_url = std::env::var("PAKT_BASE_URL").unwrap_or_default();
        let flag = |name: &str| std::env::var(name).map(|value| value == "1").unwrap_or(false);
        let optional = |name: &str| {
            std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
        };
        let days = |name: &str, default: i32| {
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|d| (1..=90).contains(d))
                .unwrap_or(default)
        };
        let oidc = match (optional("PAKT_OIDC_ISSUER"), optional("PAKT_OIDC_CLIENT_ID"), optional("PAKT_OIDC_CLIENT_SECRET")) {
            (Some(issuer), Some(client_id), Some(client_secret)) => Some(OidcConfig {
                issuer: issuer.trim_end_matches('/').to_string(),
                client_id,
                client_secret,
                trust_mfa: flag("PAKT_OIDC_TRUST_MFA"),
                link_email: std::env::var("PAKT_OIDC_LINK_EMAIL").map(|v| v != "0").unwrap_or(true),
            }),
            (None, None, None) => None,
            _ => return Err("Für die Anmeldung mit Microsoft braucht es PAKT_OIDC_ISSUER, PAKT_OIDC_CLIENT_ID und PAKT_OIDC_CLIENT_SECRET.".into()),
        };
        let ticket = match optional("PAKT_TICKET_SYSTEM") {
            None => None,
            Some(kind) => {
                let kind = match kind.to_lowercase().as_str() {
                    "jira" => TicketKind::Jira,
                    "zammad" => TicketKind::Zammad,
                    "servicenow" => TicketKind::ServiceNow,
                    "otrs" | "znuny" => TicketKind::Otrs,
                    other => return Err(format!("Unbekanntes Ticketsystem in PAKT_TICKET_SYSTEM: {other}")),
                };
                let url = optional("PAKT_TICKET_URL").ok_or("PAKT_TICKET_URL fehlt")?;
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return Err("PAKT_TICKET_URL muss mit https:// beginnen".into());
                }
                Some(TicketConfig {
                    kind,
                    url: url.trim_end_matches('/').to_string(),
                    user: optional("PAKT_TICKET_USER").unwrap_or_default(),
                    token: optional("PAKT_TICKET_TOKEN").ok_or("PAKT_TICKET_TOKEN fehlt")?,
                    queue: optional("PAKT_TICKET_QUEUE")
                        .ok_or("PAKT_TICKET_QUEUE fehlt (Projekt, Gruppe oder Queue)")?,
                    table: optional("PAKT_TICKET_TABLE").unwrap_or_else(|| "sc_task".into()),
                })
            }
        };
        let public_url =
            if base_url.is_empty() { DEFAULT_BASE_URL.to_string() } else { base_url.trim_end_matches('/').to_string() };
        // Domain for passkeys: from the address, overridable via PAKT_WEBAUTHN_RP_ID (e.g. for tests with localhost).
        let rp_id = optional("PAKT_WEBAUTHN_RP_ID").unwrap_or_else(|| {
            public_url
                .split_once("://")
                .map(|(_, rest)| rest.split(['/', ':']).next().unwrap_or("").to_string())
                .unwrap_or_default()
        });
        let mut origins = vec![public_url.clone()];
        for extra in optional("PAKT_WEBAUTHN_ORIGINS").unwrap_or_default().split(',') {
            let extra = extra.trim().trim_end_matches('/');
            if !extra.is_empty() {
                origins.push(extra.to_string());
            }
        }
        Ok(Self {
            bind,
            data_dir: std::env::var("PAKT_DATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("data")),
            dist_dir: std::env::var("PAKT_DIST").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("crates/ui/dist")),
            migration_url: std::env::var("PAKT_MIGRATION_URL")
                .ok()
                .filter(|url| !url.is_empty() && *url != database_url),
            database_url,
            app_role,
            timezone: std::env::var("PAKT_TIMEZONE").unwrap_or_else(|_| "Europe/Berlin".into()),
            secure: base_url.starts_with("https://"),
            demo: flag("PAKT_DEMO"),
            bootstrap_admin: flag("PAKT_ADMIN_BOOTSTRAP"),
            settings_locked: flag("PAKT_SETTINGS_LOCKED"),
            allow_privileged: flag("PAKT_ALLOW_PRIVILEGED_DB"),
            base_url: if base_url.is_empty() { DEFAULT_BASE_URL.into() } else { base_url.clone() },
            smtp_url: optional("PAKT_SMTP_URL"),
            mail_from: optional("PAKT_MAIL_FROM").unwrap_or_else(|| "pakt@localhost".into()),
            teams_webhook: optional("PAKT_TEAMS_WEBHOOK"),
            remind_days: days("PAKT_REMIND_DAYS", 3),
            escalate_days: days("PAKT_ESCALATE_DAYS", 7),
            oidc,
            ticket,
            ticket_poll_secs: std::env::var("PAKT_TICKET_POLL_SECS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|s| (2..=3600).contains(s))
                .unwrap_or(300),
            rp_id,
            origins,
            backup_dir: optional("PAKT_BACKUP_DIR").map(PathBuf::from),
            health_token: optional("PAKT_HEALTH_TOKEN").filter(|t| t.len() >= 16),
            trust_proxy: flag("PAKT_TRUST_PROXY"),
            reauth_secs: optional("PAKT_REAUTH_SECS")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(600)
                .clamp(60, 86_400),
            siem: SiemConfig {
                syslog: match optional("PAKT_SIEM_SYSLOG") {
                    Some(url)
                        if ["tls://", "tcp://", "udp://"].iter().any(|p| url.starts_with(p))
                            && url.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok()) =>
                    {
                        Some(url)
                    }
                    Some(_) => return Err("PAKT_SIEM_SYSLOG: tls://, tcp:// oder udp://host:port".into()),
                    None => None,
                },
                webhook: match optional("PAKT_SIEM_WEBHOOK") {
                    Some(url) if url.starts_with("https://") || url.starts_with("http://") => Some(url),
                    Some(_) => return Err("PAKT_SIEM_WEBHOOK: Adresse mit https://".into()),
                    None => None,
                },
                webhook_header: optional("PAKT_SIEM_WEBHOOK_HEADER")
                    .and_then(|h| h.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))),
                hec: optional("PAKT_SIEM_FORMAT").is_some_and(|f| f.eq_ignore_ascii_case("hec")),
            },
            anchor_mail: optional("PAKT_ANCHOR_MAIL")
                .map(|v| v.split(',').map(|a| a.trim().to_string()).filter(|a| a.contains('@')).collect())
                .unwrap_or_default(),
            security_contact: optional("PAKT_SECURITY_CONTACT"),
            agent_dir: optional("PAKT_AGENT_DIR").map(PathBuf::from).unwrap_or_else(|| {
                ["/app/agent", "/src/tools/agent"]
                    .iter()
                    .map(PathBuf::from)
                    .find(|p| p.exists())
                    .unwrap_or_else(|| PathBuf::from("/app/agent"))
            }),
        })
    }
}
