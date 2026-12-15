//! Checklists for joining and leaving. Active templates produce items per person (laptop,
//! access card, briefing …) for the responsible account group; on exit, a return item is added
//! for each issued item. Reconciled after changes to a person and hourly during maintenance.
//! If an exit is cancelled, open exit items are dropped.

use sqlx::PgConnection;

/// Join items exist for persons whose join date is at most this long ago.
const JOIN_WINDOW_DAYS: i32 = 14;

/// Reconciles the items: for one person or (during maintenance) for all. Returns the number of new items.
pub async fn sync(conn: &mut PgConnection, person: Option<i64>) -> Result<u64, sqlx::Error> {
    let from_templates = sqlx::query(
        "INSERT INTO checklist_items (person_id, kind, template_id, title, hint, group_id, person_name, person_info, due_date)
         SELECT p.id, t.kind, t.id, t.title, t.hint, t.group_id, p.name,
                concat_ws(' · ', NULLIF(p.dept, ''), NULLIF(p.function, '')),
                CASE t.kind WHEN 'join' THEN p.entry_date ELSE p.exit_date END + t.days
         FROM persons p
         JOIN checklist_templates t ON t.active AND NOT t.ask_manager AND (t.area_id IS NULL OR t.area_id = ANY (bt_area_path(p.area_id)))
         WHERE ($1::bigint IS NULL OR p.id = $1)
           AND p.anonymized_at IS NULL AND p.kind <> 'technical'
           AND ((t.kind = 'join' AND p.left_at IS NULL AND p.entry_date >= current_date - $2::int)
             OR (t.kind = 'leave' AND p.exit_date IS NOT NULL AND (p.left_at IS NULL OR p.left_at > now() - interval '30 days')))
         ON CONFLICT DO NOTHING",
    )
    .bind(person)
    .bind(JOIN_WINDOW_DAYS)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let returns = sqlx::query(
        "INSERT INTO checklist_items (person_id, kind, issue_id, title, hint, group_id, person_name, person_info, due_date)
         SELECT p.id, 'leave', i.id, 'Rückgabe: ' || a.label, a.description, a.group_id, p.name,
                concat_ws(' · ', NULLIF(p.dept, ''), NULLIF(p.function, '')), p.exit_date
         FROM asset_issues i JOIN assets a ON a.id = i.asset_id JOIN persons p ON p.id = i.person_id
         WHERE ($1::bigint IS NULL OR p.id = $1) AND i.returned_at IS NULL AND p.exit_date IS NOT NULL
         ON CONFLICT DO NOTHING",
    )
    .bind(person)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    // Exit cancelled: open exit items are dropped (completed ones remain as evidence).
    sqlx::query(
        "DELETE FROM checklist_items c USING persons p
         WHERE c.person_id = p.id AND c.kind = 'leave' AND c.done_at IS NULL
           AND p.exit_date IS NULL AND p.left_at IS NULL AND ($1::bigint IS NULL OR p.id = $1)",
    )
    .bind(person)
    .execute(&mut *conn)
    .await?;
    Ok(from_templates + returns)
}
