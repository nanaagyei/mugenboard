//! Setting up the `mugen` command from the app, for people who installed it from a download.
//!
//! It makes links in `~/.local/bin`, as `mac/build.sh` and `linux/install.sh` do. What is there already
//! and isn't ours stays, whatever it is: `openboard` may be OpenBoard's own. The person's shell files are
//! never touched; when the folder isn't on their PATH, they get the line to add. On Windows the command is
//! a folder beside the app, which the app puts on the PATH itself.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// The command and its first name.
const NAMES: [&str; 2] = ["mugen", "openboard"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum CommandState {
    /// Typing `mugen` runs this app's command.
    Ready,
    /// It's there, but the folder isn't on the PATH.
    NotOnPath,
    Missing,
    /// Another program has the name; it's left alone.
    Taken,
    /// The app runs from a place that goes away, such as the disk image.
    CantInstall,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct CommandSetup {
    pub state: CommandState,
    /// Where the command is or would be.
    pub path: String,
    /// What people read about it.
    pub line: String,
    /// What to add to the shell's settings, or empty.
    pub fix: String,
}

struct Setup {
    /// `~/.local/bin`
    folder: PathBuf,
    /// The running app's own command. `None` where a link to it wouldn't last.
    program: Option<PathBuf>,
}

/// The command inside the app that runs from `executable`: a link in the bundle on the Mac, the
/// executable itself on Linux.
fn program_of(executable: &Path) -> Option<PathBuf> {
    // macOS runs a download that wasn't moved from a random folder; a disk image is ejected.
    let goes_away = executable.starts_with("/Volumes") || executable.to_string_lossy().contains("/AppTranslocation/");
    if goes_away {
        return None;
    }
    let contents = executable.parent()?.parent()?;
    let helper = contents.join("Helpers").join(NAMES[0]);
    Some(if contents.ends_with("Contents") { helper } else { executable.to_path_buf() })
}

impl Setup {
    fn here() -> Setup {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let chosen = std::env::var_os("XDG_BIN_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
        let folder = chosen.filter(|_| !cfg!(target_os = "macos")).unwrap_or_else(|| home.join(".local/bin"));
        Setup { folder, program: std::env::current_exe().ok().and_then(|at| program_of(&at)) }
    }

    /// The program a link to `name` runs: on the Mac each name has its own link in the bundle.
    fn target(&self, name: &str) -> Option<PathBuf> {
        let program = self.program.as_ref()?;
        let is_in_app = program.parent().is_some_and(|folder| folder.ends_with("Contents/Helpers"));
        Some(if is_in_app { program.with_file_name(name) } else { program.clone() })
    }

    /// Whether what is at `place` is this app's command, or a link to a Mugen that was moved.
    fn is_ours(&self, place: &Path) -> bool {
        let same = |target: &Path| place.canonicalize().is_ok_and(|at| target.canonicalize().is_ok_and(|to| at == to));
        self.program.as_deref().is_some_and(same)
            || std::fs::read_link(place).is_ok_and(|to| to.to_string_lossy().contains("/Mugen.app/"))
    }

    /// Something is there, a link to nowhere included.
    fn is_there(place: &Path) -> bool {
        place.symlink_metadata().is_ok()
    }

    fn state(&self, path: &[PathBuf]) -> CommandSetup {
        let place = self.folder.join(NAMES[0]);
        let shown = place.to_string_lossy().into_owned();
        let answer = |state, line: String, fix: String| CommandSetup { state, path: shown.clone(), line, fix };
        if Setup::is_there(&place) && !self.is_ours(&place) {
            let line = format!("Another program is at {shown}. Mugen leaves it alone.");
            return answer(CommandState::Taken, line, String::new());
        }
        let works = place.exists() && self.is_ours(&place);
        if self.program.is_none() && !works {
            let line = "Move Mugen to your Applications folder and open it there first.".to_string();
            return answer(CommandState::CantInstall, line, String::new());
        }
        if !works {
            let line = "For the terminal, and for agents such as Claude and Codex.".to_string();
            return answer(CommandState::Missing, line, String::new());
        }
        match path.iter().map(|folder| folder.join(NAMES[0])).find(|at| at.is_file()) {
            Some(first) if self.is_ours(&first) => {
                answer(CommandState::Ready, format!("Installed at {shown}."), String::new())
            }
            Some(first) => {
                let line = format!("Installed, but typing mugen runs {} instead.", first.display());
                answer(CommandState::Taken, line, String::new())
            }
            None => {
                let folder = self.folder.to_string_lossy();
                let line =
                    format!("Installed, but the terminal doesn't look in {folder} yet. Add this to its settings:");
                answer(CommandState::NotOnPath, line, format!("export PATH=\"{folder}:$PATH\""))
            }
        }
    }

    #[cfg(unix)]
    fn install(&self) -> Result<(), CoreError> {
        let failed =
            |error: std::io::Error| CoreError::invalid(format!("Couldn't write to {}: {error}", self.folder.display()));
        std::fs::create_dir_all(&self.folder).map_err(failed)?;
        for name in NAMES {
            let place = self.folder.join(name);
            let Some(target) = self.target(name) else { continue };
            if place == target || Setup::is_there(&place) && !self.is_ours(&place) {
                continue;
            }
            // Never a program itself, only links; and beside it first, so it's never missing.
            if place.symlink_metadata().is_ok_and(|there| !there.file_type().is_symlink()) {
                continue;
            }
            let beside = self.folder.join(format!(".{name}-{}", std::process::id()));
            std::os::unix::fs::symlink(&target, &beside).map_err(failed)?;
            if let Err(error) = std::fs::rename(&beside, &place) {
                let _ = std::fs::remove_file(&beside);
                return Err(failed(error));
            }
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn install(&self) -> Result<(), CoreError> {
        Err(CoreError::invalid("On Windows the app sets the command up itself."))
    }
}

/// The folders a new terminal looks in: an app started from the Dock doesn't have them all.
fn search_path() -> Vec<PathBuf> {
    let finder = crate::agents::find::Finder::here();
    let asked = finder.ask_shell();
    let path = if asked.is_empty() { finder.path } else { asked.into() };
    std::env::split_paths(&path).filter(|folder| folder.is_absolute()).collect()
}

/// How the command stands. It asks the login shell for its PATH: not on the window's thread.
#[uniffi::export]
pub fn command_setup() -> CommandSetup {
    Setup::here().state(&search_path())
}

/// Makes the links, only where nothing else is, and answers how it stands then.
#[uniffi::export]
pub fn install_command() -> Result<CommandSetup, CoreError> {
    let (setup, path) = (Setup::here(), search_path());
    let before = setup.state(&path);
    if matches!(before.state, CommandState::Taken | CommandState::CantInstall) {
        return Err(CoreError::invalid(before.line));
    }
    setup.install()?;
    Ok(setup.state(&path))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("mugen-setup-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    /// An app bundle with its command, as `mac/build.sh` makes it.
    fn bundle(at: &Path) -> PathBuf {
        let contents = at.join("Mugen.app/Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::create_dir_all(contents.join("Helpers")).unwrap();
        fs::write(contents.join("MacOS/Mugen"), "app").unwrap();
        for name in NAMES {
            symlink("../MacOS/Mugen", contents.join("Helpers").join(name)).unwrap();
        }
        contents.join("MacOS/Mugen")
    }

    #[test]
    fn a_download_gets_both_names_and_the_line_for_the_path() {
        let root = folder();
        let app = bundle(&root);
        let setup = Setup { folder: root.join("home/.local/bin"), program: program_of(&app) };
        assert_eq!(setup.state(&[]).state, CommandState::Missing);
        setup.install().unwrap();
        for name in NAMES {
            let inside = root.join("Mugen.app/Contents/Helpers").join(name);
            assert_eq!(fs::read_link(setup.folder.join(name)).unwrap(), inside);
        }
        let state = setup.state(&[root.join("elsewhere")]);
        assert_eq!(state.state, CommandState::NotOnPath);
        assert_eq!(state.fix, format!("export PATH=\"{}:$PATH\"", setup.folder.display()));
        assert_eq!(setup.state(std::slice::from_ref(&setup.folder)).state, CommandState::Ready);

        // The app was moved: its old links lead nowhere, and are ours to renew.
        let moved = root.join("moved");
        fs::create_dir_all(&moved).unwrap();
        fs::rename(root.join("Mugen.app"), moved.join("Mugen.app")).unwrap();
        let setup = Setup { program: program_of(&moved.join("Mugen.app/Contents/MacOS/Mugen")), ..setup };
        assert_eq!(setup.state(std::slice::from_ref(&setup.folder)).state, CommandState::Missing);
        setup.install().unwrap();
        assert_eq!(setup.state(std::slice::from_ref(&setup.folder)).state, CommandState::Ready);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_programs_command_is_left_alone() {
        let root = folder();
        let setup = Setup { folder: root.join("bin"), program: program_of(&bundle(&root)) };
        fs::create_dir_all(&setup.folder).unwrap();
        // OpenBoard's own command, and a link of someone's to nowhere.
        fs::write(setup.folder.join("openboard"), "theirs").unwrap();
        setup.install().unwrap();
        assert_eq!(fs::read_to_string(setup.folder.join("openboard")).unwrap(), "theirs");
        assert_eq!(setup.state(std::slice::from_ref(&setup.folder)).state, CommandState::Ready);

        fs::remove_file(setup.folder.join("mugen")).unwrap();
        symlink("/nowhere/mugen", setup.folder.join("mugen")).unwrap();
        assert_eq!(setup.state(&[]).state, CommandState::Taken);
        setup.install().unwrap();
        assert_eq!(fs::read_link(setup.folder.join("mugen")).unwrap(), Path::new("/nowhere/mugen"));

        // One that comes first on the PATH is told.
        fs::remove_file(setup.folder.join("mugen")).unwrap();
        setup.install().unwrap();
        let first = root.join("first");
        fs::create_dir_all(&first).unwrap();
        fs::write(first.join("mugen"), "theirs").unwrap();
        assert_eq!(setup.state(&[first, setup.folder.clone()]).state, CommandState::Taken);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn on_linux_the_executable_is_the_command() {
        let root = folder();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        // install.sh put the program itself there: it must never become a link to itself.
        fs::write(bin.join("mugen"), "app").unwrap();
        let setup = Setup { folder: bin.clone(), program: program_of(&bin.join("mugen")) };
        assert_eq!(setup.state(std::slice::from_ref(&bin)).state, CommandState::Ready);
        setup.install().unwrap();
        assert_eq!(fs::read_to_string(bin.join("mugen")).unwrap(), "app");
        assert_eq!(fs::read_link(bin.join("openboard")).unwrap(), bin.join("mugen"));

        // Unpacked elsewhere, beside an installed one: that one stays.
        fs::write(root.join("mugen"), "download").unwrap();
        let other = Setup { folder: bin.clone(), program: program_of(&root.join("mugen")) };
        assert_eq!(other.state(&[]).state, CommandState::Taken);
        other.install().unwrap();
        assert_eq!(fs::read_to_string(bin.join("mugen")).unwrap(), "app");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_links_to_a_disk_image() {
        for gone in [
            "/Volumes/Mugen/Mugen.app/Contents/MacOS/Mugen",
            "/private/var/folders/x/AppTranslocation/1/d/Mugen.app/Contents/MacOS/Mugen",
        ] {
            let setup = Setup { folder: "/nowhere/bin".into(), program: program_of(Path::new(gone)) };
            assert_eq!(setup.state(&[]).state, CommandState::CantInstall);
        }
    }
}
