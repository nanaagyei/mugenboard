//! Sharing one project with other people, and nothing else.
//!
//! `scope` is the boundary: what may leave this device for a shared project, and what may come in
//! for it. Keys, invitations, and the ways a project travels are built on top and see only what
//! `scope` hands them. Everything here stays on this device.

mod scope;

pub use scope::Batch;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::apply::Summary;
use crate::db;
use crate::error::CoreError;
use crate::feed;
use crate::store::ProjectStore;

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
    for table in ["share_project", "share_row", "share_waiting"] {
        conn.execute(&format!("DELETE FROM {table} WHERE project_id = ?1"), [project_id])?;
    }
    Ok(())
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

impl ProjectStore {
    /// Starts sharing a project of this device. Returns the starting copy for the people who join.
    pub fn share_start(&self, project_id: &str) -> Result<Vec<Value>, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            db::project(&conn, project_id)?;
            begin(&conn, project_id, true)?;
            let copy = scope::starting_copy(&conn, project_id)?;
            scope::sent(&conn, project_id, &copy)?;
            Ok(copy.lines)
        })
    }

    /// Gets ready for a project someone else shares: its starting copy comes with `share_receive`.
    pub fn share_join(&self, project_id: &str) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            if db::project_exists(&conn, project_id)? {
                return Err(CoreError::invalid("This project is on this device already."));
            }
            begin(&conn, project_id, false)
        })
    }

    /// Stops sharing here. The project stays, as this device's own.
    pub fn share_stop(&self, project_id: &str) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || forget(&conn, project_id))
    }

    /// The project as it is now, for someone who joins later.
    pub fn share_copy(&self, project_id: &str) -> Result<Vec<Value>, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || {
            shared(&conn, project_id)?;
            Ok(scope::starting_copy(&conn, project_id)?.lines)
        })
    }

    /// What was changed here and hasn't gone out, looking at up to `limit` changes. Nothing is
    /// remembered until `share_sent`, so a batch that didn't arrive is simply asked for again.
    pub fn share_outgoing(&self, project_id: &str, limit: u32) -> Result<Batch, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || scope::going_out(&conn, project_id, limit))
    }

    /// The batch is stored where the others will find it.
    pub fn share_sent(&self, project_id: &str, batch: &Batch) -> Result<(), CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || scope::sent(&conn, project_id, batch))
    }

    /// Takes in what `from`, a device whose signature was checked, sent for the project.
    pub fn share_receive(&self, project_id: &str, from: &str, lines: &[Value]) -> Result<Summary, CoreError> {
        let conn = self.connection();
        db::in_write(&conn, || scope::coming_in(&conn, project_id, from, lines))
    }
}
