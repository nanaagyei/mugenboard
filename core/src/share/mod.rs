//! Sharing one project with other people, and nothing else.
//!
//! `scope` is the boundary: what may leave this device for a shared project, and what may come in
//! for it. Keys, invitations, and the ways a project travels are built on top and see only what
//! `scope` hands them. Everything here stays on this device.
//!
//! - `crypto` picks the encryption and is the only file that touches it.
//! - `chain` is the member list, `batch` a batch of changes on its way, `invite` how people join.
//! - `keys` keeps this computer's keys, and `circle` puts all of it together for `ProjectStore`.
//!
//! - `sync` sends and gets, over any `Route`: `git`, or `relay` with `wire` for how its requests are signed.
//! - `files` carries attachments, beside the changes that name them.
//! - `clash` remembers that two people changed the same thing, until someone has looked at both.
//! - `hub` is what a person does, `watch` syncs by itself, and `app` is what the screens call.
//!
//! `proposals/0001-sharing-keys.md` says how and why. No specialist has reviewed it yet.

pub mod app;
mod batch;
mod chain;
mod circle;
mod clash;
pub mod command;
mod crypto;
mod files;
mod git;
pub mod guide;
pub mod hub;
mod invite;
mod keys;
mod relay;
mod scope;
mod sync;
mod watch;
mod wire;

pub use circle::{Asked, Asking, Invitation, OpenInvitation, Received, SharedPerson, Sharing, Started};
pub(crate) use circle::{check_typed_in, create_tables as create_circle_tables, is_shared};
pub use clash::Clash;
pub(crate) use clash::create_tables as create_clash_tables;
pub use files::AttachmentNote;
pub(crate) use files::create_tables as create_file_tables;
pub(crate) use files::{offer as offer_file, remove as remove_file, row as file_row, set as set_file};
pub(crate) use files::{take_in as take_file, withdraw as withdraw_file};
pub(crate) use hub::create_table as create_route_table;
pub use keys::StorageKey;
pub(crate) use sync::create_table as create_sync_table;
pub use sync::{Engine, Page, Put, Report, Route, Status};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::CoreError;
use crate::feed;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- A project shared from here or joined. `place` is the last row of change_feed looked at for
         -- it. No reference to `project`: a joined one gets its row here before the project arrives,
         -- and a deleted one must not come back by itself.
         CREATE TABLE share_project (
            project_id TEXT PRIMARY KEY,
            place      INTEGER NOT NULL,
            arrived    INTEGER NOT NULL
         );
         -- What the others have. Rows of change_feed up to `seq` are in the copy they got.
         CREATE TABLE share_row (
            project_id TEXT NOT NULL,
            entity     TEXT NOT NULL,
            entity_id  TEXT NOT NULL,
            seq        INTEGER NOT NULL,
            PRIMARY KEY (project_id, entity, entity_id)
         ) WITHOUT ROWID;
         -- Like waiting_line, but tied to the project it came for, so an update of Mugen can't let a
         -- line past the boundary.
         CREATE TABLE share_waiting (
            project_id TEXT NOT NULL,
            id         TEXT NOT NULL,
            line       TEXT NOT NULL,
            PRIMARY KEY (project_id, id)
         );",
    )?;
    Ok(())
}

/// Where a shared project is in the feed, and whether it ever was on this device.
struct Shared {
    place: i64,
    arrived: bool,
}

fn shared(conn: &Connection, project_id: &str) -> Result<Shared, CoreError> {
    conn.query_row("SELECT place, arrived FROM share_project WHERE project_id = ?1", [project_id], |row| {
        Ok(Shared { place: row.get(0)?, arrived: row.get(1)? })
    })
    .optional()?
    .ok_or_else(|| CoreError::invalid("This project isn't shared."))
}

fn forget(conn: &Connection, project_id: &str) -> Result<(), CoreError> {
    for table in ["share_project", "share_row", "share_waiting", "share_file"] {
        conn.execute(&format!("DELETE FROM {table} WHERE project_id = ?1"), [project_id])?;
    }
    clash::forget(conn, project_id)
}

fn begin(conn: &Connection, project_id: &str, arrived: bool) -> Result<(), CoreError> {
    if shared(conn, project_id).is_ok() {
        return Err(CoreError::invalid("This project is shared already."));
    }
    forget(conn, project_id)?;
    conn.execute(
        "INSERT INTO share_project (project_id, place, arrived) VALUES (?1, ?2, ?3)",
        params![project_id, feed::latest(conn)?, arrived],
    )?;
    Ok(())
}
