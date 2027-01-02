//! Who has an issue on GitHub, and what a project does with its repository. GitHub allows several
//! assignees and a task has one, so GitHub's are kept beside it as the names they have there. All of
//! this is for this computer only: never in the change feed or an export.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use super::import::CONNECTOR;
use crate::error::CoreError;
use crate::store::ProjectStore;

/// Existing links stay as they were: they send everything and add nothing by themselves. They are read
/// again from the start, since who has an issue wasn't kept before.
pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "ALTER TABLE project_github ADD COLUMN adds_new INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE project_github ADD COLUMN sends_all INTEGER NOT NULL DEFAULT 1;
         UPDATE project_github SET read_until = '', etag = '';
         CREATE TABLE github_assignee (
            task_id TEXT NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            login   TEXT NOT NULL COLLATE NOCASE,
            is_me   INTEGER NOT NULL,
            PRIMARY KEY (task_id, login)
         ) WITHOUT ROWID;
         -- Issues whose task was deleted or untied. They don't come back by themselves. Triggers, because
         -- a link also goes with its task, with an import, and with a change from another computer.
         CREATE TABLE github_skipped (outside_id TEXT PRIMARY KEY COLLATE NOCASE) WITHOUT ROWID;
         CREATE TRIGGER github_link_gone AFTER DELETE ON outside_link WHEN OLD.connector = 'github' BEGIN
            INSERT OR IGNORE INTO github_skipped (outside_id) VALUES (OLD.outside_id);
            DELETE FROM github_assignee WHERE task_id = OLD.task_id;
         END;
         CREATE TRIGGER github_link_made AFTER INSERT ON outside_link WHEN NEW.connector = 'github' BEGIN
            DELETE FROM github_skipped WHERE outside_id = NEW.outside_id;
         END;",
    )?;
    Ok(())
}

/// What a linked project does with its repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    /// Open issues become tasks by themselves.
    pub adds_new: bool,
    /// Title and notes go to GitHub too, and not only status, labels, and who has it.
    pub sends_all: bool,
}

pub fn choices(store: &ProjectStore, project_id: &str) -> Result<Choices, CoreError> {
    store
        .connection()
        .query_row("SELECT adds_new, sends_all FROM project_github WHERE project_id = ?1", [project_id], |row| {
            Ok(Choices { adds_new: row.get(0)?, sends_all: row.get(1)? })
        })
        .optional()?
        .ok_or_else(|| CoreError::invalid("This project isn't linked to a repository."))
}

pub fn set_adds_new(store: &ProjectStore, project_id: &str, on: bool) -> Result<(), CoreError> {
    choices(store, project_id)?;
    store
        .connection()
        .execute("UPDATE project_github SET adds_new = ?2 WHERE project_id = ?1", params![project_id, on])?;
    // The next sync looks at every open issue.
    if on { super::sync::start_over(&store.connection(), project_id) } else { Ok(()) }
}

pub fn set_sends_all(store: &ProjectStore, project_id: &str, on: bool) -> Result<(), CoreError> {
    choices(store, project_id)?;
    store
        .connection()
        .execute("UPDATE project_github SET sends_all = ?2 WHERE project_id = ?1", params![project_id, on])?;
    Ok(())
}

/// A repository that's linked anew starts afresh: what was deleted in an earlier project may come.
pub(crate) fn forget_skipped(conn: &Connection, repository: &str) -> Result<(), CoreError> {
    conn.execute(
        "DELETE FROM github_skipped WHERE substr(outside_id, 1, length(?1) + 1) = ?1 || '#' COLLATE NOCASE",
        [repository],
    )?;
    Ok(())
}

pub(super) fn skipped(store: &ProjectStore) -> Result<HashSet<String>, CoreError> {
    let connection = store.connection();
    let mut statement = connection.prepare("SELECT outside_id FROM github_skipped")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.map(|id| id.map(|id| id.to_lowercase())).collect::<Result<_, _>>()?)
}

/// Someone who has an issue on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub login: String,
    /// The signed-in account.
    pub is_me: bool,
}

/// Keeps who has a task's issue, when it's news: the apps reload on every write.
pub(super) fn keep(store: &ProjectStore, task_id: &str, logins: &[String], me: &str) -> Result<(), CoreError> {
    let connection = store.connection();
    let wanted: Vec<Holder> = logins
        .iter()
        .map(|login| Holder { login: login.clone(), is_me: !me.is_empty() && login.eq_ignore_ascii_case(me) })
        .collect();
    let known = of_task(&connection, task_id)?;
    if known.len() == wanted.len() && wanted.iter().all(|holder| known.contains(holder)) {
        return Ok(());
    }
    connection.execute("DELETE FROM github_assignee WHERE task_id = ?1", [task_id])?;
    for holder in wanted {
        connection.execute(
            "INSERT OR IGNORE INTO github_assignee (task_id, login, is_me) VALUES (?1, ?2, ?3)",
            params![task_id, holder.login, holder.is_me],
        )?;
    }
    Ok(())
}

pub(super) fn of_task(conn: &Connection, task_id: &str) -> Result<Vec<Holder>, CoreError> {
    let mut statement =
        conn.prepare_cached("SELECT login, is_me FROM github_assignee WHERE task_id = ?1 ORDER BY is_me, login")?;
    let rows = statement.query_map([task_id], |row| Ok(Holder { login: row.get(0)?, is_me: row.get(1)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Everyone who has an issue on GitHub, by task.
pub(crate) fn holders(conn: &Connection) -> Result<HashMap<String, Vec<Holder>>, CoreError> {
    let mut statement =
        conn.prepare_cached("SELECT task_id, login, is_me FROM github_assignee ORDER BY is_me, login")?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, Holder { login: row.get(1)?, is_me: row.get(2)? })))?;
    let mut found: HashMap<String, Vec<Holder>> = HashMap::new();
    for row in rows {
        let (task, holder) = row?;
        found.entry(task).or_default().push(holder);
    }
    Ok(found)
}

/// `holders`, for an app.
pub fn on_github(store: &ProjectStore) -> Result<HashMap<String, Vec<Holder>>, CoreError> {
    holders(&store.connection())
}

/// Assigns the task to the person here. When others have its issue it does nothing and returns them,
/// unless the person wants to `join` them. The sync tells GitHub, after reading the issue again.
pub fn assign_me(store: &ProjectStore, task_id: &str, join: bool) -> Result<Vec<String>, CoreError> {
    let holders = of_task(&store.connection(), task_id)?;
    if !join && !holders.is_empty() && !holders.iter().any(|holder| holder.is_me) {
        return Ok(holders.into_iter().map(|holder| holder.login).collect());
    }
    store.assign_to_me(task_id.to_string())?;
    if let Some(link) = store.outside_links(Some(task_id.to_string()), Some(CONNECTOR.into()))?.into_iter().next() {
        let agreed = super::sync::asking_again(&link, join);
        store.set_outside_state(task_id.to_string(), CONNECTOR.into(), agreed)?;
    }
    Ok(Vec::new())
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
