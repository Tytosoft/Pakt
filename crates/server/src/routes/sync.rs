//! Reconciliation with the target systems: orphaned accounts, unused rights, folder rights and mailboxes.
//! Based on the agent's snapshots. People only appear if the account may see them
//! (row-level security); accounts without a person and folder rights are only seen by administrators and whoever sees
//! the top-level company.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use model::dto::{
    AclEntry, AclPath, DirAccountView, LinkInput, MailboxRow, NamedId, OrphansPage, PersonKind, PersonWithoutAccount,
    ResourcesPage, SnapshotInfo, System, UnusedPage, UnusedRow,
};

use super::clean_text;
use crate::audit;
use crate::auth::{Admin, Viewer};
use crate::db::{self, scoped};
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;

pub async fn snapshot_infos(conn: &mut sqlx::PgConnection) -> ApiResult<Vec<SnapshotInfo>> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT s.system, c.name, to_char(s.at, 'DD.MM.YYYY HH24:MI'), s.counts
         FROM snapshot_systems s JOIN connectors c ON c.id = s.connector_id ORDER BY s.system",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(system, connector, at, counts)| SnapshotInfo { system, connector, at, counts }).collect())
}

/// Status of the reported systems (for the reconciliation header).
pub async fn systems(State(st): State<AppState>, _viewer: Viewer) -> ApiResult<Json<Vec<SnapshotInfo>>> {
    let mut conn = st.pool.acquire().await?;
    Ok(Json(snapshot_infos(&mut conn).await?))
}

/// Does the account see everything that is not assigned to a person? Administrators and whoever sees the top-level company.
pub(crate) async fn sees_unassigned(conn: &mut sqlx::PgConnection, viewer: &Viewer) -> ApiResult<bool> {
    if viewer.account.is_admin {
        return Ok(true);
    }
    let roots: Vec<i64> = sqlx::query_scalar("SELECT id FROM areas WHERE parent_id IS NULL").fetch_all(conn).await?;
    Ok(roots.iter().any(|root| viewer.level(*root).can_view()))
}

type AccountRowT =
    (i64, String, String, String, String, String, bool, String, String, Option<i64>, String, String, i64);

const ACCOUNT_SELECT: &str = "SELECT d.id, d.system, d.login, d.display_name, d.mail, d.employee_id, d.enabled,
        COALESCE(to_char(d.last_logon, 'DD.MM.YYYY'), 'nie'), COALESCE(to_char(d.created, 'DD.MM.YYYY'), ''),
        d.person_id, COALESCE(p.name, ''), d.match,
        (SELECT COUNT(*) FROM directory_members m WHERE m.system = d.system AND lower(m.login) = lower(d.login))
    FROM directory_accounts d LEFT JOIN persons p ON p.id = d.person_id";

fn account_view(row: AccountRowT) -> DirAccountView {
    let (
        id,
        system,
        login,
        display_name,
        mail,
        employee_id,
        enabled,
        last_logon,
        created,
        person_id,
        person_name,
        matched,
        groups,
    ) = row;
    DirAccountView {
        id,
        system,
        login,
        display_name,
        mail,
        employee_id,
        enabled,
        last_logon,
        created,
        person_id,
        person_name,
        matched,
        groups: groups as u32,
    }
}

/// Accounts of a person (for the person page).
pub async fn person_accounts(conn: &mut sqlx::PgConnection, person_id: i64) -> ApiResult<Vec<DirAccountView>> {
    let rows: Vec<AccountRowT> =
        sqlx::query_as(&format!("{ACCOUNT_SELECT} WHERE d.person_id = $1 ORDER BY d.system, d.login"))
            .bind(person_id)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().map(account_view).collect())
}

pub async fn orphans(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<OrphansPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let all = sees_unassigned(&mut tx, &viewer).await?;
    // With person: only visible people (the link via persons is filtered by row-level security).
    let still: Vec<AccountRowT> = sqlx::query_as(&format!(
        "{ACCOUNT_SELECT} WHERE d.enabled AND p.id IS NOT NULL
           AND (p.left_at IS NOT NULL OR (p.suspended_from <= current_date AND (p.suspended_until IS NULL OR p.suspended_until >= current_date)))
         ORDER BY p.name, d.system"
    ))
    .fetch_all(&mut *tx)
    .await?;
    let (unmatched, ignored) = if all {
        let unmatched: Vec<AccountRowT> = sqlx::query_as(&format!(
            "{ACCOUNT_SELECT} WHERE d.enabled AND d.person_id IS NULL AND d.match = '' ORDER BY d.system, d.login"
        ))
        .fetch_all(&mut *tx)
        .await?;
        let ignored: Vec<AccountRowT> =
            sqlx::query_as(&format!("{ACCOUNT_SELECT} WHERE d.match = 'ohne Person' ORDER BY d.system, d.login"))
                .fetch_all(&mut *tx)
                .await?;
        (unmatched, ignored)
    } else {
        (Vec::new(), Vec::new())
    };
    // People without an account in a reported directory. Technical accounts and people before their start do not count.
    let missing: Vec<(i64, String, String, String, String, String, Vec<String>)> = sqlx::query_as(
        "SELECT p.id, p.name, a.name, p.personnel_no, p.email, p.kind,
                ARRAY(SELECT s.system FROM snapshot_systems s
                      WHERE s.system IN ('ad', 'entra')
                        AND NOT EXISTS (SELECT 1 FROM directory_accounts d WHERE d.person_id = p.id AND d.system = s.system)
                      ORDER BY s.system)
         FROM persons p JOIN areas a ON a.id = p.area_id
         WHERE p.left_at IS NULL AND p.kind <> 'technical' AND p.entry_date <= current_date
         ORDER BY p.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let without_account = missing
        .into_iter()
        .filter(|row| !row.6.is_empty())
        .map(|(person_id, name, area_name, personnel_no, email, kind, missing)| PersonWithoutAccount {
            person_id,
            name,
            area_name,
            personnel_no,
            email,
            kind: PersonKind::parse(&kind),
            missing: missing.iter().map(|s| System::parse(s).label().to_string()).collect(),
        })
        .collect();
    let persons: Vec<NamedId> = if viewer.account.is_admin {
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, name FROM persons WHERE anonymized_at IS NULL ORDER BY name")
                .fetch_all(&mut *tx)
                .await?;
        rows.into_iter().map(|(id, name)| NamedId { id, name }).collect()
    } else {
        Vec::new()
    };
    let systems = snapshot_infos(&mut tx).await?;
    Ok(Json(OrphansPage {
        unmatched: unmatched.into_iter().map(account_view).collect(),
        without_account,
        still_enabled: still.into_iter().map(account_view).collect(),
        ignored: ignored.into_iter().map(account_view).collect(),
        persons,
        systems,
    }))
}

/// Assign an account to a person by hand or deliberately mark it as "without person" (e.g. service accounts).
pub async fn link(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<LinkInput>,
) -> ApiResult<StatusCode> {
    if !matches!(input.system.as_str(), "ad" | "entra") {
        return Err(ApiError::invalid("Unbekanntes Verzeichnis."));
    }
    let login = clean_text(&input.login, "Das Konto", 1, 256)?;
    let note = clean_text(&input.note, "Die Notiz", 0, 200)?;
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let person: Option<String> = match input.person_id {
        Some(id) => Some(
            sqlx::query_scalar("SELECT name FROM persons WHERE id = $1")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(ApiError::not_found)?,
        ),
        None => None,
    };
    sqlx::query(
        "INSERT INTO directory_links (system, login, person_id, note, by_name) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (system, login) DO UPDATE SET person_id = EXCLUDED.person_id, note = EXCLUDED.note, by_name = EXCLUDED.by_name, at = now()",
    )
    .bind(&input.system)
    .bind(&login)
    .bind(input.person_id)
    .bind(&note)
    .bind(admin.name())
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT bt_match_directory()").execute(&mut *tx).await?;
    sqlx::query("SELECT bt_refresh_drifts()").execute(&mut *tx).await?;
    tx.commit().await?;
    let what = match person {
        Some(name) => format!("{} {login} gehört zu {name}", input.system),
        None => format!(
            "{} {login} bewusst ohne Person{}",
            input.system,
            if note.is_empty() { String::new() } else { format!(" ({note})") }
        ),
    };
    audit::record(&st, admin.name(), "konto_zugeordnet", &what).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unlink(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<LinkInput>,
) -> ApiResult<StatusCode> {
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let removed = sqlx::query("DELETE FROM directory_links WHERE system = $1 AND lower(login) = lower($2)")
        .bind(&input.system)
        .bind(&input.login)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(ApiError::not_found());
    }
    sqlx::query("SELECT bt_match_directory()").execute(&mut *tx).await?;
    sqlx::query("SELECT bt_refresh_drifts()").execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&st, admin.name(), "konto_zuordnung_geloest", &format!("{} {}", input.system, input.login)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Rights nobody has used for a long time: by use of the group, if reported, otherwise by the
/// last login of the account in the target system.
pub async fn unused(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<UnusedPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    let days = db::setting(&mut tx, "unused_days", 90).await?;
    let rows: Vec<(i64, String, i64, String, i64, String, String, String, Option<i64>, Option<String>, Option<i32>, String)> =
        sqlx::query_as(
            "WITH grants AS (
                 SELECT DISTINCT ON (g.person_id, g.catalog_id) g.person_id, g.catalog_id, g.role_id,
                        COALESCE(regexp_replace('Rolle ' || r.name, '^Rolle Rolle ', 'Rolle '), NULLIF(g.source, ''), 'direkt') AS source
                 FROM person_grants g LEFT JOIN roles r ON r.id = g.role_id
                 ORDER BY g.person_id, g.catalog_id, g.role_id NULLS FIRST),
             usage AS (
                 SELECT gr.person_id, gr.catalog_id,
                        (SELECT max(m.last_used) FROM directory_members m JOIN directory_accounts d
                            ON d.system = m.system AND lower(d.login) = lower(m.login)
                         WHERE d.person_id = gr.person_id AND lower(m.group_name) = lower(c.target)) AS used,
                        (SELECT max(d.last_logon) FROM directory_accounts d
                         WHERE d.person_id = gr.person_id
                           AND d.system = CASE c.system WHEN 'files' THEN 'ad' WHEN 'exchange' THEN 'entra' ELSE c.system END) AS logon,
                        EXISTS (SELECT 1 FROM directory_accounts d WHERE d.person_id = gr.person_id
                                AND d.system = CASE c.system WHEN 'files' THEN 'ad' WHEN 'exchange' THEN 'entra' ELSE c.system END) AS known
                 FROM grants gr JOIN catalog c ON c.id = gr.catalog_id
                 WHERE c.system IN ('ad', 'entra', 'files', 'exchange'))
             SELECT p.id, p.name, p.area_id, a.name, c.id, c.title, c.system, gr.source, gr.role_id,
                    to_char(COALESCE(u.used, u.logon), 'DD.MM.YYYY'),
                    (current_date - COALESCE(u.used, u.logon)::date)::int,
                    CASE WHEN u.used IS NOT NULL THEN 'Nutzung der Gruppe' ELSE 'letzte Anmeldung' END
             FROM usage u
             JOIN grants gr ON gr.person_id = u.person_id AND gr.catalog_id = u.catalog_id
             JOIN persons p ON p.id = u.person_id AND p.left_at IS NULL
             JOIN areas a ON a.id = p.area_id
             JOIN catalog c ON c.id = u.catalog_id
             WHERE u.known AND p.entry_date <= current_date - $1::int
               AND (COALESCE(u.used, u.logon) IS NULL OR COALESCE(u.used, u.logon) < now() - make_interval(days => $1::int))
             ORDER BY COALESCE(u.used, u.logon) NULLS FIRST, p.name, c.title",
        )
        .bind(days as i32)
        .fetch_all(&mut *tx)
        .await?;
    let own = viewer.account.person_id;
    let rows = rows
        .into_iter()
        .filter(|row| viewer.level(row.2).can_view())
        .map(
            |(
                person_id,
                person_name,
                area_id,
                area_name,
                catalog_id,
                title,
                system,
                source,
                role_id,
                last,
                days,
                basis,
            )| {
                let level = viewer.level(area_id);
                let mine = own == Some(person_id);
                UnusedRow {
                    person_id,
                    person_name,
                    area_name,
                    catalog_id,
                    title,
                    system: System::parse(&system),
                    source,
                    role_id,
                    last_used: last.unwrap_or_else(|| "nie".into()),
                    days: days.map(|d| d.max(0) as u32),
                    basis,
                    can_request: role_id.is_none() && level.can_request() && !mine,
                }
            },
        )
        .collect();
    let systems = snapshot_infos(&mut tx).await?;
    Ok(Json(UnusedPage { days: days as u32, rows, systems }))
}

/// Folder rights and mailbox rights related to the catalogue.
pub async fn resources(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<ResourcesPage>> {
    let mut tx = scoped(&st.pool, viewer.account.id).await?;
    if !sees_unassigned(&mut tx, &viewer).await? {
        return Err(ApiError::forbidden(
            "Ordner- und Postfachrechte sehen Administratoren und wer die oberste Firma sieht.",
        ));
    }
    let acls: Vec<(String, String, String, String, bool, bool, String)> = sqlx::query_as(
        "SELECT f.path, f.identity, f.kind, f.rights, f.inherited, f.deny,
                COALESCE((SELECT string_agg(c.title, ', ' ORDER BY c.title) FROM catalog c
                          WHERE c.system = 'files' AND c.target <> ''
                            AND (lower(f.identity) = lower(c.target)
                                 OR right(lower(f.identity), length(c.target) + 1) = '\\' || lower(c.target))), '')
         FROM file_acls f ORDER BY lower(f.path), f.inherited, f.kind, f.identity",
    )
    .fetch_all(&mut *tx)
    .await?;
    let catalog_paths: Vec<(String, String)> =
        sqlx::query_as("SELECT lower(tech), title FROM catalog WHERE system = 'files' ORDER BY title")
            .fetch_all(&mut *tx)
            .await?;
    let mut folders: BTreeMap<String, AclPath> = BTreeMap::new();
    for (path, identity, kind, rights, inherited, deny, catalog) in acls {
        let entry = folders.entry(path.to_lowercase()).or_insert_with(|| AclPath {
            path: path.clone(),
            entries: Vec::new(),
            findings: 0,
            catalog: catalog_paths.iter().filter(|(p, _)| *p == path.to_lowercase()).map(|(_, t)| t.clone()).collect(),
        });
        let finding = match kind.as_str() {
            _ if inherited || deny => String::new(),
            "user" => "Benutzer direkt in der ACL".to_string(),
            "everyone" => format!("„{identity}“ hat Zugriff"),
            "orphan" => "verwaiste SID".to_string(),
            _ => String::new(),
        };
        if !finding.is_empty() {
            entry.findings += 1;
        }
        entry.entries.push(AclEntry { identity, kind, rights, inherited, deny, catalog, finding });
    }
    let perms: Vec<(String, String, String, Option<i64>, String, String, bool)> = sqlx::query_as(
        "SELECT mp.mailbox, mp.login, mp.\"right\", p.id, COALESCE(p.name, ''), COALESCE(c.title, ''),
                EXISTS (SELECT 1 FROM person_grants g WHERE g.person_id = p.id AND g.catalog_id = c.id)
         FROM mailbox_perms mp
         LEFT JOIN directory_accounts d ON d.system = 'entra' AND lower(d.login) = lower(mp.login)
         LEFT JOIN persons p ON p.id = COALESCE(d.person_id, (SELECT min(x.id) FROM persons x WHERE lower(x.email) = lower(mp.login)))
         LEFT JOIN catalog c ON c.system = 'exchange' AND lower(c.target) = lower(mp.mailbox || ':' || mp.\"right\")
         ORDER BY mp.mailbox, mp.\"right\", mp.login",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mailboxes = perms
        .into_iter()
        .map(|(mailbox, login, right, person_id, person_name, catalog, covered)| MailboxRow {
            mailbox,
            login,
            right,
            person_id,
            person_name,
            catalog,
            covered,
        })
        .collect();
    let systems = snapshot_infos(&mut tx).await?;
    Ok(Json(ResourcesPage { folders: folders.into_values().collect(), mailboxes, systems }))
}
