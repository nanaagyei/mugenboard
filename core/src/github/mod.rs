//! GitHub, built into the core so every app and the command share it: signing in (`auth`) and the
//! HTTPS client (`http`). `openboard github …` is in `command`.

mod auth;
pub mod command;
mod http;

pub use auth::{Account, DeviceCode, GitHub, Poll, SignIn};
