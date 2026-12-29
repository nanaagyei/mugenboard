//! The member list of a shared project: a chain of signed entries that says who is in it, with
//! which computers, and which project key counts. Each entry holds the hash of the one before, so
//! whoever stores the list can't add a person or change the past.
//!
//! There is one list, never two that get merged. The place that stores it takes an entry only when
//! it follows the newest one; whoever comes second reads the new list and tries again. Two
//! different entries in one place mean that place shows people different things (`Broken::Forked`).
//!
//! `Members::take` is a plain function from entries to who is in: no database, no clock, no network.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::crypto::{self, Device, DeviceKeys, Key, Public, lock_for};
use crate::error::CoreError;

const ENTRY: &str = "mugen share entry v1";
const KEY: &str = "mugen share project key v1";
/// Generous for a project with hundreds of computers, small enough to read without a worry.
const MAX_ENTRY: usize = 512 * 1024;
const VERSION: u32 = 1;

/// Why an entry wasn't taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Broken {
    /// Wrong, or not allowed. The list stays as it was.
    Refused(String),
    /// Another entry already has this place: the storing place shows people different lists.
    Forked,
    /// Some entries before this one are missing.
    Early,
    /// Made by a newer version of Mugen.
    Newer,
}

impl From<Broken> for CoreError {
    fn from(broken: Broken) -> Self {
        CoreError::invalid(match broken {
            Broken::Refused(reason) => reason,
            Broken::Forked => {
                "The member list doesn't match the one this computer saw before. Someone may have changed what is stored.".into()
            }
            Broken::Early => "Part of the member list is missing.".into(),
            Broken::Newer => "The member list was changed by a newer Mugen. Update Mugen here.".into(),
        })
    }
}

fn refused<T>(reason: &str) -> Result<T, Broken> {
    Err(Broken::Refused(reason.into()))
}

/// A new project key: which one it is, and the key locked for each computer in the project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewKey {
    fingerprint: Public,
    locked: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Who {
    Person(String),
    Computer(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    /// The first entry. `number` names the project to whoever stores it; `project` is a hash of its
    /// real id, so a starting copy can't be for another project.
    Start {
        number: String,
        project: Public,
        person: String,
        computer: Device,
        key: NewKey,
    },
    /// `id` is the public half of the key in the link. Without `person` it's for someone new.
    Invite {
        id: Public,
        person: Option<String>,
        ends: i64,
    },
    Cancel {
        id: Public,
    },
    /// Lets in the computer that used an invitation, with the project key locked for it.
    Add {
        person: String,
        computer: Device,
        invite: Public,
        locked: String,
    },
    /// `last` is the number of the last batch that counts from each computer that goes.
    Remove {
        who: Who,
        last: BTreeMap<String, u64>,
        key: Option<NewKey>,
    },
    Key {
        key: NewKey,
    },
    Owner {
        person: String,
        owner: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    v: u32,
    n: u64,
    previous: Option<Public>,
    by: String,
    change: Change,
}

/// An entry as it's stored: the exact bytes that were signed, never written again from their parts.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    by: String,
    entry: String,
    signature: String,
}

/// A computer that is or was in the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Computer {
    pub device: Device,
    pub person: String,
    /// The computer that let it in; its own id for the first one.
    pub by: String,
    /// The entry that let it in.
    pub since: u64,
    /// The entry that removed it, and its last batch that counts.
    pub until: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Invite {
    pub person: Option<String>,
    pub ends: i64,
    pub by: String,
}

#[derive(Debug, Clone)]
struct ProjectKey {
    since: u64,
    fingerprint: Public,
    locked: BTreeMap<String, String>,
}

/// Who is in a project after some entries.
#[derive(Debug, Clone, Default)]
pub(crate) struct Members {
    pub number: String,
    pub project: Option<Public>,
    hashes: Vec<Public>,
    /// People who are in, and whether each is an owner.
    pub people: BTreeMap<String, bool>,
    pub computers: BTreeMap<String, Computer>,
    pub invites: BTreeMap<Public, Invite>,
    used: BTreeSet<Public>,
    keys: Vec<ProjectKey>,
    /// Someone left by themselves and still has the newest key.
    pub needs_key: bool,
}

/// The computer an entry says it's from.
pub(crate) fn signer(entry: &str) -> Option<String> {
    serde_json::from_str::<Stored>(entry).ok().map(|stored| stored.by)
}

/// The hash an entry would have as the first one, which is what names a list.
#[allow(dead_code)] // for relay/
pub(crate) fn first_of(entry: &str) -> Option<Public> {
    let stored: Stored = serde_json::from_str(entry).ok()?;
    Some(crypto::hash(ENTRY, &[&crypto::bytes(&stored.entry).ok()?]))
}

/// What an entry did to the list.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    New,
    Known,
}

impl Members {
    /// The list from its first entry, which must be the one with the hash `first`.
    pub(crate) fn read<'a>(first: &Public, entries: impl IntoIterator<Item = &'a str>) -> Result<Self, Broken> {
        let mut members = Self::default();
        for entry in entries {
            members.take(first, entry)?;
        }
        Ok(members)
    }

    /// The number of the newest entry.
    pub(crate) fn head(&self) -> u64 {
        self.hashes.len().saturating_sub(1) as u64
    }

    pub(crate) fn hash_at(&self, n: u64) -> Option<Public> {
        self.hashes.get(usize::try_from(n).ok()?).copied()
    }

    /// The person whose computer this is, if it's still in.
    pub(crate) fn person_at(&self, computer: &str) -> Option<&str> {
        self.computers
            .get(computer)
            .filter(|computer| computer.until.is_none())
            .map(|computer| computer.person.as_str())
    }

    pub(crate) fn is_owner(&self, person: &str) -> bool {
        self.people.get(person).copied().unwrap_or_default()
    }

    /// The computers that are in, by id.
    pub(crate) fn current(&self) -> impl Iterator<Item = (&String, &Computer)> {
        self.computers.iter().filter(|(_, computer)| computer.until.is_none())
    }

    /// Checks an entry and takes it in. On an error the list is as it was.
    pub(crate) fn take(&mut self, first: &Public, text: &str) -> Result<Taken, Broken> {
        if text.len() > MAX_ENTRY {
            return refused("An entry of the member list is too large.");
        }
        let damaged = || Broken::Refused("An entry of the member list isn't readable.".into());
        let stored: Stored = serde_json::from_str(text).map_err(|_| damaged())?;
        let raw = crypto::bytes(&stored.entry).map_err(|_| damaged())?;
        let hash = crypto::hash(ENTRY, &[&raw]);
        if self.hashes.is_empty() && hash != *first {
            return refused("This is the member list of another project.");
        }
        if self.hashes.contains(&hash) {
            return Ok(Taken::Known);
        }
        // Everyone after the first entry has to be known already; the first one is what was agreed on.
        if let Some(computer) = self.computers.get(&stored.by)
            && !crypto::verify(&computer.device.sign, ENTRY, &[&raw], &stored.signature)
        {
            return refused("An entry of the member list has a wrong signature.");
        }
        let body: Body = serde_json::from_slice(&raw).map_err(|_| match serde_json::from_slice(&raw) {
            Ok(serde_json::Value::Object(map)) if map.get("v").and_then(|v| v.as_u64()) > Some(VERSION.into()) => {
                Broken::Newer
            }
            _ => damaged(),
        })?;
        if body.v != VERSION {
            return Err(Broken::Newer);
        }
        let next = self.hashes.len() as u64;
        if self.hashes.is_empty() {
            let Change::Start { computer, .. } = &body.change else { return Err(damaged()) };
            if !crypto::verify(&computer.sign, ENTRY, &[&raw], &stored.signature) {
                return refused("An entry of the member list has a wrong signature.");
            }
        } else if !self.computers.contains_key(&stored.by) {
            return Err(if body.n > next {
                Broken::Early
            } else {
                Broken::Refused("Someone who isn't in the project tried to change its member list.".into())
            });
        }
        if body.by != stored.by {
            return Err(damaged());
        }
        if body.n < next {
            return Err(Broken::Forked);
        }
        if body.n > next {
            return Err(Broken::Early);
        }
        if body.previous != self.hashes.last().copied() {
            return Err(Broken::Forked);
        }
        let mut after = self.clone();
        after.change(&body)?;
        after.hashes.push(hash);
        *self = after;
        Ok(Taken::New)
    }

    fn change(&mut self, body: &Body) -> Result<(), Broken> {
        let n = body.n;
        if let Change::Start { number, project, person, computer, key } = &body.change {
            if n != 0 || computer.id() != body.by {
                return refused("The member list doesn't start right.");
            }
            self.number.clone_from(number);
            self.project = Some(*project);
            self.people.insert(person.clone(), true);
            self.let_in(n, &body.by, person, computer)?;
            return self.new_key(n, key);
        }
        let Some(signer) = self.person_at(&body.by).map(str::to_string) else {
            return refused("Someone who was removed tried to change the member list.");
        };
        let owner = self.is_owner(&signer);
        let not_allowed = || refused("Only an owner of the project can do this.");
        match &body.change {
            Change::Start { .. } => return refused("The member list starts twice."),
            Change::Invite { id, person, ends } => {
                if !owner && person.as_deref() != Some(&signer) {
                    return not_allowed();
                }
                if !self.used.insert(*id) {
                    return refused("This invitation was used before.");
                }
                self.invites.insert(*id, Invite { person: person.clone(), ends: *ends, by: signer });
            }
            Change::Cancel { id } => {
                let Some(invite) = self.invites.get(id) else { return refused("This invitation isn't open.") };
                if !owner && invite.by != signer {
                    return not_allowed();
                }
                self.invites.remove(id);
            }
            Change::Add { person, computer, invite, locked } => {
                if !owner && *person != signer {
                    return not_allowed();
                }
                let Some(invite) = self.invites.remove(invite) else { return refused("This invitation isn't open.") };
                match &invite.person {
                    Some(meant) if meant != person => return refused("This invitation is for someone else."),
                    None if self.knows(person) => return refused("This invitation is for someone new."),
                    _ => {}
                }
                self.people.entry(person.clone()).or_insert(false);
                self.let_in(n, &body.by, person, computer)?;
                let Some(key) = self.keys.last_mut() else { return refused("The project has no key.") };
                key.locked.insert(computer.id(), locked.clone());
            }
            Change::Remove { who, last, key } => self.remove(n, body, &signer, owner, who, last, key.as_ref())?,
            Change::Key { key } => {
                if !owner {
                    return not_allowed();
                }
                self.new_key(n, key)?;
            }
            Change::Owner { person, owner: makes } => {
                if !owner {
                    return not_allowed();
                }
                let Some(held) = self.people.get_mut(person) else { return refused("They aren't in the project.") };
                *held = *makes;
            }
        }
        if !self.people.values().any(|owner| *owner) {
            return refused("A project keeps at least one owner. Make someone else an owner first.");
        }
        Ok(())
    }

    fn knows(&self, person: &str) -> bool {
        self.people.contains_key(person) || self.computers.values().any(|computer| computer.person == person)
    }

    fn let_in(&mut self, n: u64, by: &str, person: &str, device: &Device) -> Result<(), Broken> {
        let taken = self.computers.values().any(|other| {
            [other.device.sign, other.device.open].iter().any(|key| *key == device.sign || *key == device.open)
        });
        let id = device.id();
        if taken || self.computers.contains_key(&id) {
            return refused("This computer was in the project before. It needs new keys to come back.");
        }
        let computer = Computer { device: device.clone(), person: person.into(), by: by.into(), since: n, until: None };
        self.computers.insert(id, computer);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn remove(
        &mut self,
        n: u64,
        body: &Body,
        signer: &str,
        owner: bool,
        who: &Who,
        last: &BTreeMap<String, u64>,
        key: Option<&NewKey>,
    ) -> Result<(), Broken> {
        let going = self.going(who);
        let Some(person) = going.first().map(|id| self.computers[id].person.clone()) else {
            return refused("They aren't in the project.");
        };
        if !owner && person != signer {
            return refused("Only an owner of the project can do this.");
        }
        if !going.iter().eq(last.keys()) {
            return refused("The removal doesn't name the right computers.");
        }
        for id in &going {
            if let Some(computer) = self.computers.get_mut(id) {
                computer.until = Some((n, last[id]));
            }
        }
        if !self.current().any(|(_, computer)| computer.person == person) {
            self.people.remove(&person);
        }
        // Whoever goes by themselves would know the key they make.
        match key {
            None if going.contains(&body.by) => self.needs_key = true,
            Some(_) if going.contains(&body.by) => return refused("Someone who leaves can't make the new key."),
            Some(key) => self.new_key(n, key)?,
            None => return refused("Removing someone needs a new key."),
        }
        Ok(())
    }

    /// The computers that go with `who`.
    pub(crate) fn going(&self, who: &Who) -> Vec<String> {
        self.current()
            .filter(|(id, computer)| match who {
                Who::Person(person) => computer.person == *person,
                Who::Computer(wanted) => *id == wanted,
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn new_key(&mut self, n: u64, key: &NewKey) -> Result<(), Broken> {
        if !self.current().map(|(id, _)| id).eq(key.locked.keys()) {
            return refused("The new key isn't for exactly the computers in the project.");
        }
        if self.keys.iter().any(|old| old.fingerprint == key.fingerprint) {
            return refused("The new key was used before.");
        }
        self.keys.push(ProjectKey { since: n, fingerprint: key.fingerprint, locked: key.locked.clone() });
        self.needs_key = false;
        Ok(())
    }

    /// Opens the project key that counted at entry `n` with this computer's keys.
    pub(crate) fn key_at(&self, n: u64, keys: &DeviceKeys) -> Result<Key, CoreError> {
        let id = keys.device().id();
        let key = self.keys.iter().rev().find(|key| key.since <= n).ok_or_else(crypto::unreadable)?;
        let locked = key
            .locked
            .get(&id)
            .ok_or_else(|| CoreError::invalid("This is from before this computer was in the project."))?;
        let parts: [&[u8]; 3] = [self.number.as_bytes(), &key.fingerprint.0, id.as_bytes()];
        let opened = Key::from_bytes(&keys.opener.open(KEY, &parts, locked)?)?;
        // Someone could lock different keys for different people, who would then see different things.
        if opened.fingerprint() != key.fingerprint {
            return Err(CoreError::invalid("The project key isn't the one the member list names."));
        }
        Ok(opened)
    }

    // MARK: Making entries

    fn lock(&self, key: &Key, device: &Device) -> Result<String, CoreError> {
        let id = device.id();
        let parts: [&[u8]; 3] = [self.number.as_bytes(), &key.fingerprint().0, id.as_bytes()];
        lock_for(&device.open, KEY, &parts, key.bytes())
    }

    /// A new key for everyone who is in, but for the computers in `without`.
    fn make_key(&self, without: &[String]) -> Result<NewKey, CoreError> {
        let key = Key::new()?;
        let mut locked = BTreeMap::new();
        for (id, computer) in self.current().filter(|(id, _)| !without.contains(id)) {
            locked.insert(id.clone(), self.lock(&key, &computer.device)?);
        }
        Ok(NewKey { fingerprint: key.fingerprint(), locked })
    }

    /// The first entry of a new list, and its hash.
    pub(crate) fn start(
        keys: &DeviceKeys,
        number: &str,
        project: Public,
        person: &str,
    ) -> Result<(String, Public), CoreError> {
        let number = number.to_string();
        let (device, key) = (keys.device(), Key::new()?);
        let locked = Self { number: number.clone(), ..Self::default() }.lock(&key, &device)?;
        let key = NewKey { fingerprint: key.fingerprint(), locked: BTreeMap::from([(device.id(), locked)]) };
        let change = Change::Start { number, project, person: person.into(), computer: device, key };
        let entry = Self::default().sign(keys, change)?;
        let raw = serde_json::from_str::<Stored>(&entry).map_err(|_| crypto::unreadable())?.entry;
        let first = crypto::hash(ENTRY, &[&crypto::bytes(&raw)?]);
        Self::read(&first, [entry.as_str()])?;
        Ok((entry, first))
    }

    /// An entry that follows this list, ready to store. Refused here if others would refuse it.
    pub(crate) fn write(&self, keys: &DeviceKeys, change: Change) -> Result<String, CoreError> {
        let entry = self.sign(keys, change)?;
        self.clone().take(&self.hashes[0], &entry)?;
        Ok(entry)
    }

    fn sign(&self, keys: &DeviceKeys, change: Change) -> Result<String, CoreError> {
        let by = keys.device().id();
        let body = Body {
            v: VERSION,
            n: self.hashes.len() as u64,
            previous: self.hashes.last().copied(),
            by: by.clone(),
            change,
        };
        let raw = serde_json::to_vec(&body).map_err(|_| crypto::unreadable())?;
        let stored = Stored { by, signature: keys.signer.sign(ENTRY, &[&raw]), entry: crypto::text(&raw) };
        serde_json::to_string(&stored).map_err(|_| crypto::unreadable())
    }

    /// Lets in a computer that asked with the open invitation `invite`.
    pub(crate) fn add(
        &self,
        keys: &DeviceKeys,
        person: &str,
        computer: Device,
        invite: Public,
    ) -> Result<String, CoreError> {
        let locked = self.lock(&self.key_at(self.head(), keys)?, &computer)?;
        self.write(keys, Change::Add { person: person.into(), computer, invite, locked })
    }

    /// Removes someone, or one computer. `last` tells the newest batch seen from a computer.
    pub(crate) fn remove_entry(
        &self,
        keys: &DeviceKeys,
        who: Who,
        last: impl Fn(&str) -> u64,
    ) -> Result<String, CoreError> {
        let going = self.going(&who);
        let key = if going.contains(&keys.device().id()) { None } else { Some(self.make_key(&going)?) };
        let last = going.into_iter().map(|id| (id.clone(), last(&id))).collect();
        self.write(keys, Change::Remove { who, last, key })
    }

    pub(crate) fn key_entry(&self, keys: &DeviceKeys) -> Result<String, CoreError> {
        self.write(keys, Change::Key { key: self.make_key(&[])? })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A list, and the keys of everyone who ever had some.
    pub(crate) struct Group {
        pub first: Public,
        pub entries: Vec<String>,
        pub members: Members,
    }

    impl Group {
        pub(crate) fn new(keys: &DeviceKeys) -> Self {
            let (entry, first) =
                Members::start(keys, &crypto::text(&crypto::random::<16>().unwrap()), Public([1; 32]), "ama").unwrap();
            let members = Members::read(&first, [entry.as_str()]).unwrap();
            Self { first, entries: vec![entry], members }
        }

        pub(crate) fn put(&mut self, entry: Result<String, CoreError>) -> Result<(), CoreError> {
            let entry = entry?;
            self.members.take(&self.first, &entry)?;
            self.entries.push(entry);
            Ok(())
        }

        pub(crate) fn join(&mut self, by: &DeviceKeys, person: &str, known: bool) -> Result<DeviceKeys, CoreError> {
            let (invite, computer) = (DeviceKeys::new()?.device().sign, DeviceKeys::new()?);
            let person_named = known.then(|| person.to_string());
            self.put(self.members.write(by, Change::Invite { id: invite, person: person_named, ends: 0 }))?;
            self.put(self.members.add(by, person, computer.device(), invite))?;
            Ok(computer)
        }

        pub(crate) fn remove(&mut self, by: &DeviceKeys, person: &str) -> Result<(), CoreError> {
            self.put(self.members.remove_entry(by, Who::Person(person.into()), |_| 0))
        }
    }

    /// Signs whatever it's told to, without asking whether it's allowed.
    fn forged(members: &Members, keys: &DeviceKeys, change: Change) -> String {
        members.sign(keys, change).unwrap()
    }

    #[test]
    fn people_come_and_go_and_the_key_goes_with_them() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        let eve = group.join(&ama, "eve", false).unwrap();
        let before = group.members.head();
        let key = group.members.key_at(before, &ben).unwrap();
        assert_eq!(key.bytes(), group.members.key_at(before, &ama).unwrap().bytes());

        group.remove(&ama, "ben").unwrap();
        let after = group.members.head();
        assert!(group.members.key_at(after, &ben).is_err(), "Ben can't open the new key");
        assert!(group.members.key_at(before, &ben).is_ok(), "he keeps the old one");
        assert_ne!(group.members.key_at(after, &eve).unwrap().bytes(), key.bytes());
        assert_eq!(group.members.people.keys().collect::<Vec<_>>(), ["ama", "eve"]);

        // Coming back takes an invitation and new keys, and he stays the same person.
        assert!(group.members.add(&ama, "ben", ben.device(), Public([9; 32])).is_err());
        let again = group.join(&ama, "ben", true).unwrap();
        assert!(group.members.key_at(group.members.head(), &again).is_ok());
        assert!(group.members.key_at(before, &again).is_err(), "nothing from before");
        let all = group.entries.iter().map(String::as_str);
        assert_eq!(Members::read(&group.first, all).unwrap().people, group.members.people);
    }

    #[test]
    fn only_owners_change_who_is_in() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        let eve = group.join(&ama, "eve", false).unwrap();
        let stranger = DeviceKeys::new().unwrap();
        let id = Public([5; 32]);
        let key = || group.members.make_key(&[]).unwrap();
        let owner = |person: &str, owner| Change::Owner { person: person.into(), owner };
        let without_eve = group.members.make_key(&[eve.device().id()]).unwrap();
        let remove_eve = || Change::Remove {
            who: Who::Person("eve".into()),
            last: BTreeMap::from([(eve.device().id(), 0)]),
            key: Some(without_eve.clone()),
        };
        for keys in [&ben, &stranger] {
            for change in [
                Change::Invite { id, person: None, ends: 0 },
                Change::Invite { id, person: Some("eve".into()), ends: 0 },
                owner("ben", true),
                owner("ama", false),
                Change::Key { key: key() },
                remove_eve(),
            ] {
                let entry = forged(&group.members, keys, change);
                let before = group.members.head();
                assert!(matches!(group.members.clone().take(&group.first, &entry), Err(Broken::Refused(_))), "{entry}");
                assert_eq!(group.members.head(), before);
            }
        }
        // The same changes by an owner, but wrong in themselves.
        let ama_id = ama.device().id();
        for change in [
            owner("ama", false),
            owner("nobody", true),
            Change::Cancel { id },
            Change::Remove { who: Who::Person("eve".into()), last: BTreeMap::new(), key: Some(without_eve.clone()) },
            Change::Remove {
                who: Who::Person("eve".into()),
                last: BTreeMap::from([(eve.device().id(), 0)]),
                key: None,
            },
            // A key Eve could still open, and one that leaves Ben out.
            Change::Remove {
                who: Who::Person("eve".into()),
                last: BTreeMap::from([(eve.device().id(), 0)]),
                key: Some(key()),
            },
            Change::Key { key: group.members.make_key(&[ben.device().id()]).unwrap() },
            Change::Remove { who: Who::Person("ama".into()), last: BTreeMap::from([(ama_id, 0)]), key: None },
            Change::Add { person: "zoe".into(), computer: stranger.device(), invite: id, locked: String::new() },
        ] {
            let entry = forged(&group.members, &ama, change);
            assert!(matches!(group.members.clone().take(&group.first, &entry), Err(Broken::Refused(_))), "{entry}");
        }
        // A computer of one's own needs no owner, and an invitation is for whom it says.
        let second = group.join(&ben, "ben", true).unwrap();
        assert_eq!(group.members.person_at(&second.device().id()), Some("ben"));
        group.put(group.members.write(&ama, Change::Invite { id, person: Some("eve".into()), ends: 0 })).unwrap();
        assert!(group.members.add(&ama, "ben", stranger.device(), id).is_err());
        assert!(group.members.add(&ama, "someone", stranger.device(), id).is_err());
        assert!(group.members.add(&eve, "eve", stranger.device(), id).is_ok());
    }

    #[test]
    fn two_owners_who_remove_each_other_end_the_same_way_everywhere() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        group.put(group.members.write(&ama, Change::Owner { person: "ben".into(), owner: true })).unwrap();
        let no_ben = group.members.remove_entry(&ama, Who::Person("ben".into()), |_| 0).unwrap();
        let no_ama = group.members.remove_entry(&ben, Who::Person("ama".into()), |_| 0).unwrap();
        // Ben's was stored first. Ama's doesn't fit any more, and she can't make a new one.
        group.put(Ok(no_ama)).unwrap();
        assert_eq!(group.members.clone().take(&group.first, &no_ben), Err(Broken::Forked));
        assert!(group.members.remove_entry(&ama, Who::Person("ben".into()), |_| 0).is_err());
        assert_eq!(group.members.people, BTreeMap::from([("ben".to_string(), true)]));
    }

    #[test]
    fn whoever_leaves_makes_no_key_and_an_owner_makes_it_later() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        group.remove(&ben, "ben").unwrap();
        assert!(group.members.needs_key);
        group.put(group.members.key_entry(&ama)).unwrap();
        assert!(!group.members.needs_key);
        assert!(group.members.key_at(group.members.head(), &ben).is_err());
        assert!(group.remove(&ama, "ama").is_err(), "the last one can't leave");
    }

    #[test]
    fn a_changed_list_is_noticed() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        group.remove(&ama, "ben").unwrap();
        let read =
            |entries: &[String]| Members::read(&group.first, entries.iter().map(String::as_str)).map(|m| m.head());
        assert_eq!(read(&group.entries), Ok(3));
        // Left out, swapped, twice, and the start of another project.
        assert_eq!(read(&[&group.entries[..1], &group.entries[2..]].concat()), Err(Broken::Early));
        assert!(read(&group.entries[1..]).is_err());
        let mut swapped = group.entries.clone();
        swapped.swap(1, 2);
        assert!(read(&swapped).is_err());
        let mut twice = group.entries.clone();
        twice.push(group.entries[1].clone());
        assert_eq!(read(&twice), Ok(3), "the same entry again is no news");
        assert!(Members::read(&group.first, Group::new(&ama).entries.iter().map(String::as_str)).is_err());
        // Cut short, so that Ben is still in: the list alone can't tell, but whoever saw it all can.
        let mut short = Members::read(&group.first, group.entries[..3].iter().map(String::as_str)).unwrap();
        let other = short.write(&ama, Change::Invite { id: Public([5; 32]), person: None, ends: 0 }).unwrap();
        assert_eq!(group.members.clone().take(&group.first, &other), Err(Broken::Forked));
        assert_eq!(short.take(&group.first, &other), Ok(Taken::New));
        // Signed by someone who is out by now, as if it were older.
        let late =
            short.sign(&ben, Change::Invite { id: Public([6; 32]), person: Some("ben".into()), ends: 0 }).unwrap();
        assert!(group.members.clone().take(&group.first, &late).is_err());
    }

    #[test]
    fn a_removed_computer_signs_nothing_though_its_person_stays() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let lost = group.join(&ama, "ama", true).unwrap();
        group.put(group.members.remove_entry(&ama, Who::Computer(lost.device().id()), |_| 0)).unwrap();
        assert!(group.members.is_owner("ama"));
        for change in [
            Change::Invite { id: Public([5; 32]), person: None, ends: 0 },
            Change::Owner { person: "ama".into(), owner: true },
            Change::Key { key: group.members.make_key(&[]).unwrap() },
        ] {
            let entry = forged(&group.members, &lost, change);
            assert!(matches!(group.members.clone().take(&group.first, &entry), Err(Broken::Refused(_))), "{entry}");
        }
    }

    #[test]
    fn an_invitation_never_opens_twice() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let id = Public([5; 32]);
        let invite = || Change::Invite { id, person: None, ends: 0 };
        group.put(group.members.write(&ama, invite())).unwrap();
        assert!(group.members.write(&ama, invite()).is_err(), "still open");
        group.put(group.members.write(&ama, Change::Cancel { id })).unwrap();
        assert!(group.members.write(&ama, invite()).is_err(), "cancelled");
    }

    #[test]
    fn an_entry_that_follows_another_past_is_a_fork() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let mut other = Group { entries: group.entries.clone(), members: group.members.clone(), first: group.first };
        let invite = |byte| Change::Invite { id: Public([byte; 32]), person: None, ends: 0 };
        group.put(group.members.write(&ama, invite(5))).unwrap();
        other.put(other.members.write(&ama, invite(6))).unwrap();
        // Its number is the next one, only what came before isn't what this list has.
        let next = other.members.write(&ama, invite(7)).unwrap();
        assert_eq!(group.members.take(&group.first, &next), Err(Broken::Forked));
    }

    #[test]
    fn a_flipped_byte_is_always_refused() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        group.join(&ama, "ben", false).unwrap();
        for (n, entry) in group.entries.iter().enumerate() {
            let before = Members::read(&group.first, group.entries[..n].iter().map(String::as_str)).unwrap();
            for at in 0..entry.len() {
                let mut bad = entry.clone().into_bytes();
                bad[at] ^= 1;
                let Ok(bad) = String::from_utf8(bad) else { continue };
                let mut members = before.clone();
                assert!(members.take(&group.first, &bad).is_err(), "entry {n}, byte {at}: {bad}");
            }
        }
    }

    #[test]
    fn a_dishonest_key_is_noticed() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        // Ama locks another key for Ben than the one she names.
        let mut key = group.members.make_key(&[]).unwrap();
        let other = Key::new().unwrap();
        let parts: [&[u8]; 3] = [group.members.number.as_bytes(), &key.fingerprint.0, &ben.device().id().into_bytes()];
        key.locked.insert(ben.device().id(), lock_for(&ben.device().open, KEY, &parts, other.bytes()).unwrap());
        group.put(group.members.write(&ama, Change::Key { key })).unwrap();
        assert!(group.members.key_at(group.members.head(), &ben).is_err());
        assert!(group.members.key_at(group.members.head(), &ama).is_ok());
    }

    /// Random comings and goings: whoever is out can open no key made since.
    #[test]
    fn whoever_is_out_can_never_open_a_newer_key() {
        for seed in 1..=6u64 {
            let mut state = seed;
            let mut roll = |below: usize| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 33) as usize % below
            };
            let ama = DeviceKeys::new().unwrap();
            let mut group = Group::new(&ama);
            let mut all = vec![("ama".to_string(), ama)];
            for step in 0..30 {
                let by = roll(all.len());
                let whom = all[roll(all.len())].0.clone();
                match roll(5) {
                    0 | 1 => {
                        let (person, known) = if roll(3) == 0 { (whom, true) } else { (format!("p{step}"), false) };
                        if let Ok(keys) = group.join(&all[by].1, &person, known) {
                            all.push((person, keys));
                        }
                    }
                    2 => drop(group.remove(&all[by].1, &whom)),
                    3 => {
                        let change = Change::Owner { person: whom, owner: roll(2) == 0 };
                        drop(group.put(group.members.write(&all[by].1, change)));
                    }
                    _ => drop(group.put(group.members.key_entry(&all[by].1))),
                }
                let members = &group.members;
                assert!(members.people.values().any(|owner| *owner), "seed {seed}");
                for (person, keys) in &all {
                    let id = keys.device().id();
                    let inside = members.person_at(&id) == Some(person);
                    assert_eq!(
                        members.key_at(members.head(), keys).is_ok(),
                        inside || members.needs_key && { members.keys.last().unwrap().locked.contains_key(&id) },
                        "seed {seed}, step {step}"
                    );
                }
            }
        }
    }
}
