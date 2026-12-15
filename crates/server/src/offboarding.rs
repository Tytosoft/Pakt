//! Exit file: everything to be done when a person leaves, in one place – exit items
//! from the templates, returns, revocation of rights (as a preview before the exit, as tasks afterwards).

use sqlx::PgConnection;

/// Progress (done, total). Without a planned exit (0, 0).
/// Before the exit, every right still held counts as an open item (visible according to the row-level
/// security of the transaction); afterwards the revocation and lock tasks since the exit.
pub async fn progress(conn: &mut PgConnection, person_id: i64) -> Result<(u32, u32), sqlx::Error> {
    let (done, total): (i64, i64) = sqlx::query_as(
        "WITH p AS (SELECT exit_date, left_at FROM persons WHERE id = $1),
              items AS (SELECT COUNT(*) FILTER (WHERE done_at IS NOT NULL) AS done, COUNT(*) AS total
                        FROM checklist_items WHERE person_id = $1 AND kind = 'leave'),
              work AS (SELECT COUNT(*) FILTER (WHERE t.status IN ('done', 'cancelled')) AS done, COUNT(*) AS total
                       FROM tasks t, p WHERE t.person_id = $1 AND t.change IN ('remove', 'disable')
                         AND p.left_at IS NOT NULL AND t.created_at >= p.left_at - interval '1 minute'),
              preview AS (SELECT COUNT(DISTINCT g.catalog_id) AS total FROM person_grants g, p
                          WHERE g.person_id = $1 AND p.left_at IS NULL)
         SELECT CASE WHEN p.exit_date IS NULL AND p.left_at IS NULL THEN 0 ELSE items.done + work.done END,
                CASE WHEN p.exit_date IS NULL AND p.left_at IS NULL THEN 0 ELSE items.total + work.total + preview.total END
         FROM p, items, work, preview",
    )
    .bind(person_id)
    .fetch_optional(conn)
    .await?
    .unwrap_or((0, 0));
    Ok((done as u32, total as u32))
}

/// Who should learn about the exit: members of the groups with open exit items for the person and the
/// fulfilment group for Active Directory (lock accounts).
pub async fn recipients(conn: &mut PgConnection, person_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT m.account_id FROM group_members m
         WHERE m.group_id IN (SELECT group_id FROM checklist_items WHERE person_id = $1 AND kind = 'leave' AND done_at IS NULL
                              UNION SELECT group_id FROM fulfil_routes WHERE system = 'ad')
         ORDER BY m.account_id",
    )
    .bind(person_id)
    .fetch_all(conn)
    .await
}

/// Maintenance: once the file of a departed person is fully done, the manager is told – once.
pub async fn completion_notices(
    conn: &mut PgConnection,
    config: &crate::config::Config,
) -> Result<Vec<(&'static str, String)>, sqlx::Error> {
    let people: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT p.id, p.name, (SELECT a.id FROM accounts a WHERE a.person_id = p.manager_id AND a.active)
         FROM persons p WHERE p.left_at > now() - interval '30 days' AND p.anonymized_at IS NULL ORDER BY p.id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut entries = Vec::new();
    for (id, name, manager) in people {
        let (done, total) = progress(&mut *conn, id).await?;
        if total == 0 || done < total || !crate::notify::once(&mut *conn, &format!("akte-fertig-{id}")).await? {
            continue;
        }
        if let Some(account) = manager {
            crate::notify::queue(
                &mut *conn,
                &[account],
                &format!("Austritt {name} ist vollständig umgesetzt"),
                &format!("Alle {total} Punkte der Austrittsakte sind erledigt."),
                &crate::notify::link(config, "team"),
            )
            .await?;
        }
        entries.push(("austrittsakte_erledigt", format!("{name}: alle {total} Punkte erledigt")));
    }
    Ok(entries)
}
