//! Attachments of a shared project. The change that names a file goes out with the other changes, and
//! the file follows on its own, so a large one holds nothing up.
//!
//! Each file is encrypted with a key of its own and stored under a random name. Both travel in the
//! change (`attachment`), which is encrypted itself: whoever can read the changes can open the file,
//! also someone who joins later, and the place that stores it learns only about how large it is. The
//! change says what the file has to be, too, so nobody can put another one in its place.
//!
//! A file from someone else is never opened by Mugen when it could run as a program (`can_run`), and
//! it's marked as downloaded where the system knows such a mark.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::circle;
use super::crypto::{self, Key, Public};
use super::sync::{Engine, Report};
use crate::apply::{self, Line};
use crate::attachments;
use crate::db;
use crate::error::CoreError;
use crate::feed::{self, Target};
use crate::model::Attachment;
use crate::store::ProjectStore;

const FILE: &str = "mugen share file v1";
/// Git keeps every file forever, so a shared one is smaller than one of your own can be.
pub(crate) const MAX_SHARED_FILE: i64 = 10 * 1024 * 1024;
/// What encrypting adds, with room to spare.
pub(super) const MAX_STORED_FILE: u64 = MAX_SHARED_FILE as u64 + 1024;
/// How much is stored in one go.
const AT_ONCE: usize = 16 * 1024 * 1024;

/// Where a file is.
const TO_SEND: i64 = 0;
/// Stored for everyone. It may not be here yet.
const THERE: i64 = 1;
/// The same, and it was here.
const HERE: i64 = 2;
/// What arrived, or what is here, isn't what the change says.
const WRONG: i64 = 3;
/// Attached before files were shared, when people were told nothing about that.
const HOME: i64 = 4;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- What the others need to get an attachment. One that is in another shared project by now has
         -- a name and a key of its own there.
         CREATE TABLE share_file (
            project_id    TEXT NOT NULL,
            attachment_id TEXT NOT NULL REFERENCES attachment(id) ON DELETE CASCADE,
            name          TEXT NOT NULL DEFAULT '',
            key           TEXT NOT NULL DEFAULT '',
            hash          TEXT NOT NULL DEFAULT '',
            state         INTEGER NOT NULL,
            PRIMARY KEY (project_id, attachment_id)
         ) WITHOUT ROWID;
         CREATE INDEX share_file_by_attachment ON share_file (attachment_id);
         -- Attachments someone else made. Stays when the project is no longer shared.
         CREATE TABLE received_file (
            attachment_id TEXT PRIMARY KEY REFERENCES attachment(id) ON DELETE CASCADE
         ) WITHOUT ROWID;
         -- Files whose attachment someone else removed, until they are deleted here.
         CREATE TABLE removed_file (storage_key TEXT PRIMARY KEY) WITHOUT ROWID;",
    )?;
    conn.execute(
        "INSERT INTO share_file (project_id, attachment_id, state)
         SELECT task.project_id, attachment.id, ?1 FROM attachment JOIN task ON task.id = attachment.task_id
         WHERE task.project_id IN (SELECT project_id FROM share_project)",
        [HOME],
    )?;
    Ok(())
}

/// An attachment as it travels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileRow {
    pub id: String,
    pub task_id: String,
    pub filename: String,
    /// The same everywhere: images in notes name it.
    pub storage_key: String,
    pub size_bytes: i64,
    pub created_at: i64,
    /// Its name where it's stored.
    pub file: String,
    pub key: String,
    /// Of the file before it was encrypted.
    pub hash: String,
}

const ROW: &str = "SELECT a.id, a.task_id, a.filename, a.storage_key, a.size_bytes, a.created_at,
        COALESCE(f.name, ''), COALESCE(f.key, ''), COALESCE(f.hash, '')
     FROM attachment a JOIN task t ON t.id = a.task_id
     LEFT JOIN share_file f ON f.attachment_id = a.id AND f.project_id = t.project_id";

fn from_row(row: &Row) -> rusqlite::Result<FileRow> {
    Ok(FileRow {
        id: row.get(0)?,
        task_id: row.get(1)?,
        filename: row.get(2)?,
        storage_key: row.get(3)?,
        size_bytes: row.get(4)?,
        created_at: row.get(5)?,
        file: row.get(6)?,
        key: row.get(7)?,
        hash: row.get(8)?,
    })
}

/// An attachment for the project its task is in. Without a name for the file when it isn't shared.
pub(crate) fn row(conn: &Connection, id: &str) -> Result<FileRow, CoreError> {
    conn.prepare_cached(&format!("{ROW} WHERE a.id = ?1"))?
        .query_row([id], from_row)
        .optional()?
        .ok_or_else(|| CoreError::not_found(id))
}

/// The attachments of a task that go out with it.
pub(super) fn offered(conn: &Connection, task_id: &str) -> Result<Vec<String>, CoreError> {
    let mut statement = conn.prepare_cached(&format!("{ROW} WHERE a.task_id = ?1 AND f.name != '' ORDER BY a.id"))?;
    let rows = statement.query_map([task_id], from_row)?;
    rows.map(|row| Ok(row?.id)).collect()
}

fn file_hash(bytes: &[u8]) -> String {
    crypto::hash(FILE, &[bytes]).into()
}

pub(super) fn is_name(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Gives an attachment what the others need to get it, and records the change that tells them. Does
/// nothing for one that is too large, isn't here, or has it already.
pub(crate) fn offer(conn: &Connection, dir: &Path, project_id: &str, attachment: &Attachment) -> Result<(), CoreError> {
    if attachment.size_bytes > MAX_SHARED_FILE {
        return Ok(());
    }
    let Some(bytes) = read(dir, &attachment.storage_key)? else { return Ok(()) };
    if bytes.len() as i64 != attachment.size_bytes {
        return Ok(());
    }
    let name: [u8; 16] = crypto::random()?;
    let name: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
    let new = conn.execute(
        "INSERT OR IGNORE INTO share_file (project_id, attachment_id, name, key, hash, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![project_id, attachment.id, name, crypto::text(Key::new()?.bytes()), file_hash(&bytes), TO_SEND],
    )?;
    if new == 0 {
        return Ok(());
    }
    let target = Target { entity: "attachment", id: &attachment.id, project_id };
    feed::record_row(conn, &target, None, &row(conn, &attachment.id)?, &[])
}

/// Tells the others that an attachment goes, before it does.
pub(crate) fn withdraw(conn: &Connection, project_id: &str, attachment_id: &str) -> Result<(), CoreError> {
    if row(conn, attachment_id)?.file.is_empty() {
        return Ok(());
    }
    feed::record_delete(conn, &Target { entity: "attachment", id: attachment_id, project_id })
}

fn read(dir: &Path, storage_key: &str) -> Result<Option<Vec<u8>>, CoreError> {
    Ok(match attachments::stored_file(dir, storage_key) {
        Some(path) => Some(std::fs::read(path)?),
        None => None,
    })
}

// MARK: Changes from others

/// Takes in an attachment someone else made.
pub(crate) fn take_in(conn: &Connection, line: &Line, row: Map<String, Value>) -> Result<(), CoreError> {
    let row: FileRow = apply::from_value(Value::Object(row), "attachment")?;
    let row = FileRow { filename: checked_name(&row)?, ..row };
    attachments::validate_storage_key(&row.storage_key)?;
    check_shared(&row)?;
    if !(0..=MAX_SHARED_FILE).contains(&row.size_bytes) {
        return Err(CoreError::invalid("This file is too large to be shared."));
    }
    // Otherwise a change could name a file of another project, and remove it with the next one.
    if db::attachment_by_storage_key(conn, &row.storage_key)?.is_some_and(|other| other.id != row.id) {
        return Err(CoreError::invalid("This attachment can't be kept here."));
    }
    let project_id = db::task(conn, &row.task_id)?.project_id;
    db::write_attachment(
        conn,
        &Attachment {
            mime_type: attachments::mime_type_for(&row.filename, &row.storage_key).into(),
            id: row.id.clone(),
            task_id: row.task_id.clone(),
            filename: row.filename.clone(),
            storage_key: row.storage_key.clone(),
            size_bytes: row.size_bytes,
            created_at: row.created_at,
        },
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO share_file (project_id, attachment_id, name, key, hash, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![project_id, row.id, row.file, row.key, row.hash, THERE],
    )?;
    // One that was made here comes back this way with a deleted task.
    if line.device != db::device_id(conn)? {
        conn.execute("INSERT OR IGNORE INTO received_file (attachment_id) VALUES (?1)", [&row.id])?;
    }
    record(conn, line, &row.task_id, "", &row.filename)
}

/// Two computers that had the attachment both offered it: the newer offer counts, field by field.
pub(crate) fn set(conn: &Connection, line: &Line) -> Result<(), CoreError> {
    let old = row(conn, &line.entity_id)?;
    let column = match line.field.as_str() {
        "file" => "name",
        "key" => "key",
        "hash" => "hash",
        _ => return Err(CoreError::invalid("An attachment is removed and added, never changed.")),
    };
    let new: FileRow = apply::with_field(&old, &line.field, &line.new, "attachment")?;
    let value = match column {
        "name" => &new.file,
        "key" => &new.key,
        _ => &new.hash,
    };
    conn.execute(
        &format!(
            "INSERT INTO share_file (project_id, attachment_id, {column}, state) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (project_id, attachment_id) DO UPDATE SET {column} = excluded.{column}, state = excluded.state"
        ),
        params![db::task(conn, &old.task_id)?.project_id, old.id, value, THERE],
    )?;
    Ok(())
}

/// Removes an attachment that someone else removed. Its file goes after this is saved.
pub(crate) fn remove(conn: &Connection, line: &Line) -> Result<(), CoreError> {
    let gone = db::attachment(conn, &line.entity_id)?;
    conn.execute("INSERT OR IGNORE INTO removed_file (storage_key) VALUES (?1)", [&gone.storage_key])?;
    db::delete_attachment(conn, &gone.id)?;
    record(conn, line, &gone.task_id, &gone.filename, "")
}

fn record(conn: &Connection, line: &Line, task_id: &str, old: &str, new: &str) -> Result<(), CoreError> {
    let on_task = Line { entity: "task".into(), entity_id: task_id.into(), ..line.clone() };
    apply::record(conn, &on_task, "applied", apply::Shown::text("attachments", old, new), "")
}

fn check_shared(row: &FileRow) -> Result<(), CoreError> {
    let is_key = |text: &str| crypto::bytes(text).is_ok_and(|bytes| bytes.len() == 32);
    if is_name(&row.file) && is_key(&row.key) && is_key(&row.hash) { Ok(()) } else { Err(crypto::unreadable()) }
}

/// The name of a file from someone else: without marks that turn the reading direction around, which
/// can make `fdp.exe` look like `exe.pdf`, and with the ending its file really has.
fn checked_name(row: &FileRow) -> Result<String, CoreError> {
    let turns = |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let name = attachments::validate_filename(&row.filename.chars().filter(|c| !turns(*c)).collect::<String>())?;
    if name.chars().count() > 255 {
        return Err(CoreError::invalid("The name of this attachment is too long."));
    }
    let ending = |name: &str| Path::new(name).extension().map(|end| end.to_string_lossy().to_ascii_lowercase());
    match (ending(&name), ending(&row.storage_key)) {
        (Some(shown), Some(real)) if shown != real => {
            Err(CoreError::invalid("This attachment isn't what its name says."))
        }
        _ => Ok(name),
    }
}

/// Whether opening a file with this name can start a program.
fn can_run(name: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "action",
        "app",
        "appimage",
        "appinstaller",
        "application",
        "appref-ms",
        "appx",
        "bash",
        "bat",
        "bin",
        "chm",
        "cmd",
        "com",
        "command",
        "cpl",
        "csh",
        "deb",
        "desktop",
        "dll",
        "dmg",
        "docm",
        "elf",
        "exe",
        "flatpakref",
        "gadget",
        "hta",
        "inf",
        "iso",
        "jar",
        "js",
        "jse",
        "ksh",
        "lnk",
        "mpkg",
        "msc",
        "msi",
        "msix",
        "msp",
        "pif",
        "pkg",
        "pptm",
        "ps1",
        "psm1",
        "py",
        "pyw",
        "rb",
        "reg",
        "rpm",
        "run",
        "scf",
        "scpt",
        "scr",
        "sct",
        "sh",
        "terminal",
        "tool",
        "url",
        "vb",
        "vbe",
        "vbs",
        "webloc",
        "workflow",
        "ws",
        "wsf",
        "wsh",
        "xlsm",
        "xpi",
        "zsh",
    ];
    let ending = Path::new(name).extension().map(|end| end.to_string_lossy().to_ascii_lowercase());
    ending.is_some_and(|ending| ENDINGS.contains(&ending.as_str()))
}

// MARK: On the way

fn seal(number: &str, row: &FileRow, bytes: &[u8]) -> Result<Vec<u8>, CoreError> {
    Key::from_bytes(&crypto::bytes(&row.key)?)?.encrypt(FILE, &[number.as_bytes(), row.file.as_bytes()], bytes)
}

fn open(number: &str, row: &FileRow, sealed: &[u8]) -> Option<Vec<u8>> {
    let key = Key::from_bytes(&crypto::bytes(&row.key).ok()?).ok()?;
    let bytes = key.decrypt(FILE, &[number.as_bytes(), row.file.as_bytes()], sealed).ok()?;
    let is_it = bytes.len() as i64 == row.size_bytes && Public::try_from(row.hash.clone()).is_ok();
    (is_it && file_hash(&bytes) == row.hash).then(|| bytes.to_vec())
}

impl Engine<'_> {
    fn files_in(&self, project_id: &str, states: &[i64]) -> Result<Vec<FileRow>, CoreError> {
        let conn = self.store.connection();
        let states: Vec<String> = states.iter().map(i64::to_string).collect();
        let mut statement = conn.prepare(&format!(
            "{ROW} WHERE t.project_id = ?1 AND f.state IN ({}) ORDER BY a.created_at, a.id",
            states.join(", ")
        ))?;
        let rows = statement.query_map([project_id], from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Only if it's still the file that was looked at: someone may have offered it anew meanwhile.
    fn mark(&self, project_id: &str, row: &FileRow, state: i64) -> Result<(), CoreError> {
        self.store.connection().execute(
            "UPDATE share_file SET state = ?4 WHERE project_id = ?1 AND attachment_id = ?2 AND name = ?3",
            params![project_id, row.id, row.file, state],
        )?;
        Ok(())
    }

    /// Offers attachments that were here before the project was shared, or came with a task from
    /// another project. A new one is offered as it's added.
    pub(super) fn offer_files(&self, project_id: &str) -> Result<(), CoreError> {
        let Some(dir) = self.store.attachments_dir() else { return Ok(()) };
        let conn = self.store.connection();
        let ids: Vec<String> = conn
            .prepare_cached(
                "SELECT a.id FROM attachment a JOIN task t ON t.id = a.task_id
                 WHERE t.project_id = ?1 AND a.size_bytes <= ?2 AND NOT EXISTS
                     (SELECT 1 FROM share_file f WHERE f.project_id = t.project_id AND f.attachment_id = a.id)
                 ORDER BY a.created_at, a.id",
            )?
            .query_map(params![project_id, MAX_SHARED_FILE], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            db::in_write(&conn, || match db::attachment(&conn, &id) {
                Ok(attachment) => offer(&conn, dir, project_id, &attachment),
                Err(_) => Ok(()),
            })?;
        }
        Ok(())
    }

    /// Sends and gets the files themselves, once the changes that name them are where they belong.
    pub(super) fn carry_files(&self, report: &mut Report) -> Result<(), CoreError> {
        let Some(dir) = self.store.attachments_dir() else { return Ok(()) };
        let Some(project_id) = circle::saved(&self.store.connection(), &self.number)?.project_id else { return Ok(()) };
        self.clear_removed(dir)?;
        let mut waiting = self.files_in(&project_id, &[TO_SEND])?.into_iter().peekable();
        while waiting.peek().is_some() {
            let (mut rows, mut sealed, mut size) = (Vec::new(), Vec::new(), 0);
            while size < AT_ONCE
                && let Some(row) = waiting.next()
            {
                // One that isn't there may be on a disk that comes back.
                let Some(bytes) = read(dir, &row.storage_key)? else { continue };
                if file_hash(&bytes) != row.hash {
                    self.mark(&project_id, &row, WRONG)?;
                    continue;
                }
                size += bytes.len();
                sealed.push((row.file.clone(), seal(&self.number, &row, &bytes)?));
                rows.push(row);
            }
            if sealed.is_empty() {
                continue;
            }
            self.route.put_files(&self.number, &sealed)?;
            for row in &rows {
                self.mark(&project_id, row, HERE)?;
                report.sent += 1;
            }
        }
        for row in self.files_in(&project_id, &[THERE, HERE])? {
            if attachments::stored_file(dir, &row.storage_key).is_some() {
                continue;
            }
            let Some(sealed) = self.route.file(&self.number, &row.file)? else { continue };
            match open(&self.number, &row, &sealed) {
                Some(bytes) => {
                    attachments::save_received(dir, &row.storage_key, &bytes)?;
                    self.mark(&project_id, &row, HERE)?;
                    report.received += 1;
                }
                None => self.mark(&project_id, &row, WRONG)?,
            }
        }
        Ok(())
    }

    fn clear_removed(&self, dir: &Path) -> Result<(), CoreError> {
        let conn = self.store.connection();
        let gone: Vec<String> = conn
            .prepare_cached("SELECT storage_key FROM removed_file")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for key in gone {
            if db::attachment_by_storage_key(&conn, &key)?.is_none() {
                attachments::remove_file_best_effort(Some(dir), &key);
            }
            conn.execute("DELETE FROM removed_file WHERE storage_key = ?1", [&key])?;
        }
        Ok(())
    }
}

/// How many files wait to be sent.
pub(super) fn to_send(conn: &Connection, project_id: &str) -> Result<usize, CoreError> {
    let sql = "SELECT COUNT(*) FROM share_file f JOIN attachment a ON a.id = f.attachment_id
               JOIN task t ON t.id = a.task_id AND t.project_id = f.project_id
               WHERE f.project_id = ?1 AND f.state = ?2";
    let count: i64 = conn.prepare_cached(sql)?.query_row(params![project_id, TO_SEND], |row| row.get(0))?;
    Ok(usize::try_from(count).unwrap_or_default())
}

// MARK: For people

/// What to say about an attachment, in words for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AttachmentNote {
    pub id: String,
    /// Empty when there is nothing to say.
    pub note: String,
    /// Whether the apps may open it. They show others in their folder.
    pub opens: bool,
}

#[uniffi::export]
impl ProjectStore {
    /// How sharing is doing with each attachment of a task, in the order of `attachments`.
    pub fn attachment_notes(&self, task_id: String) -> Result<Vec<AttachmentNote>, CoreError> {
        let conn = self.connection();
        let project_id = db::task(&conn, &task_id)?.project_id;
        let is_shared = circle::is_shared(&conn, &project_id)?;
        let mut notes = Vec::new();
        for attachment in db::attachments(&conn, Some(&task_id))? {
            let received: bool = conn
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM received_file WHERE attachment_id = ?1)")?
                .query_row([&attachment.id], |row| row.get(0))?;
            let state: Option<i64> = conn
                .prepare_cached("SELECT state FROM share_file WHERE project_id = ?1 AND attachment_id = ?2")?
                .query_row([&project_id, &attachment.id], |row| row.get(0))
                .optional()?;
            let is_here = self
                .attachments_dir()
                .is_some_and(|dir| attachments::stored_file(dir, &attachment.storage_key).is_some());
            let opens = !(received && (can_run(&attachment.filename) || can_run(&attachment.storage_key)));
            let note = match state.filter(|_| is_shared) {
                None if is_shared && attachment.size_bytes > MAX_SHARED_FILE => {
                    "Larger than 10 MB, so it isn't shared. Only on this computer."
                }
                None if is_shared && is_here => "Waits to be sent.",
                Some(TO_SEND) if is_here => "Waits to be sent.",
                Some(HOME) => "Not shared. Attach it again to share it.",
                Some(WRONG) if received => "It arrived damaged. Ask for it to be attached again.",
                Some(WRONG) => "It changed before it was sent. Attach it again.",
                Some(THERE | HERE) if !is_here => "On its way.",
                _ if !opens && is_here => "It can run as a program, so Mugen only shows it in its folder.",
                _ => "",
            };
            notes.push(AttachmentNote { id: attachment.id, note: note.into(), opens });
        }
        Ok(notes)
    }
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
