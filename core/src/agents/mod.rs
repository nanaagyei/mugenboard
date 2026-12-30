//! The AI tools on this computer (Claude Code, Codex, a command of the person's own): which are
//! installed, and which one a project uses. Settings stay on this computer: they never sync and
//! aren't exported, because a command that arrives from someone else is a way in.

mod brief;
mod checks;
pub mod command;
mod computer;
#[cfg(unix)]
mod family;
pub(crate) mod find;
mod launch;
mod queue;
mod review;
pub(crate) mod runs;
mod text;
#[cfg(windows)]
mod windows;
mod worker;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db;
use crate::error::CoreError;
use crate::model::{Project, TaskItem, TaskStatus, normalize_agent};
use crate::store::ProjectStore;
use crate::worktree;
use brief::Place;
pub use checks::{AgentCheck, AgentCheckState, AgentCheckSummary};
use find::Finder;
use launch::{BriefFile, Launch, Terminal};
pub(crate) use queue::create_tables as create_queue_table;
pub use queue::{AgentQueueItem, AgentQueueLimits, AgentQueueState};
pub use review::{AgentDiffKind, AgentDiffLine, AgentReview, AgentReviewFile};
use runs::Kept;
pub use runs::{AgentFileChange, AgentRun, AgentRunFile, AgentRunState};
pub(crate) use text::create_table as create_text_table;
use worker::{Here, Worker};

/// Where the brief and the session id go in a profile's arguments. Mugen makes the id up, a UUID, and
/// gives it to the agent as it opens; a tool that doesn't take one goes on with the last session of
/// its folder, and each task has a folder of its own.
pub const BRIEF: &str = "{brief}";
pub const SESSION: &str = "{session}";

/// How to start an agent. Plain data: each word is one argument, and no shell reads any of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AgentProfile {
    /// Also the name it claims tasks with.
    pub id: String,
    pub name: String,
    /// A name to look for, or a full path.
    pub program: String,
    /// Prints the version; empty when the program shouldn't be run to ask.
    pub version: Vec<String>,
    /// Opens it in a terminal with a brief.
    pub open: Vec<String>,
    /// Works on a brief without a window; empty when it can't.
    pub headless: Vec<String>,
    /// Goes on with an earlier session; empty when it can't. A word with the brief in it is left out when
    /// there is nothing to say, so it holds its option too: `--prompt={brief}`.
    pub resume: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentToolState {
    /// Found, and it answered. Whether it's signed in can't be known without using it.
    Installed,
    Missing,
    NotWorking,
}

/// An agent as found on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentTool {
    pub id: String,
    pub name: String,
    pub state: AgentToolState,
    /// Empty when it doesn't say.
    pub version: String,
    /// Its full path, or what was looked for when it's missing.
    pub program: String,
    /// Why it isn't working, or empty.
    pub problem: String,
    /// Added by the person, so it can be removed.
    pub is_custom: bool,
}

/// The agents Mugen knows, from each tool's own help: Claude Code 2.1, Codex 0.179, OpenCode 2.6,
/// and Gemini CLI's reference. None passes a flag that turns the tool's own questions off.
fn built_in() -> Vec<AgentProfile> {
    let profile = |id: &str, name: &str, open: &[&str], headless: &[&str], resume: &[&str]| {
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect();
        AgentProfile {
            id: id.into(),
            name: name.into(),
            program: id.into(),
            version: vec!["--version".into()],
            open: words(open),
            headless: words(headless),
            resume: words(resume),
        }
    };
    vec![
        profile(
            "claude",
            "Claude Code",
            &["--session-id", SESSION, BRIEF],
            &["-p", BRIEF],
            &["--resume", SESSION, BRIEF],
        ),
        profile("codex", "Codex", &[BRIEF], &["exec", BRIEF], &["resume", "--last", BRIEF]),
        profile("opencode", "OpenCode", &["--prompt", BRIEF], &["run", BRIEF], &["--continue", "--prompt={brief}"]),
        profile(
            "gemini",
            "Gemini CLI",
            &["-i", BRIEF],
            &["-p", BRIEF],
            &["--resume", "latest", "--prompt-interactive={brief}"],
        ),
    ]
}

fn is_built_in(id: &str) -> bool {
    built_in().iter().any(|profile| profile.id == id)
}

/// What the person chose in the Start with Agent window. The brief is sent as it was shown there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, uniffi::Record)]
pub struct AgentStart {
    pub task_id: String,
    pub agent: String,
    pub branch: String,
    /// Branch from what is already here, without fetching.
    pub offline: bool,
    pub brief: String,
}

/// `agent_setting` keys: the agent of projects without one of their own, and the login shell's PATH.
const DEFAULT: &str = "default";
const SHELL_PATH: &str = "shell_path";
/// The terminal the person chose, and whether moving a task to In Progress offers to start an agent.
const TERMINAL: &str = "terminal";
const OFFER: &str = "offer";

/// What the apps and the command ask about agents.
#[derive(uniffi::Object)]
pub struct AgentHub {
    store: Arc<ProjectStore>,
    worker: Mutex<Option<Worker>>,
}

/// The queue as people see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentQueue {
    /// New ones start as soon as there is a place.
    pub is_going: bool,
    /// Why it stands still, when it wasn't the person who paused it.
    pub paused: String,
    /// Some Mugen on this computer works on it: an app, or `mugen agents serve`.
    pub is_served: bool,
    pub limits: AgentQueueLimits,
    /// In the order they start.
    pub items: Vec<AgentQueueItem>,
}

/// What people should know before agents work while nobody looks. The apps show it beside the queue.
#[uniffi::export]
pub fn agent_queue_notice() -> String {
    "Agents in the queue run in your terminal, with your own sign-in and their own questions. Check that your plan \
     with their maker allows work while you're away; some ask for an API key for that."
        .into()
}

impl AgentHub {
    fn setting(&self, key: &str) -> Result<Option<String>, CoreError> {
        let connection = self.store.connection();
        let mut statement = connection.prepare("SELECT value FROM agent_setting WHERE key = ?1")?;
        Ok(statement.query_row([key], |row| row.get(0)).optional()?)
    }

    pub(crate) fn set_setting(connection: &Connection, key: &str, value: Option<&str>) -> Result<(), CoreError> {
        match value {
            Some(value) => connection.execute(
                "INSERT INTO agent_setting (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )?,
            None => connection.execute("DELETE FROM agent_setting WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    /// Where each agent was found last time, by id.
    fn found(&self) -> Result<HashMap<String, String>, CoreError> {
        let connection = self.store.connection();
        let mut statement = connection.prepare("SELECT id, program FROM agent_found")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn find_with(&self, finder: &Finder, again: bool) -> Result<Vec<AgentTool>, CoreError> {
        let profiles = self.profiles()?;
        let known = if again { HashMap::new() } else { self.found()? };
        let mut shell_path = self.setting(SHELL_PATH)?;
        let place = |profile: &AgentProfile, shell_path: Option<&str>| {
            let known = known.get(&profile.id).filter(|path| find::is_program(path.as_ref()));
            known.map(Into::into).or_else(|| finder.locate(&profile.program, shell_path))
        };
        // Asking the shell takes a moment, so its answer is kept until someone looks again.
        let is_missing = || profiles.iter().any(|profile| place(profile, None).is_none());
        if again || (shell_path.is_none() && is_missing()) {
            shell_path = Some(finder.ask_shell());
        }
        let shell = shell_path.as_deref();
        let path = finder.search_path(shell);
        let tools: Vec<AgentTool> = std::thread::scope(|scope| {
            let asked: Vec<_> = profiles
                .iter()
                .map(|profile| {
                    let (at, path) = (place(profile, shell), &path);
                    scope.spawn(move || finder.examine(profile, at, path))
                })
                .collect();
            asked.into_iter().filter_map(|answer| answer.join().ok()).collect()
        });
        let connection = self.store.connection();
        db::in_write(&connection, || {
            Self::set_setting(&connection, SHELL_PATH, shell)?;
            connection.execute("DELETE FROM agent_found", [])?;
            for tool in tools.iter().filter(|tool| tool.state != AgentToolState::Missing) {
                connection
                    .execute("INSERT INTO agent_found (id, program) VALUES (?1, ?2)", [&tool.id, &tool.program])?;
            }
            Ok(())
        })?;
        Ok(tools)
    }

    fn task(&self, id: String) -> Result<(TaskItem, Project), CoreError> {
        let connection = self.store.connection();
        let task = db::task(&connection, &id)?;
        let project = db::project(&connection, &task.project_id)?;
        Ok((task, project))
    }

    /// The agent's profile and its full path, or why it can't start.
    fn ready(&self, agent: &str, finder: &Finder, shell: Option<&str>) -> Result<(AgentProfile, String), CoreError> {
        let id = self.known_agent(agent)?;
        let Some(profile) = self.profiles()?.into_iter().find(|profile| profile.id == id) else {
            return Err(CoreError::NotFound { id });
        };
        let known = self.found()?.remove(&id).map(std::path::PathBuf::from).filter(|path| find::is_program(path));
        let place = known.or_else(|| finder.locate(&profile.program, shell)).ok_or_else(|| {
            let name = &profile.name;
            CoreError::invalid(format!(
                "{name} wasn't found on this computer. Install it, or choose Look Again in Settings › Agents."
            ))
        })?;
        Ok((profile, place.to_string_lossy().into_owned()))
    }

    /// Makes the branch and its folder, moves the task to In Progress, and says what to start there.
    /// A branch that is new starts at the end of `on`, or of the default branch.
    fn prepare(
        &self,
        start: &AgentStart,
        on: Option<&str>,
        finder: &Finder,
        shell: Option<&str>,
    ) -> Result<Launch, CoreError> {
        let text = text::now(&self.store, &start.task_id)?;
        let (task, project) = self.task(start.task_id.clone())?;
        if task.agent_session.holds() {
            return Err(CoreError::invalid(format!(
                "{} holds this item already. Release it first to start another agent.",
                task.agent
            )));
        }
        let (profile, program) = self.ready(&start.agent, finder, shell)?;
        if start.brief.trim().is_empty() {
            return Err(CoreError::invalid("The brief is empty."));
        }
        let work = worktree::start_on(&self.store, &project, &task, Some(&start.branch), on, start.offline)?;
        let run = Kept {
            id: db::new_id(),
            base: worktree::base_of(&self.store, &task.id, &work.folder)?,
            task_id: task.id,
            agent: profile.id.clone(),
            session: uuid::Uuid::new_v4().to_string(),
            branch: work.branch,
            folder: work.folder,
            ..Kept::default()
        };
        let launch = self.launch(&profile, program, &profile.open, &start.brief, &run, finder, shell)?;
        runs::add(&self.store, &run)?;
        text::keep(&self.store, &run.id, &text)?;
        Ok(launch)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &self,
        profile: &AgentProfile,
        program: String,
        words: &[String],
        brief: &str,
        run: &Kept,
        finder: &Finder,
        shell: Option<&str>,
    ) -> Result<Launch, CoreError> {
        let mut path: Vec<_> = std::env::split_paths(&finder.search_path(shell)).collect();
        // The agent reports with `mugen`, which an app that was only downloaded has inside itself.
        path.extend(crate::connector::runner::helper_path().parent().map(Into::into));
        let path = std::env::join_paths(path).map_err(|error| CoreError::invalid(error.to_string()))?;
        let mut env = vec![
            ("PATH".to_string(), path.to_string_lossy().into_owned()),
            ("OPENBOARD_ACTOR".to_string(), profile.id.clone()),
        ];
        let file = (find::is_batch(&program) && !brief.is_empty())
            .then(|| BriefFile { path: runs::brief_file(&self.store, &run.id), text: brief.into() });
        let said = file.as_ref().map(BriefFile::pointer).transpose()?;
        let said = said.as_deref().unwrap_or(brief);
        let store = self.store.connection().path().filter(|path| !path.is_empty()).map(str::to_string);
        env.extend(store.clone().map(|path| ("OPENBOARD_STORE".to_string(), path)));
        Ok(Launch {
            name: profile.name.clone(),
            program,
            // The id first: a brief may have "{session}" in it.
            args: words
                .iter()
                .filter(|word| !brief.is_empty() || !word.contains(BRIEF))
                .map(|word| word.replace(SESSION, &run.session).replace(BRIEF, said))
                .collect(),
            brief: file,
            folder: run.folder.clone(),
            env,
            run: run.id.clone(),
            store,
        })
    }

    /// `message` is what the agent reads as it goes on, or empty.
    fn prepare_again(
        &self,
        run: &Kept,
        message: &str,
        finder: &Finder,
        shell: Option<&str>,
    ) -> Result<Launch, CoreError> {
        let seen = self.runs(Some(run.task_id.clone()))?.into_iter().find(|seen| seen.id == run.id);
        if !seen.is_some_and(|seen| seen.can_resume) {
            return Err(CoreError::invalid("This run can't be resumed. It is still open, or another one followed it."));
        }
        if !std::path::Path::new(&run.folder).is_dir() {
            return Err(CoreError::invalid(format!("The folder {} is gone, and the session with it.", run.folder)));
        }
        let (profile, program) = self.ready(&run.agent, finder, shell)?;
        let launch = self.launch(&profile, program, &profile.resume, message, run, finder, shell)?;
        runs::asked_again(&self.store, &run.id)?;
        Ok(launch)
    }

    /// `finish`, which the agent calls: releases its claim and leaves its run for the person to look at.
    fn finish(&self, task: &TaskItem, agent: &str, claim: &str, summary: &str) -> Result<bool, CoreError> {
        if !task.agent_session.holds() {
            return Err(CoreError::invalid("No agent holds this item. Claim it first."));
        }
        self.store.release_task(task.id.clone(), Some(agent.into()), Some(claim.into()))?;
        runs::finished(&self.store, &task.id, claim, summary)
    }

    /// `resume` in the terminal the person is in.
    fn resume_here(&self, run_id: &str) -> Result<(), CoreError> {
        let run = runs::get(&self.store, run_id)?;
        self.prepare_again(&run, "", &Finder::here(), self.setting(SHELL_PATH)?.as_deref())?.run_here()
    }

    /// `ask_for_changes` in the terminal the person is in.
    fn ask_here(&self, run_id: &str, comment: &str) -> Result<(), CoreError> {
        let run = runs::get(&self.store, run_id)?;
        self.prepare_changes(&run, comment, &Finder::here(), self.setting(SHELL_PATH)?.as_deref())?.run_here()
    }

    /// The run, its item, and the project, while it waits for the person's answer.
    fn in_review(&self, run_id: &str) -> Result<(Kept, TaskItem, Project), CoreError> {
        let run = runs::get(&self.store, run_id)?;
        let seen = self.runs(Some(run.task_id.clone()))?.into_iter().find(|seen| seen.id == run.id);
        if seen.is_none_or(|seen| seen.state != AgentRunState::Review) {
            return Err(CoreError::invalid("This run isn't waiting for a review any more."));
        }
        let (task, project) = self.task(run.task_id.clone())?;
        if task.agent_session.holds() {
            return Err(CoreError::invalid(format!("{} works on this item now.", task.agent)));
        }
        Ok((run, task, project))
    }

    /// `review`, when it isn't the person who looks.
    fn look(&self, run_id: &str) -> Result<AgentReview, CoreError> {
        let (run, task, project) = self.in_review(run_id)?;
        let files = review::files(&run)?;
        let changed: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let (commands, mut results) = {
            let connection = self.store.connection();
            (checks::commands(&connection, &project.id)?, checks::results(&connection, &run.id)?)
        };
        let changed_checks = checks::made_of(&commands, &changed);
        if results.is_empty() {
            let waiting =
                |command| AgentCheck { command, state: AgentCheckState::Waiting, output: String::new(), seconds: None };
            results = commands.into_iter().map(waiting).collect();
        }
        Ok(AgentReview {
            uncommitted: review::uncommitted(&run.folder)?,
            task_changes: text::changes(&self.store, &run)?,
            message: format!("{}\n\n{}", task.title, run.summary).trim().to_string(),
            run_id: run.id,
            task_id: task.id,
            agent: run.agent,
            branch: run.branch,
            folder: run.folder,
            summary: run.summary,
            files,
            checks: results,
            changed_checks,
        })
    }

    /// Ends the session that is still open, writes the comment in the notes, and says how to go on.
    fn prepare_changes(
        &self,
        run: &Kept,
        comment: &str,
        finder: &Finder,
        shell: Option<&str>,
    ) -> Result<Launch, CoreError> {
        let (_, task, project) = self.in_review(&run.id)?;
        text::check_shown(&self.store, run, &task)?;
        let comment = comment.trim();
        if comment.is_empty() {
            return Err(CoreError::invalid("Write what should change."));
        }
        let (profile, _) = self.ready(&run.agent, finder, shell)?;
        if profile.resume.is_empty() {
            return Err(CoreError::invalid(format!("{} can't go on with an earlier session.", profile.name)));
        }
        if runs::ask_to_stop(&self.store, &run.id)? {
            let until = Instant::now() + Duration::from_secs(10);
            while runs::is_running(&self.store, &run.id) {
                if Instant::now() > until {
                    return Err(CoreError::invalid(format!("{} didn't end. Close its terminal first.", profile.name)));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        // Ending it took a while. An edit made since then must not be lost, or go by unseen.
        let (task, _) = self.task(task.id)?;
        text::check_shown(&self.store, run, &task)?;
        let message = brief::changes(&format!("{}-{}", project.key, task.number), &run.agent, comment);
        let launch = self.prepare_again(run, &message, finder, shell)?;
        let notes = format!("{}\n\nChanges asked for: {comment}", task.notes);
        self.store.update_task(TaskItem { notes: notes.trim_start().into(), ..task })?;
        // The person has decided what it hears of the changes until now.
        text::keep(&self.store, &run.id, &text::now(&self.store, &run.task_id)?)?;
        Ok(launch)
    }

    /// The PATH the project's checks get: the one agents get.
    fn check_path(&self) -> Result<String, CoreError> {
        let shell = self.setting(SHELL_PATH)?;
        Ok(Finder::here().search_path(shell.as_deref()).to_string_lossy().into_owned())
    }

    /// `start` in the terminal the person is in.
    fn start_here(&self, start: &AgentStart) -> Result<(), CoreError> {
        self.prepare(start, None, &Finder::here(), self.setting(SHELL_PATH)?.as_deref())?.run_here()
    }

    fn brief_on(&self, task_id: String, agent: String, branch: String, on: Option<&str>) -> Result<String, CoreError> {
        let (task, project) = self.task(task_id)?;
        let agent = self.known_agent(&agent)?;
        let branch = branch.trim();
        let folder = worktree::folder_for(&self.store, &project, branch)?;
        let own = self.project_brief(project.id.clone())?;
        // One that is there already may have been started on another before.
        let before = worktree::built_on(&self.store, &task.id)?;
        let on = on.or(before.as_deref()).unwrap_or_default();
        let on = if on.is_empty() || worktree::is_merged(&self.repository(&project)?, on)? { "" } else { on };
        brief::brief(&self.store, &project, &task, &agent, &Place { branch, folder: &folder, on }, &own)
    }

    fn repository(&self, project: &Project) -> Result<String, CoreError> {
        self.store.project_repository(project.id.clone())?.ok_or_else(|| {
            CoreError::invalid(format!(
                "{} has no folder on this computer. Choose one in Project Settings.",
                project.key
            ))
        })
    }

    fn start_on(&self, start: &AgentStart, on: Option<&str>) -> Result<(), CoreError> {
        let (finder, shell) = (Finder::here(), self.setting(SHELL_PATH)?);
        let terminal = Terminal::find(&self.terminal()?, &finder, shell.as_deref())?;
        let launch = self.prepare(start, on, &finder, shell.as_deref())?;
        let opened = launch.open(&terminal);
        if opened.is_err() {
            runs::remove(&self.store, &launch.run)?;
        }
        opened
    }

    /// `ask_for_changes`, with what the failed checks printed, which stays out of the notes. Only for
    /// a run whose session has ended.
    fn send_back(&self, run_id: &str) -> Result<(), CoreError> {
        let (finder, shell) = (Finder::here(), self.setting(SHELL_PATH)?);
        let terminal = Terminal::find(&self.terminal()?, &finder, shell.as_deref())?;
        let (run, task, project) = self.in_review(run_id)?;
        let (profile, _) = self.ready(&run.agent, &finder, shell.as_deref())?;
        if profile.resume.is_empty() {
            return Err(CoreError::invalid(format!(
                "The checks failed, and {} can't go on with an earlier session.",
                profile.name
            )));
        }
        let said = brief::failed_checks(&checks::results(&self.store.connection(), &run.id)?);
        let message = brief::changes(&format!("{}-{}", project.key, task.number), &run.agent, &said);
        let launch = self.prepare_again(&run, &message, &finder, shell.as_deref())?;
        let opened = launch.open(&terminal);
        if opened.is_err() {
            runs::put_back(&self.store, &run)?;
        }
        opened
    }

    fn known_agent(&self, id: &str) -> Result<String, CoreError> {
        let id = normalize_agent(id)?;
        let profiles = self.profiles()?;
        if profiles.iter().any(|profile| profile.id == id) {
            return Ok(id);
        }
        let names: Vec<_> = profiles.into_iter().map(|profile| profile.id).collect();
        Err(CoreError::invalid(format!("There is no agent '{id}'. There are: {}.", names.join(", "))))
    }
}

#[uniffi::export]
impl AgentHub {
    #[uniffi::constructor]
    pub fn new(store: Arc<ProjectStore>) -> Arc<Self> {
        Arc::new(AgentHub { store, worker: Mutex::default() })
    }

    /// Every agent, the person's own last, and whether it's installed. It starts each program to ask
    /// its version, so call it off an app's main thread. `again` forgets where they were found and
    /// asks the login shell for its PATH once more.
    pub fn find(&self, again: bool) -> Result<Vec<AgentTool>, CoreError> {
        self.find_with(&Finder::here(), again)
    }

    pub fn profiles(&self) -> Result<Vec<AgentProfile>, CoreError> {
        let connection = self.store.connection();
        let mut statement = connection.prepare(
            "SELECT id, name, program, version, open, headless, resume FROM agent_profile ORDER BY name, id",
        )?;
        let own = statement.query_map([], |row| {
            let words = |at: usize| {
                let text: String = row.get(at)?;
                Ok::<Vec<String>, rusqlite::Error>(serde_json::from_str(&text).unwrap_or_default())
            };
            Ok(AgentProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                program: row.get(2)?,
                version: words(3)?,
                open: words(4)?,
                headless: words(5)?,
                resume: words(6)?,
            })
        })?;
        let mut profiles = built_in();
        // A later Mugen may bring an agent the person had added; theirs goes first then.
        for own in own.collect::<Result<Vec<_>, _>>()? {
            profiles.retain(|profile| profile.id != own.id);
            profiles.push(own);
        }
        Ok(profiles)
    }

    /// Adds an agent of the person's own, or changes it. An empty `open` gets the brief as its one
    /// argument, an empty `id` is made from the name.
    pub fn save_profile(&self, profile: AgentProfile) -> Result<AgentProfile, CoreError> {
        let mut profile = profile;
        if profile.id.trim().is_empty() {
            profile.id = profile.name.split_whitespace().collect::<Vec<_>>().join("-");
        }
        profile.id = normalize_agent(&profile.id)?;
        if is_built_in(&profile.id) {
            return Err(CoreError::invalid(format!("Mugen knows '{}' already. Use another name.", profile.id)));
        }
        profile.name = profile.name.trim().to_string();
        if profile.name.is_empty() {
            profile.name = profile.id.clone();
        }
        profile.program = profile.program.trim().to_string();
        let program = &profile.program;
        if program.is_empty() || program.contains(['\n', '\0']) {
            return Err(CoreError::invalid("Give the agent's program: its name, or the full path to it."));
        }
        let is_path = program.contains(std::path::is_separator);
        if is_path && !program.starts_with("~/") && !std::path::Path::new(program).is_absolute() {
            return Err(CoreError::invalid(format!("Give the full path to {program}, or only the program's name.")));
        }
        if profile.open.is_empty() {
            profile.open = vec![BRIEF.into()];
        }
        if !profile.open.iter().any(|word| word.contains(BRIEF)) {
            return Err(CoreError::invalid(format!("Say where the brief goes in the agent's words, with {BRIEF}.")));
        }
        let has_session = |words: &[String]| words.iter().any(|word| word.contains(SESSION));
        if has_session(&profile.resume) && !has_session(&profile.open) {
            return Err(CoreError::invalid(format!(
                "To resume {SESSION}, the agent has to be given that id as it opens: put {SESSION} in its first words too."
            )));
        }
        let words = |words: &[String]| serde_json::to_string(words).unwrap_or_default();
        let connection = self.store.connection();
        db::in_write(&connection, || {
            connection.execute("DELETE FROM agent_found WHERE id = ?1", [&profile.id])?;
            connection.execute(
                "INSERT OR REPLACE INTO agent_profile (id, name, program, version, open, headless, resume)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                [
                    &profile.id,
                    &profile.name,
                    &profile.program,
                    &words(&profile.version),
                    &words(&profile.open),
                    &words(&profile.headless),
                    &words(&profile.resume),
                ],
            )?;
            Ok(())
        })?;
        drop(connection);
        Ok(profile)
    }

    /// Removes an agent of the person's own. Projects that used it go back to the default.
    pub fn remove_profile(&self, id: String) -> Result<(), CoreError> {
        let id = self.known_agent(&id)?;
        let connection = self.store.connection();
        db::in_write(&connection, || {
            if connection.execute("DELETE FROM agent_profile WHERE id = ?1", [&id])? == 0 {
                return Err(CoreError::invalid(format!("'{id}' comes with Mugen and can't be removed.")));
            }
            connection.execute("DELETE FROM agent_found WHERE id = ?1", [&id])?;
            // An agent of the same name that comes with Mugen takes its place.
            if !is_built_in(&id) {
                connection.execute("DELETE FROM project_agent WHERE agent = ?1", [&id])?;
                connection.execute("DELETE FROM agent_setting WHERE key = ?1 AND value = ?2", [DEFAULT, &id])?;
            }
            Ok(())
        })
    }

    /// The agent of projects that don't choose one, if the person picked it.
    pub fn default_agent(&self) -> Result<Option<String>, CoreError> {
        self.setting(DEFAULT)
    }

    pub fn set_default_agent(&self, id: Option<String>) -> Result<(), CoreError> {
        let id = id.map(|id| self.known_agent(&id)).transpose()?;
        Self::set_setting(&self.store.connection(), DEFAULT, id.as_deref())
    }

    /// The agent a project chose for itself; without one it uses the default.
    pub fn project_agent(&self, project_id: String) -> Result<Option<String>, CoreError> {
        let connection = self.store.connection();
        db::project(&connection, &project_id)?;
        let mut statement = connection.prepare("SELECT agent FROM project_agent WHERE project_id = ?1")?;
        Ok(statement.query_row([project_id], |row| row.get(0)).optional()?)
    }

    /// The agent a new start of this project suggests: its own, the default, or the first one that was
    /// found here.
    pub fn suggested_agent(&self, project_id: String) -> Result<Option<String>, CoreError> {
        if let Some(chosen) = self.project_agent(project_id)?.or(self.default_agent()?) {
            return Ok(Some(chosen));
        }
        let found = self.found()?;
        Ok(self.profiles()?.into_iter().map(|profile| profile.id).find(|id| found.contains_key(id)))
    }

    /// What the agent will be told, for the person to read before they start it.
    pub fn brief(&self, task_id: String, agent: String, branch: String) -> Result<String, CoreError> {
        self.brief_on(task_id, agent, branch, None)
    }

    /// Starts the agent on the task in a new terminal window. Only for something the person just did
    /// in the app: never call it for a change that came from elsewhere. It fetches, so call it off an
    /// app's main thread.
    pub fn start(&self, start: AgentStart) -> Result<(), CoreError> {
        self.start_on(&start, None)
    }

    /// Each start of an agent: one task's, newest first, or every task's with those that wait for the
    /// person on top. Quick, but it looks at files, so not for every redraw.
    pub fn runs(&self, task_id: Option<String>) -> Result<Vec<AgentRun>, CoreError> {
        let mut runs = runs::list(&self.store, task_id.as_deref())?;
        let profiles = self.profiles()?;
        for run in &mut runs {
            run.can_resume &= profiles.iter().any(|one| one.id == run.agent && !one.resume.is_empty())
                && std::path::Path::new(&run.folder).is_dir();
        }
        Ok(runs)
    }

    /// The files a run changed since its branch began. It asks Git, so call it off an app's main thread.
    pub fn run_files(&self, run_id: String) -> Result<Vec<AgentRunFile>, CoreError> {
        runs::files(&runs::get(&self.store, &run_id)?)
    }

    /// Opens a terminal where the agent goes on with the same session. Like `start`, only for what the
    /// person just did.
    pub fn resume(&self, run_id: String) -> Result<(), CoreError> {
        let (finder, shell) = (Finder::here(), self.setting(SHELL_PATH)?);
        let terminal = Terminal::find(&self.terminal()?, &finder, shell.as_deref())?;
        let run = runs::get(&self.store, &run_id)?;
        let launch = self.prepare_again(&run, "", &finder, shell.as_deref())?;
        let opened = launch.open(&terminal);
        if opened.is_err() {
            runs::put_back(&self.store, &run)?;
        }
        opened
    }

    /// Ends the agent and hands its task back. What it did stays in the branch's folder.
    pub fn stop(&self, run_id: String) -> Result<(), CoreError> {
        let run = runs::get(&self.store, &run_id)?;
        runs::ask_to_stop(&self.store, &run.id)?;
        runs::stopped(&self.store, &run.id)?;
        let (task, _) = self.task(run.task_id)?;
        if task.agent_session.holds() && !run.claim.is_empty() && task.agent_claim == run.claim {
            self.store.release_task(task.id, Some(run.agent), Some(run.claim))?;
        }
        Ok(())
    }

    /// The commands that check an agent's work in this project, one per line.
    pub fn project_checks(&self, project_id: String) -> Result<String, CoreError> {
        Ok(checks::commands(&self.store.connection(), &project_id)?.join("\n"))
    }

    pub fn set_project_checks(&self, project_id: String, lines: String) -> Result<(), CoreError> {
        checks::set_commands(&self.store, &project_id, &lines)
    }

    /// Runs the project's checks in the run's folder, which can take minutes: call it off an app's main
    /// thread. The app does this on its own once an agent finished (`AgentCheckSummary::Due`); then they
    /// wait for the person if the agent changed what they are made of. `by_hand` is the person's word.
    pub fn run_checks(&self, run_id: String, by_hand: bool) -> Result<(), CoreError> {
        let (run, _, project) = self.in_review(&run_id)?;
        let changed: Vec<String> = runs::files(&run)?.into_iter().map(|file| file.path).collect();
        checks::run(&self.store, &run, &project.id, &changed, &self.check_path()?, by_hand)
    }

    /// What an agent that says it's finished did, for the person to look at: what others changed in the
    /// task meanwhile counts as seen. It asks Git, so call it off an app's main thread.
    pub fn review(&self, run_id: String) -> Result<AgentReview, CoreError> {
        let review = self.look(&run_id)?;
        text::show(&self.store, &run_id, &review.task_changes)?;
        Ok(review)
    }
    /// The changed lines of one file of a review.
    pub fn review_file(&self, run_id: String, path: String) -> Result<Vec<AgentDiffLine>, CoreError> {
        review::diff(&runs::get(&self.store, &run_id)?, &path)
    }

    /// Moves the item to Done, after committing what isn't yet when `message` is given. The branch and
    /// its folder stay for the person to push. Call it off an app's main thread.
    pub fn accept(&self, run_id: String, message: Option<String>) -> Result<TaskItem, CoreError> {
        let (run, task, _) = self.in_review(&run_id)?;
        text::check_shown(&self.store, &run, &task)?;
        if let Some(message) = message
            && review::uncommitted(&run.folder)? > 0
        {
            review::commit(&run.folder, &message)?;
        }
        self.store.set_task_status(task.id, TaskStatus::Done)
    }

    /// Sends the comment to the same session, in a new terminal, and keeps it in the item's notes. A
    /// session that is still open is ended first. Only for what the person just did; it waits, so call
    /// it off an app's main thread.
    pub fn ask_for_changes(&self, run_id: String, comment: String) -> Result<(), CoreError> {
        let (finder, shell) = (Finder::here(), self.setting(SHELL_PATH)?);
        let terminal = Terminal::find(&self.terminal()?, &finder, shell.as_deref())?;
        let run = runs::get(&self.store, &run_id)?;
        let launch = self.prepare_changes(&run, &comment, &finder, shell.as_deref())?;
        let opened = launch.open(&terminal);
        if opened.is_err() {
            runs::put_back(&self.store, &run)?;
        }
        opened
    }

    /// Removes the run's folder with everything in it that isn't committed. The branch stays with its
    /// commits, and the item stays where it is. Ask the person first.
    pub fn discard(&self, run_id: String) -> Result<(), CoreError> {
        let (run, task, project) = self.in_review(&run_id)?;
        if runs::is_running(&self.store, &run.id) {
            return Err(CoreError::invalid("The agent is still open in that folder. Close its terminal first."));
        }
        worktree::discard(&self.store, &project, &task, &run.folder)?;
        runs::stopped(&self.store, &run.id)
    }

    /// Works on the queue from now on, as long as this hub is there. False while another Mugen does;
    /// ask again every few seconds then. The queue is paused at first, whatever it was before.
    pub fn serve_queue(&self) -> Result<bool, CoreError> {
        let mut worker = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        if worker.is_none() {
            let path = self.store.connection().path().filter(|path| !path.is_empty()).map(str::to_string);
            let Some(path) = path else { return Ok(false) };
            *worker = Worker::begin(path)?;
        }
        Ok(worker.is_some())
    }

    pub fn queue(&self) -> Result<AgentQueue, CoreError> {
        Ok(AgentQueue {
            is_going: queue::is_going(&self.store)?,
            paused: queue::paused_because(&self.store)?,
            is_served: runs::is_running(&self.store, worker::LOCK),
            limits: queue::limits(&self.store)?,
            items: queue::items(&self.store)?,
        })
    }

    /// Puts tasks at the end of the queue, all or none, with this agent or each project's own. Like
    /// everything that changes the queue, only for what the person just did: never for a change that
    /// came from elsewhere, or for an agent.
    pub fn queue_add(&self, task_ids: Vec<String>, agent: Option<String>) -> Result<(), CoreError> {
        let needs_you: Vec<String> = queue::items(&self.store)?
            .into_iter()
            .filter(|item| item.state == AgentQueueState::NeedsYou)
            .map(|item| item.task_id)
            .collect();
        let mut tasks = Vec::with_capacity(task_ids.len());
        for id in task_ids {
            let (task, project) = self.task(id.clone())?;
            self.repository(&project)?;
            let agent = match &agent {
                Some(agent) => self.known_agent(agent)?,
                None => self.suggested_agent(project.id)?.ok_or_else(|| {
                    CoreError::invalid("Choose an agent first, in Settings › Agents or for the project.")
                })?,
            };
            let newest = self.runs(Some(id.clone()))?.into_iter().next();
            if newest.is_some_and(|run| run.state == AgentRunState::Review) && !needs_you.contains(&id) {
                return Err(CoreError::invalid(format!("“{}” waits for your review.", task.title)));
            }
            tasks.push((id, agent));
        }
        queue::add(&self.store, &tasks)
    }

    /// What Add to Queue takes of a module: its open tasks nobody works on, in the order of the board,
    /// To Do before the backlog. Those in the queue already, or waiting for a review, are left out.
    pub fn queue_candidates(&self, module_id: String) -> Result<Vec<String>, CoreError> {
        let project_id: Option<String> = self
            .store
            .connection()
            .query_row("SELECT project_id FROM module WHERE id = ?1", [&module_id], |row| row.get(0))
            .optional()?;
        let tasks = self.store.tasks(project_id.ok_or(CoreError::NotFound { id: module_id.clone() })?)?;
        let items = queue::items(&self.store)?.into_iter();
        let (again, there): (Vec<_>, Vec<_>) = items.partition(|item| item.state == AgentQueueState::NeedsYou);
        let mut taken: HashSet<String> = there.into_iter().map(|item| item.task_id).collect();
        // Newest first, so the first of a task is the one that counts.
        let mut seen = HashSet::new();
        let mut runs = self.runs(None)?;
        runs.sort_by_key(|run| std::cmp::Reverse(run.started_at));
        for run in runs {
            let is_newest = seen.insert(run.task_id.clone());
            if is_newest && run.state == AgentRunState::Review && !again.iter().any(|item| item.task_id == run.task_id)
            {
                taken.insert(run.task_id);
            }
        }
        let of = |status| {
            let here = tasks.iter().filter(move |task| task.status == status && !task.agent_session.holds());
            here.filter(|task| task.module_id.as_deref() == Some(&module_id) && !taken.contains(&task.id))
                .map(|task| task.id.clone())
        };
        Ok(of(TaskStatus::Todo).chain(of(TaskStatus::Backlog)).collect())
    }

    pub fn queue_remove(&self, task_id: String) -> Result<(), CoreError> {
        queue::remove(&self.store, &task_id)
    }

    /// Moves a task to a place in the queue, counted from 0.
    pub fn queue_move(&self, task_id: String, index: u32) -> Result<(), CoreError> {
        queue::place(&self.store, &task_id, index as usize)
    }

    pub fn queue_go(&self) -> Result<(), CoreError> {
        if let Some(why) = crate::usage::queue_limit(&self.store, db::now_millis())? {
            return Err(CoreError::invalid(why));
        }
        queue::go(&self.store)
    }

    /// Nothing new starts; agents at work go on.
    pub fn queue_pause(&self) -> Result<(), CoreError> {
        queue::pause(&self.store, "")
    }

    pub fn set_queue_limits(&self, limits: AgentQueueLimits) -> Result<(), CoreError> {
        queue::set_limits(&self.store, limits)
    }

    /// Pauses the queue and ends all its agents at work, with everything they started.
    pub fn queue_stop_all(&self) -> Result<(), CoreError> {
        queue::stop_all(&self.store, &Here::new(self.store.clone()))
    }

    /// The person's lines at the end of every brief of a project.
    pub fn project_brief(&self, project_id: String) -> Result<String, CoreError> {
        let connection = self.store.connection();
        let mut statement = connection.prepare("SELECT lines FROM project_brief WHERE project_id = ?1")?;
        Ok(statement.query_row([project_id], |row| row.get(0)).optional()?.unwrap_or_default())
    }

    pub fn set_project_brief(&self, project_id: String, lines: String) -> Result<(), CoreError> {
        let lines = lines.trim();
        if lines.chars().count() > 4_000 {
            return Err(CoreError::invalid("Keep the lines for the brief under 4,000 characters."));
        }
        let connection = self.store.connection();
        db::in_write(&connection, || {
            db::project(&connection, &project_id)?;
            connection.execute(
                "INSERT OR REPLACE INTO project_brief (project_id, lines) VALUES (?1, ?2)",
                [&project_id, lines],
            )?;
            Ok(())
        })
    }

    /// The terminal to open: an app's name on a Mac, a command elsewhere. Empty for the usual one.
    pub fn terminal(&self) -> Result<String, CoreError> {
        Ok(self.setting(TERMINAL)?.unwrap_or_default())
    }

    pub fn set_terminal(&self, terminal: String) -> Result<(), CoreError> {
        let terminal = terminal.trim();
        Self::set_setting(&self.store.connection(), TERMINAL, (!terminal.is_empty()).then_some(terminal))
    }

    /// Whether moving a task to In Progress in the app asks about starting an agent. Off until the
    /// person turns it on.
    pub fn offers_start(&self) -> Result<bool, CoreError> {
        Ok(self.setting(OFFER)?.is_some())
    }

    pub fn set_offers_start(&self, offers: bool) -> Result<(), CoreError> {
        Self::set_setting(&self.store.connection(), OFFER, offers.then_some("yes"))
    }

    pub fn set_project_agent(&self, project_id: String, id: Option<String>) -> Result<(), CoreError> {
        let id = id.map(|id| self.known_agent(&id)).transpose()?;
        let connection = self.store.connection();
        db::in_write(&connection, || {
            db::project(&connection, &project_id)?;
            match &id {
                Some(id) => connection.execute(
                    "INSERT OR REPLACE INTO project_agent (project_id, agent) VALUES (?1, ?2)",
                    [&project_id, id],
                )?,
                None => connection.execute("DELETE FROM project_agent WHERE project_id = ?1", [&project_id])?,
            };
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A full path with a space in it.
    const PROGRAM: &str = if cfg!(windows) { r"C:\my tools\agent.exe" } else { "/opt/my tools/agent" };

    fn hub() -> Arc<AgentHub> {
        AgentHub::new(ProjectStore::open(":memory:".into()).unwrap())
    }

    fn own(id: &str, program: &str) -> AgentProfile {
        AgentProfile {
            id: id.into(),
            name: String::new(),
            program: program.into(),
            version: vec![],
            open: vec![],
            headless: vec![],
            resume: vec![],
        }
    }

    #[test]
    fn a_project_uses_its_own_agent_and_removing_it_goes_back_to_the_default() {
        let hub = hub();
        let project = hub.store.create_project("Website".into()).unwrap().id;
        assert_eq!(hub.default_agent().unwrap(), None);
        assert!(hub.set_default_agent(Some("nobody".into())).unwrap_err().to_string().contains("claude, codex"));
        hub.save_profile(own("Aider", "aider")).unwrap();
        hub.set_default_agent(Some("aider".into())).unwrap();
        hub.set_project_agent(project.clone(), Some("aider".into())).unwrap();
        assert_eq!(hub.project_agent(project.clone()).unwrap().as_deref(), Some("aider"));
        hub.remove_profile("aider".into()).unwrap();
        assert_eq!((hub.default_agent().unwrap(), hub.project_agent(project.clone()).unwrap()), (None, None));
        assert!(hub.remove_profile("claude".into()).is_err(), "it comes with Mugen");
        hub.set_project_agent(project.clone(), Some("codex".into())).unwrap();
        hub.store.delete_project(project).unwrap();
    }

    #[test]
    fn an_agent_of_your_own_is_one_program_and_separate_words() {
        let hub = hub();
        let saved = hub.save_profile(own("Mine", &format!(" {PROGRAM} "))).unwrap();
        assert_eq!((saved.id.as_str(), saved.name.as_str()), ("mine", "mine"));
        assert_eq!((saved.program.as_str(), saved.open), (PROGRAM, vec![BRIEF.to_string()]));
        assert_eq!(hub.profiles().unwrap().last().unwrap().program, PROGRAM);
        let named = hub.save_profile(AgentProfile { name: "My Tool".into(), ..own("", "x") }).unwrap();
        assert_eq!((named.id.as_str(), named.name.as_str()), ("my-tool", "My Tool"));
        for (wrong, why) in [
            (own("claude", "x"), "taken"),
            (own("a b", "x"), "not a name"),
            (own("mine", " "), "no program"),
            (own("mine", "./agent"), "depends on the folder"),
            (AgentProfile { open: vec!["--go".into()], ..own("mine", "x") }, "nowhere for the brief"),
            (AgentProfile { resume: vec![SESSION.into()], ..own("mine", "x") }, "an id it was never given"),
        ] {
            assert!(hub.save_profile(wrong).is_err(), "{why}");
        }
    }

    #[test]
    fn agents_stay_on_this_computer() {
        let hub = hub();
        let project = hub.store.create_project("Website".into()).unwrap().id;
        let before = hub.store.changes_for(0, 500, "", "").unwrap().len();
        hub.save_profile(own("secret-tool", "secret-tool")).unwrap();
        hub.set_default_agent(Some("secret-tool".into())).unwrap();
        hub.set_project_agent(project, Some("secret-tool".into())).unwrap();
        assert_eq!(hub.store.changes_for(0, 500, "", "").unwrap().len(), before, "nothing for sync to send");
        assert!(!hub.store.export_json().unwrap().contains("secret-tool"));
    }

    #[test]
    fn a_script_is_told_where_its_brief_is_and_never_gets_its_text() {
        let hub = hub();
        let claude = built_in().remove(0);
        let run = Kept { id: "run-1".into(), session: "s-1".into(), ..Kept::default() };
        let brief = "Fix \"%PATH%\" & calc\n{session} ^ 'now'";
        let launch = |program: &str, words: &[String], brief: &str| {
            hub.launch(&claude, program.into(), words, brief, &run, &Finder::here(), None).unwrap()
        };
        for script in [r"C:\npm\claude.cmd", r"C:\npm\claude.CMD", "/npm/claude.bat"] {
            let started = launch(script, &claude.open, brief);
            let file = started.brief.unwrap();
            assert_eq!((started.args[0].as_str(), started.args[1].as_str()), ("--session-id", "s-1"));
            assert!(started.args[2].contains(file.path.to_str().unwrap()), "{:?}", started.args);
            assert!(!started.args.iter().any(|word| word.contains(['%', '"', '&', '\n', '^'])), "{:?}", started.args);
            assert_eq!(file.text, brief);
            let silent = launch(script, &claude.resume, "");
            assert_eq!((silent.args, silent.brief), (vec!["--resume".to_string(), "s-1".into()], None));
        }
        let started = launch(r"C:\bin\claude.exe", &claude.open, brief);
        assert_eq!((started.args[2].as_str(), started.brief), (brief, None));
    }

    #[cfg(unix)]
    mod on_disk {
        use std::os::unix::fs::PermissionsExt;
        use std::path::{Path, PathBuf};
        use std::time::{Duration, Instant};

        use super::*;

        struct Folder(PathBuf);

        impl Folder {
            fn new() -> Folder {
                let root = std::env::temp_dir().join(format!("openboard-agents-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&root).unwrap();
                Folder(root)
            }

            fn program(&self, name: &str, script: &str) -> PathBuf {
                let path = self.0.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                path
            }

            fn finder(&self, path: &str) -> Finder {
                Finder {
                    path: self.0.join(path).into_os_string(),
                    usual: vec![],
                    home: self.0.clone(),
                    shell: None,
                    limit: Duration::from_millis(700),
                }
            }
        }

        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn tool<'a>(tools: &'a [AgentTool], id: &str) -> &'a AgentTool {
            tools.iter().find(|tool| tool.id == id).unwrap()
        }

        #[test]
        fn each_program_is_installed_missing_or_not_working() {
            let folder = Folder::new();
            let claude = folder.program("my bin/claude", "echo '2.1.358 (Claude Code)'");
            folder.program("my bin/codex", "/bin/sleep 20");
            folder.program("my bin/opencode", "echo 'no license' >&2; exit 3");
            std::fs::write(folder.0.join("my bin/gemini"), "not a program").unwrap();
            let hub = hub();
            let started = Instant::now();
            let tools = hub.find_with(&folder.finder("my bin"), false).unwrap();
            assert!(started.elapsed() < Duration::from_secs(5), "one that hangs doesn't hold up the rest");
            let found = tool(&tools, "claude");
            assert_eq!((found.state, found.version.as_str()), (AgentToolState::Installed, "2.1.358"));
            assert_eq!(Path::new(&found.program), claude);
            assert_eq!(tool(&tools, "codex").state, AgentToolState::NotWorking);
            let codex = tool(&tools, "codex");
            assert!(codex.problem.contains("didn't answer"), "{codex:?}");
            assert_eq!(tool(&tools, "opencode").problem, "It ended with exit code 3: no license");
            assert_eq!(tool(&tools, "gemini").state, AgentToolState::Missing);
        }

        #[test]
        fn nothing_installed_is_fine() {
            let folder = Folder::new();
            let tools = hub().find_with(&folder.finder("none"), false).unwrap();
            assert!(tools.len() == 4 && tools.iter().all(|tool| tool.state == AgentToolState::Missing));
        }

        #[test]
        fn the_login_shell_is_asked_once_and_the_path_is_kept() {
            let folder = Folder::new();
            folder.program("hidden/claude", "echo 1.0.0");
            let asked = folder.0.join("asked");
            let hidden = folder.0.join("hidden");
            // A shell that greets, as many people's do.
            let shell = folder.program(
                "shell",
                &format!(
                    "echo x >> '{}'\necho Welcome\nPATH='{}':/usr/bin:/bin\neval \"$2\"",
                    asked.display(),
                    hidden.display()
                ),
            );
            let finder = Finder { shell: Some(shell), ..folder.finder("none") };
            let hub = hub();
            let times = || std::fs::read_to_string(&asked).unwrap().lines().count();
            assert_eq!(tool(&hub.find_with(&finder, false).unwrap(), "claude").state, AgentToolState::Installed);
            assert_eq!(tool(&hub.find_with(&finder, false).unwrap(), "claude").version, "1.0.0");
            assert_eq!(times(), 1);
            // Moved: found again without asking, since the place is looked at first.
            std::fs::remove_file(hidden.join("claude")).unwrap();
            assert_eq!(tool(&hub.find_with(&finder, false).unwrap(), "claude").state, AgentToolState::Missing);
            hub.find_with(&finder, true).unwrap();
            assert_eq!(times(), 2);
        }

        #[test]
        fn an_agent_of_your_own_is_not_started_to_ask_its_version() {
            let folder = Folder::new();
            let started = folder.0.join("started");
            let program = folder.program("own/agent", &format!("touch '{}'", started.display()));
            let hub = hub();
            hub.save_profile(own("mine", &program.to_string_lossy())).unwrap();
            let tools = hub.find_with(&folder.finder("none"), false).unwrap();
            let mine = tool(&tools, "mine");
            assert_eq!((mine.state, mine.is_custom, mine.version.as_str()), (AgentToolState::Installed, true, ""));
            assert!(!started.exists());
        }

        #[test]
        fn a_start_is_the_program_with_the_brief_as_one_argument() {
            let folder = Folder::new();
            folder.program("bin/claude", "exit 1");
            let finder = folder.finder("bin");
            let site = folder.0.join("site");
            std::fs::rename(crate::git::test_repository().0, &site).unwrap();
            let hub = hub();
            let project = hub.store.create_project("Website".into()).unwrap().id;
            hub.store.set_project_repository(project.clone(), Some(site.to_string_lossy().into())).unwrap();
            let lane = hub.store.lanes(project.clone()).unwrap()[1].id.clone();
            let task = hub.store.create_task(lane, "Say `id` \"now\" $(id)".into(), false).unwrap();
            hub.set_project_brief(project.clone(), " Use tabs. ".into()).unwrap();
            assert_eq!(hub.suggested_agent(project.clone()).unwrap(), None);
            hub.find_with(&finder, false).unwrap();
            assert_eq!(hub.suggested_agent(project).unwrap().as_deref(), Some("claude"));

            let brief = hub.brief(task.id.clone(), "claude".into(), "feat/1-say".into()).unwrap();
            assert!(brief.contains("Say `id` \"now\" $(id)") && brief.contains("Use tabs."));
            let start = AgentStart {
                task_id: task.id.clone(),
                agent: "gemini".into(),
                branch: "feat/1-say".into(),
                offline: true,
                brief: brief.clone(),
            };
            let error = hub.prepare(&start, None, &finder, None).unwrap_err().to_string();
            assert!(error.contains("Gemini CLI wasn't found"), "{error}");
            let now = || hub.store.task(task.id.clone()).unwrap().unwrap();
            assert_eq!(now().status, crate::TaskStatus::Todo, "a missing agent changes nothing");

            let start = AgentStart { agent: "claude".into(), ..start };
            let launch = hub.prepare(&start, None, &finder, None).unwrap();
            assert_eq!((launch.args[0].as_str(), launch.args[1].len(), &launch.args[2]), ("--session-id", 36, &brief));
            let run = hub.runs(Some(task.id.clone())).unwrap().remove(0);
            assert_eq!((run.id, run.state, run.branch.as_str()), (launch.run, AgentRunState::Starting, "feat/1-say"));
            assert_eq!(launch.program, folder.0.join("bin/claude").to_string_lossy());
            assert!(Path::new(&launch.folder).is_dir() && brief.contains(&launch.folder));
            assert_eq!(now().status, crate::TaskStatus::Doing);
            assert!(now().agent.is_empty(), "the agent claims it, not Mugen");

            hub.store.claim_task(task.id.clone(), "codex".into(), None, false).unwrap();
            let error = hub.prepare(&start, None, &finder, None).unwrap_err().to_string();
            assert!(error.contains("codex holds this item"), "{error}");
        }

        #[test]
        fn a_program_that_needs_another_gets_the_whole_path() {
            let folder = Folder::new();
            folder.program("node/runtime", "echo v3.2.1");
            folder.program("bin/claude", "exec runtime");
            let finder = Finder { usual: vec![folder.0.join("node")], ..folder.finder("bin") };
            assert_eq!(tool(&hub().find_with(&finder, false).unwrap(), "claude").version, "3.2.1");
        }
    }
}
