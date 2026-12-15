//! Fulfilment tasks in the background: notify fulfillers, create tickets and fetch their
//! status. Supports Jira, Zammad, ServiceNow and OTRS/Znuny (Generic Interface). Once a
//! ticket is resolved, the task counts as fulfilled; rejected tickets report "failed".

use std::time::{Duration, Instant};

use model::dto::{System, TaskChange};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::config::{Config, TicketConfig, TicketKind};
use crate::fulfil::{self, TASK_SELECT, TaskRow};
use crate::state::AppState;
use crate::{approvals, audit, notify};

/// After this many failed attempts to create a ticket, the task counts as failed.
const MAX_ATTEMPTS: i32 = 5;

pub fn spawn_worker(st: AppState) {
    tokio::spawn(async move {
        let mut last_poll = Instant::now() - Duration::from_secs(3600);
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let live = st.live();
            if let Err(err) = notify_new(&st.pool, &st.config, live.ticket.is_some()).await {
                tracing::error!("Notification about tasks failed: {err}");
            }
            let Some(ticket) = live.ticket.clone() else { continue };
            if let Err(err) = create_tickets(&st, &ticket).await {
                tracing::error!("Creating tickets failed: {err}");
            }
            if last_poll.elapsed() >= Duration::from_secs(st.config.ticket_poll_secs) {
                last_poll = Instant::now();
                if let Err(err) = poll_tickets(&st, &ticket).await {
                    tracing::error!("Fetching ticket status failed: {err}");
                }
            }
        }
    });
}

/// New tasks for humans: one message per group. Without a ticket system, ticket
/// tasks also go to the group.
async fn notify_new(pool: &PgPool, config: &Config, ticket: bool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let rows: Vec<(Option<i64>, i64, String)> = sqlx::query_as(
        "UPDATE tasks SET notified_at = now()
         WHERE notified_at IS NULL AND status = 'open' AND (mode = 'task' OR (mode = 'ticket' AND NOT $1))
         RETURNING group_id, id, title",
    )
    .bind(ticket)
    .fetch_all(&mut *tx)
    .await?;
    let mut by_group: std::collections::BTreeMap<Option<i64>, Vec<String>> = Default::default();
    for (group, _, title) in rows {
        by_group.entry(group).or_default().push(title);
    }
    for (group, titles) in by_group {
        let mut to: Vec<i64> = match group {
            Some(group) => {
                sqlx::query_scalar(
                    "SELECT a.id FROM accounts a JOIN group_members m ON m.account_id = a.id WHERE m.group_id = $1 AND a.active",
                )
                .bind(group)
                .fetch_all(&mut *tx)
                .await?
            }
            None => Vec::new(),
        };
        if to.is_empty() {
            to = approvals::admins(&mut tx).await?;
        }
        let count = titles.len();
        let subject = if count == 1 {
            format!("Neue Umsetzungsaufgabe: {}", titles[0])
        } else {
            format!("{count} neue Umsetzungsaufgaben")
        };
        let mut list = titles.clone();
        list.truncate(10);
        let body = format!("Bitte umsetzen und in Pakt als erledigt melden: {}.", list.join(", "));
        notify::queue(&mut tx, &to, &subject, &body, &notify::link(config, "umsetzung")).await?;
    }
    tx.commit().await
}

/// Subject, description (with user text) and link to Pakt, separate so that Jira only escapes the user text.
fn describe(config: &Config, row: &TaskRow) -> (String, String, String) {
    let change = TaskChange::parse(&row.change);
    let summary = format!("Pakt #{}: {} „{}“ für {}", row.id, change.label(), row.title, row.person_name);
    let mut lines = vec![
        format!("Änderung: {}", change.label()),
        format!(
            "Person: {}{}",
            row.person_name,
            if row.person_info.is_empty() { String::new() } else { format!(" ({})", row.person_info) }
        ),
        format!("Recht: {}", row.title),
        format!("Zielsystem: {}", System::parse(&row.system).label()),
    ];
    if !row.tech.is_empty() {
        lines.push(format!("Technisch: {}", row.tech));
    }
    if !row.target.is_empty() {
        lines.push(format!("Ziel: {}", row.target));
    }
    if !row.logins.is_empty() {
        lines.push(format!("Konten: {}", row.logins.join(", ")));
    }
    lines.push(String::new());
    lines.push("Bitte umsetzen und das Ticket schließen. Pakt übernimmt den Stand automatisch.".into());
    (summary, lines.join("\n"), notify::link(config, "umsetzung"))
}

/// Description for Jira: user text without wiki markup for links ("[…|…]"), images ("!…!"), macros ("{…}")
/// and without bare addresses.
fn jira_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '[' | ']' | '!' | '{' | '}' | '|') {
            out.push('\\');
        }
        out.push(c);
    }
    crate::notify::defang_urls(&out)
}

fn with_auth(request: reqwest::RequestBuilder, ticket: &TicketConfig) -> reqwest::RequestBuilder {
    match ticket.kind {
        TicketKind::Zammad => request.header("Authorization", format!("Token token={}", ticket.token)),
        TicketKind::Otrs => request,
        _ if ticket.user.is_empty() => request.bearer_auth(&ticket.token),
        _ => request.basic_auth(&ticket.user, Some(&ticket.token)),
    }
}

async fn send_json(request: reqwest::RequestBuilder) -> Result<Value, String> {
    let response = request.send().await.map_err(|e| format!("nicht erreichbar: {}", e.without_url()))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("Antwort {status}"));
    }
    Ok(body)
}

/// Creates a ticket; returns identifier and link.
async fn create(
    client: &reqwest::Client,
    ticket: &TicketConfig,
    from: &str,
    summary: &str,
    text: &str,
    link: &str,
) -> Result<(String, String), String> {
    let base = &ticket.url;
    let body = &format!("{text}\nPakt: {link}");
    match ticket.kind {
        TicketKind::Jira => {
            let description = format!("{}\nPakt: {link}", jira_text(text));
            let payload = json!({"fields": {
                "project": {"key": ticket.queue}, "summary": summary, "description": description, "issuetype": {"name": "Task"}}});
            let reply =
                send_json(with_auth(client.post(format!("{base}/rest/api/2/issue")), ticket).json(&payload)).await?;
            let key = reply["key"].as_str().ok_or("Antwort ohne Schlüssel")?.to_string();
            Ok((key.clone(), format!("{base}/browse/{key}")))
        }
        TicketKind::Zammad => {
            let payload = json!({
                "title": summary, "group": ticket.queue, "customer_id": format!("guess:{from}"),
                "article": {"subject": summary, "body": body, "type": "note", "internal": true}});
            let reply =
                send_json(with_auth(client.post(format!("{base}/api/v1/tickets")), ticket).json(&payload)).await?;
            let id = reply["id"].as_i64().ok_or("Antwort ohne Nummer")?;
            Ok((id.to_string(), format!("{base}/#ticket/zoom/{id}")))
        }
        TicketKind::ServiceNow => {
            let payload = json!({"short_description": summary, "description": body, "assignment_group": ticket.queue});
            let reply = send_json(
                with_auth(client.post(format!("{base}/api/now/table/{}", ticket.table)), ticket).json(&payload),
            )
            .await?;
            let sys_id = reply["result"]["sys_id"].as_str().ok_or("Antwort ohne sys_id")?.to_string();
            Ok((sys_id.clone(), format!("{base}/nav_to.do?uri={}.do?sys_id={sys_id}", ticket.table)))
        }
        TicketKind::Otrs => {
            let payload = json!({
                "UserLogin": ticket.user, "Password": ticket.token,
                "Ticket": {"Title": summary, "Queue": ticket.queue, "State": "new", "Priority": "3 normal", "CustomerUser": from},
                "Article": {"Subject": summary, "Body": body, "ContentType": "text/plain; charset=utf8"}});
            let reply = send_json(client.post(format!("{base}/Ticket")).json(&payload)).await?;
            if let Some(error) = reply.get("Error") {
                return Err(format!("Fehler: {}", error["ErrorMessage"].as_str().unwrap_or("unbekannt")));
            }
            let id = reply["TicketID"]
                .as_str()
                .map(String::from)
                .or_else(|| reply["TicketID"].as_i64().map(|n| n.to_string()));
            let id = id.ok_or("Antwort ohne TicketID")?;
            let number = reply["TicketNumber"].as_str().unwrap_or(&id).to_string();
            Ok((id, format!("{base}/Ticket/{number}")))
        }
    }
}

/// Check connection and login without creating a ticket.
pub async fn check(client: &reqwest::Client, ticket: &TicketConfig) -> Result<String, String> {
    let base = &ticket.url;
    match ticket.kind {
        TicketKind::Jira => {
            send_json(with_auth(client.get(format!("{base}/rest/api/2/project/{}", ticket.queue)), ticket)).await?;
            Ok(format!("Jira erreichbar, Projekt {} gefunden.", ticket.queue))
        }
        TicketKind::Zammad => {
            send_json(with_auth(client.get(format!("{base}/api/v1/users/me")), ticket)).await?;
            Ok("Zammad erreichbar, Token gültig.".into())
        }
        TicketKind::ServiceNow => {
            send_json(with_auth(client.get(format!("{base}/api/now/table/{}?sysparm_limit=1", ticket.table)), ticket))
                .await?;
            Ok(format!("ServiceNow erreichbar, Tabelle {} lesbar.", ticket.table))
        }
        TicketKind::Otrs => {
            otrs_session(client, ticket).await?;
            Ok("OTRS/Znuny erreichbar, Anmeldung gültig.".into())
        }
    }
}

enum Remote {
    Open,
    Done(String),
    Failed(String),
}

/// OTRS/Znuny: session for one polling pass, so that the password never appears in a URL.
async fn otrs_session(client: &reqwest::Client, ticket: &TicketConfig) -> Result<String, String> {
    let reply = send_json(
        client
            .post(format!("{}/Session", ticket.url))
            .json(&json!({"UserLogin": ticket.user, "Password": ticket.token})),
    )
    .await?;
    if let Some(error) = reply.get("Error") {
        return Err(format!("Fehler: {}", error["ErrorMessage"].as_str().unwrap_or("unbekannt")));
    }
    reply["SessionID"].as_str().map(String::from).ok_or_else(|| "Antwort ohne SessionID".into())
}

async fn status(
    client: &reqwest::Client,
    ticket: &TicketConfig,
    session: &str,
    reference: &str,
) -> Result<Remote, String> {
    let base = &ticket.url;
    match ticket.kind {
        TicketKind::Jira => {
            let reply = send_json(with_auth(
                client.get(format!("{base}/rest/api/2/issue/{reference}?fields=status,resolution")),
                ticket,
            ))
            .await?;
            let category = reply["fields"]["status"]["statusCategory"]["key"].as_str().unwrap_or("");
            let name = reply["fields"]["status"]["name"].as_str().unwrap_or("").to_string();
            let resolution = reply["fields"]["resolution"]["name"].as_str().unwrap_or("").to_lowercase();
            Ok(match category {
                "done"
                    if resolution.contains("won")
                        || resolution.contains("abgelehnt")
                        || resolution.contains("declined") =>
                {
                    Remote::Failed(format!("Ticket {reference}: {name} ({resolution})"))
                }
                "done" => Remote::Done(format!("Ticket {reference}: {name}")),
                _ => Remote::Open,
            })
        }
        TicketKind::Zammad => {
            let reply =
                send_json(with_auth(client.get(format!("{base}/api/v1/tickets/{reference}?expand=true")), ticket))
                    .await?;
            let state = reply["state"].as_str().unwrap_or("").to_lowercase();
            Ok(match state.as_str() {
                "closed" => Remote::Done(format!("Ticket {reference}: geschlossen")),
                "merged" | "removed" => Remote::Failed(format!("Ticket {reference}: {state}")),
                _ => Remote::Open,
            })
        }
        TicketKind::ServiceNow => {
            let reply = send_json(with_auth(
                client.get(format!("{base}/api/now/table/{}/{reference}?sysparm_fields=state,number", ticket.table)),
                ticket,
            ))
            .await?;
            let state = reply["result"]["state"].as_str().unwrap_or("").to_string();
            let number = reply["result"]["number"].as_str().unwrap_or(reference).to_string();
            // sc_task: 3 closed complete, 4 closed incomplete, 7 skipped;
            // incident: 6 resolved, 7 closed, 8 cancelled.
            Ok(match (ticket.table.as_str(), state.as_str()) {
                ("incident", "6" | "7") | (_, "3") => Remote::Done(format!("Ticket {number}: geschlossen")),
                ("incident", "8") | (_, "4" | "7") => Remote::Failed(format!("Ticket {number}: nicht erledigt")),
                _ => Remote::Open,
            })
        }
        TicketKind::Otrs => {
            let url = format!("{base}/Ticket/{reference}");
            let reply = send_json(client.get(url).query(&[("SessionID", session)])).await?;
            let ticket_data = &reply["Ticket"][0];
            let kind = ticket_data["StateType"].as_str().unwrap_or("").to_lowercase();
            let state = ticket_data["State"].as_str().unwrap_or("").to_string();
            Ok(match kind.as_str() {
                "closed" if state.contains("erfolglos") || state.contains("unsuccessful") => {
                    Remote::Failed(format!("Ticket: {state}"))
                }
                "closed" => Remote::Done(format!("Ticket: {state}")),
                "removed" | "merged" => Remote::Failed(format!("Ticket: {state}")),
                _ => Remote::Open,
            })
        }
    }
}

async fn create_tickets(st: &AppState, ticket: &TicketConfig) -> Result<(), sqlx::Error> {
    let rows: Vec<TaskRow> = sqlx::query_as(&format!(
        "{TASK_SELECT} WHERE t.mode = 'ticket' AND t.status = 'open' AND t.ticket_ref = '' ORDER BY t.id LIMIT 50"
    ))
    .fetch_all(&st.pool)
    .await?;
    let (mut created, mut failed, mut obsolete, mut last_error) = (0, 0, 0, String::new());
    for row in rows {
        let (summary, text, link) = describe(&st.config, &row);
        match create(&st.http, ticket, &st.live().mail_from, &summary, &text, &link).await {
            Ok((reference, url)) => {
                // The HTTP call may take a while: only a still open task becomes "sent". Otherwise it was done or
                // cancelled meanwhile (or a new open task exists), and the new ticket is obsolete.
                let sent = sqlx::query(
                    "UPDATE tasks SET status = 'sent', ticket_ref = $2, ticket_url = $3, updated_at = now(), note = ''
                     WHERE id = $1 AND status = 'open' AND ticket_ref = ''",
                )
                .bind(row.id)
                .bind(&reference)
                .bind(&url)
                .execute(&st.pool)
                .await?
                .rows_affected();
                if sent == 0 {
                    tracing::warn!(
                        "Task #{} was closed while the ticket was being created; ticket {reference} is obsolete",
                        row.id
                    );
                    obsolete += 1;
                    audit::record(
                        st,
                        "System",
                        "ticket_angelegt",
                        &format!(
                            "#{} „{}“ bei {}: {} {reference} ist überholt, die Aufgabe wurde inzwischen geschlossen; bitte das Ticket schließen",
                            row.id,
                            row.title,
                            row.person_name,
                            ticket.kind.label()
                        ),
                    )
                    .await?;
                    continue;
                }
                audit::record(
                    st,
                    "System",
                    "ticket_angelegt",
                    &format!(
                        "#{} „{}“ bei {}: {} {reference}",
                        row.id,
                        row.title,
                        row.person_name,
                        ticket.kind.label()
                    ),
                )
                .await?;
                created += 1;
            }
            Err(err) => {
                tracing::warn!("Ticket for task #{} not created: {err}", row.id);
                failed += 1;
                last_error = format!("Ticket anlegen: {err}");
                // Only while the task is still open; it may have been closed during the HTTP call.
                let Some(attempts): Option<i32> = sqlx::query_scalar(
                    "UPDATE tasks SET attempts = attempts + 1, note = $2, updated_at = now(),
                            status = CASE WHEN attempts + 1 >= $3 THEN 'failed' ELSE status END
                     WHERE id = $1 AND status = 'open' AND ticket_ref = '' RETURNING attempts",
                )
                .bind(row.id)
                .bind(format!("Ticket konnte nicht angelegt werden: {err}"))
                .bind(MAX_ATTEMPTS)
                .fetch_optional(&st.pool)
                .await?
                else {
                    continue;
                };
                if attempts >= MAX_ATTEMPTS {
                    let mut conn = st.pool.acquire().await?;
                    let admins = approvals::admins(&mut conn).await?;
                    notify::queue(
                        &mut conn,
                        &admins,
                        &format!("Ticketsystem: Aufgabe #{} fehlgeschlagen", row.id),
                        &format!("Für „{}“ bei {} ließ sich kein Ticket anlegen: {err}", row.title, row.person_name),
                        &notify::link(&st.config, "umsetzung"),
                    )
                    .await?;
                }
            }
        }
    }
    if created + failed + obsolete > 0 {
        let (state, mut detail) = if failed > 0 {
            ("error", format!("{failed} von {} fehlgeschlagen · {last_error}", created + failed + obsolete))
        } else {
            ("ok", format!("{created} Tickets angelegt"))
        };
        if obsolete > 0 {
            detail.push_str(&format!(" · {obsolete} überholt (Aufgabe inzwischen geschlossen)"));
        }
        let mut conn = st.pool.acquire().await?;
        crate::runs::record(&mut conn, "ticket", None, ticket.kind.label(), state, &detail).await?;
    }
    Ok(())
}

async fn poll_tickets(st: &AppState, ticket: &TicketConfig) -> Result<(), sqlx::Error> {
    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        "SELECT id, ticket_ref, title, person_name FROM tasks WHERE mode = 'ticket' AND status = 'sent' AND ticket_ref <> '' ORDER BY id LIMIT 200",
    )
    .fetch_all(&st.pool)
    .await?;
    let checked = rows.len();
    let mut errors = Vec::new();
    let session = match ticket.kind {
        TicketKind::Otrs if checked > 0 => {
            otrs_session(&st.http, ticket).await.map_err(|err| errors.push(format!("Anmeldung: {err}"))).ok()
        }
        _ => None,
    };
    for (id, reference, title, person) in rows {
        if ticket.kind == TicketKind::Otrs && session.is_none() {
            break;
        }
        match status(&st.http, ticket, session.as_deref().unwrap_or(""), &reference).await {
            Ok(Remote::Open) => {}
            Ok(Remote::Done(note)) => {
                let mut tx = st.pool.begin().await?;
                let done =
                    fulfil::complete(&mut tx, id, &format!("{} {reference}", ticket.kind.label()), &note).await?;
                tx.commit().await?;
                if done {
                    audit::record(st, "System", "umsetzung_erledigt", &format!("#{id} „{title}“ bei {person}: {note}"))
                        .await?;
                }
            }
            Ok(Remote::Failed(note)) => {
                let mut tx = st.pool.begin().await?;
                let failed = fulfil::fail(&mut tx, id, &format!("{} {reference}", ticket.kind.label()), &note).await?;
                tx.commit().await?;
                if failed {
                    audit::record(
                        st,
                        "System",
                        "umsetzung_fehlgeschlagen",
                        &format!("#{id} „{title}“ bei {person}: {note}"),
                    )
                    .await?;
                }
            }
            Err(err) => {
                tracing::warn!("Status of ticket {reference} not retrievable: {err}");
                errors.push(format!("{reference}: {err}"));
            }
        }
    }
    if checked > 0 {
        let (state, detail) = if errors.is_empty() {
            ("ok", format!("{checked} Tickets abgefragt"))
        } else {
            ("error", format!("{} von {checked} nicht abrufbar · {}", errors.len(), errors[0]))
        };
        let mut conn = st.pool.acquire().await?;
        crate::runs::record(&mut conn, "ticket", None, ticket.kind.label(), state, &detail).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::jira_text;

    #[test]
    fn jira_description_shows_no_links_from_names() {
        let text =
            jira_text("Person: [Hier klicken|https://boese.example] !https://x.example/p.png! www.boese.example");
        assert!(!text.contains("://") && !text.contains("www."), "{text}");
        assert_eq!(
            text.replace('\u{2060}', ""),
            "Person: \\[Hier klicken\\|https://boese.example\\] \\!https://x.example/p.png\\! www.boese.example"
        );
        assert_eq!(jira_text("Recht: Team IT"), "Recht: Team IT");
    }
}
