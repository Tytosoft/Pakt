//! Domain logic of rights management shared by routes and maintenance: dates,
//! rule-based role assignment, segregation of duties, time limits and exits.
//!
//! All functions work on an open transaction. At runtime that is a transaction
//! on behalf of an account (row-level security filters), in maintenance one of the owner role
//! in maintenance mode.

use model::dto::{PersonKind, RoleRule, SyncSummary};
use sqlx::PgConnection;

use crate::error::{ApiError, ApiResult};

// ---------------------------------------------------------------- Dates

/// Validate a date in the format `YYYY-MM-DD`. Empty means: no date.
pub fn parse_date(value: &str, label: &str) -> ApiResult<Option<String>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let bad = || ApiError::invalid(format!("{label}: bitte ein gültiges Datum angeben (JJJJ-MM-TT)."));
    let parts: Vec<&str> = value.split('-').collect();
    let shape_ok = parts.len() == 3
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts.iter().all(|part| part.chars().all(|c| c.is_ascii_digit()));
    if !shape_ok {
        return Err(bad());
    }
    let year: i32 = parts[0].parse().map_err(|_| bad())?;
    let month: u32 = parts[1].parse().map_err(|_| bad())?;
    let day: u32 = parts[2].parse().map_err(|_| bad())?;
    if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) {
        return Err(bad());
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day == 0 || day > days {
        return Err(bad());
    }
    Ok(Some(format!("{year:04}-{month:02}-{day:02}")))
}

/// Add the role prefix only if it is missing.
pub fn role_title(name: &str) -> String {
    if name.starts_with("Rolle ") { name.to_string() } else { format!("Rolle {name}") }
}

/// Time limit for a grant: in the future, at most `max_days` (otherwise ten years).
/// If the right has a maximum duration, the time limit is mandatory.
pub async fn check_validity(
    conn: &mut PgConnection,
    value: &str,
    max_days: Option<i32>,
    title: &str,
) -> ApiResult<Option<String>> {
    let date = parse_date(value, "Befristung")?;
    let Some(date) = date else {
        return match max_days {
            Some(days) => Err(ApiError::invalid(format!(
                "„{title}“ wird höchstens {days} Tage vergeben. Bitte ein Ablaufdatum angeben."
            ))),
            None => Ok(None),
        };
    };
    let limit = max_days.unwrap_or(3650);
    let (future, within): (bool, bool) =
        sqlx::query_as("SELECT $1::date > current_date, $1::date <= current_date + $2::int")
            .bind(&date)
            .bind(limit)
            .fetch_one(conn)
            .await?;
    if !future {
        return Err(ApiError::invalid("Die Befristung muss in der Zukunft liegen."));
    }
    if !within {
        return Err(ApiError::invalid(match max_days {
            Some(days) => format!("„{title}“ darf höchstens {days} Tage gelten."),
            None => "Die Befristung darf höchstens zehn Jahre reichen.".to_string(),
        }));
    }
    Ok(Some(date))
}

// ---------------------------------------------------------------- Role rules

/// Rule from the columns of a role.
pub fn role_rule(
    depts: Vec<String>,
    functions: Vec<String>,
    locations: Vec<String>,
    cost_centers: Vec<String>,
    contracts: Vec<String>,
    kinds: Vec<String>,
) -> RoleRule {
    RoleRule {
        depts,
        functions,
        locations,
        cost_centers,
        contracts,
        kinds: kinds.iter().map(|k| PersonKind::parse(k)).collect(),
    }
}

/// Summarise the role assignment rule in one sentence.
pub fn rule_text(auto: bool, area: &str, rule: &RoleRule) -> String {
    if !auto {
        return "keine Regel, nur von Hand oder per Antrag".to_string();
    }
    let who = match rule.kinds.as_slice() {
        [] => "alle".to_string(),
        [PersonKind::Employee] => "alle Mitarbeitenden".to_string(),
        kinds if kinds.len() == PersonKind::ALL.len() => "alle".to_string(),
        kinds => format!("alle ({})", kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join(", ")),
    };
    let mut parts = Vec::new();
    for (label, values) in [
        ("Abteilung", &rule.depts),
        ("Funktion", &rule.functions),
        ("Standort", &rule.locations),
        ("Kostenstelle", &rule.cost_centers),
        ("Vertragsart", &rule.contracts),
    ] {
        if !values.is_empty() {
            parts.push(format!("{label} {}", values.join(" oder ")));
        }
    }
    if parts.is_empty() { format!("{who} in {area}") } else { format!("{who} in {area} mit {}", parts.join(", ")) }
}

/// Does a role's rule match the person? As an SQL expression over `r` (roles) and `p` (persons).
/// Within an attribute "or", between attributes "and", empty lists mean any.
const RULE_MATCH: &str = "r.auto AND p.left_at IS NULL AND r.area_id = ANY (bt_area_path(p.area_id))
    AND (cardinality(r.rule_kinds) = 0 OR p.kind = ANY (r.rule_kinds))
    AND bt_rule_has(r.rule_depts, p.dept) AND bt_rule_has(r.rule_functions, p.function)
    AND bt_rule_has(r.rule_locations, p.location) AND bt_rule_has(r.rule_cost_centers, p.cost_center)
    AND bt_rule_has(r.rule_contracts, p.contract)";

/// Reconciles role memberships and the resulting rights, for one person, one role
/// or everything. Rules assign and remove; manually assigned roles stay as long as the
/// person is within the role's scope and has not left.
pub async fn sync_roles(
    conn: &mut PgConnection,
    person: Option<i64>,
    role: Option<i64>,
) -> Result<SyncSummary, sqlx::Error> {
    let filter = "($1::bigint IS NULL OR p.id = $1) AND ($2::bigint IS NULL OR r.id = $2)";
    sqlx::query(&format!(
        "DELETE FROM person_roles pr USING roles r, persons p
         WHERE pr.role_id = r.id AND pr.person_id = p.id AND {filter}
           AND ((pr.via = 'rule' AND NOT ({RULE_MATCH}))
             OR (pr.via = 'manual' AND (p.left_at IS NOT NULL OR NOT (r.area_id = ANY (bt_area_path(p.area_id))))))"
    ))
    .bind(person)
    .bind(role)
    .execute(&mut *conn)
    .await?;
    sqlx::query(&format!(
        "INSERT INTO person_roles (person_id, role_id, via, assigned_by)
         SELECT p.id, r.id, 'rule', 'Regel' FROM persons p, roles r WHERE {filter} AND {RULE_MATCH}
         ON CONFLICT (person_id, role_id) DO NOTHING"
    ))
    .bind(person)
    .bind(role)
    .execute(&mut *conn)
    .await?;

    let removed: Vec<(String, String, String)> = sqlx::query_as(
        "WITH gone AS (
             DELETE FROM person_grants g
             WHERE g.role_id IS NOT NULL
               AND ($1::bigint IS NULL OR g.person_id = $1) AND ($2::bigint IS NULL OR g.role_id = $2)
               AND NOT EXISTS (
                   SELECT 1 FROM person_roles pr JOIN role_items ri ON ri.role_id = pr.role_id
                   WHERE pr.person_id = g.person_id AND pr.role_id = g.role_id AND ri.catalog_id = g.catalog_id)
             RETURNING g.person_id, g.catalog_id, g.role_id)
         SELECT p.name, c.title, r.name FROM gone
         JOIN persons p ON p.id = gone.person_id JOIN catalog c ON c.id = gone.catalog_id JOIN roles r ON r.id = gone.role_id
         ORDER BY 1, 2",
    )
    .bind(person)
    .bind(role)
    .fetch_all(&mut *conn)
    .await?;
    let added: Vec<(String, String, String)> = sqlx::query_as(
        "WITH new AS (
             INSERT INTO person_grants (person_id, catalog_id, role_id, source, chain, granted_by)
             SELECT pr.person_id, ri.catalog_id, pr.role_id, '', '[]'::jsonb, pr.assigned_by
             FROM person_roles pr JOIN role_items ri ON ri.role_id = pr.role_id
             WHERE ($1::bigint IS NULL OR pr.person_id = $1) AND ($2::bigint IS NULL OR pr.role_id = $2)
             ON CONFLICT (person_id, catalog_id, role_id) DO NOTHING
             RETURNING person_id, catalog_id, role_id)
         SELECT p.name, c.title, r.name FROM new
         JOIN persons p ON p.id = new.person_id JOIN catalog c ON c.id = new.catalog_id JOIN roles r ON r.id = new.role_id
         ORDER BY 1, 2",
    )
    .bind(person)
    .bind(role)
    .fetch_all(&mut *conn)
    .await?;
    let line = |(person, title, role): (String, String, String)| format!("{person}: „{title}“ ({})", role_title(&role));
    Ok(SyncSummary { added: added.into_iter().map(line).collect(), removed: removed.into_iter().map(line).collect() })
}

/// Describe additions and removals in the audit log.
pub fn summary_detail(summary: &SyncSummary) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(summary.added.iter().map(|line| format!("+ {line}")));
    parts.extend(summary.removed.iter().map(|line| format!("− {line}")));
    if parts.is_empty() { "Rechte unverändert".to_string() } else { parts.join("; ") }
}

// ---------------------------------------------------------------- Segregation of duties

/// Conflicts that would arise if the person additionally received the rights `adding`.
pub async fn conflicts(conn: &mut PgConnection, person_id: i64, adding: &[i64]) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "WITH held AS (SELECT DISTINCT catalog_id AS id FROM person_grants WHERE person_id = $1),
              new AS (SELECT unnest($2::bigint[]) AS id EXCEPT SELECT id FROM held),
              after AS (SELECT id FROM held UNION SELECT id FROM new)
         SELECT ca.title, cb.title, x.reason
         FROM catalog_conflicts x JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         WHERE x.a_id IN (SELECT id FROM after) AND x.b_id IN (SELECT id FROM after)
           AND (x.a_id IN (SELECT id FROM new) OR x.b_id IN (SELECT id FROM new))
         ORDER BY 1, 2",
    )
    .bind(person_id)
    .bind(adding)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(a, b, reason)| format!("„{a}“ und „{b}“: {reason}")).collect())
}

/// Conflicts within a set of rights (for the content of a role).
pub async fn conflicts_within(conn: &mut PgConnection, items: &[i64]) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT ca.title, cb.title, x.reason
         FROM catalog_conflicts x JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         WHERE x.a_id = ANY ($1::bigint[]) AND x.b_id = ANY ($1::bigint[])",
    )
    .bind(items)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(a, b, reason)| format!("„{a}“ und „{b}“: {reason}")).collect())
}

// ---------------------------------------------------------------- History

/// Record a fulfilled change as a completed request, so that every change appears in the same history.
pub struct Done<'a> {
    pub person_id: i64,
    pub catalog_id: Option<i64>,
    pub role_id: Option<i64>,
    pub target_name: &'a str,
    pub change: &'a str,
    pub reason: &'a str,
    pub valid_until: Option<&'a str>,
    pub account_id: Option<i64>,
    pub actor: &'a str,
}

pub async fn record_done(conn: &mut PgConnection, done: Done<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO requests (person_id, catalog_id, role_id, target_name, change, reason, valid_until, requested_by,
                               requested_by_name, status, decided_by_name, decided_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7::date, $8, $9, 'approved', $9, now())",
    )
    .bind(done.person_id)
    .bind(done.catalog_id)
    .bind(done.role_id)
    .bind(done.target_name)
    .bind(done.change)
    .bind(done.reason)
    .bind(done.valid_until)
    .bind(done.account_id)
    .bind(done.actor)
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------- Exit and expiry

/// Carry out an exit: all rights and roles removed, open requests withdrawn.
/// Returns the number of revoked rights.
pub async fn offboard(conn: &mut PgConnection, person_id: i64, actor: &str) -> Result<i64, sqlx::Error> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT catalog_id) FROM person_grants WHERE person_id = $1")
        .bind(person_id)
        .fetch_one(&mut *conn)
        .await?;
    sqlx::query(
        "UPDATE persons SET left_at = now(), status = 'left', exit_date = LEAST(COALESCE(exit_date, current_date), current_date)
         WHERE id = $1",
    )
    .bind(person_id)
    .execute(&mut *conn)
    .await?;
    // Lock linked accounts in Pakt (also with sign-in via Microsoft).
    sqlx::query("DELETE FROM sessions WHERE account_id IN (SELECT id FROM accounts WHERE person_id = $1)")
        .bind(person_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE accounts SET active = false WHERE person_id = $1 AND NOT is_admin")
        .bind(person_id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM person_roles WHERE person_id = $1").bind(person_id).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM person_grants WHERE person_id = $1").bind(person_id).execute(&mut *conn).await?;
    sqlx::query(
        "UPDATE requests SET status = 'withdrawn', decided_by_name = $2, decided_at = now()
         WHERE person_id = $1 AND status = 'open'",
    )
    .bind(person_id)
    .bind(actor)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE review_items SET decision = 'revoke', note = 'Austritt', decided_by_name = $2, decided_at = now()
         WHERE person_id = $1 AND decision IS NULL",
    )
    .bind(person_id)
    .bind(actor)
    .execute(&mut *conn)
    .await?;
    Ok(count)
}

/// Runs in maintenance: revoke expired time limits, carry out due exits.
/// Returns audit log entries (action, text).
pub async fn run_expiry(conn: &mut PgConnection) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let mut entries = Vec::new();

    let expired: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "WITH gone AS (
             DELETE FROM person_grants WHERE role_id IS NULL AND valid_until < current_date
             RETURNING person_id, catalog_id, valid_until)
         SELECT gone.person_id, gone.catalog_id, p.name, c.title, to_char(gone.valid_until, 'DD.MM.YYYY')
         FROM gone JOIN persons p ON p.id = gone.person_id JOIN catalog c ON c.id = gone.catalog_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (person_id, catalog_id, person, title, until) in expired {
        let reason = format!("Befristung bis {until} abgelaufen");
        record_done(
            &mut *conn,
            Done {
                person_id,
                catalog_id: Some(catalog_id),
                role_id: None,
                target_name: &title,
                change: "revoke",
                reason: &reason,
                valid_until: None,
                account_id: None,
                actor: "System",
            },
        )
        .await?;
        entries.push(("recht_abgelaufen", format!("„{title}“ bei {person}: {reason}")));
    }

    let roles: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "WITH gone AS (
             DELETE FROM person_roles WHERE valid_until < current_date RETURNING person_id, role_id, valid_until)
         SELECT gone.person_id, gone.role_id, p.name, r.name, to_char(gone.valid_until, 'DD.MM.YYYY')
         FROM gone JOIN persons p ON p.id = gone.person_id JOIN roles r ON r.id = gone.role_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (person_id, role_id, person, role, until) in roles {
        let summary = sync_roles(&mut *conn, Some(person_id), None).await?;
        let reason = format!("Befristung bis {until} abgelaufen");
        let target = role_title(&role);
        record_done(
            &mut *conn,
            Done {
                person_id,
                catalog_id: None,
                role_id: Some(role_id),
                target_name: &target,
                change: "revoke",
                reason: &reason,
                valid_until: None,
                account_id: None,
                actor: "System",
            },
        )
        .await?;
        entries.push((
            "rolle_abgelaufen",
            format!("Rolle „{role}“ bei {person}: {reason} · {}", summary_detail(&summary)),
        ));
    }

    let resumed: Vec<(String, String)> = sqlx::query_as(
        "UPDATE persons SET suspended_from = NULL, suspended_until = NULL, suspend_reason = ''
         WHERE suspended_until < current_date
         RETURNING name, suspend_reason",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (name, _) in resumed {
        entries.push(("ruhen_beendet", format!("{name}: Rechte gelten wieder (Ende des Ruhens erreicht)")));
    }

    let leaving: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, name, to_char(exit_date, 'DD.MM.YYYY') FROM persons
         WHERE left_at IS NULL AND exit_date < current_date ORDER BY id",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (person_id, name, date) in leaving {
        let count = offboard(&mut *conn, person_id, "System").await?;
        entries.push(("austritt_umgesetzt", format!("{name} (Austritt {date}): {count} Rechte entzogen")));
    }
    Ok(entries)
}

/// Revokes privileged rights whose hours have expired (maintenance, every five minutes).
pub async fn expire_hours(conn: &mut PgConnection) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let expired: Vec<(i64, i64, String, String, String)> = sqlx::query_as(
        "WITH gone AS (
             DELETE FROM person_grants WHERE expires_at < now() RETURNING person_id, catalog_id, expires_at)
         SELECT gone.person_id, gone.catalog_id, p.name, c.title, to_char(gone.expires_at, 'DD.MM.YYYY HH24:MI')
         FROM gone JOIN persons p ON p.id = gone.person_id JOIN catalog c ON c.id = gone.catalog_id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut entries = Vec::new();
    for (person_id, catalog_id, person, title, until) in expired {
        let reason = format!("Freischaltung bis {until} abgelaufen");
        record_done(
            &mut *conn,
            Done {
                person_id,
                catalog_id: Some(catalog_id),
                role_id: None,
                target_name: &title,
                change: "revoke",
                reason: &reason,
                valid_until: None,
                account_id: None,
                actor: "System",
            },
        )
        .await?;
        entries.push(("privileg_abgelaufen", format!("„{title}“ bei {person}: {reason}")));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_checked() {
        assert_eq!(parse_date("2026-11-19", "x").unwrap().as_deref(), Some("2026-11-19"));
        assert_eq!(parse_date("  ", "x").unwrap(), None);
        assert_eq!(parse_date("2028-02-29", "x").unwrap().as_deref(), Some("2028-02-29"));
        assert!(parse_date("2027-02-29", "x").is_err(), "not a leap year");
        assert!(parse_date("2026-04-31", "x").is_err());
        assert!(parse_date("2026-13-01", "x").is_err());
        assert!(parse_date("19.11.2026", "x").is_err());
        assert!(parse_date("2026-+1-01", "x").is_err());
        assert!(parse_date("1999-01-01", "x").is_err());
    }

    #[test]
    fn rules_read_like_sentences() {
        let empty = RoleRule::default();
        assert_eq!(rule_text(true, "Holding", &empty), "alle Mitarbeitenden in Holding");
        let rule = RoleRule {
            depts: vec!["Vertrieb".into()],
            functions: vec!["Innendienst".into(), "Außendienst".into()],
            locations: vec!["Hamburg".into()],
            ..RoleRule::default()
        };
        assert_eq!(
            rule_text(true, "Vertrieb", &rule),
            "alle Mitarbeitenden in Vertrieb mit Abteilung Vertrieb, Funktion Innendienst oder Außendienst, Standort Hamburg"
        );
        let all = RoleRule { kinds: PersonKind::ALL.to_vec(), ..RoleRule::default() };
        assert_eq!(rule_text(true, "IT", &all), "alle in IT");
        assert_eq!(rule_text(false, "Vertrieb", &rule), "keine Regel, nur von Hand oder per Antrag");
    }

    #[test]
    fn summaries() {
        let summary = SyncSummary { added: vec!["A: „x“ (Rolle R)".into()], removed: vec![] };
        assert_eq!(summary_detail(&summary), "+ A: „x“ (Rolle R)");
        assert_eq!(summary.sentence(), "1 Recht dazu");
        assert_eq!(summary_detail(&SyncSummary::default()), "Rechte unverändert");
    }
}
