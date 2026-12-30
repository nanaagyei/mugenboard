//! What became of each start of an agent. The row says what was written down; the state people see is
//! worked out when it's read, from that, the task's claim, and whether the program still runs, so a
//! crash or a restart of the computer shows even though nothing could write it down.
//!
//! The wrapper around the agent (`launch.rs`) holds a lock on a file as long as the agent runs. The
//! system lets go of it however the wrapper ends, so unlike a process id it can't be mistaken for
//! another program later.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use super::checks::{self, AgentCheckSummary};
use crate::db;
use crate::error::CoreError;
use crate::model::{AgentSession, TaskItem, TaskStatus};
use crate::store::ProjectStore;

/// A terminal that hasn't started the agent after this long won't, in milliseconds.
const GRACE: i64 = 30_000;
/// The last note shown on a card is cut here.
const MAX_NOTE: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunState {
    /// Opening, or open and not at the task yet.
    Starting,
    Working,
    /// It asked something.
    Waiting,
    /// It says it's finished; nobody has looked yet.
    Review,
    Done,
    /// The person stopped it, or it handed the task back unfinished.
    Stopped,
    /// It never got to work.
    Failed,
    /// It was at work and its program is gone.
    Lost,
}

/// One start of an agent, with its resumes. The claim key stays out of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentRun {
    pub id: String,
    pub task_id: String,
    pub agent: String,
    pub state: AgentRunState,
    pub branch: String,
    pub folder: String,
    pub started_at: i64,
    /// When it ended, as far as that is known.
    pub ended_at: Option<i64>,
    /// What the agent said it did, or what went wrong.
    pub summary: String,
    /// The end of the last note it wrote on the task.
    pub note: String,
    /// Its program is running.
    pub is_running: bool,
    /// It waits for the person: an answer, a look, or a decision to go on. Only a task's newest run.
    pub needs_you: bool,
    /// It can go on where it stopped.
    pub can_resume: bool,
    /// How the project's checks went, once it says it's finished.
    pub checks: AgentCheckSummary,
    /// How long its program was open, the time it waited for the person included, in words. Empty while
    /// it is open, and for a run from before this was counted.
    pub usage: String,
}

/// A run as written down.
#[derive(Debug, Clone, Default)]
pub(super) struct Kept {
    pub id: String,
    pub task_id: String,
    pub agent: String,
    pub session: String,
    pub claim: String,
    pub branch: String,
    pub folder: String,
    /// The commit its branch began at, which its files are compared with.
    pub base: String,
    /// When the terminal was last asked to open it.
    pub asked_at: i64,
    pub started_at: i64,
    pub opened_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub exit_code: Option<i32>,
    /// `review` or `stopped`, once somebody said so; `asked` while it goes on and hasn't claimed again.
    pub said: String,
    pub summary: String,
}

const COLUMNS: &str = "id, task_id, agent, session, claim, branch, folder, base, asked_at, started_at, opened_at, \
                       ended_at, exit_code, said, summary";

fn kept(row: &Row) -> rusqlite::Result<Kept> {
    Ok(Kept {
        id: row.get(0)?,
        task_id: row.get(1)?,
        agent: row.get(2)?,
        session: row.get(3)?,
        claim: row.get(4)?,
        branch: row.get(5)?,
        folder: row.get(6)?,
        base: row.get(7)?,
        asked_at: row.get(8)?,
        started_at: row.get(9)?,
        opened_at: row.get(10)?,
        ended_at: row.get(11)?,
        exit_code: row.get(12)?,
        said: row.get(13)?,
        summary: row.get(14)?,
    })
}

pub(super) fn add(store: &ProjectStore, run: &Kept) -> Result<(), CoreError> {
    let now = db::now_millis();
    store.connection().execute(
        "INSERT INTO agent_run (id, task_id, agent, session, branch, folder, base, asked_at, started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![run.id, run.task_id, run.agent, run.session, run.branch, run.folder, run.base, now],
    )?;
    Ok(())
}

pub(super) fn get(store: &ProjectStore, id: &str) -> Result<Kept, CoreError> {
    let connection = store.connection();
    let sql = format!("SELECT {COLUMNS} FROM agent_run WHERE id = ?1");
    let found = connection.query_row(&sql, [id], kept).optional()?;
    found.ok_or_else(|| CoreError::NotFound { id: id.into() })
}

pub(super) fn remove(store: &ProjectStore, id: &str) -> Result<(), CoreError> {
    store.connection().execute("DELETE FROM agent_run WHERE id = ?1", [id])?;
    Ok(())
}

/// About to go on: it counts as not ended again. Its next claim, or the one it still has, makes it
/// Working.
pub(super) fn asked_again(store: &ProjectStore, id: &str) -> Result<(), CoreError> {
    store.connection().execute(
        "UPDATE agent_run SET asked_at = ?2, opened_at = NULL, ended_at = NULL, exit_code = NULL, said = 'asked',
             summary = ''
         WHERE id = ?1",
        params![id, db::now_millis()],
    )?;
    Ok(())
}

/// Puts a run back as it was before `asked_again`, when no terminal opened.
pub(super) fn put_back(store: &ProjectStore, run: &Kept) -> Result<(), CoreError> {
    store.connection().execute(
        "UPDATE agent_run SET asked_at = ?2, opened_at = ?3, ended_at = ?4, exit_code = ?5, said = ?6, summary = ?7
         WHERE id = ?1",
        params![run.id, run.asked_at, run.opened_at, run.ended_at, run.exit_code, run.said, run.summary],
    )?;
    Ok(())
}

pub(super) fn opened(store: &ProjectStore, id: &str) -> Result<(), CoreError> {
    let now = db::now_millis();
    store.connection().execute("UPDATE agent_run SET opened_at = ?2 WHERE id = ?1", params![id, now])?;
    crate::usage::run_opened(store, id, now)
}

/// The program ended. `problem` is kept unless the agent said something itself.
pub(super) fn ended(store: &ProjectStore, id: &str, code: Option<i32>, problem: &str) -> Result<(), CoreError> {
    store.connection().execute(
        "UPDATE agent_run SET ended_at = ?2, exit_code = ?3,
             summary = CASE WHEN summary = '' THEN ?4 ELSE summary END
         WHERE id = ?1",
        params![id, db::now_millis(), code, problem],
    )?;
    crate::usage::run_seen(store, id, db::now_millis())
}

pub(super) fn stopped(store: &ProjectStore, id: &str) -> Result<(), CoreError> {
    store.connection().execute("UPDATE agent_run SET said = 'stopped' WHERE id = ?1", [id])?;
    Ok(())
}

/// Stopped before it was at work, or since.
pub(super) fn was_stopped(store: &ProjectStore, id: &str) -> Result<bool, CoreError> {
    let said: Option<String> =
        store.connection().query_row("SELECT said FROM agent_run WHERE id = ?1", [id], |row| row.get(0)).optional()?;
    Ok(said.as_deref() == Some("stopped"))
}

/// The agent claimed its task: the newest run of that agent on it is the one at work. Called inside
/// the claim's transaction.
pub(crate) fn claimed(connection: &Connection, task: &TaskItem) -> Result<(), CoreError> {
    connection.execute(
        "UPDATE agent_run SET claim = ?3, said = ''
         WHERE id = (SELECT id FROM agent_run WHERE task_id = ?1 AND agent = ?2 AND ended_at IS NULL
                     ORDER BY started_at DESC, rowid DESC LIMIT 1)",
        [&task.id, &task.agent, &task.agent_claim],
    )?;
    Ok(())
}

/// The agent says it's finished. Its claim was checked and released already.
pub(super) fn finished(store: &ProjectStore, task_id: &str, claim: &str, summary: &str) -> Result<bool, CoreError> {
    let connection = store.connection();
    let changed = connection.execute(
        "UPDATE agent_run SET said = 'review', summary = ?3 WHERE task_id = ?1 AND claim = ?2 AND claim <> ''",
        [task_id, claim, summary.trim()],
    )?;
    // What the checks said was about its work before.
    connection.execute(
        "DELETE FROM agent_check WHERE run_id IN (SELECT id FROM agent_run WHERE task_id = ?1 AND claim = ?2)",
        [task_id, claim],
    )?;
    Ok(changed > 0)
}

/// Runs of one task, newest first; or of every task, with those that wait for the person on top.
pub(super) fn list(store: &ProjectStore, task_id: Option<&str>) -> Result<Vec<AgentRun>, CoreError> {
    let connection = store.connection();
    let sql = format!(
        "SELECT {COLUMNS} FROM agent_run WHERE ?1 IS NULL OR task_id = ?1 ORDER BY started_at DESC, rowid DESC"
    );
    let rows = connection.prepare_cached(&sql)?.query_map([task_id], kept)?.collect::<Result<Vec<_>, _>>()?;
    let folder = locks(&connection);
    let now = db::now_millis();
    let mut seen = std::collections::HashMap::new();
    let mut runs = Vec::with_capacity(rows.len());
    for run in rows {
        let is_newest = !seen.contains_key(&run.task_id);
        if is_newest {
            seen.insert(run.task_id.clone(), db::task(&connection, &run.task_id)?);
        }
        let task = &seen[&run.task_id];
        // One that was seen to end needs no look at its file.
        let is_running = run.ended_at.is_none() && folder.as_deref().is_some_and(|folder| is_locked(folder, &run.id));
        let state = state(&run, task, is_newest, is_running, now);
        let note = if is_newest { last_note(&connection, &run)? } else { String::new() };
        use AgentRunState::{Done, Failed, Lost, Review, Starting, Waiting};
        let checks = match state {
            Review => {
                checks::summary(&connection, &run.id, &task.project_id, || checks::is_busy(folder.as_deref(), &run.id))?
            }
            _ => AgentCheckSummary::None,
        };
        let usage = if is_running { String::new() } else { crate::usage::run_words(&connection, &run.id)? };
        let is_over = !is_running && !matches!(state, Starting | Done);
        runs.push(AgentRun {
            needs_you: is_newest && matches!(state, Waiting | Review | Failed | Lost),
            can_resume: is_newest && is_over && run.opened_at.is_some() && !run.claim.is_empty(),
            summary: match state {
                Failed if run.summary.is_empty() => "The terminal didn't start it.".into(),
                Lost if run.summary.is_empty() => "Its program ended without a word.".into(),
                _ => run.summary,
            },
            id: run.id,
            task_id: run.task_id,
            agent: run.agent,
            branch: run.branch,
            folder: run.folder,
            started_at: run.started_at,
            ended_at: run.ended_at,
            state,
            note,
            is_running,
            checks,
            usage,
        });
    }
    if task_id.is_none() {
        runs.sort_by_key(|run| !run.needs_you);
    }
    Ok(runs)
}

fn state(run: &Kept, task: &TaskItem, is_newest: bool, is_running: bool, now: i64) -> AgentRunState {
    use AgentRunState::*;
    let was_claimed = !run.claim.is_empty();
    let holds = was_claimed && task.agent_session.holds() && task.agent_claim == run.claim;
    match run.said.as_str() {
        // An older one was followed by another start, so it had its look.
        "review" if task.status == TaskStatus::Done || !is_newest => return Done,
        "review" => return Review,
        "stopped" => return Stopped,
        "asked" if !holds && (is_running || run.opened_at.is_none() && now - run.asked_at < GRACE) => return Starting,
        _ => {}
    }
    if holds && task.agent_session == AgentSession::Blocked {
        return Waiting;
    }
    if is_running {
        return match (was_claimed, holds) {
            (_, true) => Working,
            (false, _) => Starting,
            _ if task.status == TaskStatus::Done => Done,
            _ => Stopped,
        };
    }
    if was_claimed {
        // Not holding it any more means it was handed back, taken over, or finished.
        return match run.exit_code {
            _ if !holds && task.status == TaskStatus::Done => Done,
            _ if !holds => Stopped,
            Some(0) => Stopped,
            _ => Lost,
        };
    }
    match (run.opened_at, run.ended_at, run.exit_code) {
        (_, Some(_), Some(0)) => Stopped,
        (None, None, _) if now - run.asked_at < GRACE => Starting,
        _ => Failed,
    }
}

/// The last paragraph of what this agent last wrote in the notes since it started.
fn last_note(connection: &Connection, run: &Kept) -> Result<String, CoreError> {
    let notes: Option<String> = connection
        .prepare_cached(
            "SELECT new_value FROM task_change WHERE task_id = ?1 AND field = 'notes' AND actor = ?2 AND at >= ?3
             ORDER BY seq DESC LIMIT 1",
        )?
        .query_row(params![run.task_id, run.agent, run.started_at], |row| row.get(0))
        .optional()?;
    let notes = notes.unwrap_or_default();
    let last = notes.trim().rsplit("\n\n").next().unwrap_or_default();
    let line = last.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(match line.char_indices().nth(MAX_NOTE) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    })
}

/// A file that a run changed, compared with where its branch began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentRunFile {
    pub path: String,
    pub change: AgentFileChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentFileChange {
    Added,
    Changed,
    Deleted,
}

/// Committed or not, new files included.
pub(super) fn files(run: &Kept) -> Result<Vec<AgentRunFile>, CoreError> {
    if !Path::new(&run.folder).is_dir() {
        return Err(CoreError::invalid("Its folder is gone, so there is nothing to compare."));
    }
    let git = |args: &[&str]| crate::git::succeed(&run.folder, args);
    let mut files = Vec::new();
    let changed = git(&["diff", "--name-status", "--no-renames", "--no-ext-diff", "-z", &run.base, "--"])?;
    let mut words = changed.split('\0');
    while let (Some(letter), Some(path)) = (words.next(), words.next()) {
        let change = match letter.trim() {
            "A" => AgentFileChange::Added,
            "D" => AgentFileChange::Deleted,
            _ => AgentFileChange::Changed,
        };
        files.push(AgentRunFile { path: path.into(), change });
    }
    let new = git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    for path in new.split('\0').filter(|path| !path.is_empty()) {
        files.push(AgentRunFile { path: path.into(), change: AgentFileChange::Added });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// `AgentRuns` beside the store. A store in memory has none.
fn locks(connection: &Connection) -> Option<PathBuf> {
    let store = connection.path().filter(|path| !path.is_empty() && *path != ":memory:")?;
    Some(Path::new(store).parent()?.join("AgentRuns"))
}

fn lock_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.lock"))
}

fn stop_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.stop"))
}

/// Where the brief of a run stands for an agent that can't take it as an argument.
pub(super) fn brief_file(store: &ProjectStore, id: &str) -> PathBuf {
    let folder = locks(&store.connection()).unwrap_or_else(std::env::temp_dir);
    folder.join(format!("{id}.md"))
}

/// Shared, so two windows that look at once don't take each other for the run.
pub(super) fn is_locked(folder: &Path, id: &str) -> bool {
    let Ok(file) = File::open(lock_file(folder, id)) else { return false };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

/// Held by the wrapper while the agent runs.
pub(super) struct Alive {
    _file: File,
    folder: PathBuf,
    id: String,
}

impl Alive {
    pub fn hold(store: &ProjectStore, id: &str) -> Result<Option<Alive>, CoreError> {
        let Some(folder) = locks(&store.connection()) else { return Ok(None) };
        std::fs::create_dir_all(&folder)?;
        let _ = std::fs::remove_file(stop_file(&folder, id));
        // Windows locks only a file that is open for reading or for all writing, not just appending.
        let file = File::options().read(true).write(true).create(true).truncate(false).open(lock_file(&folder, id))?;
        file.lock()?;
        Ok(Some(Alive { _file: file, folder, id: id.into() }))
    }

    /// `hold`, or nothing when someone holds it already.
    pub fn try_hold(store: &ProjectStore, id: &str) -> Result<Option<Alive>, CoreError> {
        let folder = locks(&store.connection()).ok_or_else(|| CoreError::invalid("This store has no folder."))?;
        std::fs::create_dir_all(&folder)?;
        let file = File::options().read(true).write(true).create(true).truncate(false).open(lock_file(&folder, id))?;
        match file.try_lock() {
            Ok(()) => {
                // Asked of the one before, which ended without taking it away.
                let _ = std::fs::remove_file(stop_file(&folder, id));
                Ok(Some(Alive { _file: file, folder, id: id.into() }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub fn should_stop(&self) -> bool {
        stop_file(&self.folder, &self.id).exists()
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(stop_file(&self.folder, &self.id));
        let _ = std::fs::remove_file(lock_file(&self.folder, &self.id));
    }
}

/// Asks the wrapper to end its agent. No process is looked up by its number, so nothing else can be
/// hit. False when it isn't running.
pub(super) fn ask_to_stop(store: &ProjectStore, id: &str) -> Result<bool, CoreError> {
    let Some(folder) = locks(&store.connection()) else { return Ok(false) };
    if !is_locked(&folder, id) {
        return Ok(false);
    }
    std::fs::write(stop_file(&folder, id), "")?;
    Ok(true)
}

pub(super) fn is_running(store: &ProjectStore, id: &str) -> bool {
    locks(&store.connection()).is_some_and(|folder| is_locked(&folder, id))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use AgentRunState::*;

    struct Desk {
        root: PathBuf,
        store: Arc<ProjectStore>,
        task: String,
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Desk {
        fn new() -> Desk {
            let root = std::env::temp_dir().join(format!("openboard-runs-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let store = ProjectStore::open(root.join("b.sqlite").to_string_lossy().into()).unwrap();
            let project = store.create_project("Website".into()).unwrap().id;
            let lane = store.lanes(project).unwrap()[1].id.clone();
            let task = store.create_task(lane, "Header".into(), false).unwrap().id;
            Desk { root, store, task }
        }

        fn run(&self, id: &str) -> Kept {
            let run = Kept { id: id.into(), task_id: self.task.clone(), agent: "claude".into(), ..Kept::default() };
            add(&self.store, &run).unwrap();
            run
        }

        fn claim(&self) -> String {
            self.store.claim_task(self.task.clone(), "claude".into(), None, false).unwrap().agent_claim
        }

        fn first(&self) -> AgentRun {
            list(&self.store, None).unwrap().remove(0)
        }
    }

    #[test]
    fn a_run_goes_from_starting_to_review_to_done() {
        let desk = Desk::new();
        desk.run("a");
        assert_eq!(desk.first().state, Starting);
        let alive = Alive::hold(&desk.store, "a").unwrap().unwrap();
        opened(&desk.store, "a").unwrap();
        assert_eq!((desk.first().state, desk.first().is_running), (Starting, true));
        let key = desk.claim();
        assert_eq!(desk.first().state, Working);
        let blocked = |session| {
            desk.store.set_agent_session(desk.task.clone(), session, None, None).unwrap();
        };
        blocked(AgentSession::Blocked);
        assert_eq!((desk.first().state, desk.first().needs_you), (Waiting, true));
        blocked(AgentSession::Working);
        desk.store.release_task(desk.task.clone(), Some("claude".into()), Some(key.clone())).unwrap();
        assert_eq!(desk.first().state, Stopped, "handed back without a word");
        assert!(finished(&desk.store, &desk.task, &key, " Header fits. ").unwrap());
        drop(alive);
        ended(&desk.store, "a", Some(0), "").unwrap();
        let run = desk.first();
        assert_eq!((run.state, run.summary.as_str(), run.can_resume), (Review, "Header fits.", true));
        desk.store.set_task_status(desk.task.clone(), TaskStatus::Done).unwrap();
        assert_eq!((desk.first().state, desk.first().needs_you), (Done, false));
    }

    #[test]
    fn after_an_hour_away_each_run_says_what_became_of_it() {
        let desk = Desk::new();
        desk.run("crashed");
        drop(Alive::hold(&desk.store, "crashed").unwrap());
        opened(&desk.store, "crashed").unwrap();
        let key = desk.claim();
        // Nothing was written down when the terminal went away.
        let run = desk.first();
        assert_eq!((run.state, run.is_running, run.can_resume, run.needs_you), (Lost, false, true, true));
        ended(&desk.store, "crashed", Some(3), "Claude Code ended with exit code 3.").unwrap();
        assert_eq!(desk.first().summary, "Claude Code ended with exit code 3.");
        // One that asked still waits, with its program gone too.
        desk.store.set_agent_session(desk.task.clone(), AgentSession::Blocked, None, None).unwrap();
        assert_eq!((desk.first().state, desk.first().can_resume), (Waiting, true));
        desk.store.set_agent_session(desk.task.clone(), AgentSession::Working, None, None).unwrap();
        asked_again(&desk.store, "crashed").unwrap();
        let _alive = Alive::hold(&desk.store, "crashed").unwrap();
        assert_eq!(desk.first().state, Working);
        desk.store.release_task(desk.task.clone(), Some("claude".into()), Some(key)).unwrap();
        // The next start takes its place.
        desk.run("next");
        let runs = list(&desk.store, Some(&desk.task)).unwrap();
        assert_eq!(runs.iter().map(|run| run.id.as_str()).collect::<Vec<_>>(), ["next", "crashed"]);
        assert!(!runs[1].needs_you && !runs[1].can_resume);
    }

    #[test]
    fn asked_for_changes_it_starts_again_until_it_claims() {
        let desk = Desk::new();
        desk.run("a");
        let _alive = Alive::hold(&desk.store, "a").unwrap();
        opened(&desk.store, "a").unwrap();
        let key = desk.claim();
        desk.store.release_task(desk.task.clone(), Some("claude".into()), Some(key.clone())).unwrap();
        finished(&desk.store, &desk.task, &key, "Done").unwrap();
        asked_again(&desk.store, "a").unwrap();
        assert_eq!((desk.first().state, desk.first().summary.as_str()), (Starting, ""));
        desk.claim();
        assert_eq!(desk.first().state, Working);
    }

    #[test]
    fn a_terminal_that_never_opened_is_a_failure_after_a_while() {
        let desk = Desk::new();
        let run = Kept { asked_at: 1_000, ..desk.run("a") };
        let task = desk.store.task(desk.task.clone()).unwrap().unwrap();
        assert_eq!(state(&run, &task, true, false, 1_000 + GRACE - 1), Starting);
        assert_eq!(state(&run, &task, true, false, 1_000 + GRACE), Failed);
        let quit = Kept { opened_at: Some(2_000), ended_at: Some(3_000), exit_code: Some(0), ..run };
        assert_eq!(state(&quit, &task, true, false, 9_000), Stopped);
    }

    #[test]
    fn stopping_reaches_only_a_run_that_is_there() {
        let desk = Desk::new();
        desk.run("a");
        assert!(!ask_to_stop(&desk.store, "a").unwrap());
        let alive = Alive::hold(&desk.store, "a").unwrap().unwrap();
        assert!(!alive.should_stop());
        assert!(ask_to_stop(&desk.store, "a").unwrap());
        assert!(alive.should_stop());
        drop(alive);
        assert!(!is_locked(&desk.root.join("AgentRuns"), "a"));
        assert_eq!(std::fs::read_dir(desk.root.join("AgentRuns")).unwrap().count(), 0);
    }

    #[test]
    fn the_last_note_is_the_agents_own_and_runs_stay_here() {
        let desk = Desk::new();
        desk.run("secret-run");
        let write = |actor: &str, notes: &str| {
            desk.store.set_actor(actor.to_string());
            let task = desk.store.task(desk.task.clone()).unwrap().unwrap();
            desk.store.update_task(TaskItem { notes: notes.into(), ..task }).unwrap();
        };
        write("ama", "From Ama");
        assert_eq!(desk.first().note, "");
        write("claude", "From Ama\n\nWhich font\nshould I use?");
        assert_eq!(desk.first().note, "Which font should I use?");
        assert!(!desk.store.export_json().unwrap().contains("secret-run"));
        desk.store.delete_task(desk.task.clone()).unwrap();
        assert!(list(&desk.store, None).unwrap().is_empty());
    }

    #[test]
    fn files_are_what_changed_since_the_branch_began() {
        let folder = crate::git::test_repository().0;
        let site = PathBuf::from(&folder);
        let base = crate::git::succeed(&folder, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(site.join("new file.txt"), "x").unwrap();
        let run = Kept { folder, base, ..Kept::default() };
        let found = files(&run).unwrap();
        assert_eq!(found, [AgentRunFile { path: "new file.txt".into(), change: AgentFileChange::Added }]);
        std::fs::remove_dir_all(&site).unwrap();
        assert!(files(&run).unwrap_err().to_string().contains("folder is gone"));
    }
}
