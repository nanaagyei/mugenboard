//! Starting an agent in the person's terminal. The terminal runs `mugen agents open FILE`, which
//! reads what to start from a private file: no shell line is ever made from a task's text.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[cfg(unix)]
use super::family::Family;
use super::find::Finder;
use super::runs::{self, Alive};
#[cfg(windows)]
use super::windows::{Job, Keys, SUSPENDED};
use crate::error::CoreError;
use crate::store::ProjectStore;

/// How long an agent has to put its things in order once it's asked to end.
const TIME_TO_END: Duration = Duration::from_secs(5);
/// How often a run says it's still open.
const SEEN_EVERY: Duration = Duration::from_secs(60);

/// A brief that stands in a file while its agent runs, and how the agent is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct BriefFile {
    pub path: PathBuf,
    pub text: String,
}

impl BriefFile {
    /// What the agent gets as its argument. Only words of ours and the path, which must not mean
    /// anything to `cmd` either.
    pub fn pointer(&self) -> Result<String, CoreError> {
        let path = self.path.to_string_lossy();
        if path.contains(['%', '"', '!', '^', '\n', '\r']) {
            return Err(CoreError::invalid(format!(
                "This agent is a script, and Windows can't safely give it a path with one of % ! ^ in it: {path}. \
                 Use the agent's own .exe instead."
            )));
        }
        Ok(format!("What I ask of you is in the file {path} - read all of it first, then do what it says."))
    }

    fn write(&self) -> Result<Written<'_>, CoreError> {
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut options = std::fs::File::options();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&self.path)?.write_all(self.text.as_bytes())?;
        Ok(Written(&self.path))
    }
}

/// Takes the file away again when the agent has ended.
struct Written<'a>(&'a Path);

impl Drop for Written<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// One start of an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Launch {
    /// The agent's name as people see it.
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// The brief, when the program is a script and `args` only say where to read it.
    #[serde(default)]
    pub brief: Option<BriefFile>,
    pub folder: String,
    /// The PATH, the store, and the actor for History.
    pub env: Vec<(String, String)>,
    /// The run it belongs to, and the store that run is in.
    pub run: String,
    pub store: Option<String>,
}

impl Launch {
    /// Runs the agent in this terminal until it ends, and writes down how it went. The store is opened
    /// for a moment each time: an agent can run for days.
    pub fn run_here(&self) -> Result<(), CoreError> {
        let store = || self.store.clone().map(ProjectStore::open).transpose();
        let mut alive = None;
        if let Some(store) = store()? {
            alive = Alive::hold(&store, &self.run)?;
            if runs::was_stopped(&store, &self.run)? {
                // The person changed their mind while the terminal opened.
                return Ok(());
            }
            runs::opened(&store, &self.run)?;
        }
        let result = self.run(alive.as_ref());
        let was_stopped = alive.as_ref().is_some_and(Alive::should_stop);
        if let Some(store) = store()? {
            let (code, problem) = match &result {
                Ok(code) => (*code, self.problem(*code).filter(|_| !was_stopped).unwrap_or_default()),
                Err(error) => (None, error.to_string()),
            };
            runs::ended(&store, &self.run, code, &problem)?;
        }
        match self.problem(result?) {
            Some(problem) if !was_stopped => Err(CoreError::invalid(problem)),
            _ => Ok(()),
        }
    }

    fn problem(&self, code: Option<i32>) -> Option<String> {
        code.filter(|code| *code != 0).map(|code| format!("{} ended with exit code {code}.", self.name))
    }

    /// Its exit code, or nothing when a signal ended it.
    fn run(&self, alive: Option<&Alive>) -> Result<Option<i32>, CoreError> {
        if !Path::new(&self.folder).is_dir() {
            return Err(CoreError::invalid(format!(
                "The folder {} is gone. Start work again to make it.",
                self.folder
            )));
        }
        let _brief = self.brief.as_ref().map(BriefFile::write).transpose()?;
        let mut command = Command::new(&self.program);
        command.args(&self.args).current_dir(&self.folder).envs(self.env.iter().cloned());
        #[cfg(unix)]
        let _keys = keys_for_child(&mut command);
        #[cfg(windows)]
        let (_keys, job) = (Keys::for_child(), Job::new()?);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, SUSPENDED);
        let failed = |error| CoreError::invalid(format!("{} couldn't start ({}): {error}", self.name, self.program));
        let mut child = super::find::spawn(&mut command).map_err(failed)?;
        #[cfg(windows)]
        if let Err(error) = job.take(&child) {
            let _ = child.kill();
            return Err(failed(error));
        }
        let mut asked: Option<Instant> = None;
        let mut seen = Instant::now();
        #[cfg(unix)]
        let mut family = Family::default();
        loop {
            if let Some(status) = child.try_wait()? {
                // What it started and left behind goes too.
                #[cfg(unix)]
                if let Some(at) = asked {
                    family.end_by(at + TIME_TO_END);
                }
                // Windows gives one it ended an exit code too, which would read as a failure.
                #[cfg(windows)]
                if asked.is_some() {
                    return Ok(None);
                }
                #[cfg(windows)]
                job.let_go();
                return Ok(status.code());
            }
            match asked {
                None if alive.is_some_and(Alive::should_stop) => {
                    asked = Some(Instant::now());
                    #[cfg(unix)]
                    {
                        family = Family::of(child.id());
                        ask_to_end(&child);
                        family.ask_to_end();
                    }
                    #[cfg(windows)]
                    job.end();
                }
                Some(at) if at.elapsed() > TIME_TO_END => child.kill()?,
                _ => {}
            }
            if seen.elapsed() > SEEN_EVERY {
                seen = Instant::now();
                self.say_seen();
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Its time so far. A store that is busy hears of it a minute later.
    fn say_seen(&self) {
        if let Some(Ok(store)) = self.store.clone().map(ProjectStore::open) {
            let _ = crate::usage::run_seen(&store, &self.run, crate::db::now_millis());
        }
    }

    /// Writes it to a folder only this person can read. Its opener removes the folder.
    fn save(&self) -> Result<PathBuf, CoreError> {
        let folder = std::env::temp_dir().join(format!("mugen-agent-{}", uuid::Uuid::new_v4()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder)?;
        let file = folder.join("start.json");
        let text = serde_json::to_vec(self).map_err(|error| CoreError::invalid(error.to_string()))?;
        std::fs::write(&file, text)?;
        Ok(file)
    }

    /// Reads it back once: the file is gone afterwards.
    fn take(file: &Path) -> Result<Launch, CoreError> {
        let text = std::fs::read(file)
            .map_err(|_| CoreError::invalid("This start was used already. Start the agent from Mugen again."))?;
        discard(file);
        serde_json::from_slice(&text).map_err(|_| CoreError::invalid("That isn't a file Mugen made to start an agent."))
    }

    /// Opens a terminal with the agent in it.
    pub fn open(&self, terminal: &Terminal) -> Result<(), CoreError> {
        let file = self.save()?;
        let opened = terminal.open(&crate::connector::runner::helper_path(), &file);
        if opened.is_err() {
            discard(&file);
        }
        opened
    }
}

/// Lets it put its things in order first. Windows has no way to ask, so there its job just ends.
#[cfg(unix)]
fn ask_to_end(child: &std::process::Child) {
    if let Ok(id @ 2..) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a plain system call; the child hasn't been waited for, so the id is still its own.
        unsafe { libc::kill(id, libc::SIGTERM) };
    }
}

/// Only a folder `save` made, and only what it put there.
fn discard(file: &Path) {
    let _ = std::fs::remove_file(file);
    if let Some(folder) = file.parent() {
        let _ = std::fs::remove_file(folder.join(SCRIPT));
        let _ = std::fs::remove_dir(folder);
    }
}

/// macOS opens a script in the person's terminal app by this ending.
const SCRIPT: &str = "Start Agent.command";

/// `mugen agents open FILE`, in the new terminal. The window stays when something went wrong, since
/// many terminals close with what they ran.
pub(super) fn open_file(file: &str) -> Result<(), CoreError> {
    require_terminal()?;
    let result = Launch::take(Path::new(file)).and_then(|launch| launch.run_here());
    if let Err(error) = &result {
        let mut out = std::io::stdout();
        let _ = write!(out, "\n{error}\nPress Return to close. ");
        let _ = out.flush();
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    result
}

/// Agents and connectors run commands without a terminal, so they can't start agents.
pub(super) fn require_terminal() -> Result<(), CoreError> {
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return Ok(());
    }
    Err(CoreError::invalid("Only a person at a terminal can start an agent."))
}

/// Ctrl-C belongs to the agent: it asks what to do, and Mugen must not end before it. Both share the
/// terminal, so Mugen ignores the key while the agent runs.
#[cfg(unix)]
fn keys_for_child(command: &mut Command) -> impl Drop + use<> {
    struct Restore(libc::sighandler_t, libc::sighandler_t);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: puts back the handlers `signal` returned.
            unsafe {
                libc::signal(libc::SIGINT, self.0);
                libc::signal(libc::SIGQUIT, self.1);
            }
        }
    }
    // SAFETY: `signal` may be called between fork and exec, and here only sets "ignore".
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(command, || {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
        Restore(libc::signal(libc::SIGINT, libc::SIG_IGN), libc::signal(libc::SIGQUIT, libc::SIG_IGN))
    }
}

/// Terminals on Linux and the words before the command to run. The first follows the desktop's own
/// choice.
const LINUX: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("kgx", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("ghostty", &["-e"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("xterm", &["-e"]),
];

/// Windows Terminal, in a window of its own.
const WINDOWS: &[(&str, &[&str])] = &[("wt", &["-w", "new", "new-tab"])];

/// How to open a terminal here.
#[derive(Debug)]
pub(super) enum Terminal {
    /// On a Mac: the app, or empty for the one that opens scripts.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    App(String),
    /// Commands to try in turn; what to run goes after their words.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Commands(Vec<Vec<String>>),
    /// On Windows: Windows Terminal when it's there, else a console window of its own.
    #[cfg_attr(not(windows), allow(dead_code))]
    Console(Vec<Vec<String>>),
}

impl Terminal {
    /// `own` is the person's choice: an app's name on a Mac, elsewhere a command such as `kitty -1`.
    pub fn find(own: &str, finder: &Finder, shell_path: Option<&str>) -> Result<Terminal, CoreError> {
        if cfg!(target_os = "macos") {
            return Ok(Terminal::App(own.trim().into()));
        }
        if cfg!(windows) && own.trim().is_empty() {
            return Ok(Terminal::Console(Terminal::known(WINDOWS, finder, shell_path)));
        }
        Terminal::command(own, LINUX, finder, shell_path)
    }

    fn command(
        own: &str,
        known: &[(&str, &[&str])],
        finder: &Finder,
        shell_path: Option<&str>,
    ) -> Result<Terminal, CoreError> {
        let mut words = words_of(own);
        // `C:\Program Files\…` is one program, with or without quotes around it.
        if words.len() > 1 && finder.locate(own.trim(), shell_path).is_some() {
            words = vec![own.trim().to_string()];
        }
        if let Some(program) = words.first_mut() {
            let found = finder.locate(program, shell_path).ok_or_else(|| {
                CoreError::invalid(format!("The terminal {program} wasn't found. Change it in Settings › Agents."))
            })?;
            *program = found.to_string_lossy().into_owned();
            return Ok(Terminal::Commands(vec![words]));
        }
        let found = Terminal::known(known, finder, shell_path);
        if found.is_empty() {
            return Err(CoreError::invalid(
                "No terminal was found. Give the command that opens yours in Settings › Agents.",
            ));
        }
        Ok(Terminal::Commands(found))
    }

    /// Those of `known` that are here, with their words.
    fn known(known: &[(&str, &[&str])], finder: &Finder, shell_path: Option<&str>) -> Vec<Vec<String>> {
        let here = known.iter().filter_map(|(program, words)| {
            let program = finder.locate(program, shell_path)?.to_string_lossy().into_owned();
            Some(std::iter::once(program).chain(words.iter().map(|word| word.to_string())).collect())
        });
        here.collect()
    }

    /// Runs `helper agents open file` in a new window.
    fn open(&self, helper: &Path, file: &Path) -> Result<(), CoreError> {
        match self {
            Terminal::App(app) => open_script(app, helper, file),
            Terminal::Console(commands) => {
                // Windows Terminal takes a `;` for the end of a command.
                let plain = |path: &Path| PathBuf::from(path.to_string_lossy().replace(';', r"\;"));
                if in_one_of(commands, &plain(helper), &plain(file)).is_ok() {
                    return Ok(());
                }
                let mut command = Command::new(helper);
                command.args(["agents", "open"]).arg(file);
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut command, 0x10); // a new console
                command.spawn()?;
                Ok(())
            }
            Terminal::Commands(commands) => in_one_of(commands, helper, file)
                .map_err(|problem| CoreError::invalid(format!("The terminal didn't open: {problem}"))),
        }
    }
}

/// The first word may be in quotes, for a path with spaces in it.
fn words_of(own: &str) -> Vec<String> {
    let own = own.trim();
    let quoted = own.strip_prefix('"').and_then(|rest| rest.split_once('"'));
    let (first, rest) = quoted.map_or((None, own), |(program, rest)| (Some(program.to_string()), rest));
    first.into_iter().chain(rest.split_whitespace().map(str::to_string)).collect()
}

/// Opens the first of these terminals that works, or says what was wrong with the last.
fn in_one_of(commands: &[Vec<String>], helper: &Path, file: &Path) -> Result<(), String> {
    let mut problem = String::from("none was found");
    for words in commands {
        let mut command = Command::new(&words[0]);
        command.args(&words[1..]).arg(helper).args(["agents", "open"]).arg(file);
        match start_window(command) {
            Ok(()) => return Ok(()),
            Err(error) => problem = format!("{} {error}", words[0]),
        }
    }
    Err(problem)
}

/// Starts a terminal that outlives Mugen. Some stay until their window closes and some hand over and
/// end, so only one that fails at once counts as failed.
fn start_window(mut command: Command) -> Result<(), String> {
    super::find::detach(&mut command);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = super::find::spawn(&mut command).map_err(|error| format!("couldn't start: {error}"))?;
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("ended with {status}")),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // Waited for on the side, so it doesn't stay behind as a finished process.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn open_script(app: &str, helper: &Path, file: &Path) -> Result<(), CoreError> {
    let script = file.with_file_name(SCRIPT);
    let line = format!("#!/bin/sh\nexec {} agents open {}\n", quoted(helper), quoted(file));
    std::fs::write(&script, line)?;
    #[cfg(unix)]
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    let mut command = Command::new("/usr/bin/open");
    if !app.is_empty() {
        command.args(["-a", app]);
    }
    let answer = command.arg(&script).stdin(Stdio::null()).output()?;
    if answer.status.success() {
        return Ok(());
    }
    let app = if app.is_empty() { "The terminal" } else { app };
    Err(CoreError::invalid(format!("{app} didn't open: {}", String::from_utf8_lossy(&answer.stderr).trim())))
}

/// One word for the shell, whatever the path has in it. Only paths Mugen made or runs from come here.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(folder: &Path) -> Launch {
        Launch {
            name: "Claude Code".into(),
            program: "claude".into(),
            args: vec!["Say \"hi\" to `whoami` $(id)\n'now'".into()],
            brief: None,
            folder: folder.to_string_lossy().into_owned(),
            env: vec![("OPENBOARD_ACTOR".into(), "claude".into())],
            run: "a".into(),
            store: None,
        }
    }

    #[test]
    fn a_start_is_kept_as_written_and_read_once() {
        let start = launch(Path::new("/work"));
        let file = start.save().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.parent().unwrap().metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(Launch::take(&file).unwrap(), start);
        assert!(!file.parent().unwrap().exists());
        assert!(Launch::take(&file).unwrap_err().to_string().contains("used already"));
    }

    #[test]
    fn a_folder_that_is_gone_starts_nothing() {
        let gone = std::env::temp_dir().join(format!("mugen-gone-{}", uuid::Uuid::new_v4()));
        assert!(launch(&gone).run_here().unwrap_err().to_string().contains("is gone"));
    }

    #[test]
    fn a_brief_is_not_put_where_a_script_would_misread_its_path() {
        let at = |path: &str| BriefFile { path: path.into(), text: String::new() }.pointer();
        assert!(at(r"C:\Users\Ama & Ben (home)\AppData\Roaming\Mugen\AgentRuns\a.md").is_ok());
        assert!(at(r"C:\100%\a.md").unwrap_err().to_string().contains(".exe"));
    }

    #[test]
    fn your_own_terminal_may_stand_in_a_folder_with_spaces() {
        assert_eq!(
            words_of(r#" "C:\Program Files\Alacritty\alacritty.exe"  -e "#),
            [r"C:\Program Files\Alacritty\alacritty.exe", "-e"]
        );
        assert_eq!(words_of("kitty -1"), ["kitty", "-1"]);
        assert!(words_of(" ").is_empty());
    }

    /// An agent as npm installs it on Windows: a script. It copies what it can read at the brief's place.
    #[cfg(unix)]
    #[test]
    fn a_script_finds_its_brief_in_a_file_that_goes_with_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("mugen script {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("agent.cmd");
        let brief = BriefFile { path: folder.join("runs/a.md"), text: "Fix \"%PATH%\" & more\nnow".into() };
        std::fs::write(&program, "#!/bin/sh\ncp runs/a.md said\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = Launch {
            program: program.to_string_lossy().into(),
            args: vec![brief.pointer().unwrap()],
            brief: Some(brief.clone()),
            ..launch(&folder)
        };
        assert_eq!(start.run(None).unwrap(), Some(0));
        assert_eq!(std::fs::read_to_string(folder.join("said")).unwrap(), brief.text);
        assert!(!brief.path.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(windows)]
    mod on_windows {
        use super::*;

        /// Writes down its words, then starts another program and waits, when it's told to.
        const FAKE: &str = r#"
            use std::{env, fs, process, thread, time::Duration};
            fn main() {
                let words: Vec<String> = env::args().skip(1).collect();
                if words.first().is_some_and(|word| word == "--wait") {
                    thread::sleep(Duration::from_secs(60));
                    return;
                }
                fs::write("said.new", words.join("\u{1}")).unwrap();
                if let Ok(other) = env::var("FAKE_STARTS") {
                    process::Command::new(other).arg("--wait").spawn().unwrap();
                }
                fs::rename("said.new", "said").unwrap();
                if env::var("FAKE_STARTS").is_ok() {
                    thread::sleep(Duration::from_secs(60));
                }
            }
        "#;
        const BRIEF: &str = "Fix \"quotes\" & %PATH% ^ (now)\nand 'this' | more";

        /// `agent.exe`, and `agent.cmd` as npm writes them: it hands its words on with `%*`.
        fn fakes() -> PathBuf {
            let folder = std::env::temp_dir().join(format!("mugen fakes {}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("agent.rs"), FAKE).unwrap();
            let made = Command::new("rustc").current_dir(&folder).args(["--edition", "2024", "agent.rs"]).status();
            assert!(made.unwrap().success());
            std::fs::copy(folder.join("agent.exe"), folder.join("other.exe")).unwrap();
            let script = "@ECHO off\r\nSETLOCAL\r\nendLocal & goto #_undefined_# 2>NUL || \
                          title %COMSPEC% & \"%~dp0\\agent.exe\" %*\r\n";
            std::fs::write(folder.join("agent.cmd"), script).unwrap();
            folder
        }

        #[test]
        fn a_program_gets_the_brief_and_a_script_the_place_of_it() {
            let folder = fakes();
            let said = |start: Launch| {
                assert_eq!(start.run(None).unwrap(), Some(0));
                let said = std::fs::read_to_string(folder.join("said")).unwrap();
                said.split('\u{1}').map(str::to_string).collect::<Vec<_>>()
            };
            let at = |name: &str| folder.join(name).to_string_lossy().into_owned();
            let words = |last: &str| vec!["--session-id".to_string(), "s-1".into(), last.into()];
            let start = Launch { program: at("agent.exe"), args: words(BRIEF), ..launch(&folder) };
            assert_eq!(said(start), words(BRIEF));
            let brief = BriefFile { path: folder.join("Ama & Ben (home).md"), text: BRIEF.into() };
            let pointer = brief.pointer().unwrap();
            let start =
                Launch { program: at("agent.cmd"), args: words(&pointer), brief: Some(brief), ..launch(&folder) };
            assert_eq!(said(start), words(&pointer));
            std::fs::remove_dir_all(&folder).unwrap();
        }

        #[test]
        fn stopping_ends_what_the_agent_started_too() {
            let folder = fakes();
            let store = ProjectStore::open(folder.join("b.sqlite").to_string_lossy().into()).unwrap();
            let start = Launch {
                program: folder.join("agent.cmd").to_string_lossy().into(),
                args: vec!["go".into()],
                env: vec![("FAKE_STARTS".into(), folder.join("other.exe").to_string_lossy().into())],
                ..launch(&folder)
            };
            let alive = Alive::hold(&store, "a").unwrap().unwrap();
            std::thread::scope(|scope| {
                let running = scope.spawn(|| start.run(Some(&alive)));
                let until = Instant::now() + Duration::from_secs(20);
                while !folder.join("said").exists() {
                    assert!(Instant::now() < until && !running.is_finished(), "it never started");
                    std::thread::sleep(Duration::from_millis(50));
                }
                assert!(std::fs::remove_file(folder.join("other.exe")).is_err(), "the other one runs");
                assert!(runs::ask_to_stop(&store, "a").unwrap());
                assert_eq!(running.join().unwrap().unwrap(), None);
            });
            // Windows lets go of a program's file a moment after it ended.
            let until = Instant::now() + Duration::from_secs(5);
            while std::fs::remove_file(folder.join("other.exe")).is_err() {
                assert!(Instant::now() < until, "the other one still runs");
                std::thread::sleep(Duration::from_millis(50));
            }
            drop((alive, store));
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }

    #[test]
    fn a_path_is_one_word_for_the_shell() {
        assert_eq!(quoted(Path::new("/it's/my $(x) app")), r"'/it'\''s/my $(x) app'");
    }

    #[test]
    fn without_a_terminal_it_says_where_to_give_one() {
        let finder =
            Finder { path: "".into(), usual: vec![], home: "/none".into(), shell: None, limit: Duration::from_secs(1) };
        let find = |own: &str| Terminal::command(own, LINUX, &finder, None).unwrap_err().to_string();
        assert!(find("").contains("Settings › Agents"));
        assert!(find("no-such-terminal -e").contains("no-such-terminal wasn't found"));
    }

    /// A stand-in terminal that writes down what it was asked to run.
    #[cfg(unix)]
    #[test]
    fn the_next_terminal_is_tried_when_one_fails() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("mugen terminals {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = |name: &str, script: &str| {
            std::fs::write(folder.join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(folder.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        program("broken", "exit 4");
        program("works", "for word; do echo \"$word\"; done > \"$(dirname \"$0\")/said\"");
        let finder = Finder {
            path: folder.clone().into_os_string(),
            usual: vec![],
            home: folder.clone(),
            shell: None,
            limit: Duration::from_secs(1),
        };
        let terminal = Terminal::command("", &[("broken", &["-e"]), ("works", &["-e"])], &finder, None).unwrap();
        terminal.open(Path::new("/my apps/mugen"), Path::new("/tmp/a b/start.json")).unwrap();
        let said = std::fs::read_to_string(folder.join("said")).unwrap();
        assert_eq!(said, "-e\n/my apps/mugen\nagents\nopen\n/tmp/a b/start.json\n");
        let broken = Terminal::command("", &[("broken", &[])], &finder, None).unwrap();
        assert!(broken.open(Path::new("/x"), Path::new("/y")).unwrap_err().to_string().contains("didn't open"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
