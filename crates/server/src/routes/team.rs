//! "My team": routes for managers. All run in `scoped_team`, so they see exactly the people
//! for whom the account is entered as manager (policy `persons_team`) – regardless of areas.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::dto::{Change, PersonKind, PersonSummary, RightKind, Risk};
use model::team::{
    EquipmentState, NewTeamPerson, TeamCatalogItem, TeamColleague, TeamEquipment, TeamExitInput, TeamForm, TeamGrant,
    TeamMember, TeamPage, TeamPersonView, TeamPhase, TeamQuestion, TeamRequest, TeamRevokeInput, TeamRightsInput,
    TeamRoleHintInput,
};
use sqlx::PgConnection;

use super::data::{check_email, check_external_end, ensure_active, ensure_present, team_rows};
use super::requests::{insert_request, notify_open, prepare};
use super::{clean_text, initials};
use crate::auth::Viewer;
use crate::db::scoped_team;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{approvals, audit, notify, offboarding, rights, team};

/// Without direct reports there is no "My team".
async fn ensure_team(st: &AppState, viewer: &Viewer) -> ApiResult<()> {
    if team::team_size(&st.pool, viewer.account.id).await? == 0 {
        return Err(ApiError::forbidden("Du bist bei niemandem als Führungskraft eingetragen."));
    }
    Ok(())
}

/// A person from the own team, otherwise 404 (as if not present).
pub(crate) async fn member(conn: &mut PgConnection, id: i64) -> ApiResult<PersonSummary> {
    team_rows(conn, Some(id)).await?.into_iter().next().ok_or_else(ApiError::not_found)
}

async fn member_view(conn: &mut PgConnection, person: &PersonSummary) -> ApiResult<TeamMember> {
    let (progress_done, progress_total) = offboarding::progress(&mut *conn, person.id).await?;
    let (reported, mine): (bool, bool) = sqlx::query_as(
        "SELECT exit_reason <> '', exit_planned_by IS NOT NULL AND exit_planned_by = NULLIF(current_setting('bt.account_id', true), '')::BIGINT
         FROM persons WHERE id = $1",
    )
    .bind(person.id)
    .fetch_one(&mut *conn)
    .await?;
    let can_cancel = mine
        && person.kind != PersonKind::External
        && !person.exit_date.is_empty()
        && person.status != model::dto::Status::Left;
    Ok(TeamMember {
        id: person.id,
        name: person.name.clone(),
        function: person.function.clone(),
        entry_date: person.entry_date.clone(),
        exit_date: person.exit_date.clone(),
        status: person.status,
        grants: person.grants,
        phase: TeamPhase::from_status(person.status, &person.exit_date, person.kind, reported),
        kind: person.kind,
        can_cancel,
        progress_done,
        progress_total,
    })
}

fn phase_rank(phase: TeamPhase) -> u8 {
    match phase {
        TeamPhase::Leaving => 0,
        TeamPhase::Joining => 1,
        TeamPhase::Active => 2,
        TeamPhase::Left => 3,
    }
}

pub async fn list(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<TeamPage>> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let area_name: String = sqlx::query_scalar("SELECT COALESCE((SELECT name FROM areas WHERE id = bt_my_area()), '')")
        .fetch_one(&mut *tx)
        .await?;
    let mut members = Vec::new();
    for person in team_rows(&mut tx, None).await? {
        members.push(member_view(&mut tx, &person).await?);
    }
    members.sort_by(|a, b| phase_rank(a.phase).cmp(&phase_rank(b.phase)).then_with(|| a.name.cmp(&b.name)));
    tx.commit().await?;
    Ok(Json(TeamPage { area_name, members }))
}

pub async fn person(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
) -> ApiResult<Json<TeamPersonView>> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    let member = member_view(&mut tx, &person).await?;
    let grants: Vec<(i64, String, String, String, String, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT g.catalog_id, c.title, c.section, to_char(g.created_at, 'DD.MM.YYYY'),
                COALESCE(to_char(g.valid_until, 'DD.MM.YYYY'), ''), g.role_id, COALESCE(r.name, ''), c.kind
         FROM person_grants g JOIN catalog c ON c.id = g.catalog_id LEFT JOIN roles r ON r.id = g.role_id
         WHERE g.person_id = $1 ORDER BY c.section, c.title, g.role_id NULLS FIRST",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let grants = grants
        .into_iter()
        .map(|(catalog_id, title, section, since, valid_until, role_id, role_name, kind)| TeamGrant {
            catalog_id,
            title,
            section,
            since,
            valid_until,
            role_id,
            role_name,
            kind: RightKind::parse(&kind),
        })
        .collect();
    let open: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, target_name, change FROM requests WHERE person_id = $1 AND status = 'open' ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let mut requests = Vec::new();
    for (request_id, title, change) in open {
        let waiting_for =
            approvals::load_ctx(&mut tx, request_id).await?.map(|ctx| ctx.waiting_for()).unwrap_or_default();
        let change = if change == "revoke" { Change::Revoke } else { Change::Grant };
        requests.push(TeamRequest { id: request_id, title, change, waiting_for });
    }
    let (exit_reason, exit_urgent): (String, bool) =
        sqlx::query_as("SELECT exit_reason, exit_urgent FROM persons WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    let (onboarding_open, onboarding_total): (i64, i64) = sqlx::query_as(
        // Only onboarding items from templates: "New right" (without a template) is not part of onboarding.
        "SELECT COUNT(*) FILTER (WHERE done_at IS NULL), COUNT(*) FROM checklist_items
         WHERE person_id = $1 AND kind = 'join' AND template_id IS NOT NULL",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    let equipment = equipment(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(TeamPersonView {
        member,
        email: person.email,
        grants,
        requests,
        exit_reason,
        exit_urgent,
        onboarding_open: onboarding_open as u32,
        onboarding_total: onboarding_total as u32,
        equipment,
    }))
}

/// Convert an onboarding question into a checklist item.
fn equipment_title(question: &str) -> String {
    let text = question.trim().trim_end_matches('?').trim_end();
    text.strip_suffix(" nötig").unwrap_or(text).trim().to_string()
}

/// Issued devices, cards and keys, followed by the ticked onboarding questions with their status.
async fn equipment(conn: &mut PgConnection, person_id: i64) -> Result<Vec<TeamEquipment>, sqlx::Error> {
    let issued: Vec<(String, String)> = sqlx::query_as(
        "SELECT a.label, to_char(i.issued_at, 'DD.MM.YYYY') FROM asset_issues i JOIN assets a ON a.id = i.asset_id
         WHERE i.person_id = $1 AND i.returned_at IS NULL ORDER BY i.issued_at, a.label",
    )
    .bind(person_id)
    .fetch_all(&mut *conn)
    .await?;
    let asked: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT i.title, i.done_at IS NOT NULL, COALESCE(to_char(COALESCE(i.done_at::date, i.due_date), 'DD.MM.YYYY'), '')
         FROM checklist_items i JOIN checklist_templates t ON t.id = i.template_id
         WHERE i.person_id = $1 AND i.kind = 'join' AND t.ask_manager ORDER BY t.position, t.id",
    )
    .bind(person_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut out: Vec<TeamEquipment> =
        issued.into_iter().map(|(title, date)| TeamEquipment { title, state: EquipmentState::Issued, date }).collect();
    out.extend(asked.into_iter().map(|(title, done, date)| TeamEquipment {
        title: equipment_title(&title),
        state: if done { EquipmentState::Ready } else { EquipmentState::Requested },
        date,
    }));
    Ok(out)
}

// ---------------------------------------------------------------- Requesting and revoking rights

/// Record the manager's approval step if someone else still decides afterwards.
async fn prefill(
    conn: &mut PgConnection,
    viewer: &Viewer,
    request_id: i64,
    chain: &[model::dto::Step],
) -> ApiResult<()> {
    if approvals::team_prefill(chain) {
        sqlx::query(
            "INSERT INTO request_approvals (request_id, account_id, name, steps) VALUES ($1, $2, $3, '{manager}')",
        )
        .bind(request_id)
        .bind(viewer.account.id)
        .bind(viewer.name())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn request_view(conn: &mut PgConnection, id: i64) -> ApiResult<TeamRequest> {
    let (title, change): (String, String) =
        sqlx::query_as("SELECT target_name, change FROM requests WHERE id = $1").bind(id).fetch_one(&mut *conn).await?;
    let waiting_for = approvals::load_ctx(&mut *conn, id).await?.map(|ctx| ctx.waiting_for()).unwrap_or_default();
    Ok(TeamRequest { id, title, change: if change == "revoke" { Change::Revoke } else { Change::Grant }, waiting_for })
}

/// Members of an account group (for notices to the fulfillers).
async fn group_accounts(conn: &mut PgConnection, group_id: Option<i64>) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT account_id FROM group_members WHERE group_id = $1").bind(group_id).fetch_all(conn).await
}

/// Create requests for a team member (onboarding and later). `missing` (free text) becomes an item for IT.
/// Returns the IDs of the new requests.
pub(crate) async fn request_rights(
    st: &AppState,
    conn: &mut PgConnection,
    viewer: &Viewer,
    person: &PersonSummary,
    catalog_ids: &[i64],
    missing: &str,
    reason: &str,
) -> ApiResult<Vec<i64>> {
    let missing = clean_text(missing, "Das fehlende Recht", 0, 200)?;
    if catalog_ids.is_empty() && missing.is_empty() {
        return Err(ApiError::invalid("Bitte mindestens ein Recht wählen oder beschreiben, was fehlt."));
    }
    // Whatever the person already has (directly or via a role) or has already requested is silently dropped:
    // "Same as" copies all rights of a colleague, often including some the person already has.
    let skip: Vec<i64> = sqlx::query_scalar(
        "SELECT catalog_id FROM person_grants WHERE person_id = $1
         UNION SELECT catalog_id FROM requests WHERE person_id = $1 AND status = 'open' AND catalog_id IS NOT NULL",
    )
    .bind(person.id)
    .fetch_all(&mut *conn)
    .await?;
    let mut wanted: Vec<i64> = Vec::new();
    for id in catalog_ids {
        if !skip.contains(id) && !wanted.contains(id) {
            wanted.push(*id);
        }
    }
    let catalog_ids = wanted.as_slice();
    if catalog_ids.is_empty() && missing.is_empty() {
        return Err(ApiError::conflict("Die Person hat alles Gewählte schon, oder es ist schon beantragt."));
    }
    if catalog_ids.len() > 25 {
        return Err(ApiError::invalid("Höchstens 25 Rechte auf einmal."));
    }
    ensure_active(person)?;
    let within = rights::conflicts_within(&mut *conn, catalog_ids).await?;
    if !within.is_empty() {
        return Err(ApiError::conflict(format!("Funktionstrennung innerhalb der Auswahl: {}.", within.join("; "))));
    }
    let batch_id: Option<i64> = if catalog_ids.len() > 1 {
        Some(sqlx::query_scalar("SELECT nextval('request_batches')").fetch_one(&mut *conn).await?)
    } else {
        None
    };
    let mut ids = Vec::new();
    let mut targets = Vec::new();
    for catalog_id in catalog_ids {
        // Rights with a maximum duration: limited to the maximum duration (the form has no expiry date).
        let until: String = sqlx::query_scalar(
            "SELECT COALESCE(to_char(current_date + max_days, 'YYYY-MM-DD'), '') FROM catalog WHERE id = $1",
        )
        .bind(catalog_id)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or_default();
        let item = prepare(&mut *conn, person, Some(*catalog_id), None, Change::Grant, &until, None).await?;
        let id = insert_request(&mut *conn, viewer, person, &item, Change::Grant, reason, batch_id).await?;
        prefill(&mut *conn, viewer, id, &item.chain).await?;
        ids.push(id);
        targets.push(item.target);
    }
    let subject = format!("Neuer Antrag der Führungskraft für {}", person.name);
    let body = format!(
        "{} beantragt {}: {reason}",
        viewer.name(),
        targets.iter().map(|t| format!("„{t}“")).collect::<Vec<_>>().join(", ")
    );
    for id in &ids {
        notify_open(st, &mut *conn, *id, &subject, &body).await?;
    }
    if !missing.is_empty() {
        let group: Option<i64> = sqlx::query_scalar("SELECT group_id FROM fulfil_routes WHERE system = 'manual'")
            .fetch_optional(&mut *conn)
            .await?
            .flatten();
        sqlx::query(
            "INSERT INTO checklist_items (person_id, kind, title, hint, group_id, person_name, person_info, due_date)
             SELECT p.id, 'join', 'Neues Recht: ' || $2, $3, $4, p.name,
                    concat_ws(' · ', NULLIF(p.dept, ''), NULLIF(p.function, '')), GREATEST(p.entry_date, current_date)
             FROM persons p WHERE p.id = $1",
        )
        .bind(person.id)
        .bind(&missing)
        .bind(format!("Gemeldet von {}: {reason}", viewer.name()))
        .bind(group)
        .execute(&mut *conn)
        .await?;
        let mut to = group_accounts(&mut *conn, group).await?;
        if to.is_empty() {
            to = sqlx::query_scalar("SELECT id FROM accounts WHERE is_admin AND active").fetch_all(&mut *conn).await?;
        }
        notify::queue(
            &mut *conn,
            &to,
            &format!("Neues Recht gewünscht: {missing}"),
            &format!(
                "{} wünscht für {}: {missing} ({reason}). Bitte im Katalog anlegen und vergeben.",
                viewer.name(),
                person.name
            ),
            &notify::link(&st.config, "ausstattung"),
        )
        .await?;
    }
    Ok(ids)
}

pub async fn create_requests(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<TeamRightsInput>,
) -> ApiResult<(StatusCode, Json<Vec<TeamRequest>>)> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let ids = request_rights(&st, &mut tx, &viewer, &person, &input.catalog_ids, &input.missing, &reason).await?;
    let mut views = Vec::new();
    for request_id in &ids {
        views.push(request_view(&mut tx, *request_id).await?);
    }
    tx.commit().await?;
    let titles: Vec<String> = views.iter().map(|v| format!("„{}“", v.title)).collect();
    let extra =
        if input.missing.trim().is_empty() { String::new() } else { format!(" · fehlt: {}", input.missing.trim()) };
    audit::record(
        &st,
        viewer.name(),
        "team_antrag_gestellt",
        &format!("{}: {}{extra} · {reason}", person.name, titles.join(", ")),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(views)))
}

pub async fn revoke(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<TeamRevokeInput>,
) -> ApiResult<(StatusCode, Json<TeamRequest>)> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    ensure_active(&person)?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    let item = prepare(&mut tx, &person, Some(input.catalog_id), None, Change::Revoke, "", None).await?;
    let request_id = insert_request(&mut tx, &viewer, &person, &item, Change::Revoke, &reason, None).await?;
    prefill(&mut tx, &viewer, request_id, &item.chain).await?;
    let subject = format!("Entzug beantragt: „{}“ für {}", item.target, person.name);
    notify_open(&st, &mut tx, request_id, &subject, &format!("{} braucht es nicht mehr: {reason}", viewer.name()))
        .await?;
    let view = request_view(&mut tx, request_id).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "team_antrag_gestellt",
        &format!("{}: Entzug „{}“ · {reason}", person.name, item.target),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)))
}

pub async fn role_hint(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<TeamRoleHintInput>,
) -> ApiResult<StatusCode> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    let reason = clean_text(&input.reason, "Die Begründung", 3, 500)?;
    // Role via rule or assignment: the person's rights come from it.
    let role: Option<String> = sqlx::query_scalar(
        "SELECT r.name FROM roles r WHERE r.id = $2
           AND (EXISTS (SELECT 1 FROM person_roles pr WHERE pr.person_id = $1 AND pr.role_id = r.id)
                OR EXISTS (SELECT 1 FROM person_grants g WHERE g.person_id = $1 AND g.role_id = r.id))",
    )
    .bind(id)
    .bind(input.role_id)
    .fetch_optional(&mut *tx)
    .await?;
    let role = role.ok_or_else(ApiError::not_found)?;
    let to = approvals::area_managers(&mut tx, person.area_id).await?;
    notify::queue(
        &mut tx,
        &to,
        &format!("Rolle passt nicht mehr: {role} für {}", person.name),
        &format!("{} meldet: {reason}", viewer.name()),
        &notify::link(&st.config, &format!("person{id}")),
    )
    .await?;
    tx.commit().await?;
    audit::record(&st, viewer.name(), "team_rolle_passt_nicht", &format!("{}: {role} · {reason}", person.name)).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Onboarding

/// The manager's area (where new people go), with its name.
async fn my_area(conn: &mut PgConnection) -> ApiResult<(i64, String)> {
    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT a.id, a.name FROM areas a WHERE a.id = bt_my_area()").fetch_optional(conn).await?;
    row.ok_or_else(|| {
        ApiError::conflict("Deiner eigenen Person ist kein Bereich zugeordnet. Bitte die Personalabteilung fragen.")
    })
}

pub async fn form(State(st): State<AppState>, viewer: Viewer) -> ApiResult<Json<TeamForm>> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let (area_id, area_name) = my_area(&mut tx).await?;
    let questions: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id, title, hint FROM checklist_templates
         WHERE active AND ask_manager AND kind = 'join' AND (area_id IS NULL OR area_id = ANY (bt_area_path($1)))
         ORDER BY position, id",
    )
    .bind(area_id)
    .fetch_all(&mut *tx)
    .await?;
    let catalog: Vec<(i64, String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, title, section, description, risk, kind FROM catalog WHERE active AND NOT privileged ORDER BY section, title",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut colleagues = Vec::new();
    for person in team_rows(&mut tx, None).await? {
        if person.status == model::dto::Status::Left {
            continue;
        }
        let catalog_ids: Vec<i64> =
            sqlx::query_scalar("SELECT DISTINCT catalog_id FROM person_grants WHERE person_id = $1 AND role_id IS NULL ORDER BY catalog_id")
                .bind(person.id)
                .fetch_all(&mut *tx)
                .await?;
        colleagues.push(TeamColleague { id: person.id, name: person.name, function: person.function, catalog_ids });
    }
    tx.commit().await?;
    Ok(Json(TeamForm {
        area_name,
        questions: questions
            .into_iter()
            .map(|(template_id, title, hint)| TeamQuestion { template_id, title, hint })
            .collect(),
        catalog: catalog
            .into_iter()
            .map(|(id, title, section, description, risk, kind)| TeamCatalogItem {
                id,
                title,
                section,
                description,
                risk: Risk::parse(&risk),
                kind: RightKind::parse(&kind),
            })
            .collect(),
        colleagues,
    }))
}

pub async fn create_person(
    State(st): State<AppState>,
    viewer: Viewer,
    Json(input): Json<NewTeamPerson>,
) -> ApiResult<(StatusCode, Json<TeamMember>)> {
    ensure_team(&st, &viewer).await?;
    let name = clean_text(&input.name, "Der Name", 2, 120)?;
    let email = clean_text(&input.email, "Die E-Mail-Adresse", 0, 200)?.to_lowercase();
    if !email.is_empty() {
        check_email(&email)?;
    }
    let function = clean_text(&input.function, "Die Funktion", 1, 80)?;
    let entry_date = crate::rights::parse_date(&input.entry_date, "Eintritt")?
        .ok_or_else(|| ApiError::invalid("Bitte das Eintrittsdatum angeben."))?;
    let mut answers = input.answers.clone();
    answers.sort_unstable();
    answers.dedup();
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let (area_id, area_name) = my_area(&mut tx).await?;
    let exit_date = match input.kind {
        PersonKind::Employee => None,
        PersonKind::External => Some(check_external_end(&mut tx, &input.exit_date).await?),
        PersonKind::Technical => return Err(ApiError::invalid("Technische Konten legt die IT an.")),
    };
    if let Some(end) = &exit_date
        && end.as_str() < entry_date.as_str()
    {
        return Err(ApiError::invalid("Das Vertragsende kann nicht vor dem ersten Arbeitstag liegen."));
    }
    let known: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM checklist_templates
         WHERE id = ANY ($1) AND active AND ask_manager AND kind = 'join' AND (area_id IS NULL OR area_id = ANY (bt_area_path($2)))",
    )
    .bind(&answers)
    .bind(area_id)
    .fetch_one(&mut *tx)
    .await?;
    if known as usize != answers.len() {
        return Err(ApiError::invalid(
            "Diese Frage gibt es im Eintrittsformular nicht (mehr). Bitte die Seite neu laden.",
        ));
    }
    // The manager is responsible for externals themselves (sponsor).
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, exit_date, kind,
                              manager_id, sponsor_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', $8::date, $9::date, $10, bt_my_person(),
                 CASE WHEN $10 = 'external' THEN bt_my_person() END) RETURNING id",
    )
    .bind(area_id)
    .bind(&name)
    .bind(initials(&name))
    .bind(&email)
    .bind(&area_name)
    .bind(&function)
    .bind(viewer.name())
    .bind(&entry_date)
    .bind(exit_date.as_deref())
    .bind(input.kind.slug())
    .fetch_one(&mut *tx)
    .await?;
    let sync = rights::sync_roles(&mut tx, Some(id), None).await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    let asked = sqlx::query(
        "INSERT INTO checklist_items (person_id, kind, template_id, title, hint, group_id, person_name, person_info, due_date)
         SELECT p.id, 'join', t.id, t.title, t.hint, t.group_id, p.name,
                concat_ws(' · ', NULLIF(p.dept, ''), NULLIF(p.function, '')), p.entry_date + t.days
         FROM persons p JOIN checklist_templates t ON t.id = ANY ($2)
         WHERE p.id = $1
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(&answers)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let shown: String =
        sqlx::query_scalar("SELECT to_char($1::date, 'DD.MM.YYYY')").bind(&entry_date).fetch_one(&mut *tx).await?;
    let person = member(&mut tx, id).await?;
    // Whatever the new person already gets via a role (rule) is not requested again.
    let held: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT catalog_id FROM person_grants WHERE person_id = $1")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    let mut wanted: Vec<i64> = input.catalog_ids.iter().copied().filter(|c| !held.contains(c)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut requests = 0;
    if !wanted.is_empty() || !input.missing.trim().is_empty() {
        let reason = format!("Eintritt {name} zum {shown}");
        requests = request_rights(&st, &mut tx, &viewer, &person, &wanted, &input.missing, &reason).await?.len();
    }
    let to: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT m.account_id FROM group_members m
         WHERE m.group_id IN (SELECT group_id FROM checklist_items WHERE person_id = $1 AND kind = 'join' AND group_id IS NOT NULL)",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    notify::queue(
        &mut tx,
        &to,
        &format!("Eintritt gemeldet: {name} zum {shown}"),
        &format!("{} meldet den Eintritt von {name} ({function}, {area_name}). Die Punkte stehen unter Geräte und Checklisten.", viewer.name()),
        &notify::link(&st.config, "ausstattung"),
    )
    .await?;
    let view = member_view(&mut tx, &person).await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "team_eintritt_gemeldet",
        &format!(
            "{name} zum {shown} in {area_name}: {asked} Fragen angekreuzt, {requests} Anträge · {}",
            rights::summary_detail(&sync)
        ),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(view)))
}

// ---------------------------------------------------------------- Exit

/// The manager only changes an already planned exit if they reported it themselves. For externals
/// the date is the end of the contract; they may report an earlier end, but extend only as sponsor (`plan_exit`).
async fn ensure_own_exit(conn: &mut PgConnection, viewer: &Viewer, person: &PersonSummary) -> ApiResult<()> {
    if person.exit_date.is_empty() || person.kind == PersonKind::External {
        return Ok(());
    }
    let planned_by: Option<i64> =
        sqlx::query_scalar("SELECT exit_planned_by FROM persons WHERE id = $1").bind(person.id).fetch_one(conn).await?;
    if planned_by != Some(viewer.account.id) {
        return Err(ApiError::conflict(
            "Diesen Austritt hat die Personalabteilung oder die Verwaltung geplant. Bitte dort ändern lassen.",
        ));
    }
    Ok(())
}

pub async fn plan_exit(
    State(st): State<AppState>,
    viewer: Viewer,
    Path(id): Path<i64>,
    Json(input): Json<TeamExitInput>,
) -> ApiResult<StatusCode> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    ensure_present(&person)?;
    ensure_own_exit(&mut tx, &viewer, &person).await?;
    let reason = clean_text(&input.reason, "Der Grund", 3, 500)?;
    let date = crate::rights::parse_date(&input.date, "Austritt")?
        .ok_or_else(|| ApiError::invalid("Bitte den letzten Arbeitstag angeben."))?;
    let date = if person.kind == PersonKind::External { check_external_end(&mut tx, &date).await? } else { date };
    let (future, after_entry, later, shown): (bool, bool, bool, String) = sqlx::query_as(
        "SELECT $1::date >= current_date, $1::date >= $2::date, COALESCE($1::date > NULLIF($3, '')::date, false),
                to_char($1::date, 'DD.MM.YYYY')",
    )
    .bind(&date)
    .bind(&person.entry_date)
    .bind(&person.exit_date)
    .fetch_one(&mut *tx)
    .await?;
    let sponsor = person.sponsor_id.is_some() && viewer.account.person_id == person.sponsor_id;
    if person.kind == PersonKind::External && later && !sponsor {
        return Err(ApiError::conflict(
            "Verlängern darf nur der Sponsor oder die Personalabteilung. Ein früheres Vertragsende kannst du melden.",
        ));
    }
    if !future {
        return Err(ApiError::invalid("Der Austritt kann nicht in der Vergangenheit liegen."));
    }
    if !after_entry {
        return Err(ApiError::invalid("Der Austritt kann nicht vor dem Eintritt liegen."));
    }
    if person.kind == PersonKind::External && later {
        // Extension by the sponsor: only the contract end, no exit and no notice to IT.
        sqlx::query("UPDATE persons SET exit_date = $1::date, exit_reason = '', exit_urgent = false WHERE id = $2")
            .bind(&date)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        crate::checklists::sync(&mut tx, Some(id)).await?;
        tx.commit().await?;
        audit::record(
            &st,
            viewer.name(),
            "team_vertrag_verlaengert",
            &format!("{} bis {shown}: {reason}", person.name),
        )
        .await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query("UPDATE persons SET exit_date = $1::date, exit_reason = $2, exit_urgent = $3, exit_planned_by = $5 WHERE id = $4")
        .bind(&date)
        .bind(&reason)
        .bind(input.urgent)
        .bind(id)
        .bind(viewer.account.id)
        .execute(&mut *tx)
        .await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    let to = offboarding::recipients(&mut tx, id).await?;
    let subject = if input.urgent {
        format!("Fristloser Austritt: {} zum {shown}", person.name)
    } else {
        format!("Austritt gemeldet: {} zum {shown}", person.name)
    };
    let body = format!(
        "{} meldet den Austritt von {} ({}): {reason}. Die Austrittsakte zeigt alles, was zu tun ist.",
        viewer.name(),
        person.name,
        person.function
    );
    notify::queue(&mut tx, &to, &subject, &body, &notify::link(&st.config, &format!("austritt{id}"))).await?;
    tx.commit().await?;
    let urgent = if input.urgent { " (fristlos)" } else { "" };
    audit::record(
        &st,
        viewer.name(),
        "team_austritt_gemeldet",
        &format!("{} zum {shown}{urgent}: {reason}", person.name),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn cancel_exit(State(st): State<AppState>, viewer: Viewer, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    ensure_team(&st, &viewer).await?;
    let mut tx = scoped_team(&st.pool, viewer.account.id).await?;
    let person = member(&mut tx, id).await?;
    ensure_present(&person)?;
    if person.kind == PersonKind::External {
        return Err(ApiError::conflict("Externe haben immer ein Enddatum. Bitte ein neues Datum melden."));
    }
    if person.exit_date.is_empty() {
        return Err(ApiError::conflict("Es ist kein Austritt gemeldet."));
    }
    ensure_own_exit(&mut tx, &viewer, &person).await?;
    // Determine recipients before reconciling: afterwards the open exit items are gone.
    let to = offboarding::recipients(&mut tx, id).await?;
    sqlx::query("UPDATE persons SET exit_date = NULL, exit_reason = '', exit_urgent = false, exit_planned_by = NULL WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    crate::checklists::sync(&mut tx, Some(id)).await?;
    notify::queue(
        &mut tx,
        &to,
        &format!("Austritt zurückgenommen: {}", person.name),
        &format!(
            "{} hat den Austritt zum {} zurückgenommen. Offene Austrittspunkte sind entfallen.",
            viewer.name(),
            person.exit_date
        ),
        &notify::link(&st.config, "ausstattung"),
    )
    .await?;
    tx.commit().await?;
    audit::record(
        &st,
        viewer.name(),
        "team_austritt_zurueckgenommen",
        &format!("{} (war gemeldet zum {})", person.name, person.exit_date),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::equipment_title;

    #[test]
    fn equipment_title_from_question() {
        assert_eq!(equipment_title("Laptop nötig?"), "Laptop");
        assert_eq!(equipment_title("Diensthandy nötig ?"), "Diensthandy");
        assert_eq!(equipment_title("Zutrittskarte"), "Zutrittskarte");
        assert_eq!(equipment_title("Parkplatz?"), "Parkplatz");
    }
}
