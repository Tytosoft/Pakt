//! Administration for administrators: accounts, account groups with mandatory 2FA, areas and
//! subsidiaries, level assignments, log.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use model::access::{Duty, Level};
use model::dto::{
    AccountProfile, AccountUpdate, AccountView, AdminData, AreaInput, AreaKind, AreaView, CatalogInput, ConflictInput,
    ConnectorInput, ConnectorToken, ConnectorView, DutyInput, DutyRow, FulfilMode, GrantInput, GrantRow, GroupInput,
    GroupView, IntegrationsPage, MemberInput, NamedId, NewAccount, OneTimePassword, RouteInput, RouteView, Subject,
    System,
};

use super::clean_text;
use crate::auth::{self, ACCOUNT_COLUMNS, AccountRow, Admin};
use crate::db::scoped;
use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::{approvals, audit, crypto};

// ---------------------------------------------------------------- Overview

pub async fn overview(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<Json<AdminData>> {
    let members: Vec<(i64, i64)> =
        sqlx::query_as("SELECT group_id, account_id FROM group_members").fetch_all(&st.pool).await?;
    let groups: Vec<(i64, String, String, bool, bool)> =
        sqlx::query_as("SELECT id, name, description, mfa_required, passkey_required FROM groups ORDER BY name")
            .fetch_all(&st.pool)
            .await?;
    let mfa_groups: HashMap<i64, bool> = groups.iter().map(|g| (g.0, g.3)).collect();

    let accounts: Vec<AccountRow> =
        sqlx::query_as(&format!("SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY display_name"))
            .fetch_all(&st.pool)
            .await?;
    let logins: HashMap<i64, String> = sqlx::query_as::<_, (i64, String)>(
        "SELECT id, to_char(last_login_at AT TIME ZONE $1, 'DD.MM.YYYY HH24:MI') FROM accounts WHERE last_login_at IS NOT NULL",
    )
    .bind(&st.config.timezone)
    .fetch_all(&st.pool)
    .await?
    .into_iter()
    .collect();
    // People only on behalf of the account (row-level security); administrators see everyone.
    let mut people_tx = scoped(&st.pool, admin.account.id).await?;
    let persons: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM persons WHERE left_at IS NULL ORDER BY name")
            .fetch_all(&mut *people_tx)
            .await?;
    drop(people_tx);
    let person_names: HashMap<i64, String> = persons.iter().cloned().collect();
    let accounts = accounts
        .into_iter()
        .map(|account| {
            let groups: Vec<i64> = members.iter().filter(|m| m.1 == account.id).map(|m| m.0).collect();
            let flags: Vec<bool> = groups.iter().map(|g| mfa_groups.get(g).copied().unwrap_or(false)).collect();
            AccountView {
                id: account.id,
                mfa_enabled: account.mfa_enabled(),
                mfa_required: model::access::mfa_required(&flags),
                username: account.username,
                display_name: account.display_name,
                is_admin: account.is_admin,
                active: account.active,
                last_login: logins.get(&account.id).cloned().unwrap_or_else(|| "noch nie".into()),
                groups,
                person_name: account.person_id.and_then(|id| person_names.get(&id).cloned()).unwrap_or_default(),
                person_id: account.person_id,
                email: account.email,
                sso_linked: account.sso_subject.is_some(),
                sso_only: account.sso_only,
                passkeys: account.passkeys as u32,
            }
        })
        .collect();

    let groups = groups
        .into_iter()
        .map(|(id, name, description, mfa_required, passkey_required)| GroupView {
            id,
            name,
            description,
            mfa_required,
            passkey_required,
            members: members.iter().filter(|m| m.0 == id).map(|m| m.1).collect(),
        })
        .collect();

    let grants: Vec<(i64, i64, Option<i64>, Option<i64>, i64, String)> = sqlx::query_as(
        "SELECT g.id, g.area_id, g.account_id, g.group_id, g.level, COALESCE(a.display_name, gr.name, '')
         FROM area_grants g
         LEFT JOIN accounts a ON a.id = g.account_id
         LEFT JOIN groups gr ON gr.id = g.group_id
         ORDER BY g.level DESC, 6",
    )
    .fetch_all(&st.pool)
    .await?;
    let duties: Vec<(i64, i64, Option<i64>, Option<i64>, String, String)> = sqlx::query_as(
        "SELECT d.id, d.area_id, d.account_id, d.group_id, d.duty, COALESCE(a.display_name, gr.name, '')
         FROM area_duties d LEFT JOIN accounts a ON a.id = d.account_id LEFT JOIN groups gr ON gr.id = d.group_id
         ORDER BY d.duty, 6",
    )
    .fetch_all(&st.pool)
    .await?;
    // Counting people only works on behalf of an account (row-level security); administrators see everyone.
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let areas: Vec<(i64, Option<i64>, String, String, i64)> = sqlx::query_as(
        "SELECT id, parent_id, kind, name, (SELECT COUNT(*) FROM persons p WHERE p.area_id = areas.id) FROM areas ORDER BY name",
    )
    .fetch_all(&mut *tx)
    .await?;
    drop(tx);
    let areas = areas
        .into_iter()
        .map(|(id, parent, kind, name, persons)| AreaView {
            id,
            parent,
            kind: AreaKind::parse(&kind),
            name,
            persons: persons as u32,
            grants: grants
                .iter()
                .filter(|g| g.1 == id)
                .map(|(grant_id, area_id, account, group, level, subject_name)| GrantRow {
                    id: *grant_id,
                    area_id: *area_id,
                    subject: match (account, group) {
                        (Some(account), _) => Subject::Account(*account),
                        (None, Some(group)) => Subject::Group(*group),
                        (None, None) => Subject::Group(0),
                    },
                    subject_name: subject_name.clone(),
                    level: Level::from_i64(*level),
                })
                .collect(),
            duties: duties
                .iter()
                .filter(|d| d.1 == id)
                .filter_map(|(duty_id, area_id, account, group, duty, subject_name)| {
                    Some(DutyRow {
                        id: *duty_id,
                        area_id: *area_id,
                        subject: match (account, group) {
                            (Some(account), _) => Subject::Account(*account),
                            (None, Some(group)) => Subject::Group(*group),
                            (None, None) => Subject::Group(0),
                        },
                        subject_name: subject_name.clone(),
                        duty: Duty::parse(duty)?,
                    })
                })
                .collect(),
        })
        .collect();
    Ok(Json(AdminData {
        accounts,
        groups,
        areas,
        persons: persons.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
    }))
}

// ---------------------------------------------------------------- Accounts

async fn account_name(st: &AppState, id: i64) -> ApiResult<String> {
    let name: Option<String> =
        sqlx::query_scalar("SELECT display_name FROM accounts WHERE id = $1").bind(id).fetch_optional(&st.pool).await?;
    name.ok_or_else(ApiError::not_found)
}

pub fn check_username(value: &str) -> ApiResult<String> {
    let name = value.trim().to_lowercase();
    let valid = (3..=40).contains(&name.len())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !valid {
        return Err(ApiError::invalid(
            "Der Benutzername braucht 3 bis 40 Zeichen: a–z, 0–9, Punkt, Strich, Unterstrich.",
        ));
    }
    Ok(name)
}

pub async fn create_account(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<NewAccount>,
) -> ApiResult<(StatusCode, Json<OneTimePassword>)> {
    let username = check_username(&input.username)?;
    let display_name = clean_text(&input.display_name, "Der Anzeigename", 1, 80)?;
    if input.is_admin {
        auth::require_recent(&st, &admin)?;
    }
    let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE username = $1")
        .bind(&username)
        .fetch_one(&st.pool)
        .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Diesen Benutzernamen gibt es schon."));
    }
    let password = crypto::random_password();
    let to_hash = password.clone();
    let hash = crypto::hash_password_limited(to_hash).await?;
    // The administrator role is never granted on creation, only through confirmation (four-eyes principle).
    // A new account starts in the language of the administrator who creates it.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (username, display_name, password_hash, is_admin, initial_password, language)
         VALUES ($1, $2, $3, false, true, COALESCE((SELECT language FROM accounts WHERE id = $4), 'en')) RETURNING id",
    )
    .bind(&username)
    .bind(&display_name)
    .bind(hash)
    .bind(admin.account.id)
    .fetch_one(&st.pool)
    .await?;
    audit::record(&st, admin.name(), "konto_angelegt", &format!("{display_name} ({username})")).await?;
    let mut note = String::new();
    if input.is_admin {
        let target = super::changes::Target { account_id: Some(id), group_id: None };
        let outcome = super::changes::propose(
            &st,
            &admin,
            "make_admin",
            target,
            serde_json::json!({}),
            &format!("{display_name} wird Administrator"),
        )
        .await?;
        note = outcome.message;
    }
    Ok((StatusCode::CREATED, Json(OneTimePassword { username, password, note })))
}

async fn other_active_admins(st: &AppState, except: i64) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE is_admin AND active AND id <> $1")
        .bind(except)
        .fetch_one(&st.pool)
        .await?)
}

pub async fn update_account(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<AccountUpdate>,
) -> ApiResult<axum::response::Response> {
    let target = auth::load_account(&st, id).await?.ok_or_else(ApiError::not_found)?;
    let loses_admin = target.is_admin && (input.active == Some(false) || input.is_admin == Some(false));
    // Deactivating an active administrator account takes over the role's four-eyes rule: it is revoked
    // and the account locked in one confirmed step (`revoke_admin` with `lock`).
    let lock_admin = target.is_admin && target.active && input.active == Some(false);
    let admin_change = input.is_admin.filter(|is_admin| *is_admin != target.is_admin);

    // Check everything first: an error must not leave half of the changes behind.
    // Unlocking and re-allowing passwords weaken protection, and locking an administrator removes
    // a control: only freshly confirmed.
    if input.active == Some(true) || input.sso_only == Some(false) || input.is_admin.is_some() || lock_admin {
        auth::require_recent(&st, &admin)?;
    }
    if id == admin.account.id && loses_admin {
        return Err(ApiError::forbidden(
            "Das eigene Konto kann man weder sperren noch die Administratorrolle abgeben.",
        ));
    }
    if loses_admin && other_active_admins(&st, id).await? == 0 {
        return Err(ApiError::conflict("Es muss mindestens ein aktiver Administrator bleiben."));
    }
    if admin_change == Some(true) && !target.active {
        return Err(ApiError::conflict("Das Konto ist gesperrt."));
    }
    if input.sso_only == Some(true) {
        if st.live().oidc.is_none() {
            return Err(ApiError::conflict("Die Anmeldung mit Microsoft ist nicht eingerichtet (PAKT_OIDC_ISSUER)."));
        }
        if id == admin.account.id {
            return Err(ApiError::forbidden("Das eigene Konto bleibt mit Passwort erreichbar (Notfallzugang)."));
        }
    }

    // Administrator role: four-eyes principle (only applies after confirmation by a second administrator). Before the
    // other writes, because it can still fail (a change for this account is already waiting).
    let mut changes = Vec::new();
    let mut outcome = None;
    let mut end_sessions = false;
    if lock_admin || admin_change.is_some() {
        let who = format!("{} ({})", target.display_name, target.username);
        let (kind, summary, done) = if lock_admin {
            (
                "revoke_admin",
                format!("{who} sperren und die Administratorrolle entziehen"),
                "gesperrt, Administratorrolle entzogen",
            )
        } else if admin_change == Some(true) {
            ("make_admin", format!("{who} zum Administrator machen"), "zum Administrator gemacht")
        } else {
            ("revoke_admin", format!("{who} die Administratorrolle entziehen"), "Administratorrolle entzogen")
        };
        let result = super::changes::propose(
            &st,
            &admin,
            kind,
            super::changes::Target { account_id: Some(id), group_id: None },
            if lock_admin { serde_json::json!({ "lock": true }) } else { serde_json::json!({}) },
            &summary,
        )
        .await?;
        if !result.pending {
            changes.push(done);
            end_sessions |= kind == "revoke_admin";
        }
        outcome = Some(result);
    }

    let mut tx = st.pool.begin().await?;
    if let Some(active) = input.active
        && !lock_admin
    {
        sqlx::query("UPDATE accounts SET active = $1 WHERE id = $2").bind(active).bind(id).execute(&mut *tx).await?;
        end_sessions |= !active;
        changes.push(if active { "entsperrt" } else { "gesperrt" });
    }
    if let Some(sso_only) = input.sso_only {
        sqlx::query("UPDATE accounts SET sso_only = $1 WHERE id = $2")
            .bind(sso_only)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if sso_only {
            // Existing sessions with a password end.
            sqlx::query("DELETE FROM sessions WHERE account_id = $1 AND method NOT LIKE 'Microsoft%'")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        changes.push(if sso_only {
            "nur noch Anmeldung mit Microsoft"
        } else {
            "Anmeldung mit Passwort wieder erlaubt"
        });
    }
    if input.sso_unlink {
        sqlx::query("UPDATE accounts SET sso_subject = NULL, sso_only = false WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        changes.push("Verknüpfung mit Microsoft gelöst");
    }
    if end_sessions {
        sqlx::query("DELETE FROM sessions WHERE account_id = $1").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if !changes.is_empty() {
        audit::record(
            &st,
            admin.name(),
            "konto_geaendert",
            &format!("{}: {}", target.display_name, changes.join(", ")),
        )
        .await?;
    }
    Ok(super::changes::reply(outcome))
}

/// Link an account to a person (against self-approval, for managers) and set the email.
pub async fn update_profile(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<AccountProfile>,
) -> ApiResult<StatusCode> {
    let target = auth::load_account(&st, id).await?.ok_or_else(ApiError::not_found)?;
    let mut email = clean_text(&input.email, "Die E-Mail-Adresse", 0, 200)?.to_lowercase();
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let person: Option<(String, String)> = match input.person_id {
        Some(person_id) => Some(
            sqlx::query_as("SELECT name, email FROM persons WHERE id = $1 AND left_at IS NULL")
                .bind(person_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ApiError::invalid("Diese Person gibt es nicht."))?,
        ),
        None => None,
    };
    if email.is_empty()
        && let Some((_, person_email)) = &person
    {
        email = person_email.clone();
    }
    if !email.is_empty() && !(email.contains('@') && email.split('@').nth(1).is_some_and(|d| d.contains('.'))) {
        return Err(ApiError::invalid("Die E-Mail-Adresse sieht nicht gültig aus."));
    }
    let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE person_id = $1 AND id <> $2")
        .bind(input.person_id)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Diese Person ist schon mit einem anderen Konto verknüpft."));
    }
    sqlx::query("UPDATE accounts SET person_id = $1, email = $2 WHERE id = $3")
        .bind(input.person_id)
        .bind(&email)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let who = person.map(|(name, _)| format!("verknüpft mit {name}")).unwrap_or_else(|| "ohne Person".into());
    let mail = if email.is_empty() { "ohne E-Mail".to_string() } else { format!("E-Mail {email}") };
    audit::record(&st, admin.name(), "konto_profil", &format!("{}: {who}, {mail}", target.display_name)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reset_password(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<OneTimePassword>> {
    auth::require_recent(&st, &admin)?;
    let target = auth::load_account(&st, id).await?.ok_or_else(ApiError::not_found)?;
    // Whoever knows the start password of an administrator could act as them and confirm their own
    // four-eyes changes. The role goes first, with four eyes; then the account is an ordinary one.
    if target.is_admin {
        return Err(ApiError::conflict(
            "Ein Administratorkonto bekommt kein Einmalpasswort. Bitte zuerst die Administratorrolle entziehen (vier Augen).",
        ));
    }
    let password = crypto::random_password();
    let to_hash = password.clone();
    let hash = crypto::hash_password_limited(to_hash).await?;
    sqlx::query("UPDATE accounts SET password_hash = $1, initial_password = true WHERE id = $2")
        .bind(hash)
        .bind(id)
        .execute(&st.pool)
        .await?;
    auth::end_all_sessions(&st, id).await?;
    audit::record(
        &st,
        admin.name(),
        "passwort_zurueckgesetzt",
        &format!("{}, alle Sitzungen beendet", target.display_name),
    )
    .await?;
    Ok(Json(OneTimePassword { username: target.username, password, note: String::new() }))
}

pub async fn reset_mfa(State(st): State<AppState>, Admin(admin): Admin, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    if id == admin.account.id {
        return Err(ApiError::forbidden("Den eigenen zweiten Faktor setzt ein anderer Administrator zurück."));
    }
    let target = auth::load_account(&st, id).await?.ok_or_else(ApiError::not_found)?;
    // For an administrator this stays possible alone (otherwise a small installation could not help an
    // administrator who lost the second factor), but only while no other administrator knows the
    // password: an unchanged start password together with a reset second factor would hand over the account.
    if target.is_admin && target.initial_password {
        return Err(ApiError::conflict(
            "Das Administratorkonto hat noch sein Startpasswort. Bitte zuerst die Administratorrolle entziehen (vier Augen).",
        ));
    }
    let mut tx = st.pool.begin().await?;
    sqlx::query("UPDATE accounts SET totp_secret = NULL, totp_pending = NULL, totp_last_step = 0 WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM recovery_codes WHERE account_id = $1").bind(id).execute(&mut *tx).await?;
    // Passkeys too: otherwise a lost key would stay valid.
    sqlx::query("DELETE FROM passkeys WHERE account_id = $1").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM sessions WHERE account_id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(
        &st,
        admin.name(),
        "zweiter_faktor_zurueckgesetzt",
        &format!("{}, alle Sitzungen beendet", target.display_name),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Account groups

async fn group_name(st: &AppState, id: i64) -> ApiResult<String> {
    let name: Option<String> =
        sqlx::query_scalar("SELECT name FROM groups WHERE id = $1").bind(id).fetch_optional(&st.pool).await?;
    name.ok_or_else(ApiError::not_found)
}

fn mfa_text(required: bool) -> &'static str {
    if required { "2FA Pflicht" } else { "2FA freiwillig" }
}

fn security_text(mfa: bool, passkey: bool) -> &'static str {
    if passkey { "nur Passkey" } else { mfa_text(mfa) }
}

pub async fn create_group(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<GroupInput>,
) -> ApiResult<StatusCode> {
    let name = clean_text(&input.name, "Der Name", 2, 80)?;
    let description = clean_text(&input.description, "Die Beschreibung", 0, 300)?;
    let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM groups WHERE lower(name) = lower($1)")
        .bind(&name)
        .fetch_one(&st.pool)
        .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Eine Gruppe mit diesem Namen gibt es schon."));
    }
    // A passkey requirement includes the 2FA requirement.
    let mfa = input.mfa_required || input.passkey_required;
    sqlx::query("INSERT INTO groups (name, description, mfa_required, passkey_required) VALUES ($1, $2, $3, $4)")
        .bind(&name)
        .bind(&description)
        .bind(mfa)
        .bind(input.passkey_required)
        .execute(&st.pool)
        .await?;
    audit::record(
        &st,
        admin.name(),
        "gruppe_angelegt",
        &format!("„{name}“, {}", security_text(mfa, input.passkey_required)),
    )
    .await?;
    Ok(StatusCode::CREATED)
}

pub async fn update_group(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<GroupInput>,
) -> ApiResult<axum::response::Response> {
    let before = group_name(&st, id).await?;
    let (was_mfa, was_passkey): (bool, bool) =
        sqlx::query_as("SELECT mfa_required, passkey_required FROM groups WHERE id = $1")
            .bind(id)
            .fetch_one(&st.pool)
            .await?;
    let name = clean_text(&input.name, "Der Name", 2, 80)?;
    let description = clean_text(&input.description, "Die Beschreibung", 0, 300)?;
    let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM groups WHERE lower(name) = lower($1) AND id <> $2")
        .bind(&name)
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Eine Gruppe mit diesem Namen gibt es schon."));
    }
    // Tightening applies immediately, weakening only with a second administrator.
    let want_passkey = input.passkey_required;
    let want_mfa = input.mfa_required || want_passkey;
    let mut outcome = None;
    let (mfa, passkey) = if was_mfa && !want_mfa {
        let summary = format!("Kontogruppe „{before}“: 2FA-Pflicht abschalten");
        outcome = Some(
            super::changes::propose(
                &st,
                &admin,
                "mfa_off",
                super::changes::Target { account_id: None, group_id: Some(id) },
                serde_json::json!({}),
                &summary,
            )
            .await?,
        );
        (was_mfa, was_passkey)
    } else if was_passkey && !want_passkey {
        let summary = format!("Kontogruppe „{before}“: Passkey-Pflicht abschalten (2FA bleibt Pflicht)");
        outcome = Some(
            super::changes::propose(
                &st,
                &admin,
                "passkey_off",
                super::changes::Target { account_id: None, group_id: Some(id) },
                serde_json::json!({}),
                &summary,
            )
            .await?,
        );
        (want_mfa, was_passkey)
    } else {
        (want_mfa, want_passkey)
    };
    // Without a second administrator the weakening applies right away (see changes::propose).
    let applied = outcome.as_ref().is_some_and(|o| !o.pending);
    let (mfa, passkey) = if applied { (want_mfa, want_passkey) } else { (mfa, passkey) };
    sqlx::query(
        "UPDATE groups SET name = $1, description = $2, mfa_required = $3, passkey_required = $4 WHERE id = $5",
    )
    .bind(&name)
    .bind(&description)
    .bind(mfa)
    .bind(passkey)
    .bind(id)
    .execute(&st.pool)
    .await?;
    audit::record(
        &st,
        admin.name(),
        "gruppe_geaendert",
        &format!("„{before}“ → „{name}“, {}", security_text(mfa, passkey)),
    )
    .await?;
    Ok(super::changes::reply(outcome))
}

pub async fn delete_group(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let name = group_name(&st, id).await?;
    // Otherwise the requirement and its members could be abolished without a second administrator.
    let (mfa, passkey, members): (bool, bool, i64) = sqlx::query_as(
        "SELECT mfa_required, passkey_required, (SELECT COUNT(*) FROM group_members m WHERE m.group_id = groups.id) FROM groups WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&st.pool)
    .await?;
    if (mfa || passkey) && members > 0 {
        return Err(ApiError::conflict(
            "Diese Gruppe verlangt einen zweiten Faktor und hat Mitglieder. Bitte zuerst die Pflicht abschalten oder die Mitglieder entfernen (beides mit Bestätigung durch einen zweiten Administrator).",
        ));
    }
    sqlx::query("DELETE FROM groups WHERE id = $1").bind(id).execute(&st.pool).await?;
    audit::record(&st, admin.name(), "gruppe_geloescht", &format!("„{name}“ samt Mitgliedschaften und Zuweisungen"))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn add_member(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<MemberInput>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let group = group_name(&st, id).await?;
    let account = account_name(&st, input.account_id).await?;
    sqlx::query("INSERT INTO group_members (group_id, account_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(input.account_id)
        .execute(&st.pool)
        .await?;
    audit::record(&st, admin.name(), "mitglied_hinzugefuegt", &format!("{account} → „{group}“")).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_member(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path((id, account_id)): Path<(i64, i64)>,
) -> ApiResult<axum::response::Response> {
    auth::require_recent(&st, &admin)?;
    let group = group_name(&st, id).await?;
    let account = account_name(&st, account_id).await?;
    // Removing someone from a group with a 2FA or passkey requirement weakens the account just like switching off the
    // requirement itself: same four-eyes principle (also for someone removing themselves).
    let (mfa, passkey): (bool, bool) =
        sqlx::query_as("SELECT mfa_required, passkey_required FROM groups WHERE id = $1")
            .bind(id)
            .fetch_one(&st.pool)
            .await?;
    let member: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM group_members WHERE group_id = $1 AND account_id = $2)")
            .bind(id)
            .bind(account_id)
            .fetch_one(&st.pool)
            .await?;
    if member && (mfa || passkey) {
        let summary = format!("{account} aus Kontogruppe „{group}“ entfernen ({})", security_text(mfa, passkey));
        let target = super::changes::Target { account_id: Some(account_id), group_id: Some(id) };
        let outcome =
            super::changes::propose(&st, &admin, "member_remove", target, serde_json::json!({}), &summary).await?;
        return Ok(super::changes::reply(Some(outcome)));
    }
    sqlx::query("DELETE FROM group_members WHERE group_id = $1 AND account_id = $2")
        .bind(id)
        .bind(account_id)
        .execute(&st.pool)
        .await?;
    audit::record(&st, admin.name(), "mitglied_entfernt", &format!("{account} aus „{group}“")).await?;
    Ok(super::changes::reply(None))
}

// ---------------------------------------------------------------- Areas and subsidiaries

async fn area_row(st: &AppState, id: i64) -> ApiResult<(Option<i64>, AreaKind, String)> {
    let row: Option<(Option<i64>, String, String)> =
        sqlx::query_as("SELECT parent_id, kind, name FROM areas WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.pool)
            .await?;
    let (parent, kind, name) = row.ok_or_else(ApiError::not_found)?;
    Ok((parent, AreaKind::parse(&kind), name))
}

/// Companies come first, subsidiaries below companies or subsidiaries, areas below everything.
async fn check_area(st: &AppState, input: &AreaInput, id: Option<i64>) -> ApiResult<String> {
    let name = clean_text(&input.name, "Der Name", 1, 120)?;
    match (input.kind, input.parent) {
        (AreaKind::Company, Some(_)) => {
            return Err(ApiError::invalid("Eine Firma steht ganz oben und hat keinen übergeordneten Bereich."));
        }
        (AreaKind::Subsidiary | AreaKind::Unit, None) => {
            return Err(ApiError::invalid("Bitte den übergeordneten Bereich wählen."));
        }
        _ => {}
    }
    if let Some(parent) = input.parent {
        let (_, parent_kind, _) =
            area_row(st, parent).await.map_err(|_| ApiError::invalid("Den übergeordneten Bereich gibt es nicht."))?;
        if input.kind == AreaKind::Subsidiary && parent_kind == AreaKind::Unit {
            return Err(ApiError::invalid("Eine Tochterfirma gehört unter eine Firma oder Tochterfirma."));
        }
        // No cycle: the new parent area must not lie below this area.
        if let Some(id) = id {
            let mut current = Some(parent);
            while let Some(step) = current {
                if step == id {
                    return Err(ApiError::invalid("Ein Bereich kann nicht unter sich selbst hängen."));
                }
                current = area_row(st, step).await?.0;
            }
        }
    }
    let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM areas WHERE parent_id IS NOT DISTINCT FROM $1 AND lower(name) = lower($2) AND id IS DISTINCT FROM $3")
        .bind(input.parent)
        .bind(&name)
        .bind(id)
        .fetch_one(&st.pool)
        .await?;
    if taken > 0 {
        return Err(ApiError::conflict("An dieser Stelle gibt es schon einen Bereich mit diesem Namen."));
    }
    Ok(name)
}

pub async fn create_area(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<AreaInput>,
) -> ApiResult<StatusCode> {
    let name = check_area(&st, &input, None).await?;
    sqlx::query("INSERT INTO areas (parent_id, kind, name) VALUES ($1, $2, $3)")
        .bind(input.parent)
        .bind(input.kind.slug())
        .bind(&name)
        .execute(&st.pool)
        .await?;
    audit::record(&st, admin.name(), "bereich_angelegt", &format!("{} „{name}“", input.kind.label())).await?;
    Ok(StatusCode::CREATED)
}

pub async fn update_area(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<AreaInput>,
) -> ApiResult<StatusCode> {
    let (_, _, before) = area_row(&st, id).await?;
    let name = check_area(&st, &input, Some(id)).await?;
    sqlx::query("UPDATE areas SET parent_id = $1, kind = $2, name = $3 WHERE id = $4")
        .bind(input.parent)
        .bind(input.kind.slug())
        .bind(&name)
        .bind(id)
        .execute(&st.pool)
        .await?;
    audit::record(&st, admin.name(), "bereich_geaendert", &format!("„{before}“ → {} „{name}“", input.kind.label()))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_area(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let (_, kind, name) = area_row(&st, id).await?;
    let mut tx = scoped(&st.pool, admin.account.id).await?;
    let blockers: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM areas WHERE parent_id = $1),
                (SELECT COUNT(*) FROM persons WHERE area_id = $1),
                (SELECT COUNT(*) FROM drifts WHERE area_id = $1),
                (SELECT COUNT(*) FROM roles WHERE area_id = $1),
                (SELECT COUNT(*) FROM reviews WHERE area_id = $1)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if blockers != (0, 0, 0, 0, 0) {
        return Err(ApiError::conflict(
            "Nur leere Bereiche lassen sich löschen: ohne Unterbereiche, Personen, Abweichungen, Rollen und Rezertifizierungen.",
        ));
    }
    sqlx::query("DELETE FROM areas WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    audit::record(&st, admin.name(), "bereich_geloescht", &format!("{} „{name}“", kind.label())).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Assignments

pub async fn create_grant(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<GrantInput>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    if input.level == Level::None {
        return Err(ApiError::invalid("Bitte eine Stufe wählen."));
    }
    let (_, _, area) = area_row(&st, input.area_id).await?;
    let (column, subject_id, subject) = match input.subject {
        Subject::Account(id) => ("account_id", id, format!("Konto {}", account_name(&st, id).await?)),
        Subject::Group(id) => ("group_id", id, format!("Gruppe „{}“", group_name(&st, id).await?)),
    };
    let existing: Option<i64> =
        sqlx::query_scalar(&format!("SELECT id FROM area_grants WHERE area_id = $1 AND {column} = $2"))
            .bind(input.area_id)
            .bind(subject_id)
            .fetch_optional(&st.pool)
            .await?;
    match existing {
        Some(grant_id) => {
            sqlx::query("UPDATE area_grants SET level = $1 WHERE id = $2")
                .bind(input.level.as_i64())
                .bind(grant_id)
                .execute(&st.pool)
                .await?;
        }
        None => {
            sqlx::query(&format!("INSERT INTO area_grants (area_id, {column}, level) VALUES ($1, $2, $3)"))
                .bind(input.area_id)
                .bind(subject_id)
                .bind(input.level.as_i64())
                .execute(&st.pool)
                .await?;
        }
    }
    audit::record(&st, admin.name(), "zugriff_vergeben", &format!("{subject}: {} in „{area}“", input.level.label()))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_grant(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let row: Option<(String, i64, String)> = sqlx::query_as(
        "SELECT a.name, g.level, COALESCE(ac.display_name, gr.name, '')
         FROM area_grants g JOIN areas a ON a.id = g.area_id
         LEFT JOIN accounts ac ON ac.id = g.account_id LEFT JOIN groups gr ON gr.id = g.group_id
         WHERE g.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    let (area, level, subject) = row.ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM area_grants WHERE id = $1").bind(id).execute(&st.pool).await?;
    audit::record(
        &st,
        admin.name(),
        "zugriff_entzogen",
        &format!("{subject}: {} in „{area}“", Level::from_i64(level).label()),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Additional duties

pub async fn create_duty(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<DutyInput>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let (_, _, area) = area_row(&st, input.area_id).await?;
    let (column, subject_id, subject) = match input.subject {
        Subject::Account(id) => ("account_id", id, format!("Konto {}", account_name(&st, id).await?)),
        Subject::Group(id) => ("group_id", id, format!("Gruppe „{}“", group_name(&st, id).await?)),
    };
    let inserted = sqlx::query(&format!(
        "INSERT INTO area_duties (area_id, {column}, duty) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING"
    ))
    .bind(input.area_id)
    .bind(subject_id)
    .bind(input.duty.slug())
    .execute(&st.pool)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ApiError::conflict("Diese Zusatzstufe ist dort schon vergeben."));
    }
    audit::record(&st, admin.name(), "zusatzstufe_vergeben", &format!("{subject}: {} in „{area}“", input.duty.label()))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_duty(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let row: Option<(String, String, String)> = sqlx::query_as(
        "SELECT a.name, d.duty, COALESCE(ac.display_name, gr.name, '')
         FROM area_duties d JOIN areas a ON a.id = d.area_id
         LEFT JOIN accounts ac ON ac.id = d.account_id LEFT JOIN groups gr ON gr.id = d.group_id
         WHERE d.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    let (area, duty, subject) = row.ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM area_duties WHERE id = $1").bind(id).execute(&st.pool).await?;
    let label = Duty::parse(&duty).map(|d| d.label()).unwrap_or("Zusatzstufe");
    audit::record(&st, admin.name(), "zusatzstufe_entzogen", &format!("{subject}: {label} in „{area}“")).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- Integrations

pub async fn integrations(State(st): State<AppState>, Admin(_admin): Admin) -> ApiResult<Json<IntegrationsPage>> {
    let rows: Vec<(
        i64,
        String,
        bool,
        bool,
        Vec<String>,
        String,
        String,
        String,
        String,
        String,
        String,
        bool,
        Vec<String>,
    )> = sqlx::query_as(
        "SELECT id, name, writes, active, systems, to_char(created_at, 'DD.MM.YYYY'),
                COALESCE(to_char(last_seen_at, 'DD.MM.YYYY HH24:MI'), 'noch nie'),
                COALESCE(to_char(last_snapshot_at, 'DD.MM.YYYY HH24:MI'), 'noch nie'),
                host, agent_version, last_error, COALESCE(last_seen_at > now() - interval '1 hour', false), networks
         FROM connectors ORDER BY name",
    )
    .fetch_all(&st.pool)
    .await?;
    let connectors = rows
        .into_iter()
        .map(
            |(
                id,
                name,
                writes,
                active,
                systems,
                created,
                last_seen,
                last_snapshot,
                host,
                version,
                last_error,
                healthy,
                networks,
            )| ConnectorView {
                id,
                name,
                writes,
                active,
                systems,
                created,
                last_seen,
                last_snapshot,
                host,
                version,
                last_error,
                healthy,
                networks,
                outdated: false,
            },
        )
        .collect::<Vec<_>>();
    let routes: Vec<(String, String, Option<i64>, String)> = sqlx::query_as(
        "SELECT r.system, r.mode, r.group_id, COALESCE(g.name, '') FROM fulfil_routes r LEFT JOIN groups g ON g.id = r.group_id",
    )
    .fetch_all(&st.pool)
    .await?;
    let mut routes: Vec<RouteView> = routes
        .into_iter()
        .map(|(system, mode, group_id, group_name)| RouteView {
            system: System::parse(&system),
            mode: FulfilMode::parse(&mode),
            group_id,
            group_name,
        })
        .collect();
    routes.sort_by_key(|r| System::ALL.iter().position(|s| *s == r.system));
    let groups: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM groups ORDER BY name").fetch_all(&st.pool).await?;
    let live = st.live();
    let ticket =
        live.ticket.as_ref().map(|t| format!("{} · {} · {}", t.kind.label(), t.url, t.queue)).unwrap_or_default();
    let sso = live.oidc.as_ref().map(|o| o.issuer.clone()).unwrap_or_default();
    let package = crate::updates::agent_package(&st.config.agent_dir);
    let (agent_version, agent_problem) = match &package {
        Some(p) => (p.version.clone(), p.problem.clone()),
        None => (String::new(), "kein Paket gefunden (PAKT_AGENT_DIR)".to_string()),
    };
    let connectors = connectors
        .into_iter()
        .map(|mut c: ConnectorView| {
            c.outdated = c.active
                && !c.version.is_empty()
                && agent_problem.is_empty()
                && crate::updates::newer(&agent_version, &c.version);
            c
        })
        .collect();
    Ok(Json(IntegrationsPage {
        connectors,
        routes,
        groups: groups.into_iter().map(|(id, name)| NamedId { id, name }).collect(),
        ticket,
        sso,
        agent_version,
        agent_problem,
    }))
}

pub async fn update_route(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(system): Path<String>,
    Json(input): Json<RouteInput>,
) -> ApiResult<StatusCode> {
    let system = System::ALL.into_iter().find(|s| s.slug() == system).ok_or_else(ApiError::not_found)?;
    if input.mode == FulfilMode::Agent && system == System::Manual {
        return Err(ApiError::invalid("Was von Hand umgesetzt wird, kann der Agent nicht übernehmen."));
    }
    let group = match input.group_id {
        Some(id) => Some(group_name(&st, id).await?),
        None => None,
    };
    sqlx::query("UPDATE fulfil_routes SET mode = $2, group_id = $3 WHERE system = $1")
        .bind(system.slug())
        .bind(input.mode.slug())
        .bind(input.group_id)
        .execute(&st.pool)
        .await?;
    let who = group.map(|g| format!(", Umsetzende „{g}“")).unwrap_or_default();
    audit::record(
        &st,
        admin.name(),
        "umsetzung_eingestellt",
        &format!("{}: {}{who}", system.label(), input.mode.label()),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn check_connector(input: &ConnectorInput) -> ApiResult<String> {
    clean_text(&input.name, "Der Name des Agenten", 2, 60)
}

pub async fn create_connector(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<ConnectorInput>,
) -> ApiResult<(StatusCode, Json<ConnectorToken>)> {
    auth::require_recent(&st, &admin)?;
    let name = check_connector(&input)?;
    let networks = crate::net::parse_list(input.networks.as_deref().unwrap_or("")).map_err(ApiError::invalid)?;
    let token = super::agent::new_token();
    let mut tx = st.pool.begin().await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO connectors (name, token_hash, writes, networks) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(&name)
    .bind(crypto::sha256_hex(token.as_bytes()))
    .bind(input.writes)
    .bind(&networks)
    .fetch_optional(&mut *tx)
    .await?;
    let id = id.ok_or_else(|| ApiError::conflict("Einen Agenten mit diesem Namen gibt es schon."))?;
    // With a one-time code nobody knows the first key; the agent fetches its own on login.
    let (token, code, expires) = if input.enroll {
        let (code, expires) = new_enrollment(&mut tx, id, admin.name()).await?;
        (String::new(), code, expires)
    } else {
        (token, String::new(), String::new())
    };
    tx.commit().await?;
    let mode = if input.writes { "liest und setzt um" } else { "liest nur" };
    let how = if input.enroll { ", Einmal-Code ausgegeben" } else { "" };
    audit::record(&st, admin.name(), "agent_angelegt", &format!("„{name}“, {mode}{how}")).await?;
    Ok((StatusCode::CREATED, Json(ConnectorToken { id, name, token, code, expires })))
}

/// New one-time code; earlier, unused codes of this agent are no longer valid.
async fn new_enrollment(conn: &mut sqlx::PgConnection, id: i64, by: &str) -> ApiResult<(String, String)> {
    let code = super::agent::new_code();
    sqlx::query("UPDATE connector_enrollments SET expires_at = now() WHERE connector_id = $1 AND used_at IS NULL AND expires_at > now()")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    let expires: String = sqlx::query_scalar(
        "INSERT INTO connector_enrollments (connector_id, code_hash, created_by) VALUES ($1, $2, $3) RETURNING to_char(expires_at, 'DD.MM.YYYY HH24:MI')",
    )
    .bind(id)
    .bind(super::agent::code_hash(&code))
    .bind(by)
    .fetch_one(&mut *conn)
    .await?;
    Ok((code, expires))
}

/// One-time code for an existing agent (e.g. new server). The previous key stays valid until the code is redeemed.
pub async fn enroll_connector(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<ConnectorToken>> {
    auth::require_recent(&st, &admin)?;
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM connectors WHERE id = $1 AND active")
        .bind(id)
        .fetch_optional(&st.pool)
        .await?;
    let name = name.ok_or_else(ApiError::not_found)?;
    let mut tx = st.pool.begin().await?;
    let (code, expires) = new_enrollment(&mut tx, id, admin.name()).await?;
    tx.commit().await?;
    audit::record(&st, admin.name(), "agent_code_neu", &format!("„{name}“: Einmal-Code bis {expires}")).await?;
    Ok(Json(ConnectorToken { id, name, token: String::new(), code, expires }))
}

/// Installation package for the agent: signed scripts, a prepared configuration with the address
/// of this installation and the public key for updates. Contains no key and no code.
pub async fn agent_package(State(st): State<AppState>, Admin(admin): Admin) -> ApiResult<axum::response::Response> {
    use axum::http::header;
    use axum::response::IntoResponse;
    let package = crate::updates::agent_package(&st.config.agent_dir)
        .filter(|p| p.problem.is_empty())
        .ok_or_else(|| ApiError::conflict("Das Paket des Agenten ist nicht gültig signiert (tools/agent-sign.sh)."))?;
    let files = crate::updates::install_files(&st.config.agent_dir, st.config.base_url.trim_end_matches('/'))
        .map_err(ApiError::conflict)?;
    audit::record(&st, admin.name(), "agent_paket_geladen", &format!("Version {}", package.version)).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"pakt-agent-{}.zip\"", package.version)),
        ],
        crate::zip::pack(&files),
    )
        .into_response())
}

pub async fn update_connector(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<ConnectorInput>,
) -> ApiResult<StatusCode> {
    auth::require_recent(&st, &admin)?;
    let name = check_connector(&input)?;
    let networks = match input.networks.as_deref() {
        Some(text) => Some(crate::net::parse_list(text).map_err(ApiError::invalid)?),
        None => None,
    };
    let updated = sqlx::query(
        "UPDATE connectors SET name = $2, writes = $3, active = $4, networks = COALESCE($5, networks) WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(input.writes)
    .bind(input.active)
    .bind(&networks)
    .execute(&st.pool)
    .await
    .map_err(|_| ApiError::conflict("Einen Agenten mit diesem Namen gibt es schon."))?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::not_found());
    }
    if !input.active {
        // A disabled agent no longer reports systems; its tasks fall back to humans.
        sqlx::query("DELETE FROM snapshot_systems WHERE connector_id = $1").bind(id).execute(&st.pool).await?;
        sqlx::query("UPDATE tasks SET status = 'open' WHERE mode = 'agent' AND status = 'sent'")
            .execute(&st.pool)
            .await?;
    }
    let mode = if input.writes { "liest und setzt um" } else { "liest nur" };
    let state = if input.active { "aktiv" } else { "abgeschaltet" };
    let nets = match &networks {
        Some(list) if list.is_empty() => ", Netze: alle".to_string(),
        Some(list) => format!(", Netze: {}", list.join(" ")),
        None => String::new(),
    };
    audit::record(&st, admin.name(), "agent_geaendert", &format!("„{name}“, {mode}, {state}{nets}")).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// New key; the old one is no longer valid from now on.
pub async fn rotate_connector(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<ConnectorToken>> {
    auth::require_recent(&st, &admin)?;
    let token = super::agent::new_token();
    let name: Option<String> = sqlx::query_scalar("UPDATE connectors SET token_hash = $2 WHERE id = $1 RETURNING name")
        .bind(id)
        .bind(crypto::sha256_hex(token.as_bytes()))
        .fetch_optional(&st.pool)
        .await?;
    let name = name.ok_or_else(ApiError::not_found)?;
    audit::record(
        &st,
        admin.name(),
        "agent_schluessel_neu",
        &format!("„{name}“: neuer Schlüssel, der alte gilt nicht mehr"),
    )
    .await?;
    Ok(Json(ConnectorToken { id, name, token, code: String::new(), expires: String::new() }))
}

// ---------------------------------------------------------------- Rights catalogue and segregation of duties

struct CleanCatalog {
    title: String,
    section: String,
    name: String,
    tech: String,
    level: String,
    description: String,
    target: String,
}

async fn check_catalog(st: &AppState, input: &CatalogInput, id: Option<i64>) -> ApiResult<CleanCatalog> {
    let item = CleanCatalog {
        title: clean_text(&input.title, "Der Titel", 2, 120)?,
        section: clean_text(&input.section, "Der Abschnitt", 2, 60)?,
        name: clean_text(&input.name, "Der Name", 1, 120)?,
        tech: clean_text(&input.tech, "Die technische Bezeichnung", 1, 200)?,
        level: clean_text(&input.level, "Die Stufe", 1, 40)?,
        description: clean_text(&input.description, "Die Beschreibung", 0, 500)?,
        target: String::new(),
    };
    if let Some(days) = input.max_days
        && !(1..=3650).contains(&days)
    {
        return Err(ApiError::invalid("Die Höchstdauer liegt zwischen 1 und 3650 Tagen."));
    }
    if input.privileged && !input.max_hours.is_some_and(|h| (1..=72).contains(&h)) {
        return Err(ApiError::invalid("Privilegierte Rechte brauchen eine Höchstdauer von 1 bis 72 Stunden."));
    }
    approvals::check(&input.chain).map_err(ApiError::invalid)?;
    if let Some(cost) = input.monthly_cost
        && !(cost.is_finite() && (0.0..=100_000.0).contains(&cost))
    {
        return Err(ApiError::invalid("Die Kosten je Monat liegen zwischen 0 und 100.000 €."));
    }
    let taken: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM catalog WHERE lower(title) = lower($1) AND id IS DISTINCT FROM $2")
            .bind(&item.title)
            .bind(id)
            .fetch_one(&st.pool)
            .await?;
    if taken > 0 {
        return Err(ApiError::conflict("Einen Eintrag mit diesem Titel gibt es schon."));
    }
    if let Some(owner) = input.owner_id {
        account_name(st, owner).await.map_err(|_| ApiError::invalid("Den Owner gibt es nicht."))?;
    }
    if let Some(group) = input.fulfil_group_id {
        group_name(st, group).await.map_err(|_| ApiError::invalid("Die Gruppe der Umsetzenden gibt es nicht."))?;
    }
    let target = clean_text(&input.target, "Das technische Ziel", 0, 256)?;
    if input.system == System::Exchange && !target.is_empty() {
        let right = target.rsplit_once(':').map(|(_, r)| r).unwrap_or("");
        if !matches!(right, "FullAccess" | "SendAs" | "SendOnBehalf") || !target.contains('@') {
            return Err(ApiError::invalid("Für Exchange: postfach@domain:FullAccess, :SendAs oder :SendOnBehalf."));
        }
    }
    if input.system == System::Manual && !target.is_empty() {
        return Err(ApiError::invalid("Was von Hand umgesetzt wird, braucht kein technisches Ziel."));
    }
    Ok(CleanCatalog { target, ..item })
}

pub async fn create_catalog(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<CatalogInput>,
) -> ApiResult<StatusCode> {
    let item = check_catalog(&st, &input, None).await?;
    sqlx::query(
        "INSERT INTO catalog (title, section, system, name, tech, level, risk, description, owner_id, max_days, active,
                              privileged, max_hours, chain, target, fulfil_group_id, monthly_cost, kind)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, round($17::numeric, 2), $18)",
    )
    .bind(&item.title)
    .bind(&item.section)
    .bind(input.system.slug())
    .bind(&item.name)
    .bind(&item.tech)
    .bind(&item.level)
    .bind(input.risk.slug())
    .bind(&item.description)
    .bind(input.owner_id)
    .bind(input.max_days)
    .bind(input.active)
    .bind(input.privileged)
    .bind(input.max_hours.filter(|_| input.privileged))
    .bind(approvals::slugs(&approvals::check(&input.chain).unwrap_or_default()))
    .bind(&item.target)
    .bind(input.fulfil_group_id)
    .bind(input.monthly_cost)
    .bind(input.kind.map(|k| k.slug()).unwrap_or(""))
    .execute(&st.pool)
    .await?;
    let limit = input.max_days.map(|d| format!(", höchstens {d} Tage")).unwrap_or_default();
    audit::record(
        &st,
        admin.name(),
        "katalog_angelegt",
        &format!("„{}“ ({}, Risiko {}{limit})", item.title, input.system.label(), input.risk.label()),
    )
    .await?;
    Ok(StatusCode::CREATED)
}

pub async fn update_catalog(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
    Json(input): Json<CatalogInput>,
) -> ApiResult<StatusCode> {
    let before: Option<(String, bool)> =
        sqlx::query_as("SELECT title, active FROM catalog WHERE id = $1").bind(id).fetch_optional(&st.pool).await?;
    let (before, was_active) = before.ok_or_else(ApiError::not_found)?;
    let item = check_catalog(&st, &input, Some(id)).await?;
    if was_active && !input.active {
        let in_roles: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM role_items WHERE catalog_id = $1")
            .bind(id)
            .fetch_one(&st.pool)
            .await?;
        if in_roles > 0 {
            return Err(ApiError::conflict(
                "Das Recht steckt noch in Rollen. Erst aus den Rollen nehmen, dann stilllegen.",
            ));
        }
    }
    sqlx::query(
        "UPDATE catalog SET title = $1, section = $2, system = $3, name = $4, tech = $5, level = $6, risk = $7,
                description = $8, owner_id = $9, max_days = $10, active = $11, privileged = $12, max_hours = $13, chain = $14,
                target = $16, fulfil_group_id = $17, monthly_cost = round($18::numeric, 2), kind = COALESCE(NULLIF($19, ''), kind)
         WHERE id = $15",
    )
    .bind(&item.title)
    .bind(&item.section)
    .bind(input.system.slug())
    .bind(&item.name)
    .bind(&item.tech)
    .bind(&item.level)
    .bind(input.risk.slug())
    .bind(&item.description)
    .bind(input.owner_id)
    .bind(input.max_days)
    .bind(input.active)
    .bind(input.privileged)
    .bind(input.max_hours.filter(|_| input.privileged))
    .bind(approvals::slugs(&approvals::check(&input.chain).unwrap_or_default()))
    .bind(id)
    .bind(&item.target)
    .bind(input.fulfil_group_id)
    .bind(input.monthly_cost)
    .bind(input.kind.map(|k| k.slug()).unwrap_or(""))
    .execute(&st.pool)
    .await?;
    let state = match (was_active, input.active) {
        (true, false) => ", stillgelegt (bestehende Vergaben bleiben)",
        (false, true) => ", wieder aktiv",
        _ => "",
    };
    audit::record(
        &st,
        admin.name(),
        "katalog_geaendert",
        &format!("„{before}“ → „{}“, Risiko {}{state}", item.title, input.risk.label()),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn create_conflict(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Json(input): Json<ConflictInput>,
) -> ApiResult<StatusCode> {
    if input.a_id == input.b_id {
        return Err(ApiError::invalid("Bitte zwei verschiedene Rechte wählen."));
    }
    let reason = clean_text(&input.reason, "Die Begründung", 3, 300)?;
    let (a, b) = (input.a_id.min(input.b_id), input.a_id.max(input.b_id));
    let titles: Vec<String> = sqlx::query_scalar("SELECT title FROM catalog WHERE id = ANY ($1) ORDER BY id")
        .bind([a, b].as_slice())
        .fetch_all(&st.pool)
        .await?;
    if titles.len() != 2 {
        return Err(ApiError::invalid("Diese Rechte gibt es im Katalog nicht."));
    }
    let inserted =
        sqlx::query("INSERT INTO catalog_conflicts (a_id, b_id, reason) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
            .bind(a)
            .bind(b)
            .bind(&reason)
            .execute(&st.pool)
            .await?
            .rows_affected();
    if inserted == 0 {
        return Err(ApiError::conflict("Diese Regel gibt es schon."));
    }
    audit::record(
        &st,
        admin.name(),
        "funktionstrennung_angelegt",
        &format!("„{}“ und „{}“: {reason}", titles[0], titles[1]),
    )
    .await?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_conflict(
    State(st): State<AppState>,
    Admin(admin): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT ca.title, cb.title FROM catalog_conflicts x JOIN catalog ca ON ca.id = x.a_id JOIN catalog cb ON cb.id = x.b_id
         WHERE x.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.pool)
    .await?;
    let (a, b) = row.ok_or_else(ApiError::not_found)?;
    sqlx::query("DELETE FROM catalog_conflicts WHERE id = $1").bind(id).execute(&st.pool).await?;
    audit::record(&st, admin.name(), "funktionstrennung_entfernt", &format!("„{a}“ und „{b}“")).await?;
    Ok(StatusCode::NO_CONTENT)
}
