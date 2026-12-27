//! Two people changed the same thing while neither saw the other. The newest edit counts and History
//! keeps the other; this remembers that it happened, until the person here has looked at both.
//!
//! Only edits of this computer are remembered: when one of them won over somebody's, and when one of
//! them lost before it was sent. What others do to each other is for them to sort out.

use rusqlite::{Connection, OptionalExtension, params};

use super::circle::Circle;
use crate::apply::{self, Line};
use crate::db;
use crate::error::CoreError;
use crate::feed;
use crate::model::TaskChange;
use crate::store::ProjectStore;

/// Fields people change by themselves. The rest follows from these.
const FIELDS: [&str; 9] =
    ["title", "notes", "lane_id", "priority", "due_date", "kind", "module_id", "label_ids", "member_id"];

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- An edit that lost, until someone has looked. `change` is its History entry, `through` the
         -- newest entry of the task then: a later one for the field means it was sorted out.
         CREATE TABLE share_clash (
            task_id TEXT NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            field   TEXT NOT NULL,
            change  INTEGER NOT NULL,
            through INTEGER NOT NULL,
            mine    INTEGER NOT NULL,
            PRIMARY KEY (task_id, field)
         );
         -- What an invitation said it was for, to show while its answer is awaited.
         CREATE TABLE share_asked (
            number  TEXT PRIMARY KEY,
            project TEXT NOT NULL,
            inviter TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Something two people changed at the same time, with both values as History shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    /// As in History: `title`, `status`, `due date`.
    pub field: String,
    pub mine: String,
    pub theirs: String,
    /// Who the other one is.
    pub who: String,
    /// Mine is on the board. Otherwise theirs is.
    pub mine_counts: bool,
}

/// What stood here before a line is taken in.
pub(super) struct Before {
    /// This computer's edit wasn't sent yet, so whoever made the line can't have seen it.
    unsent: bool,
}

/// Looks before `line` is applied. `None` when it can't clash with an edit made here.
pub(super) fn before(conn: &Connection, circle: &Circle, line: &Line, sent: i64) -> Result<Option<Before>, CoreError> {
    if line.op != "set" || !["task", "assignee"].contains(&line.entity.as_str()) || !FIELDS.contains(&&*line.field) {
        return Ok(None);
    }
    if apply::row_map(conn, &line.entity, &line.entity_id)?.get(&line.field) == Some(&line.new) {
        return Ok(None);
    }
    let device = db::device_id(conn)?;
    let clock = feed::current_clock(conn, &line.entity, &line.entity_id, &line.field)?;
    let by = clock.rsplit_once('-').map(|(_, by)| by).unwrap_or_default();
    if by != device && by != circle.me {
        return Ok(None);
    }
    let edit: Option<i64> = conn
        .prepare_cached(
            "SELECT MAX(seq) FROM change_feed WHERE entity = ?1 AND entity_id = ?2 AND op = 'set' AND field = ?3
             AND origin = '' AND device = ?4",
        )?
        .query_row(params![line.entity, line.entity_id, line.field, device], |row| row.get(0))?;
    Ok(Some(Before { unsent: edit.is_some_and(|seq| seq > sent) }))
}

/// Remembers the clash after `line` was applied, or lost (`lost`).
pub(super) fn after(conn: &Connection, line: &Line, before: &Before, lost: bool) -> Result<(), CoreError> {
    let entry: Option<(i64, String)> = conn
        .prepare_cached(
            "SELECT seq, field FROM task_change WHERE task_id = ?1 AND origin = ?2 ORDER BY seq DESC LIMIT 1",
        )?
        .query_row([&line.entity_id, &line.id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let Some((entry, field)) = entry else { return Ok(()) };
    let change = if lost {
        Some(entry)
    } else if before.unsent {
        conn.prepare_cached(
            "SELECT MAX(seq) FROM task_change WHERE task_id = ?1 AND field = ?2 AND outcome = '' AND seq < ?3",
        )?
        .query_row(params![line.entity_id, field, entry], |row| row.get(0))?
    } else {
        None
    };
    let Some(change) = change else { return Ok(()) };
    conn.prepare_cached(
        "INSERT OR REPLACE INTO share_clash (task_id, field, change, through, mine) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![line.entity_id, field, change, entry, lost])?;
    Ok(())
}

pub(super) fn forget(conn: &Connection, project_id: &str) -> Result<(), CoreError> {
    let sql = "DELETE FROM share_clash WHERE task_id IN (SELECT id FROM task WHERE project_id = ?1)";
    conn.execute(sql, [project_id])?;
    Ok(())
}

/// Whose computer a History entry is from, whatever program they used there.
fn person(conn: &Connection, change: i64) -> String {
    let sql = "SELECT m.name FROM change_member c JOIN member m ON m.id = c.member_id
               WHERE c.kind = 'task' AND c.seq = ?1 AND m.name != ''";
    conn.query_row(sql, [change], |row| row.get(0)).unwrap_or_else(|_| "Someone else".into())
}

/// The clashes that are still open, with the History entry of the edit that lost.
fn open(conn: &Connection, task_id: &str) -> Result<Vec<(Clash, i64)>, CoreError> {
    let rows: Vec<(String, i64, i64, bool)> = conn
        .prepare_cached(
            "SELECT field, change, through, mine FROM share_clash c WHERE task_id = ?1 AND NOT EXISTS
                 (SELECT 1 FROM task_change t WHERE t.task_id = c.task_id AND t.field = c.field AND t.seq > c.through
                  AND t.outcome IN ('', 'applied'))
             ORDER BY through",
        )?
        .query_map([task_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let history = db::task_changes(conn, Some(task_id))?;
    let entry = |seq: i64| -> Option<&TaskChange> { history.iter().find(|entry| entry.seq == seq) };
    Ok(rows
        .into_iter()
        .filter_map(|(field, change, through, mine_counts)| {
            let (lost, other) = (entry(change)?, entry(through)?);
            let (mine, theirs) = match mine_counts {
                // An entry of a change that lost has what was here as its old value.
                true => (lost.old_value.clone(), lost.new_value.clone()),
                false => (lost.new_value.clone(), other.new_value.clone()),
            };
            Some((Clash { field, mine, theirs, who: person(conn, through), mine_counts }, change))
        })
        .collect())
}

impl ProjectStore {
    /// What someone else changed on this task at the same time as this computer, oldest first.
    pub fn share_clashes(&self, task_id: &str) -> Result<Vec<Clash>, CoreError> {
        Ok(open(&self.connection(), task_id)?.into_iter().map(|(clash, _)| clash).collect())
    }

    /// The person looked at both. `swap` puts the one that lost on the board, as a new edit.
    pub fn share_settle(&self, task_id: &str, field: &str, swap: bool) -> Result<(), CoreError> {
        let found = open(&self.connection(), task_id)?.into_iter().find(|(clash, _)| clash.field == field);
        if let Some((_, change)) = found.filter(|_| swap) {
            self.restore_change(format!("t{change}"))?;
        }
        let sql = "DELETE FROM share_clash WHERE task_id = ?1 AND field = ?2";
        self.connection().execute(sql, [task_id, field])?;
        Ok(())
    }
}
