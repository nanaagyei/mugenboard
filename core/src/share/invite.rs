//! Invitations: the link, the request it lets someone make, and the code both sides can compare.
//!
//! A link opens nothing. Whoever has it can ask to join, and an owner lets them in; only then is the
//! project key locked for the new computer (`chain::Change::Add`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::chain::Members;
use super::crypto::{self, Device, DeviceKeys, Public, Signer};
use crate::error::CoreError;
use crate::people::checked_name;

const SECRET: &str = "mugen share invitation v1";
const JOIN: &str = "mugen share join v1";
const NAME: &str = "mugen share join name v1";
const CODE: &str = "mugen share code v1";
const LINK: &str = "mugen share link v1";
const SCHEME: &str = "mugen://join#";
const VERSION: u8 = 1;
const CHECK: usize = 8;
const MAX_ADDRESS: usize = 2000;
const MAX_REQUEST: usize = 512 * 1024;
/// How long an invitation is good for.
pub(super) const DAYS: i64 = 7;

/// Letters and digits that aren't mistaken for one another.
const LETTERS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// What an invitation link holds.
pub(super) struct Link {
    secret: Zeroizing<[u8; 32]>,
    /// The hash of the member list's first entry: nobody can show another project instead.
    pub first: Public,
    /// Where the project is stored: a repository or a relay.
    pub address: String,
}

impl Link {
    pub(super) fn new(first: Public, address: &str) -> Result<Self, CoreError> {
        if address.is_empty() || address.len() > MAX_ADDRESS || address.chars().any(char::is_control) {
            return Err(CoreError::invalid("That isn't an address a project can be shared at."));
        }
        Ok(Self { secret: Zeroizing::new(crypto::random()?), first, address: address.into() })
    }

    fn key(&self) -> Signer {
        Signer::from_seed(&crypto::hash(SECRET, &[self.secret.as_slice()]).0)
    }

    /// The public half, which stands in the member list.
    pub(super) fn id(&self) -> Public {
        self.key().public()
    }

    pub(super) fn write(&self) -> String {
        let mut all = vec![VERSION];
        all.extend(self.secret.as_slice());
        all.extend(self.first.0);
        all.extend(self.address.as_bytes());
        // Chat apps cut and change links; this notices.
        all.extend(&crypto::hash(LINK, &[&all]).0[..CHECK]);
        format!("{SCHEME}{}", crypto::text(&all))
    }

    pub(super) fn read(text: &str) -> Result<Self, CoreError> {
        let damaged = || CoreError::invalid("This isn't a whole invitation link. Copy it again, from start to end.");
        let all = crypto::bytes(text.trim().strip_prefix(SCHEME).ok_or_else(damaged)?).map_err(|_| damaged())?;
        let (rest, check) = all.split_at_checked(all.len().saturating_sub(CHECK)).ok_or_else(damaged)?;
        if rest.len() < 66 || crypto::hash(LINK, &[rest]).0[..CHECK] != *check {
            return Err(damaged());
        }
        if rest[0] != VERSION {
            return Err(CoreError::invalid("This invitation was made by a newer Mugen. Update Mugen here."));
        }
        let part = |from: usize| <[u8; 32]>::try_from(&rest[from..from + 32]).map_err(|_| damaged());
        let address = String::from_utf8(rest[65..].to_vec()).map_err(|_| damaged())?;
        Ok(Self { secret: Zeroizing::new(part(1)?), first: Public(part(33)?), address })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    v: u8,
    number: String,
    computer: Device,
    /// The name of who asks, locked for each computer in the project.
    names: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    invite: Public,
    request: String,
    /// By the key in the link, and by the computer's own.
    invited: String,
    signature: String,
}

/// A request that was really made with the invitation, by the computer it names.
pub(super) struct Request {
    pub invite: Public,
    pub computer: Device,
    pub name: String,
}

fn name_parts<'a>(number: &'a str, invite: &'a Public, id: &'a str) -> [&'a [u8]; 3] {
    [number.as_bytes(), &invite.0, id.as_bytes()]
}

/// Asks to join: signed with the link's key, with the name only people in the project can read.
pub(super) fn ask(members: &Members, link: &Link, keys: &DeviceKeys, name: &str) -> Result<String, CoreError> {
    let (invite, name) = (link.id(), checked_name(name)?);
    let mut names = BTreeMap::new();
    for (id, computer) in members.current() {
        let parts = name_parts(&members.number, &invite, id);
        names.insert(id.clone(), crypto::lock_for(&computer.device.open, NAME, &parts, name.as_bytes())?);
    }
    let body = Body { v: VERSION, number: members.number.clone(), computer: keys.device(), names };
    let raw = serde_json::to_vec(&body).map_err(|_| crypto::unreadable())?;
    let stored = Stored {
        invite,
        invited: link.key().sign(JOIN, &[&invite.0, &raw]),
        signature: keys.signer.sign(JOIN, &[&invite.0, &raw]),
        request: crypto::text(&raw),
    };
    serde_json::to_string(&stored).map_err(|_| crypto::unreadable())
}

/// The computer a request says it's from. Nothing is checked here.
pub(super) fn asks(request: &str) -> Option<String> {
    let stored: Stored = serde_json::from_str(request).ok()?;
    let body: Body = serde_json::from_slice(&crypto::bytes(&stored.request).ok()?).ok()?;
    Some(body.computer.id())
}

/// The invitation a request was made with.
pub(super) fn made_with(request: &str) -> Option<Public> {
    serde_json::from_str::<Stored>(request).ok().map(|stored| stored.invite)
}

pub(super) fn read(members: &Members, keys: &DeviceKeys, text: &str) -> Result<Request, CoreError> {
    if text.len() > MAX_REQUEST {
        return Err(crypto::unreadable());
    }
    let stored: Stored = serde_json::from_str(text).map_err(|_| crypto::unreadable())?;
    let raw = crypto::bytes(&stored.request)?;
    let parts: [&[u8]; 2] = [&stored.invite.0, &raw];
    if !crypto::verify(&stored.invite, JOIN, &parts, &stored.invited) {
        return Err(CoreError::invalid("This request wasn't made with the invitation."));
    }
    let body: Body = serde_json::from_slice(&raw).map_err(|_| crypto::unreadable())?;
    if body.v != VERSION || body.number != members.number {
        return Err(CoreError::invalid("This request is for another project."));
    }
    if !crypto::verify(&body.computer.sign, JOIN, &parts, &stored.signature) {
        return Err(CoreError::invalid("This request wasn't made by the computer it names."));
    }
    // Someone who came in after the request was made can't read the name, and still sees the code.
    let id = keys.device().id();
    let name = body
        .names
        .get(&id)
        .and_then(|locked| keys.opener.open(NAME, &name_parts(&members.number, &stored.invite, &id), locked).ok())
        .and_then(|name| String::from_utf8(name.to_vec()).ok())
        .and_then(|name| checked_name(&name).ok())
        .unwrap_or_default();
    Ok(Request { invite: stored.invite, computer: body.computer, name })
}

/// Twelve letters that are the same on both screens only if nobody put their own keys in between.
pub(super) fn code(first: &Public, invite: &Public, computer: &Device) -> String {
    let hash = crypto::hash(CODE, &[&first.0, &invite.0, &computer.sign.0, &computer.open.0]);
    let bits = hash.0[..8].iter().fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
    let letters: Vec<u8> = (0..12).map(|at| LETTERS[(bits >> (59 - 5 * at)) as usize & 31]).collect();
    letters.chunks(4).map(|part| String::from_utf8_lossy(part)).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::super::chain::tests::Group;
    use super::*;

    #[test]
    fn a_link_is_whole_or_refused() {
        let link = Link::new(Public([7; 32]), "https://relay.example.org/mugen").unwrap();
        let text = link.write();
        let read = Link::read(&format!(" {text}\n")).unwrap();
        assert_eq!((read.id(), read.first, &read.address), (link.id(), link.first, &link.address));
        for at in 0..text.len() {
            let mut bad = text.clone().into_bytes();
            bad[at] ^= 1;
            assert!(Link::read(&String::from_utf8(bad).unwrap()).is_err(), "byte {at}");
            assert!(Link::read(&text[..at]).is_err(), "cut at {at}");
        }
        assert!(Link::new(Public([7; 32]), "two\nlines").is_err());
        assert_ne!(Link::new(Public([7; 32]), "x").unwrap().id(), link.id());
    }

    #[test]
    fn a_request_needs_the_link_and_the_computer_it_names() {
        let ama = DeviceKeys::new().unwrap();
        let group = Group::new(&ama);
        let link = Link::new(group.first, "x").unwrap();
        let ben = DeviceKeys::new().unwrap();
        let text = ask(&group.members, &link, &ben, "Ben").unwrap();
        assert!(!text.contains("Ben"));
        let request = read(&group.members, &ama, &text).unwrap();
        assert_eq!((request.invite, &request.computer, request.name.as_str()), (link.id(), &ben.device(), "Ben"));
        for at in 0..text.len() {
            let mut bad = text.clone().into_bytes();
            bad[at] ^= 1;
            let Ok(bad) = String::from_utf8(bad) else { continue };
            assert!(read(&group.members, &ama, &bad).is_err(), "byte {at}: {bad}");
        }
        assert!(read(&Group::new(&ama).members, &ama, &text).is_err(), "another project");
        // Without the link, only its public half from the member list, nobody can sign.
        let mut forged: Stored = serde_json::from_str(&text).unwrap();
        forged.invited = ben.signer.sign(JOIN, &[&link.id().0, &crypto::bytes(&forged.request).unwrap()]);
        assert!(read(&group.members, &ama, &serde_json::to_string(&forged).unwrap()).is_err());
        // Someone else's keys under one's own signature.
        let mut stolen: Stored = serde_json::from_str(&text).unwrap();
        stolen.signature = ama.signer.sign(JOIN, &[&link.id().0, &crypto::bytes(&stolen.request).unwrap()]);
        assert!(read(&group.members, &ama, &serde_json::to_string(&stolen).unwrap()).is_err());
    }

    #[test]
    fn the_code_changes_with_every_key() {
        let (ben, eve) = (DeviceKeys::new().unwrap().device(), DeviceKeys::new().unwrap().device());
        let (first, invite) = (Public([1; 32]), Public([2; 32]));
        let ours = code(&first, &invite, &ben);
        assert_eq!((ours.len(), ours.matches('-').count()), (14, 2), "{ours}");
        let mixed = Device { sign: ben.sign, open: eve.open };
        for other in [code(&first, &invite, &eve), code(&first, &invite, &mixed), code(&invite, &invite, &ben)] {
            assert_ne!(ours, other);
        }
    }
}
