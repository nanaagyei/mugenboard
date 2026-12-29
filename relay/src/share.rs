//! The core's own files for the member list, batches, and requests to join, so the relay judges by the
//! same rules as every Mugen. It uses the part that needs no key: it never has one.
#![allow(dead_code)]

#[path = "../../core/src/share/batch.rs"]
pub(crate) mod batch;
#[path = "../../core/src/share/chain.rs"]
pub(crate) mod chain;
#[path = "../../core/src/share/crypto.rs"]
pub(crate) mod crypto;
#[path = "../../core/src/share/invite.rs"]
pub(crate) mod invite;
#[path = "../../core/src/share/wire.rs"]
pub(crate) mod wire;

pub(crate) use chain::Members;
pub(crate) use crypto::Public;
