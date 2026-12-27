//! The AI tools on this computer (Claude Code, Codex, a command of the person's own): which are
//! installed, and which one a project uses. Settings stay on this computer: they never sync and
//! aren't exported, because a command that arrives from someone else is a way in.

pub mod command;
mod find;

use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::db;
use crate::error::CoreError;
use crate::model::normalize_agent;
use crate::store::ProjectStore;
use find::Finder;

/// Where the brief and the session id go in a profile's arguments.
pub const BRIEF: &str = "{brief}";
pub const SESSION: &str = "{session}";

/// How to start an agent. Plain data: each word is one argument, and no shell reads any of it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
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
    /// Goes on with an earlier session; empty when it can't.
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
        profile("claude", "Claude Code", &[BRIEF], &["-p", BRIEF], &["--resume", SESSION]),
        profile("codex", "Codex", &[BRIEF], &["exec", BRIEF], &["resume", SESSION]),
        profile("opencode", "OpenCode", &["--prompt", BRIEF], &["run", BRIEF], &["--session", SESSION]),
        profile("gemini", "Gemini CLI", &["-i", BRIEF], &["-p", BRIEF], &["--resume", SESSION]),
    ]
}

fn is_built_in(id: &str) -> bool {
    built_in().iter().any(|profile| profile.id == id)
}

/// `agent_setting` keys: the agent of projects without one of their own, and the login shell's PATH.
const DEFAULT: &str = "default";
const SHELL_PATH: &str = "shell_path";

/// What the apps and the command ask about agents.
#[derive(uniffi::Object)]
pub struct AgentHub {
    store: Arc<ProjectStore>,
}

impl AgentHub {
    fn setting(&self, key: &str) -> Result<Option<String>, CoreError> {
        let connection = self.store.connection();
        let mut statement = connection.prepare("SELECT value FROM agent_setting WHERE key = ?1")?;
        Ok(statement.query_row([key], |row| row.get(0)).optional()?)
    }

    fn set_setting(connection: &Connection, key: &str, value: Option<&str>) -> Result<(), CoreError> {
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
        Arc::new(AgentHub { store })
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
        if !profile.resume.is_empty() && !profile.resume.iter().any(|word| word.contains(SESSION)) {
            return Err(CoreError::invalid(format!("Say where the session id goes, with {SESSION}.")));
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
            (AgentProfile { resume: vec!["--resume".into()], ..own("mine", "x") }, "nowhere for the session"),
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
        fn a_program_that_needs_another_gets_the_whole_path() {
            let folder = Folder::new();
            folder.program("node/runtime", "echo v3.2.1");
            folder.program("bin/claude", "exec runtime");
            let finder = Finder { usual: vec![folder.0.join("node")], ..folder.finder("bin") };
            assert_eq!(tool(&hub().find_with(&finder, false).unwrap(), "claude").version, "3.2.1");
        }
    }
}
