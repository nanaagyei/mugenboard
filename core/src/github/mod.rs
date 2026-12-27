//! GitHub, built into the core so every app and the command share it: signing in (`auth`) and the
//! HTTPS client (`http`), linking a project to a repository and importing its issues (`import`),
//! and keeping both sides the same (`sync`).
//! `mugen github …` is in `command`.

mod auth;
pub mod command;
mod http;
pub mod import;
pub mod sync;
#[cfg(test)]
mod testing;

pub use auth::{Account, DeviceCode, GitHub, Poll, SignIn};
