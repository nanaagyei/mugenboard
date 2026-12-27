//! Looking for a program and asking its version. An app started from the Dock or a launcher doesn't
//! get the PATH of the person's shell, so the usual places are looked at too, and then the login
//! shell is asked once.

use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::{AgentProfile, AgentTool, AgentToolState, is_built_in};

/// Around the shell's PATH, since a shell may greet before it answers.
const MARK: &str = "__MUGEN_PATH__";

pub(super) struct Finder {
    /// This process's PATH.
    pub path: OsString,
    pub usual: Vec<PathBuf>,
    pub home: PathBuf,
    pub shell: Option<PathBuf>,
    /// How long a program may take to say its version.
    pub limit: Duration,
}

impl Finder {
    pub fn here() -> Finder {
        let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = std::env::var_os(variable).map(PathBuf::from).unwrap_or_default();
        let mut usual: Vec<PathBuf> =
            [".local/bin", ".opencode/bin", ".volta/bin", ".npm-global/bin", ".bun/bin", ".claude/local"]
                .map(|folder| home.join(folder))
                .into();
        if cfg!(windows) {
            usual.extend(std::env::var_os("APPDATA").map(|folder| PathBuf::from(folder).join("npm")));
            // Programs from the Store, Windows Terminal among them.
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
            usual.extend(local.map(|folder| folder.join(r"Microsoft\WindowsApps")));
        } else {
            usual.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        let shell = if cfg!(windows) { None } else { std::env::var_os("SHELL").map(PathBuf::from) };
        Finder {
            path: std::env::var_os("PATH").unwrap_or_default(),
            usual,
            home,
            shell: shell.filter(|shell| shell.is_absolute()),
            limit: Duration::from_secs(3),
        }
    }

    fn folders(&self, shell_path: Option<&str>) -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = Vec::new();
        let shell = shell_path.map(OsString::from).unwrap_or_default();
        let all =
            std::env::split_paths(&self.path).chain(self.usual.iter().cloned()).chain(std::env::split_paths(&shell));
        // Only full paths: a relative one would mean another program in another folder.
        for folder in all.filter(|folder| folder.is_absolute()) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// The PATH to start an agent with: it may need others, such as `node`.
    pub fn search_path(&self, shell_path: Option<&str>) -> OsString {
        std::env::join_paths(self.folders(shell_path)).unwrap_or_else(|_| self.path.clone())
    }

    /// The full path of a program given by name, by path, or from the home folder (`~/…`).
    pub fn locate(&self, program: &str, shell_path: Option<&str>) -> Option<PathBuf> {
        let given = match program.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => PathBuf::from(program),
        };
        if given.is_absolute() {
            return with_extensions(given).into_iter().find(|path| is_program(path));
        }
        let folders = self.folders(shell_path);
        folders.into_iter().flat_map(|folder| with_extensions(folder.join(program))).find(|path| is_program(path))
    }

    /// The PATH of the person's login shell, or empty when it doesn't answer in time.
    pub fn ask_shell(&self) -> String {
        let Some(shell) = &self.shell else { return String::new() };
        let mut command = Command::new(shell);
        // Interactive too: many people set their PATH in the file only an interactive shell reads.
        // The marks are words of their own: `$PATH` followed by letters would name another variable.
        command.args(["-ilc", &format!("printf %s {MARK} \"$PATH\" {MARK}")]).current_dir(std::env::temp_dir());
        let Ok(answer) = run(command, self.limit.max(Duration::from_secs(5))) else { return String::new() };
        answer.out.split(MARK).nth(1).unwrap_or_default().into()
    }

    /// Whether the program found at `at` works, asked by its version.
    pub fn examine(&self, profile: &AgentProfile, at: Option<PathBuf>, path: &OsString) -> AgentTool {
        let mut tool = AgentTool {
            id: profile.id.clone(),
            name: profile.name.clone(),
            state: AgentToolState::Missing,
            version: String::new(),
            program: profile.program.clone(),
            problem: String::new(),
            is_custom: !is_built_in(&profile.id),
        };
        let Some(at) = at else { return tool };
        tool.program = at.to_string_lossy().into_owned();
        tool.state = AgentToolState::Installed;
        if profile.version.is_empty() {
            return tool;
        }
        let mut command = Command::new(&at);
        // Not in a project's folder, where a tool may read or write settings.
        command.args(&profile.version).env("PATH", path).current_dir(std::env::temp_dir());
        let problem = match run(command, self.limit) {
            Ok(Answer { code: Some(0), out, err }) => {
                tool.version = version_in(&out).or_else(|| version_in(&err)).unwrap_or_default();
                return tool;
            }
            Ok(Answer { code: None, .. }) => {
                format!("It didn't answer within {} seconds.", self.limit.as_secs_f32().ceil())
            }
            Ok(Answer { code: Some(code), out, err }) => {
                let said = err.lines().chain(out.lines()).map(str::trim).find(|line| !line.is_empty());
                let said: String = said.unwrap_or_default().chars().take(160).collect();
                match said.as_str() {
                    "" => format!("It ended with exit code {code}."),
                    said => format!("It ended with exit code {code}: {said}"),
                }
            }
            Err(error) => format!("It couldn't start: {error}"),
        };
        tool.state = AgentToolState::NotWorking;
        tool.problem = problem;
        tool
    }
}

/// On Windows a program's file has an ending its name leaves out.
fn with_extensions(path: PathBuf) -> Vec<PathBuf> {
    if !cfg!(windows) || path.extension().is_some() {
        return vec![path];
    }
    ["exe", "cmd", "bat"].map(|ending| path.with_extension(ending)).into()
}

/// Whether it's a script that `cmd` runs, as npm makes for every tool. `cmd` reads the words after it a
/// second time, so `%PATH%` or a quote in one would mean something there.
pub(super) fn is_batch(program: &str) -> bool {
    let ending = Path::new(program).extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("cmd") || ending.eq_ignore_ascii_case("bat"))
}

pub(super) fn is_program(path: &Path) -> bool {
    // A program from the Windows Store is a link that can be started but not opened.
    let file = path.metadata().or_else(|error| if cfg!(windows) { path.symlink_metadata() } else { Err(error) });
    let Ok(file) = file else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.is_file() && file.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    file.is_file()
}

/// The first word that reads like a version: `2.1.358 (Claude Code)`, `opencode v2.6.6`.
fn version_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|word| word.trim_start_matches('v').trim_end_matches([',', ')', ';']))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.'))
        .map(str::to_string)
}

struct Answer {
    /// Nothing when it was stopped for taking too long.
    code: Option<i32>,
    out: String,
    err: String,
}

/// Runs a program that only has something to say: no input, a time limit, and what it started ends
/// with it.
fn run(mut command: Command, limit: Duration) -> std::io::Result<Answer> {
    detach(&mut command);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(&mut command)?;
    let (out, err) = (reading(child.stdout.take()), reading(child.stderr.take()));
    let deadline = Instant::now() + limit;
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status.code().unwrap_or(-1));
        }
        if Instant::now() >= deadline {
            stop(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    // Something it left behind may hold its output open; what came until now is enough.
    let text = |from: mpsc::Receiver<Vec<u8>>| {
        let mut bytes = Vec::new();
        let until = Instant::now() + Duration::from_millis(300);
        while let Ok(more) = from.recv_timeout(until.saturating_duration_since(Instant::now())) {
            bytes.extend(more);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(Answer { code, out: text(out), err: text(err) })
}

/// Reads on a thread of its own, up to 64 KB, so a full pipe never holds the program up.
fn reading(from: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut from) = from {
        std::thread::spawn(move || {
            let (mut buffer, mut kept) = ([0; 4096], 0);
            while let Ok(count @ 1..) = from.read(&mut buffer) {
                kept += count;
                if kept <= 64 * 1024 && sender.send(buffer[..count].to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    receiver
}

/// Starts a program, waiting a moment for one that is just being updated and can't start.
pub(super) fn spawn(command: &mut Command) -> std::io::Result<Child> {
    for _ in 0..20 {
        match command.spawn() {
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {}
            spawned => return spawned,
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    command.spawn()
}

/// Gives the program a session of its own: it can be stopped with all it started, and a shell that
/// expects a terminal doesn't take over the one `mugen` runs in.
pub(super) fn detach(command: &mut Command) {
    #[cfg(unix)]
    // SAFETY: between fork and exec only setsid runs, which is allowed there.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(command, || {
            if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        });
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // no console window
}

/// Ends a program that hasn't been waited for yet, so its id is still its own.
pub(super) fn stop(child: &mut Child) {
    // Its whole group: a shell or a script may be waiting on something it started.
    #[cfg(unix)]
    if let Ok(group @ 2..) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a plain system call; `detach` made the child the leader of this group.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    crate::process::kill(child);
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::version_in;

    #[test]
    fn versions_read_from_what_each_tool_prints() {
        for (said, version) in [
            ("2.1.358 (Claude Code)", Some("2.1.358")),
            ("codex-cli 0.179.0", Some("0.179.0")),
            ("opencode v2.6.6\n", Some("2.6.6")),
            ("0.30.6", Some("0.30.6")),
            ("a tool", None),
        ] {
            assert_eq!(version_in(said).as_deref(), version, "{said}");
        }
    }
}
