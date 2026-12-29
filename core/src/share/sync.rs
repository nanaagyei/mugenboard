//! The sync engine: sends what changed here, gets what the others sent, and merges. How it travels
//! is up to a `Route`: a Git repository, a relay, or memory in tests.
//!
//! One `round` does everything there is to do now. It can stop anywhere, by an error or a crash, and
//! the next one goes on: what came in is saved together with how far it was read, and what goes out
//! stays the same until it's known to be stored. No network call is made inside a transaction.

use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};

use super::Asking;
use super::circle::{self, Received, Saved, saved};
use super::keys::StorageKey;
use super::{files, scope};
use crate::db;
use crate::error::CoreError;
use crate::people;
use crate::store::ProjectStore;

/// How many changes go in one batch.
const BATCH: u32 = 500;
/// How often to start over when others change the member list at the same time.
const TRIES: usize = 8;
/// How long to wait for another engine. An app syncs as soon as something arrives, which is just when
/// someone does something about it.
const PATIENCE: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(10) };
const MINUTE: i64 = 60 * 1000;

const ON_ITS_WAY: &str = "You're in. The project is on its way.";
const NOT_LET_IN: &str = "Waiting for an owner to let you in.";
const NOT_ALL_HERE: &str = "Some changes haven't arrived yet, and others build on them.";
const LIST_MOVES: &str = "The member list keeps changing. Mugen tries again.";
/// Troubles that end by themselves.
pub(super) const PASSING: [&str; 5] = [ON_ITS_WAY, NOT_LET_IN, NOT_ALL_HERE, LIST_MOVES, super::git::BUSY];

/// Whether this is only a missing connection.
pub(super) fn is_offline(trouble: &str) -> bool {
    trouble.starts_with(super::git::NO_CONNECTION)
}

pub(crate) fn create_table(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- How far a shared project was read where it's stored, and how the last round went.
         CREATE TABLE share_sync (
            number  TEXT PRIMARY KEY,
            place   TEXT NOT NULL DEFAULT '',
            copied  INTEGER NOT NULL DEFAULT 0,
            request TEXT NOT NULL DEFAULT '',
            checked INTEGER NOT NULL DEFAULT 0,
            trouble TEXT NOT NULL DEFAULT ''
         );",
    )?;
    Ok(())
}

/// The answer to storing something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Stored,
    /// Surely not stored: the member list there is newer than the sender's.
    Behind,
}

/// Some batches, and where to go on.
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub batches: Vec<String>,
    pub place: String,
    pub more: bool,
}

/// A place that stores shared projects, by their number. It can read none of what it stores. An
/// error means it isn't known whether something was stored.
pub trait Route {
    /// The member list from entry `from` on.
    fn entries(&self, number: &str, from: u64) -> Result<Vec<String>, CoreError>;

    /// Stores entry `n` if it's the next one. Storing the same one again is fine.
    fn add_entry(&self, number: &str, n: u64, entry: &str) -> Result<Put, CoreError>;

    /// Stores a batch if `head` is the newest entry. One that is stored already is `Stored`,
    /// whatever the list says by now.
    fn send(&self, number: &str, head: u64, batch: &str) -> Result<Put, CoreError>;

    /// Batches after `place`, those of each computer in order. Empty for the start.
    fn receive(&self, number: &str, place: &str) -> Result<Page, CoreError>;

    /// The starting copy for people who join.
    fn copy(&self, number: &str) -> Result<Option<String>, CoreError>;

    fn put_copy(&self, number: &str, copy: &str) -> Result<(), CoreError>;

    /// Requests to join. Old ones may be among them.
    fn requests(&self, number: &str) -> Result<Vec<String>, CoreError>;

    fn put_request(&self, number: &str, request: &str) -> Result<(), CoreError>;

    /// Stores encrypted files by their names. One that is there already stays as it is.
    fn put_files(&self, number: &str, files: &[(String, Vec<u8>)]) -> Result<(), CoreError>;

    /// An encrypted file, or `None` while it isn't there.
    fn file(&self, number: &str, name: &str) -> Result<Option<Vec<u8>>, CoreError>;

    /// Waits until something may be new after `place`. A route that can't tell returns at once.
    fn wait(&self, _number: &str, _place: &str) -> Result<(), CoreError> {
        Ok(())
    }
}

/// What a round did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Changes and files from others that were taken in.
    pub received: u32,
    /// Batches and files sent.
    pub sent: u32,
    /// Changes that lost to a newer one of the same field. The other value is in History.
    pub older: u32,
    /// What was turned away, in words for people.
    pub refused: Vec<String>,
    /// Why this isn't up to date, empty when it is.
    pub trouble: String,
}

/// A request to join, as the invitation and this computer know it.
#[derive(Debug, Default)]
pub(super) struct Waiting {
    pub project: String,
    pub inviter: String,
    /// Empty once an owner let this computer in.
    pub code: String,
}

/// How a shared project is doing, as far as this computer knows without asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Changes made here that the others don't have.
    pub waiting: u32,
    /// When a round last got through, 0 for never.
    pub checked: i64,
    pub trouble: String,
}

impl Status {
    pub fn up_to_date(&self) -> bool {
        self.waiting == 0 && self.checked > 0 && self.trouble.is_empty()
    }

    /// One line for people.
    pub fn line(&self, now: i64) -> String {
        let ago = match (now - self.checked) / MINUTE {
            _ if self.checked == 0 => "never".to_string(),
            ..1 => "just now".into(),
            1 => "a minute ago".into(),
            minutes @ ..120 => format!("{minutes} minutes ago"),
            minutes @ ..2880 => format!("{} hours ago", minutes / 60),
            minutes => format!("{} days ago", minutes / 1440),
        };
        let waiting = match self.waiting {
            0 => String::new(),
            1 => "1 change waits to be sent. ".into(),
            many => format!("{many} changes wait to be sent. "),
        };
        if self.up_to_date() {
            return format!("Up to date. Checked {ago}.");
        }
        let trouble = if self.trouble.is_empty() { String::new() } else { format!("{} ", self.trouble) };
        format!("{waiting}{trouble}Last checked: {ago}.")
    }
}

pub(super) fn place(conn: &Connection, number: &str) -> Result<String, CoreError> {
    Ok(row(conn, number)?.0)
}

pub(super) fn save_place(conn: &Connection, number: &str, place: &str) -> Result<(), CoreError> {
    set(conn, number, "place", place)
}

/// The place, the newest computer that got a copy from here, and the request to join.
fn row(conn: &Connection, number: &str) -> Result<(String, i64, String), CoreError> {
    Ok(conn
        .prepare_cached("SELECT place, copied, request FROM share_sync WHERE number = ?1")?
        .query_row([number], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?
        .unwrap_or_default())
}

fn set(conn: &Connection, number: &str, column: &str, value: impl rusqlite::ToSql) -> Result<(), CoreError> {
    conn.prepare_cached(&format!(
        "INSERT INTO share_sync (number, {column}) VALUES (?1, ?2)
         ON CONFLICT (number) DO UPDATE SET {column} = excluded.{column}"
    ))?
    .execute(params![number, value])?;
    Ok(())
}

impl ProjectStore {
    /// How a project that is shared is doing. `None` when it isn't shared.
    pub fn share_status(&self, project_id: &str) -> Result<Option<Status>, CoreError> {
        let conn = self.connection();
        circle::load(&conn, "project_id", project_id)?.map(|saved| status(&conn, &saved)).transpose()
    }

    /// Every shared project here, with its id once it has arrived.
    pub fn share_statuses(&self) -> Result<Vec<(Option<String>, Status)>, CoreError> {
        let conn = self.connection();
        let numbers: Vec<String> = conn
            .prepare("SELECT number FROM share_circle ORDER BY number")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let one = |number: &String| {
            let saved = saved(&conn, number)?;
            Ok((saved.project_id.clone(), status(&conn, &saved)?))
        };
        numbers.iter().map(one).collect()
    }

    /// One of them, by its number.
    pub fn share_status_of(&self, number: &str) -> Result<Option<(Option<String>, Status)>, CoreError> {
        let conn = self.connection();
        let saved = circle::load(&conn, "number", number)?;
        saved.map(|saved| Ok((saved.project_id.clone(), status(&conn, &saved)?))).transpose()
    }

    /// Keeps why a project couldn't be synced, when that was before a round began.
    pub(super) fn share_trouble(&self, number: &str, trouble: &str) -> Result<(), CoreError> {
        set(&self.connection(), number, "trouble", trouble)
    }

    /// What is known of a request to join that wasn't answered yet.
    pub(super) fn share_waiting(&self, number: &str) -> Result<Waiting, CoreError> {
        let conn = self.connection();
        let named: Option<(String, String)> = conn
            .query_row("SELECT project, inviter FROM share_asked WHERE number = ?1", [number], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let (project, inviter) = named.unwrap_or_default();
        let is_in = saved(&conn, number)?;
        let is_in = is_in.members.person_at(&is_in.computer).is_some();
        let request = row(&conn, number)?.2;
        let code = super::invite::code_of(&saved(&conn, number)?.first, &request).filter(|_| !is_in);
        Ok(Waiting { project, inviter, code: code.unwrap_or_default() })
    }

    /// The request to join that was made here, or nothing.
    pub(super) fn share_request(&self, number: &str) -> Result<String, CoreError> {
        Ok(row(&self.connection(), number)?.2)
    }

    /// The project with this number, once it's here.
    pub fn shared_project(&self, number: &str) -> Result<Option<String>, CoreError> {
        Ok(saved(&self.connection(), number)?.project_id)
    }
}

fn status(conn: &Connection, saved: &Saved) -> Result<Status, CoreError> {
    let (checked, mut trouble): (i64, String) = conn
        .query_row("SELECT checked, trouble FROM share_sync WHERE number = ?1", [&saved.number], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?
        .unwrap_or_default();
    if !saved.problem.is_empty() {
        trouble.clone_from(&saved.problem);
    }
    let waiting = match saved.circle() {
        Some(circle) if saved.members.person_at(&saved.computer).is_some() => {
            scope::going_out(conn, &circle, u32::MAX)?.lines.len() + files::to_send(conn, &circle.project_id)?
        }
        _ => 0,
    };
    Ok(Status { waiting: u32::try_from(waiting).unwrap_or(u32::MAX), checked, trouble })
}

/// One shared project of a store, and the route it travels by.
pub struct Engine<'a> {
    pub store: &'a ProjectStore,
    pub storage: &'a StorageKey,
    pub route: &'a dyn Route,
    pub number: String,
}

/// Where this computer stands.
enum Standing {
    In,
    /// In, and the project isn't here yet.
    NoProject,
    /// Asked to join. `open` while the invitation is.
    Asked {
        open: bool,
    },
    Out,
}

impl<'a> Engine<'a> {
    /// Asks to join with an invitation link. Returns the engine for the project, and the code to
    /// compare. The project arrives in a later round, once someone let this computer in. `number` is
    /// how the route's address names the project.
    pub fn join(
        store: &'a ProjectStore,
        storage: &'a StorageKey,
        route: &'a dyn Route,
        number: &str,
        link: &str,
        remember: impl FnOnce(&str) -> Result<(), CoreError>,
    ) -> Result<(Self, String), CoreError> {
        let asked = store.share_ask(link, &route.entries(number, 0)?, storage)?;
        set(&store.connection(), &asked.number, "request", &asked.request)?;
        remember(&asked.number)?;
        let engine = Self { store, storage, route, number: asked.number };
        engine.round()?;
        Ok((engine, asked.code))
    }

    /// Does all there is to do: reads the list, gets and merges, hands out copies, and sends.
    pub fn round(&self) -> Result<Report, CoreError> {
        let until = Instant::now() + PATIENCE;
        let mut lock = self.lock(false)?;
        while lock.is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            lock = self.lock(false)?;
        }
        let Some(_lock) = lock else {
            return Err(CoreError::invalid("This project is being synced by another Mugen on this computer."));
        };
        self.round_locked()
    }

    fn round_locked(&self) -> Result<Report, CoreError> {
        let mut report = Report::default();
        let done = self.work(&mut report);
        if let Err(error) = &done {
            report.trouble = error.to_string();
        }
        let conn = self.store.connection();
        set(&conn, &self.number, "trouble", &report.trouble)?;
        if done.is_ok() {
            set(&conn, &self.number, "checked", db::now_millis())?;
        }
        done.map(|()| report)
    }

    /// One engine at a time for a store, whatever process it's in. The system lets go of the lock
    /// however that process ends.
    fn lock(&self, wait: bool) -> Result<Option<Option<std::fs::File>>, CoreError> {
        let path = self.store.connection().path().filter(|path| !path.is_empty()).map(std::path::PathBuf::from);
        let Some(path) = path else { return Ok(Some(None)) };
        let path = path.with_file_name(".sharing.lock");
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
        if wait {
            file.lock()?;
        } else if file.try_lock().is_err() {
            return Ok(None);
        }
        Ok(Some(Some(file)))
    }

    fn work(&self, report: &mut Report) -> Result<(), CoreError> {
        for _ in 0..TRIES {
            self.read_list()?;
            match self.standing()? {
                Standing::In => {}
                Standing::NoProject => {
                    let Some(copy) = self.route.copy(&self.number)? else {
                        report.trouble = ON_ITS_WAY.into();
                        return Ok(());
                    };
                    match self.store.share_receive(&self.number, self.storage, &copy)? {
                        Received::Applied(summary) => report.received += summary.applied,
                        // Made for someone who joined earlier. The next one is for this computer.
                        _ => {
                            report.trouble = ON_ITS_WAY.into();
                            return Ok(());
                        }
                    }
                }
                Standing::Asked { open: true } => {
                    let request = row(&self.store.connection(), &self.number)?.2;
                    self.route.put_request(&self.number, &request)?;
                    report.trouble = NOT_LET_IN.into();
                    return Ok(());
                }
                Standing::Asked { open: false } => {
                    report.trouble = "This invitation was used or cancelled. Ask for a new one.".into();
                    return Ok(());
                }
                Standing::Out => {
                    report.trouble = "You're no longer in this project.".into();
                    return Ok(());
                }
            }
            self.read_batches(report)?;
            self.settle()?;
            let state = self.saved()?;
            if !state.problem.is_empty() {
                report.trouble = state.problem;
                return Ok(());
            }
            if let Some(project) = &state.project_id {
                self.offer_files(project)?;
            }
            self.hand_out(&state)?;
            let me = state.members.person_at(&state.computer).unwrap_or_default();
            if state.members.needs_key && state.members.is_owner(me) {
                // Whoever comes second finds the key made, and goes on with that.
                let entry = self.store.share_new_key(&self.number, self.storage)?;
                self.route.add_entry(&self.number, state.members.head() + 1, &entry)?;
                continue;
            }
            if self.send(report)? {
                return self.carry_files(report);
            }
        }
        report.trouble = LIST_MOVES.into();
        Ok(())
    }

    fn settle(&self) -> Result<(), CoreError> {
        let conn = self.store.connection();
        let Some(circle) = saved(&conn, &self.number)?.circle() else { return Ok(()) };
        db::in_write(&conn, || scope::settle(&conn, &circle))
    }

    fn saved(&self) -> Result<Saved, CoreError> {
        saved(&self.store.connection(), &self.number)
    }

    fn standing(&self) -> Result<Standing, CoreError> {
        let state = self.saved()?;
        let is_in = state.members.person_at(&state.computer).is_some();
        Ok(match (is_in, &state.project_id) {
            (true, Some(_)) => Standing::In,
            (true, None) => Standing::NoProject,
            (false, None) if !state.members.computers.contains_key(&state.computer) => {
                let request = row(&self.store.connection(), &self.number)?.2;
                let open = super::invite::made_with(&request).is_some_and(|id| state.members.invites.contains_key(&id));
                Standing::Asked { open }
            }
            (false, _) => Standing::Out,
        })
    }

    /// Reads the member list on from the newest entry known here, that one included: the same place
    /// must still hold it.
    fn read_list(&self) -> Result<(), CoreError> {
        let state = self.saved()?;
        let head = state.members.head();
        let entries = self.route.entries(&self.number, head)?;
        let known = |n: u64| -> Result<String, CoreError> {
            let sql = "SELECT entry FROM share_entry WHERE number = ?1 AND n = ?2";
            Ok(self.store.connection().query_row(sql, params![self.number, n as i64], |row| row.get(0))?)
        };
        if let Some(there) = entries.first() {
            self.store.share_take(&self.number, &entries)?;
            // Another entry by someone who may sign has set the problem by now. This is any other.
            if *there == known(head)? || !self.saved()?.problem.is_empty() {
                return Ok(());
            }
        }
        // The first entry of a project that was just shared here.
        let own = state.members.computers.get(&state.computer).is_some_and(|computer| computer.since == 0);
        if entries.is_empty() && head == 0 && own && self.route.add_entry(&self.number, 0, &known(0)?)? == Put::Stored {
            return Ok(());
        }
        Err(CoreError::invalid(
            "Where this project is stored, the member list isn't the one this computer saw. Something was lost or \
             put back there, so nothing is sent.",
        ))
    }

    /// Gets every batch after the saved place. The place moves only past what never has to be read
    /// again; what is here already is recognized, so reading it twice does no harm.
    fn read_batches(&self, report: &mut Report) -> Result<(), CoreError> {
        let mut place = place(&self.store.connection(), &self.number)?;
        let mut waiting: Vec<String> = Vec::new();
        let mut newer = false;
        loop {
            let page = self.route.receive(&self.number, &place)?;
            waiting.extend(page.batches);
            // One that builds on another may come before it.
            loop {
                let before = waiting.len();
                let mut left = Vec::new();
                for text in std::mem::take(&mut waiting) {
                    match self.take(&text, report)? {
                        Received::Missing | Received::NoProject | Received::ListIsOld => left.push(text),
                        Received::Newer => {
                            newer = true;
                            left.push(text);
                        }
                        _ => {}
                    }
                }
                waiting = left;
                if waiting.is_empty() || waiting.len() == before {
                    break;
                }
            }
            if waiting.is_empty() {
                save_place(&self.store.connection(), &self.number, &page.place)?;
            }
            if !page.more || page.place == place {
                break;
            }
            place = page.place;
        }
        if newer {
            report.trouble = "Someone uses a newer Mugen. Update Mugen here to get their changes.".into();
        } else if !waiting.is_empty() {
            report.trouble = NOT_ALL_HERE.into();
        }
        Ok(())
    }

    fn take(&self, text: &str, report: &mut Report) -> Result<Received, CoreError> {
        let mut received = self.store.share_receive(&self.number, self.storage, text)?;
        if received == Received::ListIsOld {
            // An entry is stored before any batch that was made with it, so it's there by now.
            self.read_list()?;
            received = self.store.share_receive(&self.number, self.storage, text)?;
            if received == Received::ListIsOld {
                received = Received::Refused("These changes are from someone who isn't in the project.".into());
            }
        }
        match &received {
            Received::Applied(summary) => {
                report.received += summary.applied;
                report.older += summary.older;
                if !summary.refusals.is_empty() {
                    let name = self.sender(text)?;
                    let reasons = summary.refusals.iter().map(|refusal| format!("{name}: {}", refusal.reason));
                    report.refused.extend(reasons);
                }
            }
            Received::Refused(reason) => report.refused.push(format!("{}: {reason}", self.sender(text)?)),
            _ => {}
        }
        Ok(received)
    }

    /// Whose computer a batch says it's from, by name.
    fn sender(&self, text: &str) -> Result<String, CoreError> {
        let state = self.saved()?;
        let computer = super::batch::sender(text).and_then(|id| state.members.computers.get(&id).cloned());
        let conn = self.store.connection();
        let name = computer.and_then(|computer| people::member(&conn, &computer.person).ok());
        Ok(name.map_or_else(|| "Someone".into(), |member| member.name))
    }

    /// Whoever let a computer in owes it a copy. Kept until it's stored, so a crash in between
    /// doesn't leave someone waiting for good.
    fn hand_out(&self, state: &Saved) -> Result<(), CoreError> {
        let copied = row(&self.store.connection(), &self.number)?.1;
        let newest = state
            .members
            .current()
            .filter(|(id, computer)| computer.by == state.computer && **id != state.computer)
            .filter_map(|(_, computer)| i64::try_from(computer.since).ok())
            .max()
            .unwrap_or_default();
        if newest > copied {
            self.route.put_copy(&self.number, &self.store.share_copy(&self.number, self.storage)?)?;
            set(&self.store.connection(), &self.number, "copied", newest)?;
        }
        Ok(())
    }

    /// Sends all that waits. False when the member list has moved on meanwhile.
    fn send(&self, report: &mut Report) -> Result<bool, CoreError> {
        let head = self.saved()?.members.head();
        while let Some(batch) = self.store.share_next(&self.number, self.storage, BATCH)? {
            match self.route.send(&self.number, head, &batch)? {
                Put::Stored => {
                    self.store.share_stored(&self.number)?;
                    report.sent += 1;
                }
                Put::Behind => {
                    self.store.share_not_stored(&self.number)?;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    // MARK: What people decide

    /// Stores the entry `make` writes, after everything stored was read. When someone else's comes
    /// first, it's made again, or refused if it no longer makes sense.
    fn change<T>(&self, make: impl Fn() -> Result<(String, T), CoreError>) -> Result<T, CoreError> {
        let _lock = self.lock(true)?;
        for _ in 0..TRIES {
            let report = self.round_locked()?;
            if !report.trouble.is_empty() {
                return Err(CoreError::invalid(report.trouble));
            }
            let (entry, result) = make()?;
            let n = self.saved()?.members.head() + 1;
            if self.route.add_entry(&self.number, n, &entry)? == Put::Stored {
                // It counts from here. Should the rest fail, the next round does it.
                self.store.share_take(&self.number, &[entry])?;
                let _ = self.round_locked();
                return Ok(result);
            }
        }
        Err(CoreError::invalid("The member list keeps changing. Try again in a moment."))
    }

    /// Makes an invitation and returns its link. `address` is where the others find the route.
    pub fn invite(&self, address: &str, person: Option<String>) -> Result<String, CoreError> {
        self.change(|| {
            let made = self.store.share_invite(&self.number, self.storage, address, person.clone())?;
            Ok((made.entry, made.link))
        })
    }

    pub fn cancel(&self, invitation: &str) -> Result<(), CoreError> {
        self.change(|| Ok((self.store.share_cancel(&self.number, self.storage, invitation)?, ())))
    }

    /// Who asks to join, for this device's person to decide.
    pub fn asking(&self) -> Result<Vec<Asking>, CoreError> {
        let requests = self.route.requests(&self.number)?;
        self.store.share_asking(&self.number, self.storage, &requests)
    }

    pub fn let_in(&self, request: &str, member: Option<String>) -> Result<(), CoreError> {
        self.change(|| Ok((self.store.share_let_in(&self.number, self.storage, request, member.clone())?, ())))
    }

    pub fn remove_person(&self, person: &str) -> Result<(), CoreError> {
        self.change(|| Ok((self.store.share_remove_person(&self.number, self.storage, person)?, ())))
    }

    pub fn remove_computer(&self, computer: &str) -> Result<(), CoreError> {
        self.change(|| Ok((self.store.share_remove_computer(&self.number, self.storage, computer)?, ())))
    }

    pub fn set_owner(&self, person: &str, owner: bool) -> Result<(), CoreError> {
        self.change(|| Ok((self.store.share_set_owner(&self.number, self.storage, person, owner)?, ())))
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
pub(in crate::share) mod tests;
