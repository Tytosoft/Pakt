//! Shared types for the server and the UI, and the rules for who may see
//! and edit which area. No I/O, so that it also runs in WebAssembly.

pub mod access;
pub mod browse;
pub mod dto;
pub mod setup;
pub mod team;
