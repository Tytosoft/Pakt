//! Data protection: subject access report for a person (Art. 15 GDPR) as JSON and the status of retention periods.
//! The report is available to administrators, anyone with "Manage" in the area and anyone with the extra
//! level "Data protection". Every report is recorded in the audit log.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use model::access::Duty;
use model::dto::{PrivacyPage, RetentionCandidate, RetentionSettings};
use serde_json::{Value, json};

use crate::audit;
use crate::auth::{Admin, Viewer};
use crate::db::{self, scoped_duty};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

/// Rows of a query as JSON objects (column names as keys).
async fn rows(conn: &mut sqlx::PgConnection, sql: &str, id: i64) -> ApiResult<Value> {
    let values: Vec<Value> =
        sqlx::query_scalar(&format!("SELECT to_jsonb(x) FROM ({sql}) x")).bind(id).fetch_all(conn).await?;
    Ok(Value::Array(values))
}

pub async fn disclosure(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<Response> {
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Privacy]).await?;
    let person: Option<(i64, String, bool)> =
        sqlx::query_as("SELECT area_id, name, anonymized_at IS NOT NULL FROM persons WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (area_id, name, anonymized) = person.ok_or_else(ApiError::not_found)?;
    if !(viewer.level(area_id).can_manage() || viewer.duty(area_id, Duty::Privacy)) {
        return Err(if viewer.level(area_id).can_view() {
            ApiError::forbidden("Eine Auskunft erstellt, wer im Bereich „Verwalten“ oder „Datenschutz“ hat.")
        } else {
            ApiError::not_found()
        });
    }
    let master = rows(
        &mut tx,
        "SELECT p.id, p.name, p.email, p.kind, p.personnel_no, a.name AS bereich, p.dept AS abteilung, p.function AS funktion,
                p.location AS standort, p.cost_center AS kostenstelle, p.contract AS vertragsart, p.manager AS vorgesetzte,
                m.name AS vorgesetzte_person, s.name AS sponsor, p.entry_date AS eintritt, p.exit_date AS austritt,
                p.left_at AS ausgetreten_am, p.suspended_from AS ruht_ab, p.suspended_until AS ruht_bis, p.suspend_reason AS ruht_grund,
                p.status, p.anonymized_at AS anonymisiert_am
         FROM persons p JOIN areas a ON a.id = p.area_id
         LEFT JOIN persons m ON m.id = p.manager_id LEFT JOIN persons s ON s.id = p.sponsor_id WHERE p.id = $1",
        id,
    )
    .await?;
    let grants = rows(
        &mut tx,
        "SELECT c.title AS recht, c.system AS zielsystem, c.tech AS technisch, c.risk AS risiko,
                COALESCE(regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), NULLIF(g.source, ''), 'direkt') AS herkunft, g.granted_by AS vergeben_von,
                g.created_at AS seit, g.valid_until AS befristet_bis, g.expires_at AS freigeschaltet_bis, g.exception AS ausnahme,
                EXISTS (SELECT 1 FROM grant_effective e WHERE e.person_id = g.person_id AND e.catalog_id = g.catalog_id) AS umgesetzt
         FROM person_grants g JOIN catalog c ON c.id = g.catalog_id LEFT JOIN roles r ON r.id = g.role_id
         WHERE g.person_id = $1 ORDER BY c.title",
        id,
    )
    .await?;
    let roles = rows(
        &mut tx,
        "SELECT r.name AS rolle, pr.via AS zuordnung, pr.assigned_by AS zugeordnet_von, pr.created_at AS seit, pr.valid_until AS befristet_bis
         FROM person_roles pr JOIN roles r ON r.id = pr.role_id WHERE pr.person_id = $1 ORDER BY r.name",
        id,
    )
    .await?;
    let requests = rows(
        &mut tx,
        "SELECT r.id, r.created_at AS gestellt, r.change AS aenderung, COALESCE(NULLIF(r.target_name, ''), c.title) AS was,
                r.reason AS begruendung, r.requested_by_name AS gestellt_von, r.status, r.decided_by_name AS entschieden_von,
                r.decided_at AS entschieden_am, r.decision_reason AS grund_der_entscheidung, r.valid_until AS befristet_bis,
                (SELECT COALESCE(jsonb_agg(jsonb_build_object('von', k.name, 'am', k.at, 'text', k.text) ORDER BY k.at), '[]'::jsonb)
                 FROM request_comments k WHERE k.request_id = r.id) AS rueckfragen
         FROM requests r LEFT JOIN catalog c ON c.id = r.catalog_id WHERE r.person_id = $1 ORDER BY r.created_at",
        id,
    )
    .await?;
    let reviews = rows(
        &mut tx,
        "SELECT v.title AS pruefung, i.what AS was, i.decision AS entscheidung, i.note AS notiz, i.decided_by_name AS entschieden_von,
                i.decided_at AS entschieden_am
         FROM review_items i JOIN reviews v ON v.id = i.review_id WHERE i.person_id = $1 ORDER BY v.created_at",
        id,
    )
    .await?;
    let tasks = rows(
        &mut tx,
        "SELECT t.id, t.created_at AS angelegt, t.change AS aenderung, t.title AS recht, t.system AS zielsystem, t.mode AS weg,
                t.status, t.done_by AS erledigt_von, t.done_at AS erledigt_am, t.ticket_ref AS ticket
         FROM tasks t WHERE t.person_id = $1 ORDER BY t.created_at",
        id,
    )
    .await?;
    let directory = rows(
        &mut tx,
        "SELECT d.system AS verzeichnis, d.login AS konto, d.display_name AS anzeigename, d.mail AS e_mail, d.enabled AS aktiv,
                d.last_logon AS letzte_anmeldung, d.created AS angelegt, d.match AS zuordnung,
                ARRAY(SELECT m.group_name FROM directory_members m WHERE m.system = d.system AND lower(m.login) = lower(d.login) ORDER BY 1) AS gruppen
         FROM directory_accounts d WHERE d.person_id = $1 ORDER BY d.system",
        id,
    )
    .await?;
    let accounts = rows(
        &mut tx,
        "SELECT a.username AS benutzername, a.display_name AS anzeigename, a.email AS e_mail, a.created_at AS angelegt,
                a.last_login_at AS letzte_anmeldung, a.active AS aktiv, a.sso_subject IS NOT NULL AS mit_microsoft
         FROM accounts a WHERE a.person_id = $1",
        id,
    )
    .await?;
    let account_names: Vec<String> = sqlx::query_scalar("SELECT display_name FROM accounts WHERE person_id = $1")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    drop(tx);
    // Audit log entries that mention the name or come from one of the person's accounts.
    let needle = format!("%{}%", name.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let audit_rows: Vec<Value> = if anonymized {
        Vec::new()
    } else {
        sqlx::query_scalar(
            "SELECT jsonb_build_object('nr', id, 'zeit', at, 'wer', actor, 'aktion', action, 'details', detail)
             FROM audit WHERE detail ILIKE $1 OR actor = ANY ($2) ORDER BY id LIMIT 5000",
        )
        .bind(&needle)
        .bind(&account_names)
        .fetch_all(&st.pool)
        .await?
    };
    let stamp: String =
        sqlx::query_scalar("SELECT to_char(now(), 'YYYY-MM-DD\"T\"HH24:MI:SSOF')").fetch_one(&st.pool).await?;
    let retention = db::setting(&mut *st.pool.acquire().await?, "retention_months", 24).await?;
    let body = json!({
        "auskunft": {
            "erstellt": stamp,
            "erstellt_von": viewer.name(),
            "rechtsgrundlage": "Art. 15 DSGVO",
            "zweck": "Verwaltung von Zugriffsrechten (Beantragung, Freigabe, Umsetzung, Rezertifizierung, Nachweis)",
            "herkunft": "Personalabteilung (Stammdaten, Import), Anträge und Entscheidungen in Pakt, Momentaufnahmen aus den Zielsystemen",
            "empfaenger": "Umsetzende der Zielsysteme, Ticketsystem (falls eingerichtet), Prüfende der Rezertifizierung",
            "speicherdauer": format!("Stammdaten bis {retention} Monate nach dem Austritt, dann anonymisiert; Protokoll nach Löschkonzept"),
        },
        "stammdaten": master,
        "rechte": grants,
        "rollen": roles,
        "antraege": requests,
        "rezertifizierungen": reviews,
        "umsetzungsaufgaben": tasks,
        "konten_in_zielsystemen": directory,
        "konten_in_pakt": accounts,
        "protokoll": audit_rows,
    });
    audit::record(&st, viewer.name(), "auskunft_erstellt", &format!("Auskunft nach Art. 15 DSGVO für {name}")).await?;
    let file = format!("auskunft-person-{id}.json");
    Ok((
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\"")),
        ],
        serde_json::to_string_pretty(&body).unwrap_or_default(),
    )
        .into_response())
}

async fn settings_of(conn: &mut sqlx::PgConnection) -> ApiResult<RetentionSettings> {
    Ok(RetentionSettings {
        retention_months: db::setting(&mut *conn, "retention_months", 24).await? as u32,
        audit_retention_months: db::setting(&mut *conn, "audit_retention_months", 120).await? as u32,
        notification_retention_months: db::setting(&mut *conn, "notification_retention_months", 12).await? as u32,
        unused_days: db::setting(&mut *conn, "unused_days", 90).await? as u32,
    })
}

pub async fn page(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<PrivacyPage>> {
    if !viewer.any_duty(Duty::Privacy) {
        return Err(ApiError::forbidden("Die Löschfristen sehen Administratoren und wer „Datenschutz“ hat."));
    }
    let mut tx = scoped_duty(&st.pool, viewer.account.id, &[Duty::Privacy]).await?;
    let settings = settings_of(&mut tx).await?;
    let rows: Vec<(i64, i64, String, String, String, String)> = sqlx::query_as(
        "SELECT p.id, p.area_id, p.name, a.name, to_char(p.left_at, 'DD.MM.YYYY'),
                to_char(p.left_at + make_interval(months => $1), 'DD.MM.YYYY')
         FROM persons p JOIN areas a ON a.id = p.area_id
         WHERE p.left_at IS NOT NULL AND p.anonymized_at IS NULL
           AND p.left_at + make_interval(months => $1) < now() + interval '90 days'
         ORDER BY p.left_at",
    )
    .bind(settings.retention_months as i32)
    .fetch_all(&mut *tx)
    .await?;
    let anonymized: Vec<i64> =
        sqlx::query_scalar("SELECT area_id FROM persons WHERE anonymized_at IS NOT NULL").fetch_all(&mut *tx).await?;
    let people: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT id, area_id, name FROM persons WHERE anonymized_at IS NULL ORDER BY name")
            .fetch_all(&mut *tx)
            .await?;
    let oldest: Option<String> =
        sqlx::query_scalar("SELECT to_char(min(at), 'DD.MM.YYYY') FROM audit").fetch_one(&mut *tx).await?;
    drop(tx);
    let anchor =
        audit::anchor(&st).await?.map(|(id, _, at)| format!("Eintrag {id}, gesetzt am {at}")).unwrap_or_default();
    Ok(Json(PrivacyPage {
        upcoming: rows
            .into_iter()
            .filter(|row| viewer.sees_for(row.1, Duty::Privacy))
            .map(|(person_id, _, name, area_name, left, due)| RetentionCandidate {
                person_id,
                name,
                area_name,
                left,
                due,
            })
            .collect(),
        anonymized: anonymized.iter().filter(|area| viewer.sees_for(**area, Duty::Privacy)).count() as u32,
        audit_oldest: oldest.unwrap_or_default(),
        audit_anchor: anchor,
        can_edit: viewer.account.is_admin,
        persons: people
            .into_iter()
            .filter(|(_, area, _)| viewer.level(*area).can_manage() || viewer.duty(*area, Duty::Privacy))
            .map(|(id, _, name)| model::dto::NamedId { id, name })
            .collect(),
        settings,
    }))
}

pub async fn save_settings(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<RetentionSettings>,
) -> ApiResult<axum::response::Response> {
    let checks = [
        (input.retention_months, 6, 120, "Die Frist für Personen muss zwischen 6 und 120 Monaten liegen."),
        (input.audit_retention_months, 12, 240, "Die Frist für das Protokoll muss zwischen 12 und 240 Monaten liegen."),
        (
            input.notification_retention_months,
            1,
            60,
            "Die Frist für Benachrichtigungen muss zwischen 1 und 60 Monaten liegen.",
        ),
        (input.unused_days, 30, 365, "„Ungenutzt“ muss zwischen 30 und 365 Tagen liegen."),
    ];
    for (value, min, max, message) in checks {
        if !(min..=max).contains(&value) {
            return Err(ApiError::invalid(message));
        }
    }
    // "Unused" applies immediately; retention periods only after confirmation by a second administrator.
    sqlx::query("UPDATE settings SET value = $1 WHERE key = 'unused_days'")
        .bind(input.unused_days.to_string())
        .execute(&st.pool)
        .await?;
    let current: Vec<(String, String)> = sqlx::query_as(
        "SELECT key, value FROM settings WHERE key IN ('retention_months', 'audit_retention_months', 'notification_retention_months')",
    )
    .fetch_all(&st.pool)
    .await?;
    let now = |key: &str| current.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.parse::<i64>().ok()).unwrap_or(0);
    let changed = now("retention_months") != input.retention_months as i64
        || now("audit_retention_months") != input.audit_retention_months as i64
        || now("notification_retention_months") != input.notification_retention_months as i64;
    let mut outcome = None;
    if changed {
        let summary = format!(
            "Löschfristen: Personen {} Monate nach Austritt, Protokoll {} Monate, Benachrichtigungen {} Monate",
            input.retention_months, input.audit_retention_months, input.notification_retention_months
        );
        let payload = serde_json::json!({
            "retention_months": input.retention_months,
            "audit_retention_months": input.audit_retention_months,
            "notification_retention_months": input.notification_retention_months,
        });
        outcome = Some(
            super::changes::propose(&st, &admin, "retention", super::changes::Target::default(), payload, &summary)
                .await?,
        );
    }
    audit::record(&st, admin.name(), "fristen_geaendert", &format!("ungenutzt ab {} Tagen", input.unused_days)).await?;
    Ok(super::changes::reply(outcome))
}
