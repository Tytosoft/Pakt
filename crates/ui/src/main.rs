//! Pakt web interface.
//!
//! The API handles sign-in and supplies data for the areas the user can access.
//! The interface shows actions based on the user's permissions.

#[macro_use]
mod i18n;

mod account;
mod admin;
mod adopt;
mod api;
mod app;
mod auth;
mod chain;
mod connect;
mod dashboard;
mod equipment;
mod filters;
mod fold;
mod folders;
mod help;
mod lists;
mod manage;
mod offboarding;
mod operations;
mod pages;
mod picker;
mod protocol;
mod reauth;
mod request_page;
mod security;
mod settings;
mod setup;
mod shell;
mod shop;
mod standard;
mod state;
mod structure;
mod team;
mod webauthn;
mod widgets;
mod work;

fn main() {
    console_error_panic_hook::set_once();
    i18n::init();
    leptos::mount::mount_to_body(app::App);
}
