//! The project's own checks (`cargo test`), run in a run's folder once its agent says it's finished.
//! The person sets them, one shell line each, and they stay on this computer: a check that came from
//! someone else would be a way to run code here. They run what the agent wrote, so when it changed a
//! file they are made of, they wait until the person says so.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::find;
use super::runs::{self, Alive, Kept};
use crate::db;
use crate::error::CoreError;
use crate::store::ProjectStore;

/// Each check is stopped after this long.
const LIMIT: Duration = Duration::from_secs(600);
/// A check that prints more than this is stopped, before it fills the disk.
const MAX_PRINTED: u64 = 200 * 1024 * 1024;
/// The end of what a check printed is kept, up to this many bytes.
const MAX_KEPT: u64 = 12 * 1024;

/// How a run's checks stand, all together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentCheckSummary {
    /// The project has none.
    None,
    /// To be run by the app.
    Due,
    /// Not run, or not to the end: they wait for the person.
    Held,
    Running,
    Passed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentCheckState {
    /// Its turn hasn't come, or never came.
    Waiting,
    Running,
    Passed,
    Failed,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentCheck {
    pub command: String,
    pub state: AgentCheckState,
    /// The end of what it printed.
    pub output: String,
    pub seconds: Option<i64>,
}

pub(super) fn commands(connection: &Connection, project_id: &str) -> Result<Vec<String>, CoreError> {
    let lines: Option<String> = connection
        .prepare_cached("SELECT lines FROM project_check WHERE project_id = ?1")?
        .query_row([project_id], |row| row.get(0))
        .optional()?;
    let lines = lines.unwrap_or_default();
    Ok(lines.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect())
}

pub(super) fn set_commands(store: &ProjectStore, project_id: &str, lines: &str) -> Result<(), CoreError> {
    let connection = store.connection();
    db::project(&connection, project_id)?;
    if lines.contains('\0') {
        return Err(CoreError::invalid("A check is one line of text."));
    }
    if lines.trim().is_empty() {
        connection.execute("DELETE FROM project_check WHERE project_id = ?1", [project_id])?;
    } else {
        connection.execute(
            "INSERT OR REPLACE INTO project_check (project_id, lines) VALUES (?1, ?2)",
            [project_id, lines.trim()],
        )?;
    }
    Ok(())
}

pub(super) fn results(connection: &Connection, run_id: &str) -> Result<Vec<AgentCheck>, CoreError> {
    let mut statement = connection
        .prepare_cached("SELECT command, state, output, seconds FROM agent_check WHERE run_id = ?1 ORDER BY place")?;
    let rows = statement.query_map([run_id], |row| {
        let state: String = row.get(1)?;
        Ok(AgentCheck {
            command: row.get(0)?,
            state: match state.as_str() {
                "running" => AgentCheckState::Running,
                "passed" => AgentCheckState::Passed,
                "failed" => AgentCheckState::Failed,
                "timed_out" => AgentCheckState::TimedOut,
                _ => AgentCheckState::Waiting,
            },
            output: row.get(2)?,
            seconds: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `is_busy` looks whether they are being run at this moment; it's asked only when that matters.
pub(super) fn summary(
    connection: &Connection,
    run_id: &str,
    project_id: &str,
    is_busy: impl FnOnce() -> bool,
) -> Result<AgentCheckSummary, CoreError> {
    let results = results(connection, run_id)?;
    let has = |state| results.iter().any(|check| check.state == state);
    Ok(if results.is_empty() {
        if commands(connection, project_id)?.is_empty() { AgentCheckSummary::None } else { AgentCheckSummary::Due }
    } else if has(AgentCheckState::Waiting) || has(AgentCheckState::Running) {
        if is_busy() { AgentCheckSummary::Running } else { AgentCheckSummary::Held }
    } else if has(AgentCheckState::Failed) || has(AgentCheckState::TimedOut) {
        AgentCheckSummary::Failed
    } else {
        AgentCheckSummary::Passed
    })
}

pub(super) fn forget(connection: &Connection, run_id: &str) -> Result<(), CoreError> {
    connection.execute("DELETE FROM agent_check WHERE run_id = ?1", [run_id])?;
    Ok(())
}

/// The name the checks of a run hold their lock under.
pub(super) fn lock_name(run_id: &str) -> String {
    format!("{run_id}-checks")
}

/// Files that say what a common check does, wherever they are in the project.
const RECIPES: &[&str] = &[
    "makefile",
    "gnumakefile",
    "justfile",
    "taskfile.yml",
    "rakefile",
    "gemfile",
    "package.json",
    "deno.json",
    "cargo.toml",
    "build.rs",
    "config.toml",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "tox.ini",
    "noxfile.py",
    "conftest.py",
    "pytest.ini",
    "cmakelists.txt",
    "build.gradle",
    "build.gradle.kts",
    "pom.xml",
    "composer.json",
    "package.swift",
    "directory.build.props",
    "directory.build.targets",
    "gradlew",
    "mvnw",
];

/// The changed files that the checks are made of: named in a check, or one of `RECIPES`.
pub(super) fn made_of(commands: &[String], changed: &[String]) -> Vec<String> {
    let trimmed = |word: &str| {
        let word = word.trim_matches(['"', '\'', ';', '(', ')', '&']).replace('\\', "/");
        word.strip_prefix("./").unwrap_or(&word).to_string()
    };
    let words: Vec<String> = commands.iter().flat_map(|line| line.split_whitespace()).map(trimmed).collect();
    let is_part = |path: &&String| {
        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
        // `cd web && ./test.sh` names web/test.sh by its end.
        let is_named = words.iter().any(|word| {
            !word.is_empty()
                && (*path == word || path.strip_suffix(word.as_str()).is_some_and(|rest| rest.ends_with('/')))
        });
        is_named || RECIPES.contains(&name.as_str())
    };
    if commands.is_empty() { Vec::new() } else { changed.iter().filter(is_part).cloned().collect() }
}

/// Runs them one after the other. Without `by_hand`, only when they weren't run since the agent
/// finished, and not when `changed` has a file they are made of.
pub(super) fn run(
    store: &Arc<ProjectStore>,
    kept: &Kept,
    project_id: &str,
    changed: &[String],
    path: &str,
    by_hand: bool,
) -> Result<(), CoreError> {
    let commands = commands(&store.connection(), project_id)?;
    if commands.is_empty() {
        return Err(CoreError::invalid("This project has no checks. Add them in Project Settings."));
    }
    let Some(busy) = Alive::try_hold(store, &lock_name(&kept.id))? else {
        return if by_hand { Err(CoreError::invalid("The checks are running already.")) } else { Ok(()) };
    };
    {
        let connection = store.connection();
        let is_due = results(&connection, &kept.id)?.is_empty();
        if !by_hand && !is_due {
            return Ok(());
        }
        db::in_write(&connection, || {
            forget(&connection, &kept.id)?;
            for (place, command) in commands.iter().enumerate() {
                connection.execute(
                    "INSERT INTO agent_check (run_id, place, command) VALUES (?1, ?2, ?3)",
                    params![kept.id, place as i64, command],
                )?;
            }
            Ok(())
        })?;
    }
    if !by_hand && !made_of(&commands, changed).is_empty() {
        return Ok(());
    }
    for (place, command) in commands.iter().enumerate() {
        let write = |state: &str, output: &str, seconds: Option<i64>| {
            store.connection().execute(
                "UPDATE agent_check SET state = ?3, output = ?4, seconds = ?5 WHERE run_id = ?1 AND place = ?2",
                params![kept.id, place as i64, state, output, seconds],
            )
        };
        write("running", "", None)?;
        let begun = Instant::now();
        let (state, output) = match one(command, &kept.folder, path, LIMIT, || busy.should_stop()) {
            Ok((Some(0), output)) => ("passed", output),
            Ok((Some(_), output)) => ("failed", output),
            Ok((None, output)) => ("timed_out", output),
            Err(error) => ("failed", format!("It couldn't start: {error}")),
        };
        if busy.should_stop() {
            // Not run to the end, so they wait for the person.
            write("waiting", "", None)?;
            return Ok(());
        }
        write(state, &output, Some(begun.elapsed().as_secs() as i64))?;
    }
    Ok(())
}

/// Its exit code, or nothing when it was stopped (by the person, for taking too long, or for printing
/// too much), and the end of what it printed.
fn one(
    line: &str,
    folder: &str,
    path: &str,
    limit: Duration,
    should_stop: impl Fn() -> bool,
) -> std::io::Result<(Option<i32>, String)> {
    let mut command = shell(line);
    // To a file: a pipe would stay open in whatever the check leaves behind.
    let name = std::env::temp_dir().join(format!("mugen-check-{}", uuid::Uuid::new_v4()));
    let mut printed = private(&name)?;
    let _ = std::fs::remove_file(&name);
    command.current_dir(folder).env("PATH", path).stdin(Stdio::null());
    command.stdout(printed.try_clone()?).stderr(printed.try_clone()?);
    find::detach(&mut command);
    let mut child = find::spawn(&mut command)?;
    let deadline = Instant::now() + limit;
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status.code().unwrap_or(-1));
        }
        if should_stop() || Instant::now() >= deadline || printed.metadata()?.len() > MAX_PRINTED {
            find::stop(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let length = printed.metadata()?.len();
    printed.seek(SeekFrom::Start(length.saturating_sub(MAX_KEPT)))?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut printed).take(MAX_KEPT).read_to_end(&mut bytes)?;
    // Windows removes it only once it's closed.
    drop(printed);
    let _ = std::fs::remove_file(&name);
    Ok((code, plain(&String::from_utf8_lossy(&bytes))))
}

fn private(path: &std::path::Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.read(true).append(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// The person typed the line for a shell to read, on this computer.
fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        // CREATE_NO_WINDOW. The line goes as it is: cmd has quoting rules of its own.
        command.args(["/D", "/S", "/C"]).raw_arg(format!("\"{line}\"")).creation_flags(0x0800_0000);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("sh");
        command.args(["-c", line]);
        command
    }
}

/// Without the codes that color a terminal, and with only the last state of a line a progress bar
/// wrote over.
fn plain(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            kept.push(letter);
        } else if letters.next_if_eq(&'[').is_some() {
            for letter in letters.by_ref() {
                if ('@'..='~').contains(&letter) {
                    break;
                }
            }
        } else {
            letters.next();
        }
    }
    let lines = kept.lines().map(|line| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default());
    let text = lines.map(|line| line.replace(|c: char| c.is_control() && c != '\t', "")).collect::<Vec<_>>();
    text.join("\n").trim().to_string()
}

/// Whether the checks of a run are being run at this moment.
pub(super) fn is_busy(folder: Option<&std::path::Path>, run_id: &str) -> bool {
    folder.is_some_and(|folder| runs::is_locked(folder, &lock_name(run_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printed_text_loses_its_colors_and_progress() {
        assert_eq!(plain("\u{1b}[1;32mok\u{1b}[0m 1%\r\n10%\r100%\nend\u{7}\n"), "ok 1%\n100%\nend");
    }

    #[test]
    fn a_changed_file_the_checks_are_made_of_is_noticed() {
        let of = |command: &str, files: &[&str]| {
            made_of(&[command.to_string()], &files.iter().map(|file| file.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(of("bash ./scripts/test.sh --all", &["scripts/test.sh", "src/a.rs"]), ["scripts/test.sh"]);
        assert_eq!(of("cd web && ./test.sh", &["web/test.sh", "web/latest.sh"]), ["web/test.sh"]);
        assert_eq!(of("cargo test", &["core/Cargo.toml", "core/build.rs", "core/a.rs"]).len(), 2);
        assert!(made_of(&[], &["Makefile".into()]).is_empty());
    }

    fn desk() -> (std::path::PathBuf, Arc<ProjectStore>, String, Kept) {
        let root = std::env::temp_dir().join(format!("openboard-checks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = ProjectStore::open(root.join("b.sqlite").to_string_lossy().into()).unwrap();
        let project = store.create_project("Website".into()).unwrap().id;
        let lane = store.lanes(project.clone()).unwrap()[1].id.clone();
        let task_id = store.create_task(lane, "Header".into(), false).unwrap().id;
        let folder = root.to_string_lossy().into_owned();
        let kept = Kept { id: "a".into(), task_id, agent: "claude".into(), folder, ..Kept::default() };
        runs::add(&store, &kept).unwrap();
        (root, store, project, kept)
    }

    #[test]
    fn checks_run_once_by_themselves_and_wait_when_the_agent_changed_them() {
        let (root, store, project, kept) = desk();
        let path = std::env::var("PATH").unwrap();
        let go = |changed: &[&str], by_hand| {
            let changed: Vec<String> = changed.iter().map(|file| file.to_string()).collect();
            run(&store, &kept, &project, &changed, &path, by_hand)
        };
        let told = || summary(&store.connection(), "a", &project, || false).unwrap();
        assert_eq!(told(), AgentCheckSummary::None);
        assert!(go(&[], true).is_err());
        set_commands(&store, &project, " echo fine \n\nexit 3\n").unwrap();
        assert_eq!(told(), AgentCheckSummary::Due);
        go(&["Makefile"], false).unwrap();
        assert_eq!(told(), AgentCheckSummary::Held);
        go(&["Makefile"], true).unwrap();
        assert_eq!(told(), AgentCheckSummary::Failed);
        let kept_results = results(&store.connection(), "a").unwrap();
        assert_eq!((kept_results[0].state, kept_results[0].output.as_str()), (AgentCheckState::Passed, "fine"));
        assert_eq!(kept_results[1].state, AgentCheckState::Failed);
        set_commands(&store, &project, "echo fine").unwrap();
        go(&[], false).unwrap();
        assert_eq!(told(), AgentCheckSummary::Failed, "it ran for this work already");
        let busy = Alive::try_hold(&store, &lock_name("a")).unwrap();
        assert!(busy.is_some() && go(&[], true).is_err());
        drop(busy);
        go(&[], true).unwrap();
        assert_eq!(told(), AgentCheckSummary::Passed);
        assert!(!store.export_json().unwrap().contains("echo fine"));
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_check_that_takes_too_long_is_stopped() {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let path = std::env::var("PATH").unwrap();
        let (code, output) = one("echo begun; sleep 30", &folder, &path, Duration::from_millis(500), || false).unwrap();
        assert_eq!((code, output.as_str()), (None, "begun"));
    }
}
