//! How a request to a relay is signed. The relay is built from this same file, so both sides agree.
//!
//! The signature covers what is asked, when, and the hash of what is sent, so a request can't be turned
//! into another one, and the relay can refuse a stranger before it reads anything long. Sending the
//! same request again is harmless: everything a relay is asked to store it stores once.

use super::crypto::{self, Public, Signer};

const REQUEST: &str = "mugen relay request v1";
const BODY: &str = "mugen relay body v1";

/// Which computer asks, by its id in the project.
pub(crate) const DEVICE: &str = "mugen-device";
/// Instead of it for someone who only has an invitation: its public half.
pub(crate) const INVITE: &str = "mugen-invite";
/// Milliseconds since 1970.
pub(crate) const TIME: &str = "mugen-time";
pub(crate) const HASH: &str = "mugen-body";
pub(crate) const SIGNATURE: &str = "mugen-signature";
/// Only for making a project: whoever runs the relay gives it to those who may.
pub(crate) const PASSWORD: &str = "mugen-password";

/// How far the two clocks may be apart.
#[allow(dead_code)] // for relay/
pub(crate) const CLOCK: u64 = 5 * 60 * 1000;
/// The longest a relay holds a request while nothing is new, in seconds.
pub(crate) const WAIT: u64 = 50;

pub(crate) fn hash(body: &[u8]) -> Public {
    crypto::hash(BODY, &[body])
}

/// `path` is the part after the relay's own address, with its question mark.
pub(crate) fn sign(key: &Signer, method: &str, path: &str, time: u64, body: &Public) -> String {
    key.sign(REQUEST, &[method.as_bytes(), path.as_bytes(), &time.to_le_bytes(), &body.0])
}

#[allow(dead_code)] // for relay/
pub(crate) fn is_signed(key: &Public, method: &str, path: &str, time: u64, body: &Public, signature: &str) -> bool {
    let parts: [&[u8]; 4] = [method.as_bytes(), path.as_bytes(), &time.to_le_bytes(), &body.0];
    crypto::verify(key, REQUEST, &parts, signature)
}
