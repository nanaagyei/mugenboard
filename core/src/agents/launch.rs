//! Starting an agent in the person's terminal. The terminal runs `mugen agents open FILE`, which
//! reads what to start from a private file: no shell line is ever made from a task's text.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::find::Finder;
use super::runs::{self, Alive};
use crate::error::CoreError;
use crate::store::ProjectStore;

/// One start of an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Launch {
    /// The agent's name as people see it.
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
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
            runs::opened(&store, &self.run)?;
        }
        let result = self.run(alive.as_ref());
        if let Some(store) = store()? {
            let (code, problem) = match &result {
                Ok(code) => (*code, self.problem(*code).unwrap_or_default()),
                Err(error) => (None, error.to_string()),
            };
            runs::ended(&store, &self.run, code, &problem)?;
        }
        let was_stopped = alive.as_ref().is_some_and(Alive::should_stop);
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
        let mut command = Command::new(&self.program);
        command.args(&self.args).current_dir(&self.folder).envs(self.env.iter().cloned());
        #[cfg(unix)]
        let _keys = keys_for_child(&mut command);
        let mut child = super::find::spawn(&mut command)
            .map_err(|error| CoreError::invalid(format!("{} couldn't start ({}): {error}", self.name, self.program)))?;
        let mut asked: Option<Instant> = None;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(status.code());
            }
            match asked {
                None if alive.is_some_and(Alive::should_stop) => {
                    asked = Some(Instant::now());
                    ask_to_end(&mut child);
                }
                Some(at) if at.elapsed() > Duration::from_secs(5) => child.kill()?,
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Writes it to a folder only this person can read. Its opener removes the folder.
    fn save(&self) -> Result<PathBuf, CoreError> {
        let folder = std::env::temp_dir().join(format!("mugen-agent-{}", uuid::Uuid::new_v4()));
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

/// Lets it put its things in order first, where the system has a way to ask.
fn ask_to_end(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(id @ 2..) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a plain system call; the child hasn't been waited for, so the id is still its own.
        unsafe { libc::kill(id, libc::SIGTERM) };
    }
    #[cfg(not(unix))]
    let _ = child.kill();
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

/// How to open a terminal here.
#[derive(Debug)]
pub(super) enum Terminal {
    /// On a Mac: the app, or empty for the one that opens scripts.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    App(String),
    /// Commands to try in turn; what to run goes after their words.
    #[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
    Commands(Vec<Vec<String>>),
    /// On Windows: a console window of its own, in the terminal the person chose there.
    #[cfg_attr(not(windows), allow(dead_code))]
    Console,
}

impl Terminal {
    /// `own` is the person's choice: an app's name on a Mac, elsewhere a command such as `kitty -1`.
    pub fn find(own: &str, finder: &Finder, shell_path: Option<&str>) -> Result<Terminal, CoreError> {
        if cfg!(target_os = "macos") {
            return Ok(Terminal::App(own.trim().into()));
        }
        if cfg!(windows) {
            return Ok(Terminal::Console);
        }
        Terminal::command(own, LINUX, finder, shell_path)
    }

    fn command(
        own: &str,
        known: &[(&str, &[&str])],
        finder: &Finder,
        shell_path: Option<&str>,
    ) -> Result<Terminal, CoreError> {
        let mut words: Vec<String> = own.split_whitespace().map(str::to_string).collect();
        if let Some(program) = words.first_mut() {
            let found = finder.locate(program, shell_path).ok_or_else(|| {
                CoreError::invalid(format!("The terminal {program} wasn't found. Change it in Settings › Agents."))
            })?;
            *program = found.to_string_lossy().into_owned();
            return Ok(Terminal::Commands(vec![words]));
        }
        let found: Vec<Vec<String>> = known
            .iter()
            .filter_map(|(program, words)| {
                let program = finder.locate(program, shell_path)?.to_string_lossy().into_owned();
                Some(std::iter::once(program).chain(words.iter().map(|word| word.to_string())).collect())
            })
            .collect();
        if found.is_empty() {
            return Err(CoreError::invalid(
                "No terminal was found. Give the command that opens yours in Settings › Agents.",
            ));
        }
        Ok(Terminal::Commands(found))
    }

    /// Runs `helper agents open file` in a new window.
    fn open(&self, helper: &Path, file: &Path) -> Result<(), CoreError> {
        match self {
            Terminal::App(app) => open_script(app, helper, file),
            Terminal::Console => {
                let mut command = Command::new(helper);
                command.args(["agents", "open"]).arg(file);
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut command, 0x10); // a new console
                command.spawn()?;
                Ok(())
            }
            Terminal::Commands(commands) => {
                let mut problem = String::new();
                for words in commands {
                    let mut command = Command::new(&words[0]);
                    command.args(&words[1..]).arg(helper).args(["agents", "open"]).arg(file);
                    match start_window(command) {
                        Ok(()) => return Ok(()),
                        Err(error) => problem = format!("{} {error}", words[0]),
                    }
                }
                Err(CoreError::invalid(format!("The terminal didn't open: {problem}")))
            }
        }
    }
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
