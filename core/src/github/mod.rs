//! GitHub, built into the core so every app and the command share it: signing in (`auth`) and the
//! HTTPS client (`http`), linking a project to a repository and importing its issues (`import`),
//! keeping both sides the same (`sync`), who has an issue (`people`), and their pull requests (`pulls`).
//! `app` is what the apps show, and `mugen github …` is in `command`.

pub mod app;
mod auth;
pub mod command;
pub(crate) mod http;
pub mod import;
pub mod people;
pub mod pulls;
pub mod sync;
#[cfg(test)]
pub(crate) mod testing;

pub use auth::{Account, DeviceCode, GitHub, Poll, SignIn};
