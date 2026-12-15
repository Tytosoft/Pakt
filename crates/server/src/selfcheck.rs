//! Self-check before go-live: time, DNS and certificate, mail, ticket system and Microsoft, privileges
//! of the database roles, backup and restore, accounts with initial password. On the page
//! Administration → Setup and as the command `server self-check`.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use model::dto::{SelfCheck, SelfCheckReport};
use tokio::net::TcpStream;

use crate::crypto::verify_password;
use crate::routes::{health, settings};
use crate::state::AppState;

struct Checks {
    list: Vec<SelfCheck>,
    group: &'static str,
}

impl Checks {
    fn add(&mut self, state: &str, name: &str, detail: impl Into<String>, hint: &str) {
        self.list.push(SelfCheck {
            group: self.group.into(),
            name: name.into(),
            state: state.into(),
            detail: detail.into(),
            hint: if state == "ok" { String::new() } else { hint.into() },
        });
    }
}

/// `host`: address under which the page is currently open (unknown on the command line).
pub async fn run(st: &AppState, host: Option<&str>) -> SelfCheckReport {
    let mut c = Checks { list: Vec::new(), group: "System" };
    system(st, host, &mut c).await;
    c.group = "Anbindungen";
    connections(st, &mut c).await;
    c.group = "Datenbank";
    if let Err(err) = database(st, &mut c).await {
        c.add("fail", "Datenbank", format!("nicht prüfbar: {err}"), "Log des Dienstes ansehen");
    }
    c.group = "Datensicherung";
    for check in health::report(st).await.checks {
        if check.name.contains("icherung") || check.name == "Wiederherstellungstest" {
            let hint = if check.name == "Wiederherstellungstest" {
                "Einmal laufen lassen: docker exec <backup> sh -c 'BACKUP_ONCE=1 sh /backup.sh'"
            } else {
                "Container „backup“ und age-Schlüssel einrichten (docs/de/operations.md)"
            };
            c.add(&check.state, &check.name, check.detail, hint);
        }
    }
    c.group = "Konten";
    if let Err(err) = accounts(st, &mut c).await {
        c.add("fail", "Konten", format!("nicht prüfbar: {err}"), "Log des Dienstes ansehen");
    }
    c.group = "Betrieb";
    operations(st, &mut c).await;
    let at: String =
        sqlx::query_scalar("SELECT to_char(now(), 'DD.MM.YYYY HH24:MI')").fetch_one(&st.pool).await.unwrap_or_default();
    let status = if c.list.iter().any(|x| x.state == "fail") {
        "fail"
    } else if c.list.iter().any(|x| x.state == "warn") {
        "warn"
    } else {
        "ok"
    };
    SelfCheckReport { status: status.into(), at, checks: c.list }
}

// ---------------------------------------------------------------- System

async fn system(st: &AppState, host: Option<&str>, c: &mut Checks) {
    // Time: service against database, and if possible against a server outside.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    match sqlx::query_scalar::<_, f64>("SELECT EXTRACT(EPOCH FROM clock_timestamp())::float8").fetch_one(&st.pool).await
    {
        Ok(db) if (db - now).abs() <= 2.0 => c.add("ok", "Uhrzeit", "Dienst und Datenbank stimmen überein", ""),
        Ok(db) => c.add(
            "fail",
            "Uhrzeit",
            format!("Dienst und Datenbank gehen {:.0} Sekunden auseinander", (db - now).abs()),
            "Zeitsynchronisation (NTP) auf beiden Rechnern einschalten",
        ),
        Err(err) => {
            c.add("fail", "Uhrzeit", format!("Datenbank antwortet nicht: {err}"), "Verbindung zur Datenbank prüfen")
        }
    }
    let outside = st
        .live()
        .oidc
        .as_ref()
        .map(|o| format!("{}/.well-known/openid-configuration", o.issuer))
        .or_else(|| std::env::var("PAKT_UPDATE_FEED").ok().filter(|u| u.starts_with("http")));
    if let Some(url) = outside {
        let date = match st.http.get(&url).send().await {
            Ok(response) => response.headers().get("date").and_then(|v| v.to_str().ok()).and_then(http_date),
            Err(_) => None,
        };
        match date {
            Some(theirs) if (theirs as f64 - now).abs() <= 60.0 => c.add("ok", "Uhrzeit gegen außen", "weicht weniger als eine Minute ab", ""),
            Some(theirs) => c.add(
                "fail",
                "Uhrzeit gegen außen",
                format!("weicht {:.0} Sekunden ab", (theirs as f64 - now).abs()),
                "Zeitsynchronisation (NTP) einschalten, sonst scheitern Codes der Authenticator-App und die Anmeldung mit Microsoft",
            ),
            None => c.add("warn", "Uhrzeit gegen außen", "kein Vergleich möglich", "Zeitsynchronisation des Servers von Hand prüfen"),
        }
    }

    let base = reqwest::Url::parse(&st.config.base_url).ok();
    let name = base.as_ref().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    if let Some(open) = host {
        let expected = st.config.base_url.split_once("://").map(|(_, rest)| rest.trim_end_matches('/')).unwrap_or("");
        if open.eq_ignore_ascii_case(expected) {
            c.add("ok", "Adresse", format!("{} wie eingerichtet", st.config.base_url), "");
        } else {
            c.add("warn", "Adresse", format!("geöffnet unter {open}, eingerichtet ist {expected}"), "Links in E-Mails, Passkeys und die Anmeldung mit Microsoft brauchen die eingerichtete Adresse (PAKT_BASE_URL)");
        }
    }
    if !st.config.secure {
        c.add(
            "fail",
            "HTTPS",
            format!("{} ist nicht verschlüsselt", st.config.base_url),
            "Pakt hinter Caddy mit HTTPS betreiben (deploy/compose.yaml)",
        );
        return;
    }
    let port = base.as_ref().and_then(|u| u.port_or_known_default()).unwrap_or(443);
    let addresses =
        match tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((name.as_str(), port))).await {
            Ok(Ok(list)) => list.collect::<Vec<_>>(),
            _ => Vec::new(),
        };
    if addresses.is_empty() {
        c.add("fail", "DNS", format!("{name} lässt sich nicht auflösen"), "DNS-Eintrag für die Adresse anlegen");
        return;
    }
    c.add(
        "ok",
        "DNS",
        format!("{name} → {}", addresses.iter().take(3).map(|a| a.ip().to_string()).collect::<Vec<_>>().join(", ")),
        "",
    );
    match certificate(&name, port).await {
        Ok(der) => match not_after(&der) {
            Some(end) => {
                let days = (end - now as i64) / 86_400;
                match days {
                    d if d < 0 => c.add("fail", "Zertifikat", "abgelaufen", "Zertifikat erneuern (Caddy erledigt das von selbst, wenn Port 80/443 erreichbar sind)"),
                    d if d < 21 => c.add("warn", "Zertifikat", format!("läuft in {d} Tagen ab"), "Erneuerung prüfen (Log von Caddy)"),
                    d => c.add("ok", "Zertifikat", format!("gültig, noch {d} Tage"), ""),
                }
            }
            None => c.add("warn", "Zertifikat", "gültig, Ablauf nicht lesbar", "Ablaufdatum im Browser prüfen"),
        },
        Err(err) => c.add(
            "warn",
            "Zertifikat",
            format!("von hier nicht prüfbar: {err}"),
            "Bei eigener Zertifizierungsstelle normal, solange die Arbeitsplätze ihr vertrauen; sonst Zertifikat prüfen",
        ),
    }
}

async fn certificate(name: &str, port: u16) -> Result<Vec<u8>, String> {
    let timeout = Duration::from_secs(8);
    let stream = tokio::time::timeout(timeout, TcpStream::connect((name, port)))
        .await
        .map_err(|_| "Zeitüberschreitung".to_string())?
        .map_err(|e| e.to_string())?;
    let server = rustls_pki_types::ServerName::try_from(name.to_string()).map_err(|e| e.to_string())?;
    let connector = tokio_rustls::TlsConnector::from(Arc::clone(&crate::siem::tls_config()?));
    let tls = tokio::time::timeout(timeout, connector.connect(server, stream))
        .await
        .map_err(|_| "Zeitüberschreitung".to_string())?
        .map_err(|e| e.to_string())?;
    tls.get_ref()
        .1
        .peer_certificates()
        .and_then(|list| list.first())
        .map(|cert| cert.to_vec())
        .ok_or_else(|| "kein Zertifikat".to_string())
}

// ---------------------------------------------------------------- Integrations

async fn connections(st: &AppState, c: &mut Checks) {
    let live = st.live();
    let hint = "Verwaltung → Einstellungen";
    for (key, label, on, needed) in [
        ("mail", "Mailserver", live.smtp_url.is_some(), true),
        ("ticket", "Ticketsystem", live.ticket.is_some(), false),
        ("microsoft", "Anmeldung mit Microsoft", live.oidc.is_some(), false),
    ] {
        if !on {
            if needed {
                c.add("warn", label, "nicht eingerichtet, Benachrichtigungen erscheinen nur in Pakt", hint);
            } else {
                c.add("ok", label, "nicht eingerichtet (freiwillig)", "");
            }
            continue;
        }
        match settings::run_test(st, key, &live, "").await {
            Ok(message) => c.add("ok", label, message, ""),
            Err(message) => c.add("fail", label, message, hint),
        }
    }
    let agents: Vec<(String, bool, bool)> = sqlx::query_as("SELECT name, COALESCE(last_seen_at > now() - interval '1 hour', false), last_seen_at IS NULL FROM connectors WHERE active")
        .fetch_all(&st.pool)
        .await
        .unwrap_or_default();
    let silent: Vec<&str> = agents.iter().filter(|a| !a.1 && !a.2).map(|a| a.0.as_str()).collect();
    let never: Vec<&str> = agents.iter().filter(|a| a.2).map(|a| a.0.as_str()).collect();
    if agents.is_empty() {
        c.add(
            "warn",
            "Agent",
            "kein Agent eingerichtet, kein Abgleich mit den Zielsystemen",
            "Verwaltung → Anbindungen",
        );
    } else if silent.is_empty() && !never.is_empty() {
        c.add(
            "warn",
            "Agent",
            format!("noch nie gemeldet: {}", never.join(", ")),
            "Agent mit dem Einmal-Code anmelden oder löschen",
        );
    } else if silent.is_empty() {
        c.add("ok", "Agent", format!("{} aktiv, alle melden sich", agents.len()), "");
    } else {
        c.add(
            "warn",
            "Agent",
            format!("länger als eine Stunde still: {}", silent.join(", ")),
            "Geplante Aufgabe auf dem Windows-Server prüfen",
        );
    }
}

// ---------------------------------------------------------------- Database

async fn database(st: &AppState, c: &mut Checks) -> Result<(), sqlx::Error> {
    let (role, privileged, owned): (String, bool, i64) = sqlx::query_as(
        "SELECT current_user::text, (SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user),
                (SELECT COUNT(*) FROM pg_tables WHERE schemaname = 'public' AND tableowner = current_user)",
    )
    .fetch_one(&st.pool)
    .await?;
    if privileged {
        c.add(
            "fail",
            "Betriebsrolle",
            format!("{role} darf die Row-Level Security umgehen"),
            "Eigene Rolle ohne Superuser und BYPASSRLS (tools/postgres-init.sh)",
        );
    } else if owned > 0 {
        c.add(
            "fail",
            "Betriebsrolle",
            format!("{role} besitzt {owned} Tabellen"),
            "Migrationen mit eigener Rolle (PAKT_MIGRATION_URL)",
        );
    } else {
        c.add("ok", "Betriebsrolle", format!("{role}: nur Datenrechte"), "");
    }
    let (audit_change, person_delete): (bool, bool) = sqlx::query_as(
        "SELECT has_table_privilege(current_user, 'audit', 'UPDATE') OR has_table_privilege(current_user, 'audit', 'DELETE'),
                has_table_privilege(current_user, 'persons', 'DELETE')",
    )
    .fetch_one(&st.pool)
    .await?;
    if audit_change || person_delete {
        c.add(
            "fail",
            "Protokoll und Personen",
            "die Betriebsrolle kann ändern oder löschen, was sie nicht darf",
            "Rechte neu vergeben: Dienst mit PAKT_MIGRATION_URL starten",
        );
    } else {
        c.add("ok", "Protokoll und Personen", "Protokoll nur lesen und anhängen, Personen nicht löschbar", "");
    }
    let open: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class WHERE relnamespace = 'public'::regnamespace
           AND relname IN ('persons', 'drifts', 'person_grants', 'person_roles', 'requests', 'request_approvals', 'request_comments', 'review_items')
           AND NOT (relrowsecurity AND relforcerowsecurity) ORDER BY 1",
    )
    .fetch_all(&st.pool)
    .await?;
    if open.is_empty() {
        c.add("ok", "Row-Level Security", "auf allen Tabellen mit Personendaten erzwungen", "");
    } else {
        c.add(
            "fail",
            "Row-Level Security",
            format!("fehlt auf: {}", open.join(", ")),
            "Migrationen erneut ausführen (server migrate-only)",
        );
    }
    let version: i32 =
        sqlx::query_scalar("SELECT current_setting('server_version_num')::int").fetch_one(&st.pool).await?;
    let shown: String = sqlx::query_scalar("SELECT current_setting('server_version')").fetch_one(&st.pool).await?;
    match postgres_state(version) {
        Some(minimum) => c.add(
            "warn",
            "PostgreSQL-Version",
            format!("{shown}: Sicherheitsupdate fehlt (mindestens {minimum}, u. a. CVE-2026-6460)"),
            "deploy/update.sh base holt das aktuelle Image der Hauptversion",
        ),
        None if version < 150000 => c.add(
            "fail",
            "PostgreSQL-Version",
            format!("{shown}: ohne Sicherheitsupdates"),
            "Auf PostgreSQL 18 umziehen (docs/de/operations.md)",
        ),
        None => c.add("ok", "PostgreSQL-Version", format!("{shown}, aktuell"), ""),
    }
    if crate::audit::chain_ok(st).await? {
        c.add("ok", "Protokollkette", "lückenlos", "");
    } else {
        c.add(
            "fail",
            "Protokollkette",
            "unterbrochen: ein Eintrag wurde verändert oder gelöscht",
            "Mit einem Anker aus SIEM oder Mail eingrenzen (Berichte → Protokoll)",
        );
    }
    Ok(())
}

/// Is the security update of 12 Nov 2026 (52 CVEs, including CVE-2026-6460) missing? Then the minimum version.
/// Update this with new security releases.
fn postgres_state(version_num: i32) -> Option<&'static str> {
    let (major, minor) = (version_num / 10000, version_num % 10000);
    let (needed, label) = match major {
        18 => (7, "18.7"),
        17 => (12, "17.12"),
        16 => (16, "16.16"),
        15 => (20, "15.20"),
        _ => return None,
    };
    (minor < needed).then_some(label)
}

// ---------------------------------------------------------------- Accounts

async fn accounts(st: &AppState, c: &mut Checks) -> Result<(), sqlx::Error> {
    let start: Vec<String> = sqlx::query_scalar(
        "SELECT display_name FROM accounts WHERE active AND initial_password AND NOT sso_only ORDER BY display_name",
    )
    .fetch_all(&st.pool)
    .await?;
    if start.is_empty() {
        c.add("ok", "Startpasswörter", "kein aktives Konto nutzt noch sein Startpasswort", "");
    } else {
        let names = start.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        let more = if start.len() > 8 { format!(" und {} weitere", start.len() - 8) } else { String::new() };
        c.add(
            "warn",
            "Startpasswörter",
            format!("{}: {names}{more}", start.len()),
            "Passwort unter Mein Konto ändern lassen oder Konto sperren",
        );
    }
    // Guessable passwords for administrators: user name or the usual ones.
    let admins: Vec<(i64, String, String, String)> =
        sqlx::query_as("SELECT id, username, display_name, password_hash FROM accounts WHERE active AND is_admin AND NOT sso_only LIMIT 20").fetch_all(&st.pool).await?;
    let mut weak = Vec::new();
    for (_, username, name, hash) in &admins {
        let (hash, username) = (hash.clone(), username.clone());
        let hit = tokio::task::spawn_blocking(move || {
            [username.as_str(), "admin", "passwort", "password", "changeme"]
                .iter()
                .any(|guess| verify_password(&hash, guess))
        })
        .await
        .unwrap_or(false);
        if hit {
            weak.push(name.clone());
        }
    }
    if weak.is_empty() {
        c.add("ok", "Erratbare Passwörter", "keines bei Administratoren", "");
    } else {
        c.add(
            "fail",
            "Erratbare Passwörter",
            format!("Administratoren: {}", weak.join(", ")),
            "Sofort ändern (Mein Konto → Anmeldung und Sicherheit)",
        );
    }
    let (count, without): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE a.totp_secret IS NULL AND NOT EXISTS (SELECT 1 FROM passkeys k WHERE k.account_id = a.id))
         FROM accounts a WHERE a.is_admin AND a.active",
    )
    .fetch_one(&st.pool)
    .await?;
    if count >= 2 {
        c.add("ok", "Administratoren", format!("{count}, das Vier-Augen-Prinzip greift"), "");
    } else {
        c.add(
            "warn",
            "Administratoren",
            "nur einer: kein Vier-Augen-Prinzip, kein Ersatz",
            "Zweiten Administrator anlegen (Verwaltung → Konten)",
        );
    }
    if without == 0 {
        c.add("ok", "Zweiter Faktor", "bei allen Administratoren eingerichtet", "");
    } else {
        c.add(
            "warn",
            "Zweiter Faktor",
            format!("fehlt bei {without} von {count} Administratoren"),
            "Passkey oder Authenticator-App unter Mein Konto, oder Kontogruppe mit 2FA-Pflicht",
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- Operation

async fn operations(st: &AppState, c: &mut Checks) {
    let demo: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM demo_objects").fetch_one(&st.pool).await.unwrap_or(0);
    if demo == 0 {
        c.add("ok", "Beispieldaten", "keine", "");
    } else {
        c.add("warn", "Beispieldaten", "noch vorhanden", "Verwaltung → Einrichtung → Beispieldaten entfernen");
    }
    let leftovers: Vec<&str> = ["initial-credentials.txt", crate::routes::setup::CODE_FILE]
        .into_iter()
        .filter(|f| st.config.data_dir.join(f).exists())
        .collect();
    if leftovers.is_empty() {
        c.add("ok", "Zugangsdateien", "keine Datei mit Zugängen im Datenordner", "");
    } else {
        c.add(
            "warn",
            "Zugangsdateien",
            format!("im Datenordner liegt noch {}", leftovers.join(", ")),
            "Nach dem Notieren löschen",
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::metadata(st.config.data_dir.join("secret.key")).map(|m| m.permissions().mode() & 0o077) {
            Ok(0) => c.add("ok", "Hauptschlüssel", "nur für den Dienst lesbar", ""),
            Ok(_) => c.add("fail", "Hauptschlüssel", "secret.key ist für andere lesbar", "chmod 600 secret.key"),
            Err(err) => {
                c.add("fail", "Hauptschlüssel", format!("nicht lesbar: {err}"), "Datenordner (PAKT_DATA) prüfen")
            }
        }
    }
    if st.config.allow_privileged {
        c.add(
            "fail",
            "Datenbankschutz",
            "PAKT_ALLOW_PRIVILEGED_DB ist gesetzt",
            "Nur für Tests; für den Betrieb entfernen",
        );
    }
    if st.config.secure && !st.config.trust_proxy {
        c.add(
            "warn",
            "Proxy",
            "PAKT_TRUST_PROXY ist aus: Anmeldebremse und Protokoll sehen nur die Adresse des Proxys",
            "Hinter Caddy PAKT_TRUST_PROXY=1 setzen",
        );
    }
    let version = crate::updates::info(st).await;
    match version.support.as_str() {
        "ended" => c.add(
            "fail",
            "Version",
            format!("{} bekommt keine Updates mehr", version.installed),
            "Aktualisieren mit deploy/update.sh",
        ),
        _ if version.security => c.add(
            "fail",
            "Version",
            format!("Sicherheitsupdate {} verfügbar", version.latest),
            "Aktualisieren mit deploy/update.sh",
        ),
        _ if !version.feed => c.add(
            "warn",
            "Version",
            "kein Update-Feed eingerichtet",
            "PAKT_UPDATE_FEED setzen, damit Sicherheitsupdates auffallen",
        ),
        _ => c.add(
            "ok",
            "Version",
            format!(
                "{} {}",
                version.installed,
                if version.newer { format!("({} verfügbar)", version.latest) } else { "aktuell".into() }
            ),
            "",
        ),
    }
}

// ---------------------------------------------------------------- Small parsers

/// "Sun, 22 Nov 2026 12:04:11 GMT" → seconds since 1970.
fn http_date(value: &str) -> Option<i64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() < 6 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|m| *m == parts[2])? as i64
        + 1;
    let year: i64 = parts[3].parse().ok()?;
    let mut time = parts[4].split(':').map(|p| p.parse::<i64>().ok());
    epoch(year, month, day, time.next()??, time.next()??, time.next()??)
}

/// Calendar after Howard Hinnant.
fn epoch(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400 + hour * 3600 + minute * 60 + second)
}

/// DER element: (tag, content, rest).
fn der(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (tag, rest) = data.split_first()?;
    let (first, rest) = rest.split_first()?;
    let (len, rest) = if first & 0x80 == 0 {
        (*first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        (rest[..n].iter().fold(0usize, |acc, b| (acc << 8) | *b as usize), &rest[n..])
    };
    if rest.len() < len {
        return None;
    }
    Some((*tag, &rest[..len], &rest[len..]))
}

/// Expiry of a certificate (Certificate → tbsCertificate → validity → notAfter).
fn not_after(cert: &[u8]) -> Option<i64> {
    let (_, outer, _) = der(cert)?;
    let (_, tbs, _) = der(outer)?;
    let mut rest = tbs;
    let (tag, _, next) = der(rest)?;
    if tag == 0xa0 {
        rest = next; // version
    }
    let (_, _, next) = der(rest)?; // serial number
    let (_, _, next) = der(next)?; // signature algorithm
    let (_, _, next) = der(next)?; // issuer
    let (_, validity, _) = der(next)?;
    let (_, _, after) = der(validity)?;
    let (tag, time, _) = der(after)?;
    let text = std::str::from_utf8(time).ok()?;
    // UTCTime YYMMDDHHMMSSZ or GeneralizedTime YYYYMMDDHHMMSSZ
    let (year, rest) = if tag == 0x17 {
        let yy: i64 = text.get(..2)?.parse().ok()?;
        (if yy >= 50 { 1900 + yy } else { 2000 + yy }, text.get(2..)?)
    } else {
        (text.get(..4)?.parse().ok()?, text.get(4..)?)
    };
    let n = |from: usize| rest.get(from..from + 2).and_then(|v| v.parse::<i64>().ok());
    epoch(year, n(0)?, n(2)?, n(4)?, n(6)?, n(8)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postgres_security_level() {
        assert_eq!(super::postgres_state(180006), Some("18.7"));
        assert_eq!(super::postgres_state(180007), None);
        assert_eq!(super::postgres_state(170011), Some("17.12"));
        assert_eq!(super::postgres_state(190000), None);
    }

    #[test]
    fn dates() {
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:10 GMT"), Some(10));
        assert_eq!(http_date("Sun, 22 Nov 2026 12:04:11 GMT"), Some(1_795_349_051));
        assert_eq!(http_date("Unsinn"), None);
        assert_eq!(epoch(2000, 3, 1, 0, 0, 0), Some(951_868_800));
    }

    #[test]
    fn certificate_end() {
        // Certificate { tbs { [0]{2}, serial 1, alg {}, issuer {}, validity { UTCTime 260101000000Z, UTCTime 270101000000Z } } }
        let time = |t: &str| [vec![0x17, t.len() as u8], t.as_bytes().to_vec()].concat();
        let seq = |inner: Vec<u8>| [vec![0x30, inner.len() as u8], inner].concat();
        let validity = seq([time("260101000000Z"), time("270101000000Z")].concat());
        let tbs = seq([vec![0xa0, 3, 2, 1, 2], vec![2, 1, 1], seq(vec![]), seq(vec![]), validity].concat());
        assert_eq!(not_after(&seq(tbs)), epoch(2027, 1, 1, 0, 0, 0));
        assert_eq!(not_after(&[0x30, 0x05]), None);
    }
}
