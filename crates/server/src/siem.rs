//! Forwarding the audit log to a SIEM and a daily anchor of the hash chain outside Pakt.
//!
//! Every audit log entry goes in order to the configured targets: syslog per RFC 5424
//! (over TLS per RFC 5425, TCP with length prefix or UDP) and/or a webhook (JSON list or
//! Splunk HTTP Event Collector). The position per target is kept in `siem_targets`; if a target fails,
//! the service catches up on the backlog. Once a day an entry "protokoll_anker" records number and
//! hash of the last entry; it goes to the SIEM like all others and optionally out by email.
//! With this anchor one can later check whether someone with database access has rewritten
//! the chain (Reports → Audit log).

use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio_rustls::rustls;

use crate::state::AppState;
use crate::{audit, notify};

const BATCH: i64 = 200;
/// Private Enterprise Number for the structured data (32473 = IANA example number).
const SD_ID: &str = "pakt@32473";

struct Event {
    id: i64,
    time: String,
    epoch: f64,
    actor: String,
    action: String,
    detail: String,
    hash: String,
}

pub fn spawn(st: AppState) {
    if !st.config.siem.enabled() && st.config.anchor_mail.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().unwrap_or_default();
        loop {
            if let Err(err) = daily_anchor(&st).await {
                tracing::error!("Anchoring the audit log chain failed: {err}");
            }
            if let Some(url) = st.config.siem.syslog.clone() {
                deliver(&st, "syslog", |events| {
                    let url = url.clone();
                    let host = hostname(&st);
                    async move { send_syslog(&url, &host, &events).await }
                })
                .await;
            }
            if let Some(url) = st.config.siem.webhook.clone() {
                deliver(&st, "webhook", |events| {
                    let (url, client, st) = (url.clone(), client.clone(), st.clone());
                    async move { send_webhook(&st, &client, &url, &events).await }
                })
                .await;
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
}

fn hostname(st: &AppState) -> String {
    let host = st.config.base_url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    let host: String = host.chars().filter(|c| c.is_ascii_graphic()).take(255).collect();
    if host.is_empty() { "pakt".into() } else { host }
}

/// Fetches the next entries for a target, sends them and remembers the position.
async fn deliver<F, Fut>(st: &AppState, target: &str, send: F)
where
    F: Fn(Vec<Event>) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let result: Result<(), String> = async {
        sqlx::query("INSERT INTO siem_targets (target) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(target)
            .execute(&st.pool)
            .await
            .map_err(|e| e.to_string())?;
        for _ in 0..10 {
            let last: i64 = sqlx::query_scalar("SELECT last_id FROM siem_targets WHERE target = $1")
                .bind(target)
                .fetch_one(&st.pool)
                .await
                .map_err(|e| e.to_string())?;
            let rows: Vec<(i64, String, f64, String, String, String, String)> = sqlx::query_as(
                "SELECT id, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), EXTRACT(EPOCH FROM at)::float8,
                        actor, action, detail, hash
                 FROM audit WHERE id > $1 ORDER BY id LIMIT $2",
            )
            .bind(last)
            .bind(BATCH)
            .fetch_all(&st.pool)
            .await
            .map_err(|e| e.to_string())?;
            if rows.is_empty() {
                return Ok(());
            }
            let count = rows.len() as i64;
            let max = rows.last().map(|r| r.0).unwrap_or(last);
            let events = rows
                .into_iter()
                .map(|(id, time, epoch, actor, action, detail, hash)| Event { id, time, epoch, actor, action, detail, hash })
                .collect();
            send(events).await?;
            sqlx::query("UPDATE siem_targets SET last_id = $2, sent = sent + $3, last_ok_at = now() WHERE target = $1")
                .bind(target)
                .bind(max)
                .bind(count)
                .execute(&st.pool)
                .await
                .map_err(|e| e.to_string())?;
            if count < BATCH {
                return Ok(());
            }
        }
        Ok(())
    }
    .await;
    if let Err(err) = result {
        let err: String = err.chars().take(300).collect();
        let previous: Option<String> = sqlx::query_scalar("SELECT last_error FROM siem_targets WHERE target = $1")
            .bind(target)
            .fetch_optional(&st.pool)
            .await
            .ok()
            .flatten();
        if previous.as_deref() != Some(err.as_str()) {
            tracing::warn!("SIEM ({target}) not reachable: {err}");
        }
        let _ = sqlx::query("UPDATE siem_targets SET last_error_at = now(), last_error = $2 WHERE target = $1")
            .bind(target)
            .bind(&err)
            .execute(&st.pool)
            .await;
    }
}

// ---------------------------------------------------------------- Syslog

fn sd_escape(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| match c {
            '"' | '\\' | ']' => vec!['\\', c],
            c => vec![c],
        })
        .collect()
}

/// One line per RFC 5424: facility authpriv (10), severity warning for failures, otherwise notice.
fn syslog_line(host: &str, event: &Event) -> String {
    let failure = ["fehlgeschlagen", "abgewiesen", "abgelehnt", "falsch"].iter().any(|w| event.action.contains(w));
    let pri = 10 * 8 + if failure { 4 } else { 5 };
    let msgid: String = event.action.chars().filter(|c| c.is_ascii_graphic()).take(32).collect();
    let msgid = if msgid.is_empty() { "-".to_string() } else { msgid };
    let detail: String = event.detail.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!(
        "<{pri}>1 {} {host} pakt - {msgid} [{SD_ID} id=\"{}\" actor=\"{}\" hash=\"{}\"] \u{feff}{detail}",
        event.time,
        event.id,
        sd_escape(&event.actor),
        event.hash
    )
}

pub fn tls_config() -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // Custom certificate authority for an internal SIEM.
    if let Ok(path) = std::env::var("PAKT_SIEM_CA")
        && !path.trim().is_empty()
    {
        use rustls_pki_types::pem::PemObject;
        for cert in
            rustls_pki_types::CertificateDer::pem_file_iter(path.trim()).map_err(|e| format!("PAKT_SIEM_CA: {e}"))?
        {
            roots.add(cert.map_err(|e| format!("PAKT_SIEM_CA: {e}"))?).map_err(|e| format!("PAKT_SIEM_CA: {e}"))?;
        }
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

async fn send_syslog(url: &str, host: &str, events: &[Event]) -> Result<(), String> {
    let (scheme, address) = url.split_once("://").ok_or("Adresse ohne Schema")?;
    let lines: Vec<String> = events.iter().map(|e| syslog_line(host, e)).collect();
    let timeout = Duration::from_secs(10);
    match scheme {
        "udp" => {
            let socket = tokio::net::UdpSocket::bind(if address.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" })
                .await
                .map_err(|e| e.to_string())?;
            socket.connect(address).await.map_err(|e| e.to_string())?;
            for line in &lines {
                // One datagram per entry; very long texts truncated (usual limit 2048 bytes).
                let bytes = line.as_bytes();
                let cut = &bytes[..bytes.len().min(2048)];
                socket.send(cut).await.map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        "tcp" | "tls" => {
            let mut framed = Vec::new();
            for line in &lines {
                framed.extend_from_slice(format!("{} ", line.len()).as_bytes());
                framed.extend_from_slice(line.as_bytes());
            }
            let stream = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(address))
                .await
                .map_err(|_| "Zeitüberschreitung".to_string())?
                .map_err(|e| e.to_string())?;
            if scheme == "tcp" {
                let mut stream = stream;
                stream.write_all(&framed).await.map_err(|e| e.to_string())?;
                stream.shutdown().await.map_err(|e| e.to_string())?;
                return Ok(());
            }
            let host_name = address
                .rsplit_once(':')
                .map(|(h, _)| h)
                .unwrap_or(address)
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string();
            let name = rustls_pki_types::ServerName::try_from(host_name).map_err(|e| e.to_string())?;
            let connector = tokio_rustls::TlsConnector::from(tls_config()?);
            let mut tls = tokio::time::timeout(timeout, connector.connect(name, stream))
                .await
                .map_err(|_| "Zeitüberschreitung beim TLS-Aufbau".to_string())?
                .map_err(|e| e.to_string())?;
            tls.write_all(&framed).await.map_err(|e| e.to_string())?;
            tls.shutdown().await.map_err(|e| e.to_string())?;
            Ok(())
        }
        other => Err(format!("unbekanntes Schema {other}")),
    }
}

// ---------------------------------------------------------------- Webhook

fn event_json(st: &AppState, event: &Event) -> serde_json::Value {
    serde_json::json!({
        "id": event.id,
        "time": event.time,
        "actor": event.actor,
        "action": event.action,
        "detail": event.detail,
        "hash": event.hash,
        "source": "pakt",
        "host": hostname(st),
    })
}

async fn send_webhook(st: &AppState, client: &reqwest::Client, url: &str, events: &[Event]) -> Result<(), String> {
    let body = if st.config.siem.hec {
        // Splunk HEC: events one after another, each with a timestamp in seconds.
        events
            .iter()
            .map(|e| serde_json::json!({ "time": e.epoch, "host": hostname(st), "source": "pakt", "sourcetype": "pakt:audit", "event": event_json(st, e) }).to_string())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::Value::Array(events.iter().map(|e| event_json(st, e)).collect()).to_string()
    };
    let mut request = client.post(url).header("content-type", "application/json").body(body);
    if let Some((name, value)) = &st.config.siem.webhook_header {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Antwort {}", response.status()));
    }
    Ok(())
}

// ---------------------------------------------------------------- Anchor

/// Once a day: number and hash of the last entry as a separate entry (goes to the SIEM) and by mail.
async fn daily_anchor(st: &AppState) -> Result<(), sqlx::Error> {
    let day: String = sqlx::query_scalar("SELECT to_char(now(), 'YYYY-MM-DD')").fetch_one(&st.pool).await?;
    let mut conn = st.pool.acquire().await?;
    if !notify::once(&mut conn, &format!("protokoll_anker:{day}")).await? {
        return Ok(());
    }
    drop(conn);
    let Some((id, hash, at)) = audit::head(&st.pool).await? else { return Ok(()) };
    audit::record(st, "System", "protokoll_anker", &format!("Kette bis Eintrag {id}: {hash} ({at})")).await?;
    for to in &st.config.anchor_mail {
        let body = format!(
            "Anker der Protokollkette von Pakt ({}), Stand {at}:\n\nEintrag: {id}\nHash: {hash}\n\n\
             Bitte diese Mail unverändert aufbewahren. Prüfen unter Berichte → Protokoll → „Mit Anker prüfen“: \
             Stimmen Nummer und Hash nicht mehr, wurde das Protokoll nachträglich verändert.",
            hostname(st)
        );
        if let Err(err) = notify::send_plain(&st.live(), to, &format!("Anker der Protokollkette {day}"), &body).await {
            tracing::warn!("Anchor mail to {to} failed: {err}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syslog_lines_follow_rfc5424() {
        let event = Event {
            id: 7,
            time: "2026-11-21T10:00:00.000000Z".into(),
            epoch: 0.0,
            actor: "Anna \"A\" [x]".into(),
            action: "anmeldung_fehlgeschlagen".into(),
            detail: "von 10.0.0.1\nneue Zeile".into(),
            hash: "ab".into(),
        };
        let line = syslog_line("pakt.example.com", &event);
        assert!(line.starts_with(
            "<84>1 2026-11-21T10:00:00.000000Z pakt.example.com pakt - anmeldung_fehlgeschlagen [pakt@32473 id=\"7\""
        ));
        assert!(line.contains("actor=\"Anna \\\"A\\\" [x\\]\""));
        assert!(!line.contains('\n'));
        let ok = Event { action: "anmeldung".into(), ..event };
        assert!(syslog_line("h", &ok).starts_with("<85>1 "));
    }
}
