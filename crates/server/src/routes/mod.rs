//! API routes and serving of the UI.

mod admin;
mod adopt;
pub mod agent;
pub mod changes;
mod dashboard;
mod data;
mod equipment;
mod folders;
pub mod health;
mod impact;
mod import;
mod me;
mod offboarding;
mod passkeys;
mod privacy;
mod protocol;
pub mod reports;
mod requests;
pub mod reviews;
mod roles;
mod security;
mod session;
pub mod settings;
pub mod setup;
mod setup_import;
mod shop;
pub mod sso;
mod standard;
mod sync;
mod tasks;
mod team;
mod tokens;
mod views;
mod work;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{delete, get, patch, post};
use tower_http::services::ServeDir;

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use crate::web;

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/session", get(session::info))
        .route("/setup", get(setup::info).post(setup::run))
        .route("/login", post(session::login))
        .route("/login/mfa", post(session::mfa_verify))
        .route("/logout", post(session::logout))
        .route("/mfa/setup/start", post(session::mfa_setup_start))
        .route("/mfa/setup/finish", post(session::mfa_setup_finish))
        .route("/me", get(session::me))
        .route("/me/password", post(session::change_password))
        .route("/me/settings", post(me::settings))
        .route("/me/delegations", get(me::delegations).post(me::add_delegation))
        .route("/me/delegations/{id}", axum::routing::delete(me::delete_delegation))
        .route("/me/sessions", get(me::sessions))
        .route("/me/sessions/others", delete(me::end_other_sessions))
        .route("/me/sessions/{id}", delete(me::end_session))
        .route("/me/theme", post(me::theme))
        .route("/passkeys", get(passkeys::list))
        .route("/passkeys/register/start", post(passkeys::register_start))
        .route("/passkeys/register/finish", post(passkeys::register_finish))
        .route("/passkeys/{id}", delete(passkeys::delete))
        .route("/login/passkey/start", post(passkeys::login_start))
        .route("/login/passkey/finish", post(passkeys::login_finish))
        .route("/sso/start", get(sso::start))
        .route("/sso/callback", get(sso::callback))
        .route("/sso/link", post(sso::link))
        .route("/tasks", get(tasks::list))
        .route("/tasks/{id}", post(tasks::act))
        .route("/tasks/{id}/retry", post(tasks::retry))
        .route("/sync/systems", get(sync::systems))
        .route("/sync/orphans", get(sync::orphans))
        .route("/sync/links", post(sync::link).delete(sync::unlink))
        .route("/sync/unused", get(sync::unused))
        .route("/sync/resources", get(sync::resources))
        .route("/sync/folders", get(folders::tree))
        .route("/sync/folder", get(folders::folder))
        .route("/review-schedules", get(crate::schedules::list).post(crate::schedules::create))
        .route("/review-schedules/{id}", patch(crate::schedules::update).delete(crate::schedules::delete))
        .route("/reports/pruefbericht.pdf", get(reports::audit_pdf))
        .route("/audit", get(protocol::search))
        .route("/audit.csv", get(protocol::export))
        .route("/privacy", get(privacy::page))
        .route("/privacy/settings", post(privacy::save_settings))
        .route("/persons/{id}/disclosure", get(privacy::disclosure))
        .route("/notifications", get(me::notifications))
        .route("/notifications/read", post(me::read_notifications))
        .route("/overview", get(data::overview))
        .route("/dashboard", get(dashboard::dashboard))
        .route("/my/work", get(work::my_work))
        .route("/persons/bulk/roles", post(data::bulk_roles))
        .route("/assets", get(equipment::assets).post(equipment::create_asset))
        .route("/assets/{id}", patch(equipment::update_asset))
        .route("/assets/{id}/issue", post(equipment::issue_asset))
        .route("/assets/{id}/return", post(equipment::return_asset))
        .route("/persons/{id}/assets", get(equipment::person_assets))
        .route("/persons/{id}/checklist", get(equipment::person_checklist))
        .route("/checklists", get(equipment::checklist))
        .route("/checklists/{id}", post(equipment::act_item))
        .route("/admin/checklist-templates", get(equipment::templates).post(equipment::create_template))
        .route("/admin/checklist-templates/{id}", patch(equipment::update_template).delete(equipment::delete_template))
        .route("/admin/tokens", get(tokens::list).post(tokens::create))
        .route("/admin/tokens/{id}", delete(tokens::revoke))
        .route("/admin/health", get(health::admin_health))
        .route("/admin/import", post(setup_import::admin_import))
        .route("/me/language", post(me::language))
        .route("/me/reauth", get(session::reauth_options).post(session::reauth))
        .route("/me/reauth/passkey/start", post(passkeys::reauth_start))
        .route("/me/reauth/passkey", post(passkeys::reauth_finish))
        .route("/admin/changes", get(changes::list))
        .route("/admin/changes/{id}/approve", post(changes::approve))
        .route("/admin/changes/{id}/reject", post(changes::reject))
        .route("/admin/security", get(security::settings).post(security::save_settings))
        .route("/admin/version", get(health::version))
        .route("/admin/channel", post(health::set_channel))
        .route("/admin/settings", get(settings::page))
        .route("/admin/settings/{key}", post(settings::save).delete(settings::reset))
        .route("/admin/settings/{key}/test", post(settings::test))
        .route("/admin/setup", get(setup::progress).post(setup::dismiss))
        .route("/admin/selfcheck", post(setup::check))
        .route("/admin/demo", get(setup::demo).post(setup::remove_demo))
        .route("/admin/adopt", get(adopt::page).post(adopt::apply))
        .route("/admin/agent-package", get(admin::agent_package))
        .route("/audit/anchor-check", post(security::check_anchor))
        .route("/persons", get(data::persons).post(data::create_person))
        .route("/persons/{id}", get(data::person).patch(data::update_person))
        .route("/team", get(team::list))
        .route("/team/form", get(team::form))
        .route("/team/persons", post(team::create_person))
        .route("/team/persons/{id}", get(team::person))
        .route("/team/persons/{id}/requests", post(team::create_requests))
        .route("/team/persons/{id}/revoke", post(team::revoke))
        .route("/team/persons/{id}/role-hint", post(team::role_hint))
        .route("/team/persons/{id}/exit", post(team::plan_exit))
        .route("/team/persons/{id}/exit/cancel", post(team::cancel_exit))
        .route("/persons/{id}/offboarding", get(offboarding::view))
        .route("/persons/{id}/offboarding/now", post(offboarding::execute_now))
        .route("/persons/{id}/exit", post(data::plan_exit))
        .route("/persons/{id}/exit/cancel", post(data::cancel_exit))
        .route("/persons/{id}/suspend", post(data::suspend))
        .route("/persons/{id}/resume", post(data::resume))
        .route("/persons/{id}/compare/{other}", get(data::compare))
        .route("/persons/import", post(import::import))
        .route("/persons/{id}/grants", post(data::grant_direct))
        .route("/persons/{id}/grants/{grant_id}/revoke", post(data::revoke_direct))
        .route("/persons/{id}/roles", post(data::assign_role))
        .route("/persons/{id}/roles/{role_id}/remove", post(data::remove_role))
        .route("/catalog", get(data::catalog))
        .route("/conflicts", get(data::conflicts))
        .route("/requests", get(requests::requests).post(requests::create_request))
        .route("/requests/batch", post(requests::create_batch))
        .route("/requests/{id}", get(requests::request))
        .route("/requests/{id}/impact", get(requests::impact))
        .route("/shop/{person_id}", get(shop::page))
        .route("/shop/check", post(shop::check))
        .route("/views", get(views::list).post(views::save))
        .route("/views/{id}", delete(views::delete))
        .route("/export", post(views::export).layer(DefaultBodyLimit::max(16 * 1024 * 1024)))
        .route("/requests/{id}/decision", post(requests::decide))
        .route("/requests/{id}/withdraw", post(requests::withdraw))
        .route("/requests/{id}/comments", get(requests::comments).post(requests::add_comment))
        .route("/drifts", get(data::drifts))
        .route("/drifts/{id}", post(data::resolve_drift))
        .route("/roles", get(roles::list).post(roles::create))
        .route("/roles/suggestions", get(roles::suggestions))
        .route("/roles/{id}", patch(roles::update).delete(roles::delete))
        .route("/roles/{id}/items", post(roles::add_item))
        .route("/roles/{id}/items/{catalog_id}", axum::routing::delete(roles::remove_item))
        .route("/roles/{id}/recertify", post(roles::recertify))
        .route("/reviews", get(reviews::list).post(reviews::create))
        .route("/reviews/{id}", get(reviews::detail))
        .route("/reviews/{id}/items/{item_id}", post(reviews::decide))
        .route("/reviews/{id}/close", post(reviews::close))
        .route("/reviews/{id}/advice", post(reviews::apply_advice))
        .route("/reviews/{id}/items/{item_id}/forward", get(reviews::options).post(reviews::forward))
        .route("/reports", get(reports::overview))
        .route("/reports/grants.csv", get(reports::grants_csv))
        .route("/admin", get(admin::overview))
        .route("/admin/accounts", post(admin::create_account))
        .route("/admin/accounts/{id}", patch(admin::update_account))
        .route("/admin/accounts/{id}/password", post(admin::reset_password))
        .route("/admin/accounts/{id}/profile", post(admin::update_profile))
        .route("/admin/accounts/{id}/mfa-reset", post(admin::reset_mfa))
        .route("/admin/groups", post(admin::create_group))
        .route("/admin/groups/{id}", patch(admin::update_group).delete(admin::delete_group))
        .route("/admin/groups/{id}/members", post(admin::add_member))
        .route("/admin/groups/{id}/members/{account_id}", axum::routing::delete(admin::remove_member))
        .route("/admin/areas", post(admin::create_area))
        .route("/admin/areas/{id}", patch(admin::update_area).delete(admin::delete_area))
        .route("/admin/grants", post(admin::create_grant))
        .route("/admin/grants/{id}", axum::routing::delete(admin::delete_grant))
        .route("/admin/audit", get(protocol::search))
        .route("/admin/duties", post(admin::create_duty))
        .route("/admin/duties/{id}", delete(admin::delete_duty))
        .route("/admin/integrations", get(admin::integrations))
        .route("/admin/routes/{system}", patch(admin::update_route))
        .route("/admin/connectors", post(admin::create_connector))
        .route("/admin/connectors/{id}", patch(admin::update_connector))
        .route("/admin/connectors/{id}/token", post(admin::rotate_connector))
        .route("/admin/connectors/{id}/code", post(admin::enroll_connector))
        .route("/admin/catalog", post(admin::create_catalog))
        .route("/admin/standard", get(standard::page).post(standard::apply))
        .route("/admin/catalog/{id}", patch(admin::update_catalog))
        .route("/admin/conflicts", post(admin::create_conflict))
        .route("/admin/conflicts/{id}", axum::routing::delete(admin::delete_conflict))
        // Agent: own authentication with a key; snapshots may be large.
        .route("/agent/snapshot", post(agent::snapshot).layer(DefaultBodyLimit::max(64 * 1024 * 1024)))
        .route("/agent/enroll", post(agent::enroll))
        .route("/agent/tasks", get(agent::tasks))
        .route("/agent/update", get(agent::update_info))
        .route("/agent/update/script", get(agent::update_script))
        .route("/agent/tasks/{id}", post(agent::task_result))
        .fallback(|| async { ApiError::not_found() })
        .layer(middleware::from_fn_with_state(state.clone(), crate::auth::admin_net));

    let ui = ServeDir::new(&state.config.dist_dir).append_index_html_on_directories(true);
    Router::new()
        .route("/health", get(health::health))
        .route("/.well-known/security.txt", get(security::security_txt))
        .nest("/api", api)
        .fallback_service(ui)
        .layer(middleware::from_fn_with_state(state.clone(), web::guard))
        .layer(middleware::from_fn_with_state(state.clone(), web::real_ip))
        .with_state(state)
}

/// Initials from the display name, at most two.
pub fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|word| word.chars().next()).take(2).collect::<String>().to_uppercase()
}

/// Free text with length limits, without control characters.
pub fn clean_text(value: &str, label: &str, min: usize, max: usize) -> ApiResult<String> {
    let cleaned: String = value.trim().chars().filter(|c| !c.is_control()).collect();
    let len = cleaned.chars().count();
    if len < min {
        return Err(ApiError::invalid(if min <= 1 {
            format!("{label} fehlt.")
        } else {
            format!("{label} braucht mindestens {min} Zeichen.")
        }));
    }
    if len > max {
        return Err(ApiError::invalid(format!("{label} darf höchstens {max} Zeichen haben.")));
    }
    Ok(cleaned)
}
