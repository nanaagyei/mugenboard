//! What a relay keeps, in one SQLite file, and the rules for it. Everything that is answered as stored
//! is on the disk by then, so the program can be killed at any moment.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::limits::{self, Limits};
use crate::share::batch::{self, Kind};
use crate::share::chain::{self, Broken, Taken};
use crate::share::crypto::Device;
use crate::share::{Members, Public, invite};

const SCHEMA: &str = "
CREATE TABLE project (
    number  TEXT PRIMARY KEY,
    -- Moves with everything that is stored, for those who wait.
    version INTEGER NOT NULL DEFAULT 1,
    entries INTEGER NOT NULL DEFAULT 0,
    bytes   INTEGER NOT NULL DEFAULT 0,
    -- The day of the last change, in days since 1970: enough to see what nobody uses any more.
    used    INTEGER NOT NULL
) STRICT;
CREATE TABLE entry (
    project TEXT NOT NULL REFERENCES project ON DELETE CASCADE,
    n       INTEGER NOT NULL,
    text    TEXT NOT NULL,
    PRIMARY KEY (project, n)
) STRICT;
CREATE TABLE batch (
    project  TEXT NOT NULL REFERENCES project ON DELETE CASCADE,
    seq      INTEGER NOT NULL,
    computer TEXT NOT NULL,
    n        INTEGER NOT NULL,
    text     TEXT NOT NULL,
    PRIMARY KEY (project, seq),
    UNIQUE (project, computer, n)
) STRICT;
CREATE TABLE base (
    project TEXT PRIMARY KEY REFERENCES project ON DELETE CASCADE,
    entry   INTEGER NOT NULL,
    text    TEXT NOT NULL
) STRICT;
CREATE TABLE request (
    project  TEXT NOT NULL REFERENCES project ON DELETE CASCADE,
    computer TEXT NOT NULL,
    sign     TEXT NOT NULL,
    invite   TEXT NOT NULL,
    text     TEXT NOT NULL,
    PRIMARY KEY (project, computer)
) STRICT;
CREATE TABLE file (
    project TEXT NOT NULL REFERENCES project ON DELETE CASCADE,
    name    TEXT NOT NULL,
    sealed  BLOB NOT NULL,
    PRIMARY KEY (project, name)
) STRICT;
PRAGMA user_version = 1;
";

/// Why something isn't done. The word goes to the computer that asked, which says it in its own words.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No such project, or it's none of theirs. Nobody can tell which.
    Unknown,
    /// 409 with a word: the member list moved on (`behind`), something else is there (`taken`), or
    /// what comes before is missing (`gap`).
    Conflict(&'static str),
    /// It isn't what it should be.
    Wrong,
    /// By a newer Mugen than this relay knows.
    Newer,
    /// No room left (`full`), or too many projects (`projects`).
    Full(&'static str),
    /// The disk, most likely.
    Broken(String),
}

impl From<rusqlite::Error> for Refused {
    fn from(error: rusqlite::Error) -> Self {
        Self::Broken(error.to_string())
    }
}

type Answer<T = ()> = Result<T, Refused>;

/// A project and who is in it, as of one moment.
pub(crate) struct Project {
    pub number: String,
    pub members: Arc<Members>,
}

/// Who asks, once their signature was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Who {
    In(String),
    /// Removed, by this entry. They may read the list up to it, which tells them so.
    Out(u64),
    /// Has an invitation, or asked to join with one that is still open.
    Asking,
}

/// One project, for whoever runs the relay.
#[derive(Debug)]
pub struct About {
    pub number: String,
    pub bytes: u64,
    /// Days since anything was stored.
    pub idle: u64,
}

pub(crate) struct Store {
    db: Mutex<Connection>,
    /// Member lists that were read and checked already.
    lists: Mutex<HashMap<String, Arc<Members>>>,
    versions: Mutex<HashMap<String, u64>>,
    news: Condvar,
    limits: Limits,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn today() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_secs() / 86_400)
}

pub(crate) fn is_number(text: &str) -> bool {
    (8..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn is_file(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Store {
    pub(crate) fn open(path: &Path, limits: Limits) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(10))?;
        // FULL: what was answered as stored is there even after the power fails.
        db.execute_batch(
            "PRAGMA auto_vacuum = INCREMENTAL; PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON; PRAGMA journal_size_limit = 67108864;",
        )?;
        match db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? {
            0 => db.execute_batch(&format!("BEGIN IMMEDIATE; {SCHEMA} COMMIT;"))?,
            1 => {}
            _ => return Err(rusqlite::Error::InvalidParameterName("this data is from a newer relay".into())),
        }
        Ok(Self {
            db: Mutex::new(db),
            lists: Mutex::default(),
            versions: Mutex::default(),
            news: Condvar::new(),
            limits,
        })
    }

    pub(crate) fn is_well(&self) -> bool {
        locked(&self.db).query_row("SELECT COUNT(*) FROM project", [], |row| row.get::<_, i64>(0)).is_ok()
    }

    // MARK: Who is in

    fn members(&self, db: &Connection, number: &str) -> Answer<Arc<Members>> {
        let sql = "SELECT entries FROM project WHERE number = ?1";
        let entries: Option<u64> = db.prepare_cached(sql)?.query_row([number], |row| row.get(0)).optional()?;
        let entries = entries.ok_or(Refused::Unknown)?;
        if let Some(known) = locked(&self.lists).get(number)
            && known.number == number
            && known.head() + 1 == entries
        {
            return Ok(known.clone());
        }
        let sql = "SELECT text FROM entry WHERE project = ?1 ORDER BY n";
        let all: Vec<String> =
            db.prepare_cached(sql)?.query_map([number], |row| row.get(0))?.collect::<Result<_, _>>()?;
        let damaged = || Refused::Broken("a member list can't be read any more".into());
        let first = all.first().and_then(|entry| chain::first_of(entry)).ok_or_else(damaged)?;
        let members = Members::read(&first, all.iter().map(String::as_str)).map_err(|_| damaged())?;
        let members = Arc::new(members);
        self.remember(number, &members);
        Ok(members)
    }

    fn remember(&self, number: &str, members: &Arc<Members>) {
        let mut lists = locked(&self.lists);
        if lists.len() >= 1000 {
            lists.clear();
        }
        lists.insert(number.into(), members.clone());
    }

    pub(crate) fn project(&self, number: &str) -> Answer<Project> {
        let members = self.members(&locked(&self.db), number)?;
        Ok(Project { number: number.into(), members })
    }

    /// The key a request has to be signed with, and what that makes whoever has it.
    pub(crate) fn who(&self, project: &Project, computer: &str) -> Answer<Option<(Public, Who)>> {
        if let Some(known) = project.members.computers.get(computer) {
            let who = known.until.map_or_else(|| Who::In(computer.into()), |(entry, _)| Who::Out(entry));
            return Ok(Some((known.device.sign, who)));
        }
        let sql = "SELECT sign FROM request WHERE project = ?1 AND computer = ?2";
        let db = locked(&self.db);
        let sign: Option<String> =
            db.prepare_cached(sql)?.query_row([&project.number, computer], |row| row.get(0)).optional()?;
        Ok(sign.and_then(|sign| Public::try_from(sign).ok()).map(|sign| (sign, Who::Asking)))
    }

    // MARK: Writing

    /// Runs `work` in one transaction and tells those who wait, if it changed anything.
    fn write<T>(&self, number: &str, work: impl FnOnce(&Transaction) -> Answer<(T, bool)>) -> Answer<T> {
        let mut db = locked(&self.db);
        let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (done, is_news) = work(&transaction)?;
        if !is_news {
            return Ok(done);
        }
        let sql = "UPDATE project SET version = version + 1, used = ?2 WHERE number = ?1 RETURNING version";
        let version: Option<u64> = transaction.query_row(sql, params![number, today()], |row| row.get(0)).optional()?;
        transaction.commit()?;
        drop(db);
        if let Some(version) = version {
            locked(&self.versions).insert(number.into(), version);
        }
        self.news.notify_all();
        Ok(done)
    }

    /// Counts `more` bytes, or refuses them.
    fn room(&self, db: &Connection, number: &str, more: u64, extra: u64) -> Answer {
        let sql = "UPDATE project SET bytes = bytes + ?2 WHERE number = ?1 RETURNING bytes";
        let own: u64 = db.prepare_cached(sql)?.query_row(params![number, more], |row| row.get(0))?;
        let all: u64 = db.query_row("SELECT COALESCE(SUM(bytes), 0) FROM project", [], |row| row.get(0))?;
        if own > self.limits.project + extra || all > self.limits.total + extra {
            return Err(Refused::Full("full"));
        }
        Ok(())
    }

    fn give_back(db: &Connection, number: &str, bytes: u64) -> Answer {
        let sql = "UPDATE project SET bytes = MAX(0, bytes - ?2) WHERE number = ?1";
        db.prepare_cached(sql)?.execute(params![number, bytes])?;
        Ok(())
    }

    /// Whether another project may be made.
    pub(crate) fn has_room(&self) -> Answer {
        let sql = "SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM project";
        let (projects, bytes): (u64, u64) =
            locked(&self.db).query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
        if projects >= self.limits.projects {
            return Err(Refused::Full("projects"));
        }
        if bytes >= self.limits.total { Err(Refused::Full("full")) } else { Ok(()) }
    }

    /// The computer that starts a project with this entry, and the list it starts.
    pub(crate) fn starts(entry: &str) -> Answer<(Device, Members)> {
        let first = chain::first_of(entry).ok_or(Refused::Wrong)?;
        let mut members = Members::default();
        members.take(&first, entry).map_err(refused)?;
        let computer = members.computers.values().next().ok_or(Refused::Wrong)?.device.clone();
        if is_number(&members.number) { Ok((computer, members)) } else { Err(Refused::Wrong) }
    }

    pub(crate) fn create(&self, members: Members, entry: &str) -> Answer {
        let number = members.number.clone();
        let there = |db: &Connection| -> Answer<Option<String>> {
            let sql = "SELECT text FROM entry WHERE project = ?1 AND n = 0";
            Ok(db.query_row(sql, [&number], |row| row.get(0)).optional()?)
        };
        // Counted outside the transaction: one project too many does no harm.
        if there(&locked(&self.db))?.is_none() {
            self.has_room()?;
        }
        self.write(&number, |db| {
            if let Some(there) = there(db)? {
                return if there == entry { Ok(((), false)) } else { Err(Refused::Conflict("taken")) };
            }
            db.execute("INSERT INTO project (number, entries, used) VALUES (?1, 1, ?2)", params![number, today()])?;
            db.execute("INSERT INTO entry (project, n, text) VALUES (?1, 0, ?2)", params![number, entry])?;
            self.room(db, &number, entry.len() as u64, limits::FOR_THE_LIST)?;
            Ok(((), true))
        })?;
        self.remember(&number, &Arc::new(members));
        Ok(())
    }

    /// The next entry of the member list, by the computer that signed it.
    pub(crate) fn add_entry(&self, number: &str, by: &str, entry: &str) -> Answer {
        if chain::signer(entry).as_deref() != Some(by) {
            return Err(Refused::Wrong);
        }
        let after = self.write(number, |db| {
            let known = self.members(db, number)?;
            let first = known.hash_at(0).ok_or(Refused::Wrong)?;
            let mut after = Members::clone(&known);
            match after.take(&first, entry) {
                Ok(Taken::Known) => return Ok((None, false)),
                Ok(Taken::New) => {}
                Err(broken) => return Err(refused(broken)),
            }
            let n = after.head();
            db.execute("INSERT INTO entry (project, n, text) VALUES (?1, ?2, ?3)", params![number, n, entry])?;
            db.execute("UPDATE project SET entries = ?2 WHERE number = ?1", params![number, n + 1])?;
            self.room(db, number, entry.len() as u64, limits::FOR_THE_LIST)?;
            // Requests go with their invitation, used or cancelled.
            let sql = "SELECT computer, invite, LENGTH(text) FROM request WHERE project = ?1";
            let all: Vec<(String, String, u64)> = db
                .prepare(sql)?
                .query_map([number], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<_, _>>()?;
            for (computer, invite, bytes) in all {
                if Public::try_from(invite).is_ok_and(|invite| after.invites.contains_key(&invite)) {
                    continue;
                }
                db.execute("DELETE FROM request WHERE project = ?1 AND computer = ?2", [number, &computer])?;
                Self::give_back(db, number, bytes)?;
            }
            Ok((Some(after), true))
        })?;
        if let Some(after) = after {
            self.remember(number, &Arc::new(after));
        }
        Ok(())
    }

    pub(crate) fn add_batch(&self, number: &str, by: &str, text: &str) -> Answer {
        let about = batch::about(text).ok_or(Refused::Wrong)?;
        if about.project != number || about.by != by || about.kind != Kind::Changes {
            return Err(Refused::Wrong);
        }
        if !(1..=i64::MAX as u64).contains(&about.n) {
            return Err(Refused::Wrong);
        }
        self.write(number, |db| {
            let sql = "SELECT text FROM batch WHERE project = ?1 AND computer = ?2 AND n = ?3";
            let there: Option<String> =
                db.prepare_cached(sql)?.query_row(params![number, by, about.n], |row| row.get(0)).optional()?;
            if let Some(there) = there {
                return if there == text { Ok(((), false)) } else { Err(Refused::Conflict("taken")) };
            }
            // Read again in here: someone may have been removed since the request was let through.
            let members = self.members(db, number)?;
            let computer = members.computers.get(by).filter(|computer| computer.until.is_none());
            let computer = computer.ok_or(Refused::Unknown)?;
            if about.entry != members.head() {
                return Err(Refused::Conflict("behind"));
            }
            if !batch::is_signed(&computer.device.sign, text) {
                return Err(Refused::Wrong);
            }
            let sql = "SELECT COALESCE(MAX(n), 0) FROM batch WHERE project = ?1 AND computer = ?2";
            let last: u64 = db.prepare_cached(sql)?.query_row([number, by], |row| row.get(0))?;
            if about.n != last + 1 {
                return Err(Refused::Conflict("gap"));
            }
            let sql = "INSERT INTO batch (project, seq, computer, n, text)
                       VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM batch WHERE project = ?1), ?2, ?3, ?4)";
            db.prepare_cached(sql)?.execute(params![number, by, about.n, text])?;
            self.room(db, number, text.len() as u64, 0)?;
            Ok(((), true))
        })
    }

    pub(crate) fn put_base(&self, number: &str, by: &str, text: &str) -> Answer {
        let about = batch::about(text).ok_or(Refused::Wrong)?;
        if about.project != number || about.by != by || about.kind != Kind::Copy {
            return Err(Refused::Wrong);
        }
        self.write(number, |db| {
            let members = self.members(db, number)?;
            let computer = members.computers.get(by).filter(|computer| computer.until.is_none());
            let computer = computer.ok_or(Refused::Unknown)?;
            if about.entry > members.head() || !batch::is_signed(&computer.device.sign, text) {
                return Err(Refused::Wrong);
            }
            let sql = "SELECT entry, LENGTH(text), text = ?2 FROM base WHERE project = ?1";
            let there: Option<(u64, u64, bool)> =
                db.query_row(sql, [number, text], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
            // One made with a newer list has a key for everyone the older one has.
            if there.is_some_and(|(entry, _, same)| entry > about.entry || same) {
                return Ok(((), false));
            }
            if let Some((_, bytes, _)) = there {
                Self::give_back(db, number, bytes)?;
            }
            let sql = "INSERT OR REPLACE INTO base (project, entry, text) VALUES (?1, ?2, ?3)";
            db.execute(sql, params![number, about.entry, text])?;
            self.room(db, number, text.len() as u64, 0)?;
            Ok(((), true))
        })
    }

    /// The computer that asks to join, and the key it has to sign with. `None` for anything that wasn't
    /// made with an open invitation of this project.
    pub(crate) fn asks(project: &Project, text: &str) -> Option<(Public, Device)> {
        invite::made_by(&project.members, text)
    }

    pub(crate) fn put_request(&self, number: &str, text: &str) -> Answer {
        self.write(number, |db| {
            let members = self.members(db, number)?;
            let (invite, computer) = invite::made_by(&members, text).ok_or(Refused::Unknown)?;
            let (id, invite) = (computer.id(), String::from(invite));
            if members.computers.contains_key(&id) {
                return Err(Refused::Wrong);
            }
            let sql = "SELECT LENGTH(text), text = ?3 FROM request WHERE project = ?1 AND computer = ?2";
            let there: Option<(u64, bool)> =
                db.query_row(sql, [number, &id, text], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
            match there {
                Some((_, true)) => return Ok(((), false)),
                Some((bytes, false)) => Self::give_back(db, number, bytes)?,
                None => {
                    let sql = "SELECT COUNT(*) FROM request WHERE project = ?1 AND invite = ?2";
                    if db.query_row(sql, [number, &invite], |row| row.get::<_, u64>(0))? >= limits::REQUESTS {
                        return Err(Refused::Full("full"));
                    }
                }
            }
            let sql = "INSERT OR REPLACE INTO request (project, computer, sign, invite, text)
                       VALUES (?1, ?2, ?3, ?4, ?5)";
            db.execute(sql, params![number, id, String::from(computer.sign), invite, text])?;
            self.room(db, number, text.len() as u64, 0)?;
            Ok(((), true))
        })
    }

    pub(crate) fn put_file(&self, number: &str, name: &str, sealed: &[u8]) -> Answer {
        self.write(number, |db| {
            let sql = "INSERT OR IGNORE INTO file (project, name, sealed) VALUES (?1, ?2, ?3)";
            if db.prepare_cached(sql)?.execute(params![number, name, sealed])? == 0 {
                return Ok(((), false));
            }
            self.room(db, number, sealed.len() as u64, 0)?;
            Ok(((), true))
        })
    }

    /// Removes a project with everything in it, and gives the disk its room back.
    pub(crate) fn remove(&self, number: &str) -> Answer<bool> {
        let gone = self.write(number, |db| {
            let gone = db.execute("DELETE FROM project WHERE number = ?1", [number])? > 0;
            Ok((gone, gone))
        })?;
        locked(&self.lists).remove(number);
        locked(&self.versions).remove(number);
        let db = locked(&self.db);
        let mut freed = db.prepare("PRAGMA incremental_vacuum")?;
        let mut rows = freed.query([])?;
        while rows.next()?.is_some() {}
        Ok(gone)
    }

    // MARK: Reading

    /// Texts with their places from a query with three parameters, up to one answer's size.
    fn page(&self, sql: &str, number: &str, from: u64, to: u64) -> Answer<(Vec<String>, u64, bool)> {
        let db = locked(&self.db);
        let mut query = db.prepare_cached(sql)?;
        let mut rows = query.query(params![number, from, i64::try_from(to).unwrap_or(i64::MAX)])?;
        let (mut texts, mut last, mut bytes) = (Vec::new(), from, 0);
        while let Some(row) = rows.next()? {
            let text: String = row.get(1)?;
            bytes += text.len() as u64;
            if !texts.is_empty() && (bytes > limits::PAGE || texts.len() == limits::PAGE_BATCHES) {
                return Ok((texts, last, true));
            }
            (last, _) = (row.get(0)?, texts.push(text));
        }
        Ok((texts, last, false))
    }

    pub(crate) fn entries(&self, number: &str, from: u64, who: &Who) -> Answer<Value> {
        let to = if let Who::Out(entry) = who { *entry } else { u64::MAX };
        let sql = "SELECT n, text FROM entry WHERE project = ?1 AND n >= ?2 AND n <= ?3 ORDER BY n";
        let (entries, _, more) = self.page(sql, number, from, to)?;
        Ok(json!({ "entries": entries, "more": more }))
    }

    pub(crate) fn batches(&self, number: &str, after: u64) -> Answer<Value> {
        let sql = "SELECT COALESCE(MAX(seq), 0) FROM batch WHERE project = ?1";
        let newest: u64 = locked(&self.db).query_row(sql, [number], |row| row.get(0))?;
        // From before this relay was set back to an older copy of its data: from the start, then.
        let after = if after > newest { 0 } else { after };
        let sql = "SELECT seq, text FROM batch WHERE project = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq";
        let (batches, last, more) = self.page(sql, number, after, u64::MAX)?;
        Ok(json!({ "batches": batches, "place": last.to_string(), "more": more }))
    }

    pub(crate) fn base(&self, number: &str) -> Answer<Value> {
        let sql = "SELECT text FROM base WHERE project = ?1";
        let base: Option<String> = locked(&self.db).query_row(sql, [number], |row| row.get(0)).optional()?;
        Ok(json!({ "base": base }))
    }

    pub(crate) fn requests(&self, number: &str) -> Answer<Value> {
        let db = locked(&self.db);
        let mut query = db.prepare_cached("SELECT text FROM request WHERE project = ?1 ORDER BY computer")?;
        let all: Vec<String> = query.query_map([number], |row| row.get(0))?.collect::<Result<_, _>>()?;
        Ok(json!({ "requests": all }))
    }

    pub(crate) fn file(&self, number: &str, name: &str) -> Answer<Vec<u8>> {
        let sql = "SELECT sealed FROM file WHERE project = ?1 AND name = ?2";
        let sealed = locked(&self.db).query_row(sql, [number, name], |row| row.get(0)).optional()?;
        sealed.ok_or(Refused::Conflict("missing"))
    }

    /// Waits until the project's version isn't `seen` any more, or for `longest`, and says what it is.
    pub(crate) fn wait(&self, number: &str, seen: u64, longest: Duration) -> Answer<u64> {
        let until = Instant::now() + longest;
        if !locked(&self.versions).contains_key(number) {
            let db = locked(&self.db);
            let sql = "SELECT version FROM project WHERE number = ?1";
            let version = db.query_row(sql, [number], |row| row.get(0)).optional()?.ok_or(Refused::Unknown)?;
            // Not over a newer one: that is written after its transaction.
            let mut versions = locked(&self.versions);
            let newest = versions.entry(number.into()).or_insert(version);
            *newest = version.max(*newest);
        }
        let mut versions = locked(&self.versions);
        loop {
            let version = *versions.get(number).ok_or(Refused::Unknown)?;
            let left = until.saturating_duration_since(Instant::now());
            if version != seen || left.is_zero() {
                return Ok(version);
            }
            versions = self.news.wait_timeout(versions, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }

    // MARK: For whoever runs it

    pub(crate) fn all(&self) -> Answer<Vec<About>> {
        let db = locked(&self.db);
        let mut query = db.prepare("SELECT number, bytes, used FROM project ORDER BY bytes DESC")?;
        let all = query.query_map([], |row| {
            let used: u64 = row.get(2)?;
            Ok(About { number: row.get(0)?, bytes: row.get(1)?, idle: today().saturating_sub(used) })
        })?;
        Ok(all.collect::<Result<_, _>>()?)
    }

    /// A whole copy of the data, also while the relay runs.
    pub(crate) fn back_up(&self, to: &Path) -> Answer {
        locked(&self.db).execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        Ok(())
    }
}

/// Puts the data in `from` in the place of the relay's own at `path`, which is kept beside it. Refuses
/// what isn't whole, and anything while a relay is using it.
pub(crate) fn restore(path: &Path, from: &mut impl std::io::Read) -> Result<(), String> {
    let said = |error: &dyn std::fmt::Display| error.to_string();
    let new = path.with_extension("restoring");
    let copied = std::fs::File::create(&new).and_then(|mut file| {
        std::io::copy(from, &mut file)?;
        file.sync_all()
    });
    let check = || -> rusqlite::Result<bool> {
        let db = Connection::open(&new)?;
        let whole: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        db.query_row("SELECT COUNT(*) FROM project, entry", [], |row| row.get::<_, i64>(0))?;
        Ok(whole == "ok" && version == 1)
    };
    let done = copied.map_err(|error| said(&error)).and_then(|()| {
        if !check().unwrap_or(false) {
            return Err("That isn't a whole backup of a relay.".into());
        }
        if path.exists() {
            // Only the last one to have it open can end the WAL, which also puts all of it in one file.
            let alone = Connection::open(path)
                .and_then(|db| db.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get::<_, String>(0)));
            if alone.as_deref() != Ok("delete") {
                return Err("The relay is running. Stop it first.".into());
            }
            std::fs::rename(path, path.with_extension("before-restore.sqlite")).map_err(|error| said(&error))?;
        }
        std::fs::rename(&new, path).map_err(|error| said(&error))
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

fn refused(broken: Broken) -> Refused {
    match broken {
        Broken::Refused(_) => Refused::Wrong,
        Broken::Forked | Broken::Early => Refused::Conflict("behind"),
        Broken::Newer => Refused::Newer,
    }
}
