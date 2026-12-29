//! A shared project as this computer knows it: its member list, this computer's keys, and which
//! batches were seen. Nothing here talks to a network: what has to be stored somewhere is returned
//! as text, and what was found there is handed in as text.
//!
//! An entry this computer writes counts only once it comes back through `share_take`, after the
//! storing place took it. That way everyone goes by the same list.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::batch::{self, Kind, Read, Seen};
use super::chain::{self, Broken, Change, Members, Taken, Who};
use super::crypto::{self, DeviceKeys, Public};
use super::invite::{self, Link};
use super::keys::StorageKey;
use super::{begin, forget, scope, shared};
use crate::apply::Summary;
use crate::db;
use crate::error::CoreError;
use crate::people::{self, Member, MemberState};
use crate::store::ProjectStore;

const PROJECT: &str = "mugen share project v1";
/// The most to put in one batch, before it's encrypted.
const MAX_CONTENTS: usize = 16 * 1024 * 1024;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- This computer's place in a shared project. `number` names the project where it's stored;
         -- its real id is known once the project arrived. `keys` is locked with the storage key.
         CREATE TABLE share_circle (
            number     TEXT PRIMARY KEY,
            project_id TEXT UNIQUE,
            first      TEXT NOT NULL,
            computer   TEXT NOT NULL,
            keys       TEXT NOT NULL,
            problem    TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE share_entry (
            number TEXT NOT NULL,
            n      INTEGER NOT NULL,
            entry  TEXT NOT NULL,
            PRIMARY KEY (number, n)
         );
         -- The last batch seen from each computer, and the last one sent from this one.
         CREATE TABLE share_seen (
            number   TEXT NOT NULL,
            computer TEXT NOT NULL,
            seen     TEXT NOT NULL,
            PRIMARY KEY (number, computer)
         );
         -- A batch on its way: sent again as it is until it's stored.
         CREATE TABLE share_outbox (
            number TEXT PRIMARY KEY,
            batch  TEXT NOT NULL,
            seen   TEXT NOT NULL,
            told   TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Who is in, as the boundary needs it.
pub(super) struct Circle {
    pub project_id: String,
    /// This computer's id in the project. Its real one stays home.
    pub me: String,
    /// Every computer that is or was in, and whose it is.
    pub computers: BTreeMap<String, String>,
    /// The computers that are in now.
    pub current: BTreeSet<String>,
    /// Everyone who joined with a computer, and whether they are still in.
    pub people: BTreeMap<String, bool>,
}

/// A row of `share_circle`, with its member list read and checked.
pub(super) struct Saved {
    pub number: String,
    pub project_id: Option<String>,
    pub first: Public,
    pub computer: String,
    keys: String,
    pub problem: String,
    pub members: Members,
}

pub(super) fn load(conn: &Connection, column: &str, key: &str) -> Result<Option<Saved>, CoreError> {
    let sql =
        format!("SELECT number, project_id, first, computer, keys, problem FROM share_circle WHERE {column} = ?1");
    let row: Option<(String, Option<String>, String, String, String, String)> = conn
        .prepare_cached(&sql)?
        .query_row([key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)))
        .optional()?;
    let Some((number, project_id, first, computer, keys, problem)) = row else { return Ok(None) };
    let first = Public::try_from(first)?;
    let entries: Vec<String> = conn
        .prepare_cached("SELECT entry FROM share_entry WHERE number = ?1 ORDER BY n")?
        .query_map([&number], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let members = Members::read(&first, entries.iter().map(String::as_str))?;
    Ok(Some(Saved { number, project_id, first, computer, keys, problem, members }))
}

pub(super) fn saved(conn: &Connection, number: &str) -> Result<Saved, CoreError> {
    load(conn, "number", number)?.ok_or_else(|| CoreError::invalid("This project isn't shared."))
}

impl Saved {
    /// `None` until the project arrived.
    pub fn circle(&self) -> Option<Circle> {
        self.project_id.as_deref().map(|project_id| self.circle_of(project_id))
    }

    fn circle_of(&self, project_id: &str) -> Circle {
        let computers: BTreeMap<String, String> =
            self.members.computers.iter().map(|(id, computer)| (id.clone(), computer.person.clone())).collect();
        let people =
            computers.values().map(|person| (person.clone(), self.members.people.contains_key(person))).collect();
        let current = self.members.current().map(|(id, _)| id.clone()).collect();
        Circle { project_id: project_id.into(), me: self.computer.clone(), computers, current, people }
    }

    /// For what needs the project here and a member list that adds up.
    fn ready(&self) -> Result<Circle, CoreError> {
        if !self.problem.is_empty() {
            return Err(CoreError::invalid(self.problem.clone()));
        }
        self.circle().ok_or_else(|| CoreError::invalid("The project hasn't arrived yet."))
    }

    fn person(&self) -> Result<&str, CoreError> {
        self.members.person_at(&self.computer).ok_or_else(|| CoreError::invalid("You're no longer in this project."))
    }
}

/// The circle of a project that is shared from here or was joined.
pub(super) fn circle(conn: &Connection, project_id: &str) -> Result<Option<Circle>, CoreError> {
    Ok(load(conn, "project_id", project_id)?.and_then(|saved| saved.circle()))
}

pub(crate) fn is_shared(conn: &Connection, project_id: &str) -> Result<bool, CoreError> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM share_circle WHERE project_id = ?1)")?
        .query_row([project_id], |row| row.get(0))?)
}

/// Refuses to change someone who is in a shared project with a computer of their own.
pub(crate) fn check_typed_in(conn: &Connection, member: &Member) -> Result<(), CoreError> {
    let joined = circle(conn, &member.project_id)?.is_some_and(|circle| circle.people.contains_key(&member.id));
    if joined {
        return Err(CoreError::invalid(format!(
            "{} joined this shared project from their own computer. Only they can change how they show up, and an \
             owner takes them out under sharing.",
            member.name
        )));
    }
    Ok(())
}

pub(super) fn forget_circle(conn: &Connection, project_id: &str) -> Result<(), CoreError> {
    let number: Option<String> = conn
        .query_row("SELECT number FROM share_circle WHERE project_id = ?1", [project_id], |row| row.get(0))
        .optional()?;
    number.map_or(Ok(()), |number| forget_number(conn, &number))
}

fn forget_number(conn: &Connection, number: &str) -> Result<(), CoreError> {
    for table in
        ["share_circle", "share_entry", "share_seen", "share_outbox", "share_sync", "share_route", "share_asked"]
    {
        conn.execute(&format!("DELETE FROM {table} WHERE number = ?1"), [number])?;
    }
    Ok(())
}

fn add_circle(
    conn: &Connection,
    members: &Members,
    first: &Public,
    project_id: Option<&str>,
    keys: &DeviceKeys,
    storage: &StorageKey,
) -> Result<(), CoreError> {
    let number = &members.number;
    conn.execute(
        "INSERT INTO share_circle (number, project_id, first, computer, keys) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![number, project_id, String::from(*first), keys.device().id(), storage.lock(number, keys)?],
    )?;
    Ok(())
}

fn add_entry(conn: &Connection, number: &str, n: u64, entry: &str) -> Result<(), CoreError> {
    conn.prepare_cached("INSERT INTO share_entry (number, n, entry) VALUES (?1, ?2, ?3)")?.execute(params![
        number,
        i64::try_from(n).map_err(|_| crypto::unreadable())?,
        entry
    ])?;
    Ok(())
}

fn seen(conn: &Connection, number: &str, computer: &str) -> Result<Seen, CoreError> {
    let text: Option<String> = conn
        .prepare_cached("SELECT seen FROM share_seen WHERE number = ?1 AND computer = ?2")?
        .query_row([number, computer], |row| row.get(0))
        .optional()?;
    text.map_or(Ok(Seen::default()), |text| read_json(&text))
}

fn all_seen(conn: &Connection, number: &str) -> Result<BTreeMap<String, Seen>, CoreError> {
    let rows: Vec<(String, String)> = conn
        .prepare_cached("SELECT computer, seen FROM share_seen WHERE number = ?1")?
        .query_map([number], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter().map(|(computer, seen)| Ok((computer, read_json(&seen)?))).collect()
}

fn save_seen(conn: &Connection, number: &str, computer: &str, seen: &Seen) -> Result<(), CoreError> {
    conn.prepare_cached("INSERT OR REPLACE INTO share_seen (number, computer, seen) VALUES (?1, ?2, ?3)")?
        .execute(params![number, computer, write_json(seen)?])?;
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, CoreError> {
    serde_json::from_str(text).map_err(|_| crypto::unreadable())
}

fn write_json<T: Serialize>(value: &T) -> Result<String, CoreError> {
    serde_json::to_string(value).map_err(|_| crypto::unreadable())
}

fn project_hash(number: &str, project_id: &str) -> Public {
    crypto::hash(PROJECT, &[number.as_bytes(), project_id.as_bytes()])
}

fn set_state(conn: &Connection, member: Member, state: MemberState) -> Result<(), CoreError> {
    if member.state != state {
        people::upsert_member(conn, &Member { state, ..member })?;
    }
    Ok(())
}

/// Whether people are in comes from the member list, never from a change.
fn follow_list(conn: &Connection, circle: &Circle) -> Result<(), CoreError> {
    for (person, is_in) in &circle.people {
        if let Ok(member) = people::member(conn, person)
            && member.project_id == circle.project_id
        {
            set_state(conn, member, if *is_in { MemberState::Active } else { MemberState::Removed })?;
        }
    }
    Ok(())
}

/// A project that was just shared.
#[derive(Debug)]
pub struct Started {
    /// Names the project where it's stored.
    pub number: String,
    /// The first entry of its member list, to be stored there.
    pub entry: String,
}

/// An invitation: the entry to store, and the link to send once it's stored. Whoever has the link
/// can ask to join, so it's shown once and never kept.
pub struct Invitation {
    pub entry: String,
    pub link: String,
}

/// A request to join, to be stored where the project is.
#[derive(Debug)]
pub struct Asked {
    pub number: String,
    pub request: String,
    pub code: String,
}

/// Someone who asks to join, for an owner to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    /// Empty when this computer can't read it.
    pub name: String,
    /// The same as on their screen, unless someone is in between.
    pub code: String,
    /// Set when the invitation was for someone already in the project.
    pub person: Option<String>,
    /// Another computer asks with the same invitation: someone else has the link.
    pub contested: bool,
    pub expired: bool,
    pub request: String,
}

/// What became of a batch that was found where the project is stored.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    Applied(Summary),
    /// This computer has it already.
    Known,
    /// The member list has to be read further first.
    ListIsOld,
    /// The starting copy has to come first.
    NoProject,
    /// It builds on a batch that isn't here yet. Try again after that one.
    Missing,
    /// A newer Mugen sent it. Try again after an update.
    Newer,
    /// Damaged, or not from who it says. It's no use to try again.
    Refused(String),
}

/// Who is in a shared project, for people to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sharing {
    pub number: String,
    /// This computer's person, `None` before they were let in and after they left.
    pub me: Option<String>,
    pub people: Vec<SharedPerson>,
    pub invitations: Vec<OpenInvitation>,
    /// Someone left by themselves, and an owner's computer has to make a new key.
    pub needs_key: bool,
    /// Why nothing is sent any more, in words for people. Empty when all is well.
    pub problem: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedPerson {
    /// Their member id in the project.
    pub id: String,
    pub owner: bool,
    pub computers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenInvitation {
    pub id: String,
    pub person: Option<String>,
    pub ends: i64,
}

/// What a starting copy holds.
#[derive(Serialize, Deserialize)]
struct Copy {
    project_id: String,
    /// The batches that are in it already.
    seen: BTreeMap<String, Seen>,
    lines: Vec<Value>,
    /// How far the sender had read where the project is stored.
    #[serde(default)]
    place: String,
    /// Changes the sender's version can't read. Another one may.
    #[serde(default)]
    waiting: Vec<Value>,
}

/// What a batch holds.
#[derive(Serialize, Deserialize)]
struct Changes {
    /// The batches the sender had from everyone else. Its changes build on them, and places keep
    /// the batches of one computer in order, not those of all.
    after: BTreeMap<String, u64>,
    lines: Vec<Value>,
}

/// Whether everything the sender had is here too.
fn is_ready(conn: &Connection, saved: &Saved, after: &BTreeMap<String, u64>) -> Result<bool, CoreError> {
    for (id, n) in after {
        let Some(computer) = saved.members.computers.get(id) else { continue };
        // What a removed computer sent after its last batch that counts never comes.
        let wanted = computer.until.map_or(*n, |(_, last)| last.min(*n));
        if seen(conn, &saved.number, id)?.n < wanted {
            return Ok(false);
        }
    }
    Ok(true)
}

impl ProjectStore {
    /// Runs `work` in one transaction with the shared project `number` and this computer's keys.
    fn in_circle<T>(
        &self,
        number: &str,
        storage: &StorageKey,
        work: impl FnOnce(&Connection, &Saved, &DeviceKeys) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            let saved = saved(&conn, number)?;
            work(&conn, &saved, &storage.open(number, &saved.keys)?)
        })
    }

    /// This computer's keys for a project, for a route that has to prove who asks.
    pub(super) fn share_keys(&self, number: &str, storage: &StorageKey) -> Result<DeviceKeys, CoreError> {
        storage.open(number, &saved(&self.connection(), number)?.keys)
    }

    /// Starts sharing a project of this device, with this device's person as its first owner.
    pub fn share_start(&self, project_id: &str, storage: &StorageKey) -> Result<Started, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            db::project(&conn, project_id)?;
            begin(&conn, project_id, true)?;
            let person = people::me(&conn, project_id, true)?.ok_or_else(people::no_profile)?;
            let keys = DeviceKeys::new()?;
            let number = crypto::text(&crypto::random::<16>()?);
            let (entry, first) = Members::start(&keys, &number, project_hash(&number, project_id), &person)?;
            let members = Members::read(&first, [entry.as_str()])?;
            add_circle(&conn, &members, &first, Some(project_id), &keys, storage)?;
            add_entry(&conn, &number, 0, &entry)?;
            let circle = saved(&conn, &number)?.ready()?;
            // Whoever joins gets a copy, so what's here now never has to go out as changes.
            let copy = scope::starting_copy(&conn, &circle)?;
            scope::sent(&conn, project_id, &copy)?;
            Ok(Started { number, entry })
        })
    }

    /// Stops sharing here and forgets the keys. The project stays, as this device's own. The others
    /// go on without it, and hear of it only by a `share_remove_person` that was stored before.
    pub fn share_stop(&self, project_id: &str) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            forget_circle(&conn, project_id)?;
            forget(&conn, project_id)
        })
    }

    /// Takes back a request to join that wasn't answered.
    pub fn share_forget_request(&self, number: &str) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || match saved(&conn, number)?.project_id {
            Some(_) => Err(CoreError::invalid("You're in this project already.")),
            None => forget_number(&conn, number),
        })
    }

    pub fn sharing(&self, project_id: &str) -> Result<Option<Sharing>, CoreError> {
        let conn = self.connection();
        Ok(load(&conn, "project_id", project_id)?.map(|saved| Sharing {
            me: saved.members.person_at(&saved.computer).map(str::to_string),
            people: saved
                .members
                .people
                .iter()
                .map(|(id, owner)| SharedPerson {
                    id: id.clone(),
                    owner: *owner,
                    computers: saved.members.going(&Who::Person(id.clone())),
                })
                .collect(),
            invitations: saved
                .members
                .invites
                .iter()
                .map(|(id, open)| OpenInvitation {
                    id: String::from(*id),
                    person: open.person.clone(),
                    ends: open.ends,
                })
                .collect(),
            needs_key: saved.members.needs_key,
            number: saved.number,
            problem: saved.problem,
        }))
    }

    // MARK: The member list

    /// Takes in entries of the member list as they are stored, in order. Known ones may be among
    /// them. Returns how many were new. The ones before a wrong one count.
    pub fn share_take(&self, number: &str, entries: &[String]) -> Result<u32, CoreError> {
        let actor = self.current_actor();
        let conn = self.connection();
        let (new, broken) = db::in_write(&conn, || {
            let mut saved = saved(&conn, number)?;
            let (mut new, mut broken) = (0, None);
            for entry in entries {
                match saved.members.take(&saved.first, entry) {
                    Ok(Taken::Known) => {}
                    Ok(Taken::New) => {
                        add_entry(&conn, number, saved.members.head(), entry)?;
                        new += 1;
                        if let Some(circle) = saved.circle() {
                            follow_list(&conn, &circle)?;
                            // One computer does this for all: the one that made the new key.
                            if chain::signer(entry).as_deref() == Some(saved.computer.as_str()) {
                                for (person, _) in circle.people.iter().filter(|(_, is_in)| !**is_in) {
                                    people::unassign(&conn, person, &actor)?;
                                }
                            }
                        }
                    }
                    Err(reason) => {
                        broken = Some(reason);
                        break;
                    }
                }
            }
            if broken == Some(Broken::Forked) {
                let problem = CoreError::from(Broken::Forked).to_string();
                conn.execute("UPDATE share_circle SET problem = ?2 WHERE number = ?1", [number, &problem])?;
            }
            Ok((new, broken))
        })?;
        broken.map_or(Ok(new), |broken| Err(broken.into()))
    }

    /// Makes an invitation to the project stored at `address`: for someone new, or for another
    /// computer of `person`.
    pub fn share_invite(
        &self,
        number: &str,
        storage: &StorageKey,
        address: &str,
        person: Option<String>,
    ) -> Result<Invitation, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            let project = db::project(conn, &saved.ready()?.project_id)?.name;
            let from = people::profile(conn)?.map(|profile| profile.name).unwrap_or_default();
            let link = Link::new(saved.first, address, &project, &from)?;
            let ends = db::now_millis() + invite::DAYS * 24 * 60 * 60 * 1000;
            let entry = saved.members.write(keys, Change::Invite { id: link.id(), person, ends })?;
            Ok(Invitation { entry, link: link.write() })
        })
    }

    /// The entry that closes an open invitation.
    pub fn share_cancel(&self, number: &str, storage: &StorageKey, invitation: &str) -> Result<String, CoreError> {
        let id = Public::try_from(invitation.to_string())?;
        self.in_circle(number, storage, |_, saved, keys| {
            saved.ready()?;
            saved.members.write(keys, Change::Cancel { id })
        })
    }

    /// Which of the stored requests this device's person can decide on. Damaged ones, and those
    /// whose invitation was used or cancelled, are left out.
    pub fn share_asking(
        &self,
        number: &str,
        storage: &StorageKey,
        requests: &[String],
    ) -> Result<Vec<Asking>, CoreError> {
        self.in_circle(number, storage, |_, saved, keys| {
            let person = saved.person()?;
            let mut read = Vec::new();
            for text in requests {
                let Ok(request) = invite::read(&saved.members, keys, text) else { continue };
                let Some(open) = saved.members.invites.get(&request.invite) else { continue };
                if saved.members.is_owner(person) || open.person.as_deref() == Some(person) {
                    read.push((request, open, text));
                }
            }
            Ok(read
                .iter()
                .map(|(request, open, text)| Asking {
                    name: request.name.clone(),
                    code: invite::code(&saved.first, &request.invite, &request.computer),
                    person: open.person.clone(),
                    contested: read
                        .iter()
                        .any(|(other, _, _)| other.invite == request.invite && other.computer != request.computer),
                    expired: open.ends < db::now_millis(),
                    request: (*text).clone(),
                })
                .collect())
        })
    }

    /// The entry that lets in who asks. `member` says who they are, when they were typed in by name
    /// before they joined. Once it's stored, they need `share_copy`.
    pub fn share_let_in(
        &self,
        number: &str,
        storage: &StorageKey,
        request: &str,
        member: Option<String>,
    ) -> Result<String, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            let circle = saved.ready()?;
            let request = invite::read(&saved.members, keys, request)?;
            let open = saved.members.invites.get(&request.invite);
            let open = open.ok_or_else(|| CoreError::invalid("This invitation was used or cancelled."))?;
            if open.ends < db::now_millis() {
                return Err(CoreError::invalid("This invitation has ended. Send them a new one."));
            }
            let person = match (&open.person, member) {
                (Some(person), None) => person.clone(),
                (Some(_), Some(_)) => {
                    return Err(CoreError::invalid("This invitation is for someone who is in the project already."));
                }
                (None, Some(id)) => {
                    let member = people::member(conn, &id)?;
                    if member.project_id != circle.project_id || !member.active() {
                        return Err(CoreError::invalid("They aren't in this project."));
                    }
                    check_typed_in(conn, &member)?;
                    id
                }
                // The same id when it's tried again, so nobody is in the list twice.
                (None, None) => {
                    let made = crypto::hash("mugen share person v1", &[number.as_bytes(), &request.computer.sign.0]);
                    let id = crypto::text(&made.0[..16]);
                    if people::member(conn, &id).is_err() {
                        let name = if request.name.is_empty() { "New person" } else { &request.name };
                        people::upsert_member(conn, &people::new_member(id.clone(), &circle.project_id, name)?)?;
                    }
                    id
                }
            };
            saved.members.add(keys, &person, request.computer, request.invite)
        })
    }

    /// The entry that takes someone out of the shared project, with all their computers, and makes a
    /// new key for the rest. Read everything that is stored first: later batches of theirs won't count.
    pub fn share_remove_person(&self, number: &str, storage: &StorageKey, person: &str) -> Result<String, CoreError> {
        self.share_remove(number, storage, Who::Person(person.into()))
    }

    /// The same for one computer, such as a lost one.
    pub fn share_remove_computer(&self, number: &str, storage: &StorageKey, id: &str) -> Result<String, CoreError> {
        self.share_remove(number, storage, Who::Computer(id.into()))
    }

    fn share_remove(&self, number: &str, storage: &StorageKey, who: Who) -> Result<String, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            saved.ready()?;
            let seen = all_seen(conn, number)?;
            saved.members.remove_entry(keys, who, |id| seen.get(id).map_or(0, |seen| seen.n))
        })
    }

    /// The entry with a new key, for after someone left by themselves (`Sharing::needs_key`).
    pub fn share_new_key(&self, number: &str, storage: &StorageKey) -> Result<String, CoreError> {
        self.in_circle(number, storage, |_, saved, keys| {
            saved.ready()?;
            saved.members.key_entry(keys)
        })
    }

    /// The entry that makes someone an owner, or takes that back.
    pub fn share_set_owner(
        &self,
        number: &str,
        storage: &StorageKey,
        person: &str,
        owner: bool,
    ) -> Result<String, CoreError> {
        self.in_circle(number, storage, |_, saved, keys| {
            saved.ready()?;
            saved.members.write(keys, Change::Owner { person: person.into(), owner })
        })
    }

    // MARK: Joining

    /// Where the project of an invitation link is stored.
    pub fn share_address(link: &str) -> Result<String, CoreError> {
        Ok(Link::read(link)?.address)
    }

    /// Asks to join with an invitation link, given the member list as it's stored. Asking again with
    /// it makes the same computer ask, with the same code.
    pub fn share_ask(&self, link: &str, entries: &[String], storage: &StorageKey) -> Result<Asked, CoreError> {
        let link = Link::read(link)?;
        let members = Members::read(&link.first, entries.iter().map(String::as_str))?;
        if !members.invites.contains_key(&link.id()) {
            return Err(CoreError::invalid("This invitation was used or cancelled. Ask for a new one."));
        }
        let conn = self.connection();
        db::in_write(&conn, || {
            let name = people::profile(&conn)?.ok_or_else(people::no_profile)?.name;
            let number = members.number.clone();
            let keys = match load(&conn, "number", &number)? {
                Some(saved) if saved.members.person_at(&saved.computer).is_some() => {
                    return Err(CoreError::invalid("You're in this project already."));
                }
                Some(saved) if saved.project_id.is_none() => storage.open(&number, &saved.keys)?,
                Some(_) => {
                    return Err(CoreError::invalid(
                        "This project is still here from before. Stop sharing it here, and delete or export it first.",
                    ));
                }
                None => {
                    let keys = DeviceKeys::new()?;
                    add_circle(&conn, &members, &link.first, None, &keys, storage)?;
                    for (n, entry) in entries.iter().enumerate().take(members.head() as usize + 1) {
                        add_entry(&conn, &number, n as u64, entry)?;
                    }
                    keys
                }
            };
            let request = invite::ask(&members, &link, &keys, &name)?;
            Ok(Asked { request, code: invite::code(&link.first, &link.id(), &keys.device()), number })
        })
    }

    /// The project as it is now, encrypted, for whoever was just let in.
    pub fn share_copy(&self, number: &str, storage: &StorageKey) -> Result<String, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            let circle = saved.ready()?;
            shared(conn, &circle.project_id)?;
            let lines = scope::starting_copy(conn, &circle)?.lines;
            let waiting = scope::all_waiting(conn, &circle.project_id)?;
            let place = super::sync::place(conn, number)?;
            let copy = Copy { project_id: circle.project_id, seen: all_seen(conn, number)?, lines, place, waiting };
            Ok(batch::seal(&saved.members, keys, Kind::Copy, &Seen::default(), write_json(&copy)?.as_bytes())?.0)
        })
    }

    // MARK: Changes

    /// The next batch of changes made here, encrypted, or `None` when there is nothing to send. It
    /// stays the same until `share_stored` or `share_not_stored`.
    pub fn share_next(&self, number: &str, storage: &StorageKey, limit: u32) -> Result<Option<String>, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            let circle = saved.ready()?;
            saved.person()?;
            let waiting: Option<String> = conn
                .query_row("SELECT batch FROM share_outbox WHERE number = ?1", [number], |row| row.get(0))
                .optional()?;
            if waiting.is_some() {
                return Ok(waiting);
            }
            let mut limit = limit.max(1);
            let (batch, contents) = loop {
                let before = shared(conn, &circle.project_id)?.place;
                let mut batch = scope::going_out(conn, &circle, limit)?;
                let after = all_seen(conn, number)?.into_iter().filter(|(id, _)| *id != saved.computer);
                let after = after.map(|(id, seen)| (id, seen.n)).collect();
                let is_empty = batch.lines.is_empty();
                let contents = write_json(&Changes { after, lines: std::mem::take(&mut batch.lines) })?;
                if contents.len() > MAX_CONTENTS && limit > 1 {
                    limit /= 2;
                } else if !is_empty {
                    break (batch, contents);
                } else {
                    // Changes to other projects only.
                    scope::sent(conn, &circle.project_id, &batch)?;
                    if shared(conn, &circle.project_id)?.place == before {
                        return Ok(None);
                    }
                }
            };
            let last = seen(conn, number, &saved.computer)?;
            let (text, seen) = batch::seal(&saved.members, keys, Kind::Changes, &last, contents.as_bytes())?;
            conn.execute(
                "INSERT INTO share_outbox (number, batch, seen, told) VALUES (?1, ?2, ?3, ?4)",
                params![number, text, write_json(&seen)?, batch.told().to_string()],
            )?;
            Ok(Some(text))
        })
    }

    /// The batch from `share_next` is stored where the others will find it.
    pub fn share_stored(&self, number: &str) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            let saved = saved(&conn, number)?;
            let circle = saved.circle().ok_or_else(crypto::unreadable)?;
            stored(&conn, number, &saved.computer, &circle.project_id)
        })
    }

    /// The batch from `share_next` was refused, because the member list has moved on. Take in the new
    /// entries first; the next one is then made with them. Never call it when the answer got lost:
    /// the batch may be stored, and another one with its number would be refused by everyone.
    pub fn share_not_stored(&self, number: &str) -> Result<(), CoreError> {
        self.connection().execute("DELETE FROM share_outbox WHERE number = ?1", [number])?;
        Ok(())
    }

    /// Takes in a batch or a starting copy that was found where the project is stored.
    pub fn share_receive(&self, number: &str, storage: &StorageKey, text: &str) -> Result<Received, CoreError> {
        self.in_circle(number, storage, |conn, saved, keys| {
            let last = |computer: &str| seen(conn, number, computer);
            let opened = match batch::open(&saved.members, keys, last, text) {
                Ok(Read::Known) => return Ok(Received::Known),
                Ok(Read::ListIsOld) => return Ok(Received::ListIsOld),
                Ok(Read::Missing) => return Ok(Received::Missing),
                Ok(Read::Newer) => return Ok(Received::Newer),
                Ok(Read::New(opened)) => opened,
                Err(CoreError::InvalidInput { message }) => return Ok(Received::Refused(message)),
                Err(error) => return Err(error),
            };
            if opened.kind == Kind::Copy {
                return if saved.project_id.is_some() {
                    Ok(Received::Known)
                } else {
                    arrive(conn, saved, &opened).map(Received::Applied)
                };
            }
            let Some(circle) = saved.circle() else { return Ok(Received::NoProject) };
            if opened.by == saved.computer {
                // Stored, though the answer never came. Otherwise this computer sent it in a past
                // that its data no longer knows about.
                let waiting: Option<String> = conn
                    .query_row("SELECT seen FROM share_outbox WHERE number = ?1", [number], |row| row.get(0))
                    .optional()?;
                if waiting != Some(write_json(&opened.seen)?) {
                    let problem = "Mugen's data here is older than what this computer sent before. Stop sharing the \
                                   project here, and ask to join again.";
                    conn.execute("UPDATE share_circle SET problem = ?2 WHERE number = ?1", [number, problem])?;
                    return Ok(Received::Refused(problem.into()));
                }
                stored(conn, number, &saved.computer, &circle.project_id)?;
                return Ok(Received::Known);
            }
            // Contents that make no sense are one refused change, not the end of all that follow.
            let changes = serde_json::from_slice(&opened.contents)
                .unwrap_or_else(|_| Changes { after: BTreeMap::new(), lines: vec![Value::Null] });
            if !is_ready(conn, saved, &changes.after)? {
                return Ok(Received::Missing);
            }
            let summary = scope::coming_in(conn, &circle, &opened.by, &changes.lines, false)?;
            save_seen(conn, number, &opened.by, &opened.seen)?;
            Ok(Received::Applied(summary))
        })
    }
}

fn stored(conn: &Connection, number: &str, computer: &str, project_id: &str) -> Result<(), CoreError> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT seen, told FROM share_outbox WHERE number = ?1", [number], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((seen, told)) = row else { return Ok(()) };
    save_seen(conn, number, computer, &read_json(&seen)?)?;
    scope::sent(conn, project_id, &scope::Batch::from_told(read_json(&told)?)?)?;
    conn.execute("DELETE FROM share_outbox WHERE number = ?1", [number])?;
    Ok(())
}

/// The project comes to this device with its starting copy.
fn arrive(conn: &Connection, saved: &Saved, opened: &batch::Opened) -> Result<Summary, CoreError> {
    let person = saved.person()?;
    let sender = saved.members.person_at(&opened.by).unwrap_or_default();
    if sender != person && !saved.members.is_owner(sender) {
        return Err(CoreError::invalid("Only an owner can send the project to someone new."));
    }
    let copy: Copy = serde_json::from_slice(&opened.contents).map_err(|_| crypto::unreadable())?;
    if saved.members.project != Some(project_hash(&saved.number, &copy.project_id)) {
        return Err(CoreError::invalid("This is a copy of another project."));
    }
    if db::project_exists(conn, &copy.project_id)? {
        return Err(CoreError::invalid(
            "This project is on this device already. Export and delete it here, then try again.",
        ));
    }
    begin(conn, &copy.project_id, false)?;
    conn.execute("UPDATE share_circle SET project_id = ?2 WHERE number = ?1", [&saved.number, &copy.project_id])?;
    let circle = saved.circle_of(&copy.project_id);
    scope::keep_all_waiting(conn, &copy.project_id, &copy.waiting)?;
    let summary = {
        let _held = people::NotJoining::start();
        scope::coming_in(conn, &circle, &opened.by, &copy.lines, true)?
    };
    if !db::project_exists(conn, &copy.project_id)? {
        return Err(CoreError::invalid("The copy of the project isn't whole."));
    }
    // From here on this device's person is that member, whatever others are called. The name can be
    // missing in a copy that was made for someone else who joined at the same time.
    let profile = people::profile(conn)?.ok_or_else(people::no_profile)?;
    let member = match people::member(conn, person) {
        Ok(member) if member.project_id == copy.project_id => member,
        Ok(_) => return Err(CoreError::invalid("The copy of the project isn't whole.")),
        Err(_) => {
            let member = people::new_member(person.into(), &copy.project_id, &profile.name)?;
            people::write_member(conn, &member)?;
            member
        }
    };
    people::remember_me(conn, &copy.project_id, person)?;
    let people::Profile { name, color, icon } = profile;
    people::upsert_member(conn, &Member { name, color, icon, ..member })?;
    follow_list(conn, &circle)?;
    for (computer, seen) in copy.seen.iter().filter(|(computer, _)| **computer != saved.computer) {
        save_seen(conn, &saved.number, computer, seen)?;
    }
    super::sync::save_place(conn, &saved.number, &copy.place)?;
    Ok(summary)
}

#[cfg(test)]
#[path = "circle_tests.rs"]
pub(super) mod tests;
