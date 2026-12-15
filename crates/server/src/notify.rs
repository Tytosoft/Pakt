//! Notifications. Every message first lands in the `notifications` table (in the same
//! transaction as the change), appears in the UI and is sent by email in the background
//! if a mail server is configured and the account has an address. Messages
//! without an account go to a Teams channel (workflow webhook), if configured.
//!
//! Reminders and escalations are created by the hourly maintenance.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use sqlx::{PgConnection, PgPool};

use crate::approvals;
use crate::config::Config;
use crate::live::Live;

/// Message to accounts.
pub async fn queue(
    conn: &mut PgConnection,
    accounts: &[i64],
    subject: &str,
    body: &str,
    link: &str,
) -> Result<(), sqlx::Error> {
    if accounts.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO notifications (account_id, subject, body, link)
         SELECT DISTINCT unnest($1::bigint[]), $2, $3, $4",
    )
    .bind(accounts)
    .bind(subject)
    .bind(body)
    .bind(link)
    .execute(conn)
    .await?;
    Ok(())
}

/// Message for the Teams channel.
pub async fn channel(conn: &mut PgConnection, subject: &str, body: &str, link: &str) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO notifications (account_id, subject, body, link) VALUES (NULL, $1, $2, $3)")
        .bind(subject)
        .bind(body)
        .bind(link)
        .execute(conn)
        .await?;
    Ok(())
}

/// `true` on the first call with this key, `false` afterwards. Against duplicate reminders.
pub async fn once(conn: &mut PgConnection, key: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query("INSERT INTO notification_keys (key) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(key)
        .execute(conn)
        .await?
        .rows_affected()
        == 1)
}

/// Link into the UI, e.g. `#antraege`.
pub fn link(config: &Config, page: &str) -> String {
    format!("{}/#{page}", config.base_url.trim_end_matches('/'))
}

// ---------------------------------------------------------------- Sending

struct Outgoing {
    id: i64,
    account_id: Option<i64>,
    subject: String,
    body: String,
    link: String,
    email: Option<String>,
    notify_email: Option<bool>,
}

async fn mark(pool: &PgPool, id: i64, error: Option<&str>, done: bool) -> Result<(), sqlx::Error> {
    if done {
        sqlx::query("UPDATE notifications SET sent_at = now(), send_error = $2 WHERE id = $1")
            .bind(id)
            .bind(error.unwrap_or(""))
            .execute(pool)
            .await?;
    } else {
        sqlx::query("UPDATE notifications SET send_attempts = send_attempts + 1, send_error = $2 WHERE id = $1")
            .bind(id)
            .bind(error.unwrap_or(""))
            .execute(pool)
            .await?;
    }
    Ok(())
}

fn text_body(item: &Outgoing) -> String {
    let mut text = item.body.clone();
    if !item.link.is_empty() {
        text.push_str(&format!("\n\nIn Pakt öffnen: {}", item.link));
    }
    text.push_str("\n\n-- \nDiese Nachricht hat Pakt automatisch verschickt. Benachrichtigungen per E-Mail lassen sich unter „Mein Konto“ abschalten.");
    text
}

fn transport(live: &Live) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let url = live.smtp_url.as_deref().ok_or("kein Mailserver eingerichtet")?;
    Ok(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)
        .map_err(|e| e.to_string())?
        .timeout(Some(Duration::from_secs(15)))
        .build())
}

/// Connection (including TLS and login) without a message.
pub async fn check_mail(live: &Live) -> Result<(), String> {
    match transport(live)?.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err("der Mailserver nimmt die Verbindung nicht an".into()),
        Err(err) => Err(err.to_string()),
    }
}

async fn send_mail(live: &Live, to: &str, item: &Outgoing) -> Result<(), String> {
    let transport = transport(live)?;
    let message = Message::builder()
        .from(live.mail_from.parse().map_err(|_| "Der Absender ist keine gültige Adresse".to_string())?)
        .to(to.parse().map_err(|_| format!("ungültige Adresse {to}"))?)
        .subject(format!("Pakt: {}", item.subject))
        .header(ContentType::TEXT_PLAIN)
        .body(text_body(item))
        .map_err(|e| e.to_string())?;
    transport.send(message).await.map(|_| ()).map_err(|e| e.to_string())
}

/// Plain mail without a notification in Pakt (e.g. the daily anchor of the audit log chain).
pub async fn send_plain(live: &Live, to: &str, subject: &str, body: &str) -> Result<(), String> {
    let item = Outgoing {
        id: 0,
        account_id: None,
        subject: subject.into(),
        body: body.into(),
        link: String::new(),
        email: None,
        notify_email: None,
    };
    send_mail(live, to, &item).await
}

/// Test message to the Teams channel (Administration → Settings).
pub async fn test_teams(client: &reqwest::Client, webhook: &str) -> Result<(), String> {
    let item = Outgoing {
        id: 0,
        account_id: None,
        subject: "Testnachricht".into(),
        body: "Diese Nachricht bestätigt, dass Pakt in diesen Kanal schreiben kann.".into(),
        link: String::new(),
        email: None,
        notify_email: None,
    };
    send_teams(client, webhook, &item).await
}

/// Breaks bare addresses ("https://…", "www.…") with an invisible word joiner so that Teams and Jira
/// do not turn user text into clickable links.
pub(crate) fn defang_urls(text: &str) -> String {
    text.replace("://", ":\u{2060}//").replace("www.", "www\u{2060}.")
}

/// Text for an Adaptive Card: Teams renders Markdown, titles and names come from users.
/// "[Approve here](https://…)" would otherwise be a disguised link (phishing).
fn card_text(text: &str) -> String {
    defang_urls(&text.replace("](", "]\u{2060}("))
}

async fn send_teams(client: &reqwest::Client, webhook: &str, item: &Outgoing) -> Result<(), String> {
    let mut actions = Vec::new();
    if !item.link.is_empty() {
        actions.push(serde_json::json!({ "type": "Action.OpenUrl", "title": "In Pakt öffnen", "url": item.link }));
    }
    let card = serde_json::json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [
                    { "type": "TextBlock", "text": card_text(&item.subject), "weight": "Bolder", "wrap": true },
                    { "type": "TextBlock", "text": card_text(&item.body), "wrap": true }
                ],
                "actions": actions
            }
        }]
    });
    // The webhook URL is itself a secret: not in error messages.
    let response = client.post(webhook).json(&card).send().await.map_err(|e| e.without_url().to_string())?;
    if response.status().is_success() { Ok(()) } else { Err(format!("Teams antwortet {}", response.status())) }
}

async fn deliver(pool: &PgPool, live: &Live, client: &reqwest::Client) -> Result<(), sqlx::Error> {
    let rows: Vec<(i64, Option<i64>, String, String, String, Option<String>, Option<bool>)> = sqlx::query_as(
        "SELECT n.id, n.account_id, n.subject, n.body, n.link, a.email, a.notify_email
         FROM notifications n LEFT JOIN accounts a ON a.id = n.account_id
         WHERE n.sent_at IS NULL AND n.send_attempts < 5 AND n.created_at > now() - interval '1 day'
         ORDER BY n.id LIMIT 50",
    )
    .fetch_all(pool)
    .await?;
    for (id, account_id, subject, body, link, email, notify_email) in rows {
        let item = Outgoing { id, account_id, subject, body, link, email, notify_email };
        match item.account_id {
            None => match live.teams_webhook.as_deref() {
                None => mark(pool, item.id, Some("kein Teams-Kanal eingerichtet"), true).await?,
                Some(webhook) => match send_teams(client, webhook, &item).await {
                    Ok(()) => mark(pool, item.id, None, true).await?,
                    Err(err) => {
                        tracing::warn!("Teams message {} not delivered: {err}", item.id);
                        mark(pool, item.id, Some(&err), false).await?;
                    }
                },
            },
            Some(_) => {
                let address = item.email.clone().unwrap_or_default();
                if address.is_empty() || item.notify_email == Some(false) {
                    mark(pool, item.id, Some("nur in Pakt"), true).await?;
                } else if live.smtp_url.is_none() {
                    mark(pool, item.id, Some("kein Mailserver eingerichtet"), true).await?;
                } else {
                    match send_mail(live, &address, &item).await {
                        Ok(()) => mark(pool, item.id, None, true).await?,
                        Err(err) => {
                            tracing::warn!("Email {} not delivered: {err}", item.id);
                            mark(pool, item.id, Some(&err), false).await?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Sends whatever is in the queue every 15 seconds.
pub fn spawn_worker(st: crate::state::AppState) {
    tokio::spawn(async move {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().unwrap_or_default();
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            if let Err(err) = deliver(&st.pool, &st.live(), &client).await {
                tracing::error!("Sending notifications failed: {err}");
            }
        }
    });
}

// ---------------------------------------------------------------- Reminders (maintenance)

/// Runs in maintenance as the owner role in maintenance mode. Returns audit log entries.
pub async fn reminders(
    conn: &mut PgConnection,
    config: &Config,
    live: &Live,
) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let mut entries = Vec::new();
    let requests_link = link(config, "antraege");

    // Open requests: first remind, then escalate.
    let due: Vec<(i64, String, String, i32, bool, bool)> = sqlx::query_as(
        "SELECT r.id, COALESCE(c.title, regexp_replace('Rolle ' || ro.name, '^Rolle Rolle ', 'Rolle '), r.target_name), p.name,
                (current_date - r.created_at::date)::int,
                r.reminded_at IS NULL AND r.created_at < now() - make_interval(days => $1),
                r.escalated_at IS NULL AND r.created_at < now() - make_interval(days => $2)
         FROM requests r JOIN persons p ON p.id = r.person_id
         LEFT JOIN catalog c ON c.id = r.catalog_id LEFT JOIN roles ro ON ro.id = r.role_id
         WHERE r.status = 'open'
           AND ((r.reminded_at IS NULL AND r.created_at < now() - make_interval(days => $1))
             OR (r.escalated_at IS NULL AND r.created_at < now() - make_interval(days => $2)))",
    )
    .bind(live.remind_days)
    .bind(live.escalate_days)
    .fetch_all(&mut *conn)
    .await?;
    for (id, what, person, days, remind, escalate) in due {
        let Some(ctx) = approvals::load_ctx(&mut *conn, id).await? else { continue };
        if escalate {
            let mut to = approvals::admins(&mut *conn).await?;
            to.extend(approvals::recipients(&mut *conn, &ctx).await?);
            let subject = format!("Eskalation: Antrag #{id} wartet seit {days} Tagen");
            let body = format!("„{what}“ für {person} ist seit {days} Tagen offen. Es fehlt: {}.", ctx.waiting_for());
            queue(&mut *conn, &to, &subject, &body, &requests_link).await?;
            channel(&mut *conn, &subject, &body, &requests_link).await?;
            sqlx::query(
                "UPDATE requests SET escalated_at = now(), reminded_at = COALESCE(reminded_at, now()) WHERE id = $1",
            )
            .bind(id)
            .execute(&mut *conn)
            .await?;
            entries.push(("antrag_eskaliert", format!("#{id} „{what}“ für {person}, offen seit {days} Tagen")));
        } else if remind {
            let to = approvals::recipients(&mut *conn, &ctx).await?;
            let subject = format!("Erinnerung: Antrag #{id} wartet auf dich");
            let body = format!("„{what}“ für {person} wartet seit {days} Tagen. Es fehlt: {}.", ctx.waiting_for());
            queue(&mut *conn, &to, &subject, &body, &requests_link).await?;
            sqlx::query("UPDATE requests SET reminded_at = now() WHERE id = $1").bind(id).execute(&mut *conn).await?;
        }
    }

    // Recertifications: one week and three days before the due date and when overdue, to the
    // reviewers with open entries; overdue ones additionally to the administrators.
    let reviews: Vec<(i64, i64, String, String, bool, bool)> = sqlx::query_as(
        "SELECT v.id, v.area_id, v.title, to_char(v.due_date, 'DD.MM.YYYY'), v.due_date < current_date, v.due_date <= current_date + 3
         FROM reviews v
         WHERE v.closed_at IS NULL AND v.due_date <= current_date + 7
           AND EXISTS (SELECT 1 FROM review_items i WHERE i.review_id = v.id AND i.decision IS NULL)",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (id, area_id, title, due, overdue, soon) in reviews {
        let stage = if overdue {
            "overdue"
        } else if soon {
            "due"
        } else {
            "week"
        };
        if once(&mut *conn, &format!("review:{id}:{stage}")).await? {
            let mut to = crate::routes::reviews::reviewers(&mut *conn, id, area_id, true).await?;
            if overdue {
                to.extend(approvals::admins(&mut *conn).await?);
            }
            let subject = if overdue {
                format!("Rezertifizierung überfällig: {title}")
            } else {
                format!("Rezertifizierung fällig am {due}: {title}")
            };
            let body = format!("In „{title}“ sind noch Einträge offen. Fällig am {due}.");
            queue(&mut *conn, &to, &subject, &body, &link(config, &format!("pruefung{id}"))).await?;
        }
    }

    // Time-limited rights: one week before, to the person and the managers.
    let expiring: Vec<(i64, String, String, String, Option<i64>, Option<i64>, i64)> = sqlx::query_as(
        "SELECT g.id, c.title, p.name, to_char(g.valid_until, 'DD.MM.YYYY'),
                (SELECT a.id FROM accounts a WHERE a.person_id = p.id AND a.active),
                (SELECT a.id FROM accounts a WHERE a.person_id = p.manager_id AND a.active),
                p.id
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN catalog c ON c.id = g.catalog_id
         WHERE g.role_id IS NULL AND p.left_at IS NULL AND g.valid_until BETWEEN current_date AND current_date + 7",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (grant_id, title, person, until, own, manager, person_id) in expiring {
        if once(&mut *conn, &format!("grant:{grant_id}:{until}")).await? {
            let to: Vec<i64> = own.into_iter().chain(manager).collect();
            let subject = format!("Läuft ab am {until}: {title}");
            let body = format!(
                "„{title}“ von {person} ist bis {until} befristet. Wird es weiter gebraucht, bitte rechtzeitig neu beantragen."
            );
            queue(&mut *conn, &to, &subject, &body, &link(config, &format!("person{person_id}"))).await?;
        }
    }

    // External staff: two weeks before contract end, to the sponsor.
    let externals: Vec<(i64, String, String, Option<i64>)> = sqlx::query_as(
        "SELECT p.id, p.name, to_char(p.exit_date, 'DD.MM.YYYY'),
                (SELECT a.id FROM accounts a WHERE a.person_id = p.sponsor_id AND a.active)
         FROM persons p
         WHERE p.kind = 'external' AND p.left_at IS NULL AND p.exit_date BETWEEN current_date AND current_date + 14",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (person_id, name, until, sponsor) in externals {
        if let Some(sponsor) = sponsor
            && once(&mut *conn, &format!("external:{person_id}:{until}")).await?
        {
            let subject = format!("Externer Zugang endet am {until}: {name}");
            let body = format!(
                "Der Zugang von {name} endet am {until}. Soll er weiterlaufen, bitte als Sponsor das Enddatum verlängern."
            );
            queue(&mut *conn, &[sponsor], &subject, &body, &link(config, &format!("person{person_id}"))).await?;
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::card_text;

    #[test]
    fn teams_cards_show_no_links_from_user_text() {
        let text = card_text("Bitte [hier freigeben](https://boese.example/login) – danke");
        assert!(!text.contains("]("), "{text}");
        // Looks the same: only an invisible word joiner is added.
        assert!(!text.contains("://"), "{text}");
        assert_eq!(text.replace('\u{2060}', ""), "Bitte [hier freigeben](https://boese.example/login) – danke");
        assert_eq!(card_text("Antrag „Team IT“ für Nina Vogel"), "Antrag „Team IT“ für Nina Vogel");
    }
}
