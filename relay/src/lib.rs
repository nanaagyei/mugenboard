//! A relay for shared Mugen projects: it stores what computers send each other, encrypted, and hands it
//! out. It can read none of it. What it knows is which keys belong to a project, how much they send,
//! and when.
//!
//! `store` is what's kept and every rule about it, `server` answers one request, `http` reads and writes
//! it on the wire, and `limits` is how much of everything there may be.

mod http;
mod limits;
mod server;
mod share;
mod store;

pub use limits::Limits;
pub use server::{Relay, Running};
pub use store::About;

/// What the shared files expect of the crate they are in.
mod error {
    #[derive(Debug)]
    pub enum CoreError {
        InvalidInput(String),
        Storage { message: String },
    }

    impl CoreError {
        pub(crate) fn invalid(message: impl Into<String>) -> Self {
            Self::InvalidInput(message.into())
        }
    }

    impl std::fmt::Display for CoreError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let (Self::InvalidInput(message) | Self::Storage { message }) = self;
            f.write_str(message)
        }
    }
}

mod clock {
    pub(crate) fn is_device_id(text: &str) -> bool {
        text.len() == 16 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }
}

mod people {
    use crate::error::CoreError;

    /// Names are encrypted for the people in a project; nothing here ever sees one.
    pub(crate) fn checked_name(name: &str) -> Result<String, CoreError> {
        Ok(name.trim().to_string())
    }
}
