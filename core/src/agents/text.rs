//! The task's text as an agent got it, and what others changed in it since. An edit is never handed to
//! an agent at work: the person sees it in the review, and sends it on or doesn't. What the agent
//! wrote itself is left out, or every task with a note of it would look changed.

use rusqlite::{Connection, OptionalExtension, params};

use super::review::{AgentDiffKind, AgentDiffLine};
use super::runs::Kept;
use crate::db;
use crate::error::CoreError;
use crate::model::{TaskChange, TaskItem};
use crate::store::ProjectStore;

pub(crate) fn create_table(connection: &Connection) -> Result<(), CoreError> {
    // `shown`: the changes the person has seen in the review.
    connection.execute_batch(
        "CREATE TABLE agent_run_text (
            run_id TEXT PRIMARY KEY REFERENCES agent_run(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            notes TEXT NOT NULL,
            seq INTEGER NOT NULL,
            at INTEGER NOT NULL,
            shown TEXT NOT NULL DEFAULT ''
         );",
    )?;
    Ok(())
}

/// A task's text, and the newest entry of History that is in it.
pub(super) struct Text {
    title: String,
    notes: String,
    seq: i64,
    at: i64,
}

pub(super) fn now(store: &ProjectStore, task_id: &str) -> Result<Text, CoreError> {
    let connection = store.connection();
    // One statement, so no edit falls between the two.
    let sql = "SELECT title, notes, (SELECT COALESCE(MAX(seq), 0) FROM task_change) FROM task WHERE id = ?1";
    let at = db::now_millis();
    Ok(connection
        .query_row(sql, [task_id], |row| Ok(Text { title: row.get(0)?, notes: row.get(1)?, seq: row.get(2)?, at }))?)
}

/// The agent of the run knows this text now.
pub(super) fn keep(store: &ProjectStore, run_id: &str, text: &Text) -> Result<(), CoreError> {
    store.connection().execute(
        "INSERT OR REPLACE INTO agent_run_text (run_id, title, notes, seq, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![run_id, text.title, text.notes, text.seq, text.at],
    )?;
    Ok(())
}

/// The lines others added and removed since the agent got the text. Nothing for a run from before
/// this was kept.
pub(super) fn changes(store: &ProjectStore, run: &Kept) -> Result<Vec<AgentDiffLine>, CoreError> {
    let connection = store.connection();
    let sql = "SELECT title, notes, seq, at FROM agent_run_text WHERE run_id = ?1";
    let text = connection.query_row(sql, [&run.id], |row| {
        Ok(Text { title: row.get(0)?, notes: row.get(1)?, seq: row.get(2)?, at: row.get(3)? })
    });
    let Some(text) = text.optional()? else { return Ok(Vec::new()) };
    let mut entries = db::task_changes(&connection, Some(&run.task_id))?;
    entries.sort_by_key(|entry| entry.seq);
    Ok(since(text, &entries, &run.agent))
}

fn since(text: Text, entries: &[TaskChange], agent: &str) -> Vec<AgentDiffLine> {
    let (mut title, mut notes) = (text.title, text.notes);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    for entry in entries {
        // Typing goes on in the entry before, so one from before the start may have more in it now, even
        // from the same millisecond. One that has nothing more in it changes nothing below.
        let is_new = entry.seq > text.seq || entry.outcome.is_empty() && entry.at >= text.at;
        if !is_new || !matches!(entry.outcome.as_str(), "" | "applied") {
            continue;
        }
        let (old, new) = match entry.field.as_str() {
            "title" => (std::mem::replace(&mut title, entry.new_value.clone()), entry.new_value.clone()),
            "notes" => (std::mem::replace(&mut notes, entry.new_value.clone()), entry.new_value.clone()),
            _ => continue,
        };
        // Its MCP client has a name of its own: "claude-code" for claude. The same agent on someone
        // else's computer is someone else.
        let is_own = entry.actor.strip_prefix(agent).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
        if is_own && entry.outcome.is_empty() {
            continue;
        }
        let (gone, come) = (without(&old, &new), without(&new, &old));
        // What is taken back again hasn't changed.
        for line in gone {
            if !take(&mut added, &line) {
                removed.push(line);
            }
        }
        for line in come {
            if !take(&mut removed, &line) {
                added.push(line);
            }
        }
    }
    let line = |kind| move |text| AgentDiffLine { kind, number: 0, text };
    let removed = removed.into_iter().map(line(AgentDiffKind::Removed));
    removed.chain(added.into_iter().map(line(AgentDiffKind::Added))).collect()
}

/// The lines of `text` that `other` doesn't have. One that only moved isn't among them.
fn without(text: &str, other: &str) -> Vec<String> {
    let mut there: Vec<String> = other.lines().map(|line| line.trim_end().to_string()).collect();
    let lines = text.lines().map(str::trim_end).filter(|line| !line.is_empty());
    lines.filter(|line| !take(&mut there, line)).map(str::to_string).collect()
}

fn take(lines: &mut Vec<String>, line: &str) -> bool {
    let at = lines.iter().position(|one| one == line);
    at.map(|at| lines.remove(at)).is_some()
}

fn told(changes: &[AgentDiffLine]) -> String {
    let mark = |line: &AgentDiffLine| if line.kind == AgentDiffKind::Removed { '-' } else { '+' };
    changes.iter().map(|line| format!("{} {}", mark(line), line.text)).collect::<Vec<_>>().join("\n")
}

/// The person has these changes in front of them.
pub(super) fn show(store: &ProjectStore, run_id: &str, changes: &[AgentDiffLine]) -> Result<(), CoreError> {
    // Only when it's another text: each write makes the windows load again.
    store.connection().execute(
        "UPDATE agent_run_text SET shown = ?2 WHERE run_id = ?1 AND shown <> ?2",
        params![run_id, told(changes)],
    )?;
    Ok(())
}

/// Refuses while there are changes the person hasn't seen, so nobody decides on an older text.
pub(super) fn check_shown(store: &ProjectStore, run: &Kept, task: &TaskItem) -> Result<(), CoreError> {
    let told = told(&changes(store, run)?);
    if told.is_empty() {
        return Ok(());
    }
    let sql = "SELECT shown FROM agent_run_text WHERE run_id = ?1";
    let shown: String = store.connection().query_row(sql, [&run.id], |row| row.get(0))?;
    if shown == told {
        return Ok(());
    }
    Err(CoreError::invalid(format!(
        "“{}” changed while the agent worked, and you haven’t seen how. Look at the review again first.",
        task.title
    )))
}

#[cfg(test)]
mod tests {
    use super::super::runs;
    use super::*;
    use std::sync::Arc;

    struct Desk {
        store: Arc<ProjectStore>,
        run: Kept,
    }

    impl Desk {
        /// An agent has just started on a task.
        fn new() -> Desk {
            let store = ProjectStore::open(":memory:".into()).unwrap();
            let project = store.create_project("Website".into()).unwrap().id;
            let lane = store.lanes(project).unwrap()[1].id.clone();
            let task = store.create_task(lane, "Roof".into(), false).unwrap();
            let desk = Desk {
                store,
                run: Kept { id: "a".into(), task_id: task.id, agent: "claude".into(), ..Kept::default() },
            };
            desk.write("", "Red tiles\nBy May");
            runs::add(&desk.store, &desk.run).unwrap();
            keep(&desk.store, "a", &now(&desk.store, &desk.run.task_id).unwrap()).unwrap();
            desk
        }

        fn task(&self) -> TaskItem {
            self.store.task(self.run.task_id.clone()).unwrap().unwrap()
        }

        fn write(&self, actor: &str, notes: &str) {
            self.store.set_actor(actor);
            self.store.update_task(TaskItem { notes: notes.into(), ..self.task() }).unwrap();
        }

        fn told(&self) -> String {
            told(&changes(&self.store, &self.run).unwrap())
        }
    }

    #[test]
    fn what_others_wrote_is_told_apart_from_the_agents_own_notes() {
        let desk = Desk::new();
        assert_eq!(desk.told(), "");
        desk.write("claude", "Red tiles\nBy May\n\nFound the ladder");
        desk.write("claude-code", "Red tiles\nBy May\n\nFound the ladder\nAnd nails");
        assert_eq!(desk.told(), "", "all its own");
        desk.write("", "Blue tiles\nBy May\n\nFound the ladder\nAnd nails");
        assert_eq!(desk.told(), "- Red tiles\n+ Blue tiles");
        desk.write("codex", "Blue tiles\nBy May\nAdd a window\n\nFound the ladder\nAnd nails");
        assert_eq!(desk.told(), "- Red tiles\n+ Blue tiles\n+ Add a window", "another agent is someone else");
        desk.write("", "Red tiles\nBy May\n\nFound the ladder\nAnd nails");
        assert_eq!(desk.told(), "", "taken back");
        desk.store.update_task(TaskItem { title: "Flat roof".into(), ..desk.task() }).unwrap();
        assert_eq!(desk.told(), "- Roof\n+ Flat roof");
    }

    #[test]
    fn typing_that_goes_on_after_the_start_counts_from_the_start() {
        let desk = Desk::new();
        let entries = |at| {
            let mut all = db::task_changes(&desk.store.connection(), Some(&desk.run.task_id)).unwrap();
            all.retain(|entry| entry.field == "notes");
            all[0].new_value = "Red tiles\nBy May\nAnd a chimney".into();
            all[0].at = at;
            all
        };
        let text = || Text { at: 1_000, ..now(&desk.store, &desk.run.task_id).unwrap() };
        assert_eq!(told(&since(text(), &entries(1_500), "claude")), "+ And a chimney");
        assert_eq!(told(&since(text(), &entries(1_000), "claude")), "+ And a chimney", "in the same millisecond");
        assert_eq!(told(&since(text(), &entries(900), "claude")), "", "that was in it");
        // The same agent on another computer, and an edit that lost to a newer one.
        let mut other = entries(900);
        (other[0].seq, other[0].actor, other[0].outcome) = (i64::MAX, "claude".into(), "applied".into());
        assert_eq!(told(&since(text(), &other, "claude")), "+ And a chimney");
        other[0].outcome = "older".into();
        assert_eq!(told(&since(text(), &other, "claude")), "");
    }

    #[test]
    fn nothing_is_decided_on_a_text_the_person_hasnt_seen() {
        let desk = Desk::new();
        let check = || check_shown(&desk.store, &desk.run, &desk.task());
        check().unwrap();
        desk.write("", "Blue tiles\nBy May");
        assert!(check().unwrap_err().to_string().contains("changed while the agent worked"));
        show(&desk.store, "a", &changes(&desk.store, &desk.run).unwrap()).unwrap();
        check().unwrap();
        desk.write("", "Green tiles\nBy May");
        assert!(check().is_err(), "again since");
        // Sent back with what changed, it starts from here.
        keep(&desk.store, "a", &now(&desk.store, &desk.run.task_id).unwrap()).unwrap();
        check().unwrap();
        assert_eq!(desk.told(), "");
    }

    #[test]
    fn a_run_from_before_this_was_kept_has_no_changes() {
        let desk = Desk::new();
        desk.store.connection().execute("DELETE FROM agent_run_text", []).unwrap();
        desk.write("", "Blue tiles");
        assert_eq!(desk.told(), "");
        check_shown(&desk.store, &desk.run, &desk.task()).unwrap();
    }
}
