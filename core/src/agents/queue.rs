//! The queue: tasks the person lined up for agents, worked through within the limits they set. A plain
//! state machine with its state in the database. Nothing here guesses what runs next: it's the first
//! one in the person's order that can.
//!
//! What it asks of the outside goes through `Desk`, so the rules are tested without an agent. Each step
//! is written down before it's taken. A process that takes the queue over (`take_over`) starts nothing
//! until the person says so again, since it can't know what happened in between.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::AgentHub;
use super::checks::AgentCheckSummary;
use super::runs::{AgentRun, AgentRunState};
use crate::db;
use crate::error::CoreError;
use crate::model::{LinkKind, TaskItem, TaskStatus, normalize_agent};
use crate::store::ProjectStore;

/// An agent says it's finished a moment before its last words are written. Milliseconds.
const LAST_WORDS: i64 = 10_000;
/// One that still runs this long after it was asked to end needs the person. Milliseconds.
const WONT_END: i64 = 60_000;

const GOING: &str = "queue_going";
const PAUSED: &str = "queue_paused";
const AT_ONCE: &str = "queue_at_once";
const MINUTES: &str = "queue_minutes";
const TRIES: &str = "queue_tries";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentQueueState {
    /// Its turn hasn't come.
    Waiting,
    /// Written down, and its terminal is about to open.
    Starting,
    Working,
    /// The agent is finished; its session ends and the project's checks run.
    Checking,
    /// Good as far as the checks can tell. It waits for the person's look.
    Review,
    /// It can't go on without the person. `why` says what happened.
    NeedsYou,
}

impl AgentQueueState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Checking => "checking",
            Self::Review => "review",
            Self::NeedsYou => "needs_you",
        }
    }

    fn from_str(text: &str) -> Self {
        match text {
            "waiting" => Self::Waiting,
            "starting" => Self::Starting,
            "working" => Self::Working,
            "checking" => Self::Checking,
            "review" => Self::Review,
            _ => Self::NeedsYou,
        }
    }

    /// It takes one of the places for agents at once.
    fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Working | Self::Checking)
    }
}

/// One task in the queue. It leaves when the task is done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentQueueItem {
    pub task_id: String,
    pub agent: String,
    pub state: AgentQueueState,
    /// What it waits for or what went wrong, in plain words. May be empty.
    pub why: String,
    /// What the person should know about its branch: another run changes the same file, or the branch
    /// it builds on went on. May be empty.
    pub warning: String,
    /// How often it was sent back because the checks failed.
    pub tries: i64,
    /// When it came into this state.
    pub since: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AgentQueueLimits {
    /// Agents at work at the same time.
    pub at_once: i64,
    /// How long one may take, each time it's started or sent back.
    pub minutes: i64,
    /// How often one is sent back when the checks fail.
    pub tries: i64,
}

impl AgentQueueLimits {
    const USUAL: Self = AgentQueueLimits { at_once: 2, minutes: 45, tries: 1 };
}

/// Where a new branch starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Base {
    Default,
    /// The branch of the one task this builds on.
    Branch(String),
    /// Not yet, and why.
    Wait(String),
}

/// The world outside the rules.
pub(super) trait Desk {
    fn now(&self) -> i64;
    /// The newest run of each task.
    fn runs(&self) -> Result<Vec<AgentRun>, CoreError>;
    /// Why nothing new should start on this computer now: its disk is nearly full, say.
    fn trouble(&self) -> Option<String>;
    /// `built_on` are the finished tasks that blocked this one.
    fn base(&self, task: &TaskItem, built_on: &[TaskItem]) -> Result<Base, CoreError>;
    fn start(&self, task: &TaskItem, agent: &str, base: &Base) -> Result<(), CoreError>;
    /// Sends the run back to its session with what the checks said.
    fn send_back(&self, run_id: &str) -> Result<(), CoreError>;
    /// Runs the checks without waiting for them. Asked again as long as they are due.
    fn check(&self, run_id: &str) -> Result<(), CoreError>;
    /// Ends the session of an agent that is finished.
    fn close(&self, run_id: &str) -> Result<(), CoreError>;
    /// Ends one at work and hands its task back. One that is finished stays so; its checks end.
    fn stop(&self, run: &AgentRun) -> Result<(), CoreError>;
}

/// This device only, like all about agents: never in the feed or the export. A line that came from
/// elsewhere would start a program here.
pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE agent_queue (
            task_id TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
            place INTEGER NOT NULL,
            agent TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'waiting',
            why TEXT NOT NULL DEFAULT '',
            warning TEXT NOT NULL DEFAULT '',
            run_id TEXT NOT NULL DEFAULT '',
            tries INTEGER NOT NULL DEFAULT 0,
            since INTEGER NOT NULL,
            seen TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// A row as written down.
#[derive(Debug, Clone)]
struct Line {
    item: AgentQueueItem,
    run_id: String,
    /// The task's words when the person added it.
    seen: String,
}

fn lines(connection: &Connection) -> Result<Vec<Line>, CoreError> {
    let mut statement = connection.prepare_cached(
        "SELECT task_id, agent, state, why, tries, since, run_id, seen, warning FROM agent_queue ORDER BY place, rowid",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Line {
            item: AgentQueueItem {
                task_id: row.get(0)?,
                agent: row.get(1)?,
                state: AgentQueueState::from_str(&row.get::<_, String>(2)?),
                why: row.get(3)?,
                tries: row.get(4)?,
                since: row.get(5)?,
                warning: row.get(8)?,
            },
            run_id: row.get(6)?,
            seen: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The rows, with the store let go again: a loop over `lines` would hold it, and wait for itself.
fn read(store: &ProjectStore) -> Result<Vec<Line>, CoreError> {
    lines(&store.connection())
}

pub(super) fn items(store: &ProjectStore) -> Result<Vec<AgentQueueItem>, CoreError> {
    Ok(read(store)?.into_iter().map(|line| line.item).collect())
}

/// What an agent will read of a task. Someone else may change it between the person's look and the
/// start.
fn words(task: &TaskItem) -> String {
    format!("{}\n{}", task.title, task.notes)
}

fn setting(connection: &Connection, key: &str) -> Result<Option<String>, CoreError> {
    let mut statement = connection.prepare_cached("SELECT value FROM agent_setting WHERE key = ?1")?;
    Ok(statement.query_row([key], |row| row.get(0)).optional()?)
}

pub(super) fn is_going(store: &ProjectStore) -> Result<bool, CoreError> {
    Ok(setting(&store.connection(), GOING)?.is_some())
}

/// Why it stands still, when it wasn't the person who paused it.
pub(super) fn paused_because(store: &ProjectStore) -> Result<String, CoreError> {
    Ok(setting(&store.connection(), PAUSED)?.unwrap_or_default())
}

/// Only for what the person just did.
pub(super) fn go(store: &ProjectStore) -> Result<(), CoreError> {
    let connection = store.connection();
    db::in_write(&connection, || {
        AgentHub::set_setting(&connection, PAUSED, None)?;
        AgentHub::set_setting(&connection, GOING, Some("yes"))
    })
}

/// Nothing new starts. Agents at work go on, within their time.
pub(super) fn pause(store: &ProjectStore, why: &str) -> Result<(), CoreError> {
    let connection = store.connection();
    db::in_write(&connection, || {
        AgentHub::set_setting(&connection, GOING, None)?;
        AgentHub::set_setting(&connection, PAUSED, (!why.is_empty()).then_some(why))
    })
}

pub(super) fn limits(store: &ProjectStore) -> Result<AgentQueueLimits, CoreError> {
    let connection = store.connection();
    let number = |key, usual| -> Result<i64, CoreError> {
        Ok(setting(&connection, key)?.and_then(|text| text.parse().ok()).unwrap_or(usual))
    };
    let usual = AgentQueueLimits::USUAL;
    Ok(AgentQueueLimits {
        at_once: number(AT_ONCE, usual.at_once)?,
        minutes: number(MINUTES, usual.minutes)?,
        tries: number(TRIES, usual.tries)?,
    })
}

pub(super) fn set_limits(store: &ProjectStore, limits: AgentQueueLimits) -> Result<(), CoreError> {
    let within = [
        (limits.at_once, 1, 8, "Agents at once is a number from 1 to 8."),
        (limits.minutes, 5, 720, "The time for one run is 5 to 720 minutes."),
        (limits.tries, 0, 5, "Tries after failed checks is a number from 0 to 5."),
    ];
    if let Some((.., problem)) = within.iter().find(|(value, least, most, _)| !(least..=most).contains(&value)) {
        return Err(CoreError::invalid(*problem));
    }
    let connection = store.connection();
    db::in_write(&connection, || {
        for (key, value) in [(AT_ONCE, limits.at_once), (MINUTES, limits.minutes), (TRIES, limits.tries)] {
            AgentHub::set_setting(&connection, key, Some(&value.to_string()))?;
        }
        Ok(())
    })
}

/// Puts tasks at the end in the order given, all or none. One that is there already keeps its place;
/// one that needed the person waits for its turn again. Only for what the person just did.
pub(super) fn add(store: &ProjectStore, tasks: &[(String, String)]) -> Result<(), CoreError> {
    let connection = store.connection();
    db::in_write(&connection, || {
        for (task_id, agent) in tasks {
            let task = db::task(&connection, task_id)?;
            let agent = normalize_agent(agent)?;
            if task.status == TaskStatus::Done || task.archived_at.is_some() {
                return Err(CoreError::invalid(format!("“{}” is finished already.", task.title)));
            }
            connection.execute(
                "INSERT INTO agent_queue (task_id, place, agent, since, seen)
                 VALUES (?1, (SELECT COALESCE(MAX(place), 0) + 1 FROM agent_queue), ?2, ?3, ?4)
                 ON CONFLICT (task_id) DO UPDATE SET agent = excluded.agent, state = 'waiting', why = '', warning = '',
                     run_id = '', tries = 0, since = excluded.since, seen = excluded.seen
                 WHERE state IN ('waiting', 'needs_you')",
                params![task_id, agent, db::now_millis(), words(&task)],
            )?;
        }
        Ok(())
    })
}

/// Takes a task out. One at work is stopped first.
pub(super) fn remove(store: &ProjectStore, task_id: &str) -> Result<(), CoreError> {
    let gone = store.connection().execute(
        "DELETE FROM agent_queue WHERE task_id = ?1 AND state NOT IN ('starting', 'working', 'checking')",
        [task_id],
    )?;
    if gone == 0 && read(store)?.iter().any(|line| line.item.task_id == task_id) {
        return Err(CoreError::invalid("An agent works on this item now. Stop it first."));
    }
    Ok(())
}

/// Moves a task to a place in the queue, counted from 0.
pub(super) fn place(store: &ProjectStore, task_id: &str, index: usize) -> Result<(), CoreError> {
    let connection = store.connection();
    db::in_write(&connection, || {
        let mut order: Vec<String> = lines(&connection)?.into_iter().map(|line| line.item.task_id).collect();
        let Some(from) = order.iter().position(|id| id == task_id) else {
            return Err(CoreError::invalid("This item isn't in the queue."));
        };
        let moved = order.remove(from);
        order.insert(index.min(order.len()), moved);
        for (place, id) in order.iter().enumerate() {
            connection
                .execute("UPDATE agent_queue SET place = ?2 WHERE task_id = ?1", params![id, place as i64 + 1])?;
        }
        Ok(())
    })
}

/// Pauses the queue and ends every agent it has at work. Each keeps its branch and its session.
pub(super) fn stop_all(store: &ProjectStore, desk: &impl Desk) -> Result<(), CoreError> {
    pause(store, "")?;
    let runs = newest(desk)?;
    let mut problem = None;
    for line in read(store)?.iter().filter(|line| line.item.state.is_active()) {
        // First the row: a start that is under way sees it and ends what it opened.
        change(store, line, AgentQueueState::NeedsYou, "You stopped it.", desk.now())?;
        if let Some(run) = runs.get(&line.item.task_id) {
            // One that can't be stopped doesn't keep the others going.
            problem = desk.stop(run).err().or(problem);
        }
    }
    problem.map_or(Ok(()), Err)
}

/// This process works on the queue from now on. Whatever happened to the last one, nothing new starts
/// before the person says so.
pub(super) fn take_over(store: &ProjectStore, desk: &impl Desk) -> Result<(), CoreError> {
    if is_going(store)? {
        pause(store, "Mugen was closed while the queue was going.")?;
    }
    let runs = newest(desk)?;
    for line in read(store)?.iter().filter(|line| line.item.state == AgentQueueState::Starting) {
        match runs.get(&line.item.task_id).filter(|run| is_at_work(run) && belongs(run, line)) {
            Some(run) => adopt(store, line, run, desk.now())?,
            None => {
                let why = "Mugen was closed before the agent started.";
                change(store, line, AgentQueueState::NeedsYou, why, desk.now())?;
            }
        }
    }
    Ok(())
}

/// One look at everything: what became of those at work, then new ones as far as the limits allow.
/// Called every second or so by the one process that works on the queue.
pub(super) fn step(store: &ProjectStore, desk: &impl Desk) -> Result<(), CoreError> {
    let all = read(store)?;
    if all.is_empty() {
        return Ok(());
    }
    // Those at work finish within their own time.
    if is_going(store)?
        && let Some(why) = crate::usage::queue_limit(store, desk.now())?
    {
        pause(store, &why)?;
    }
    let limits = limits(store)?;
    let runs = newest(desk)?;
    for line in all {
        let task = store.task(line.item.task_id.clone())?;
        if task.is_none_or(|task| task.status == TaskStatus::Done || task.archived_at.is_some()) {
            store.connection().execute("DELETE FROM agent_queue WHERE task_id = ?1", [&line.item.task_id])?;
        } else if let Err(error) = look_after(store, desk, &limits, &line, runs.get(&line.item.task_id)) {
            // One that goes wrong doesn't hold up the others.
            change(store, &line, AgentQueueState::NeedsYou, &error.to_string(), desk.now())?;
        }
    }
    fill(store, desk, &limits)
}

/// What became of one task since the last look.
fn look_after(
    store: &ProjectStore,
    desk: &impl Desk,
    limits: &AgentQueueLimits,
    line: &Line,
    run: Option<&AgentRun>,
) -> Result<(), CoreError> {
    use AgentQueueState::{Checking, NeedsYou, Review, Starting, Waiting, Working};
    let now = desk.now();
    let to = |state, why: &str| change(store, line, state, why, now).map(|_| ());
    let state = line.item.state;
    if matches!(state, Waiting | Starting) {
        return Ok(());
    }
    let Some(run) = run else {
        return if state.is_active() { to(NeedsYou, "Its run is gone.") } else { Ok(()) };
    };
    if state != Working && is_at_work(run) {
        // The person sent it on themselves.
        return adopt(store, line, run, now);
    }
    match (state, run.state) {
        (Working, _) if is_at_work(run) => {
            if now - line.item.since < limits.minutes * 60_000 {
                return Ok(());
            }
            let why = format!("It was stopped after {} minutes.", limits.minutes);
            if change(store, line, NeedsYou, &why, now)? { desk.stop(run) } else { Ok(()) }
        }
        (Working, AgentRunState::Review) => to(Checking, ""),
        (Checking, AgentRunState::Review) if run.is_running => match now - line.item.since {
            ..LAST_WORDS => Ok(()),
            WONT_END.. => to(NeedsYou, "The agent is finished, but its session doesn't end. Close its terminal."),
            _ => desk.close(&run.id),
        },
        (Checking, AgentRunState::Review) => match run.checks {
            AgentCheckSummary::Due => desk.check(&run.id),
            AgentCheckSummary::Running => Ok(()),
            AgentCheckSummary::None | AgentCheckSummary::Passed => to(Review, ""),
            AgentCheckSummary::Held => to(NeedsYou, "The checks wait for you: look at what changed, then run them."),
            AgentCheckSummary::Failed if line.item.tries < limits.tries => send_back(store, desk, line, run),
            AgentCheckSummary::Failed => to(NeedsYou, "The checks failed."),
        },
        // The person ran the checks again.
        (NeedsYou, AgentRunState::Review) if run.checks == AgentCheckSummary::Passed && !run.is_running => {
            to(Review, "")
        }
        (Working | Checking, _) if !run.summary.is_empty() => to(NeedsYou, &run.summary),
        (Working | Checking, _) => to(NeedsYou, "It was stopped, or gave the item back."),
        _ => Ok(()),
    }
}

fn send_back(store: &ProjectStore, desk: &impl Desk, line: &Line, run: &AgentRun) -> Result<(), CoreError> {
    // A new try is a new start, so it waits while the queue is paused.
    let written = store.connection().execute(
        "UPDATE agent_queue SET state = 'starting', why = '', since = ?2, tries = tries + 1
         WHERE task_id = ?1 AND state = 'checking' AND EXISTS (SELECT 1 FROM agent_setting WHERE key = ?3)",
        params![line.item.task_id, desk.now(), GOING],
    )?;
    if written == 0 {
        return Ok(());
    }
    let result = desk.send_back(&run.id);
    opened(store, desk, &line.item.task_id, result)
}

/// Starts the first ones that can, until the places are taken.
fn fill(store: &ProjectStore, desk: &impl Desk, limits: &AgentQueueLimits) -> Result<(), CoreError> {
    if !is_going(store)? {
        return Ok(());
    }
    let lines = read(store)?;
    let runs = newest(desk)?;
    // One that was stopped keeps its place until its program is gone.
    let is_taken =
        |line: &&Line| line.item.state.is_active() || runs.get(&line.item.task_id).is_some_and(|run| run.is_running);
    let mut free = limits.at_once - lines.iter().filter(is_taken).count() as i64;
    let trouble = desk.trouble();
    for line in lines.iter().filter(|line| line.item.state == AgentQueueState::Waiting) {
        if free <= 0 {
            // Still its turn in time, so what it waited for before isn't true any more.
            say(store, line, "")?;
            continue;
        }
        if let Some(trouble) = &trouble {
            say(store, line, trouble)?;
            continue;
        }
        let Some(task) = store.task(line.item.task_id.clone())? else { continue };
        if words(&task) != line.seen {
            let why = "Its text changed after you added it. Read it, then add it again.";
            change(store, line, AgentQueueState::NeedsYou, why, desk.now())?;
            continue;
        }
        let base = match ready(store, desk, &task, runs.get(&task.id)) {
            Ok(Base::Wait(why)) => {
                say(store, line, &why)?;
                continue;
            }
            Ok(base) => base,
            Err(error) => {
                change(store, line, AgentQueueState::NeedsYou, &error.to_string(), desk.now())?;
                continue;
            }
        };
        let written = store.connection().execute(
            "UPDATE agent_queue SET state = 'starting', why = '', since = ?2
             WHERE task_id = ?1 AND state = 'waiting' AND EXISTS (SELECT 1 FROM agent_setting WHERE key = ?3)",
            params![task.id, desk.now(), GOING],
        )?;
        if written == 0 {
            continue;
        }
        let result = desk.start(&task, &line.item.agent, &base);
        opened(store, desk, &task.id, result)?;
        // A start that failed doesn't take a place, but the next one waits for the next look.
        free -= 1;
    }
    Ok(())
}

/// After a terminal was asked to open: the row goes on to Working, or the run ends again when the
/// person stopped everything in the meantime.
fn opened(
    store: &ProjectStore,
    desk: &impl Desk,
    task_id: &str,
    result: Result<(), CoreError>,
) -> Result<(), CoreError> {
    let line = read(store)?.into_iter().find(|line| line.item.task_id == task_id);
    let is_expected = line.as_ref().is_some_and(|line| line.item.state == AgentQueueState::Starting);
    let run = newest(desk)?.remove(task_id);
    match (result, line, run) {
        (Err(error), Some(line), _) if is_expected => {
            change(store, &line, AgentQueueState::NeedsYou, &error.to_string(), desk.now()).map(|_| ())
        }
        (Ok(()), Some(line), Some(run)) if is_expected => adopt(store, &line, &run, desk.now()),
        (Ok(()), Some(line), None) if is_expected => {
            change(store, &line, AgentQueueState::NeedsYou, "Its run is gone.", desk.now()).map(|_| ())
        }
        (Ok(()), _, Some(run)) => desk.stop(&run),
        _ => Ok(()),
    }
}

/// Whether nothing stands in the way of this task, and where its branch starts.
fn ready(store: &ProjectStore, desk: &impl Desk, task: &TaskItem, run: Option<&AgentRun>) -> Result<Base, CoreError> {
    if crate::repeat::future(task, &crate::quick::today()) {
        return Ok(Base::Wait("Waits for its due date.".into()));
    }
    if task.agent_session.holds() {
        return Ok(Base::Wait(format!("{} holds it.", task.agent)));
    }
    if run.is_some_and(|run| run.is_running || is_at_work(run)) {
        return Ok(Base::Wait("An agent is still open on it.".into()));
    }
    let mut built_on = Vec::new();
    for link in store.item_links(Some(task.id.clone()))? {
        if link.kind != LinkKind::Blocks || link.target_item.as_deref() != Some(&task.id) {
            continue;
        }
        let Some(other) = store.task(link.source_item)? else { continue };
        if other.status == TaskStatus::Done {
            built_on.push(other);
        } else if other.archived_at.is_none() {
            let key = db::project(&store.connection(), &other.project_id)?.key;
            return Ok(Base::Wait(format!("Waits for {key}-{}.", other.number)));
        }
    }
    desk.base(task, &built_on)
}

fn newest(desk: &impl Desk) -> Result<HashMap<String, AgentRun>, CoreError> {
    let mut newest: HashMap<String, AgentRun> = HashMap::new();
    for run in desk.runs()? {
        match newest.get(&run.task_id) {
            Some(seen) if seen.started_at >= run.started_at => {}
            _ => {
                newest.insert(run.task_id.clone(), run);
            }
        }
    }
    Ok(newest)
}

fn is_at_work(run: &AgentRun) -> bool {
    matches!(run.state, AgentRunState::Starting | AgentRunState::Working | AgentRunState::Waiting)
}

/// The start this row wrote down made the run, or sent it back.
fn belongs(run: &AgentRun, line: &Line) -> bool {
    run.id == line.run_id || run.started_at >= line.item.since
}

/// The run is this row's now, with its time counted from here.
fn adopt(store: &ProjectStore, line: &Line, run: &AgentRun, now: i64) -> Result<(), CoreError> {
    // Tries count for the queue's own ones; when the person sends it on, they begin again.
    let by_queue = line.item.state == AgentQueueState::Starting;
    store.connection().execute(
        "UPDATE agent_queue SET state = 'working', why = '', since = ?3, run_id = ?4,
             tries = CASE WHEN ?5 THEN tries ELSE 0 END
         WHERE task_id = ?1 AND state = ?2",
        params![line.item.task_id, line.item.state.as_str(), now, run.id, by_queue],
    )?;
    Ok(())
}

/// False when the row isn't as it was read any more: the person changed it in the meantime.
fn change(store: &ProjectStore, line: &Line, state: AgentQueueState, why: &str, now: i64) -> Result<bool, CoreError> {
    let written = store.connection().execute(
        "UPDATE agent_queue SET state = ?3, why = ?4, since = ?5 WHERE task_id = ?1 AND state = ?2",
        params![line.item.task_id, line.item.state.as_str(), state.as_str(), why, now],
    )?;
    Ok(written > 0)
}

/// Written only when it's new, like `say`.
pub(super) fn warn(store: &ProjectStore, item: &AgentQueueItem, warning: &str) -> Result<(), CoreError> {
    if item.warning != warning {
        store
            .connection()
            .execute("UPDATE agent_queue SET warning = ?2 WHERE task_id = ?1", [&item.task_id, warning])?;
    }
    Ok(())
}

/// What a waiting task waits for. Written only when it's new: each write makes the apps look again.
fn say(store: &ProjectStore, line: &Line, why: &str) -> Result<(), CoreError> {
    if line.item.why != why {
        store.connection().execute(
            "UPDATE agent_queue SET why = ?2 WHERE task_id = ?1 AND state = 'waiting'",
            [&line.item.task_id, why],
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
