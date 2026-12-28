//! A private Git repository as the way to travel. Everything in it is encrypted or a random number.
//!
//! ```text
//! mugen.json                          the format and the project's number
//! members/00000012.json               the member list, one entry each
//! changes/<computer>/00004/00004321.json   batches, a thousand to a folder
//! base/<computer>.json                a starting copy, the newest that computer made
//! requests/<computer>.json            requests to join
//! files/<ab>/<name>                   attachments, by the random names the changes know them by
//! ```
//!
//! Mugen uses the `git` on this computer with the person's own sign-in. Its copy is bare: files are
//! never laid out on the disk, so a link, an odd path, a hook, or a filter in the repository has
//! nothing to act on, and only files with the names above are looked at, up to a size.
//!
//! Each computer writes only files of its own, except for the next entry of the member list. A push
//! goes through only if nobody pushed since, which is how a write based on an old list is refused.
//! What someone deletes or changes by hand is put back from the copy here.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::batch::{self, MAX_BATCH};
use super::sync::{Page, Put, Route};
use super::{crypto, files};
use crate::error::CoreError;

const FORMAT: u64 = 1;
const BRANCH: &str = "refs/heads/main";
/// The newest commit that was read and found whole.
const KNOWN: &str = "refs/mugen/known";
const FETCHED: &str = "refs/mugen/fetched";
/// How often to try again when others push at the same time.
const TRIES: usize = 8;
const MAX_FILE: u64 = MAX_BATCH as u64;
/// A page of batches: enough to go on quickly, not enough to fill the memory.
const PAGE: usize = 200;
const PAGE_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const NO_CONNECTION: &str = "Can't reach ";
pub(super) const BUSY: &str = "Others are sending a lot right now. Mugen tries again.";
const README: &str = "# A project shared with Mugen\n\nMugen writes these files. They are encrypted, and \
                      changing them by hand does nothing: Mugen puts them back.\n\nKeep this repository \
                      private. Whoever may push to it still has to be let in by an owner of the project.\n";

/// Files by their path: what Git calls the content, and its size.
type Files = BTreeMap<String, (String, u64)>;

#[derive(Default, Clone)]
struct Tree {
    /// The commit, empty while the repository is.
    tip: String,
    files: Files,
}

pub struct GitRoute {
    folder: PathBuf,
    address: String,
    tree: RefCell<Tree>,
}

/// What a push came to.
enum Pushed {
    Done,
    /// Someone else was first.
    Late,
}

impl GitRoute {
    /// The route to `address`, with its copy in `root`. Nothing is asked of the network yet.
    pub fn open(root: &Path, address: &str) -> Result<Self, CoreError> {
        let address = checked_address(address)?;
        let name = crypto::hash("mugen share git folder v1", &[address.as_bytes()]);
        let folder = root.join(format!("{}.git", &hex(&name.0)[..24]));
        let route = Self { folder, address, tree: RefCell::default() };
        if !route.folder.join("HEAD").exists() {
            std::fs::create_dir_all(&route.folder)?;
            route.git(&["init", "--bare", "--quiet", "--template=", "."], &[])??;
        }
        if let Ok(tip) = route.git(&["rev-parse", "--verify", "--quiet", KNOWN], &[])? {
            route.tree.replace(route.read_tree(&tip)?);
        }
        Ok(route)
    }

    /// The same for a repository that will hold a project from now on: it has to be empty.
    pub fn open_empty(root: &Path, address: &str) -> Result<Self, CoreError> {
        let route = Self::open(root, address)?;
        route.needs_empty()?;
        Ok(route)
    }

    fn needs_empty(&self) -> Result<(), CoreError> {
        let there = self.git(&["ls-remote", "--", &self.address], &[])?.map_err(|said| self.explain(&said))?;
        if !there.is_empty() {
            return Err(CoreError::invalid(
                "There is something in this repository already. Make a new, empty one, without a README, for the project.",
            ));
        }
        Ok(())
    }

    /// Whether a project can be shared through `address`, without writing anything there. Leaves
    /// nothing behind here either.
    pub fn try_out(root: &Path, address: &str) -> Result<(), CoreError> {
        let route = Self::open(root, address)?;
        let works = route.needs_empty().and_then(|()| {
            let wanted = format!("{}:{BRANCH}", route.commit(&Tree::default(), &[])?);
            let push = ["push", "--dry-run", "--porcelain", "--no-verify", "--", &route.address, &wanted];
            route.git(&push, &[])?.map(|_| ()).map_err(|said| route.explain(&said))
        });
        route.forget()?;
        works
    }

    /// Removes the copy here. What's in the repository stays.
    pub fn forget(self) -> Result<(), CoreError> {
        Ok(std::fs::remove_dir_all(&self.folder)?)
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    // MARK: Git

    /// Git in the copy. The outer error means it didn't run, the inner one is what it said.
    fn git(&self, args: &[&str], input: &[u8]) -> Result<Result<String, CoreErrorText>, CoreError> {
        let out = self.run(args, input, None)?;
        Ok(out.map(|out| String::from_utf8_lossy(&out).trim_end().to_string()))
    }

    fn run(
        &self,
        args: &[&str],
        input: &[u8],
        index: Option<&Path>,
    ) -> Result<Result<Vec<u8>, CoreErrorText>, CoreError> {
        let mut command = self.command(args);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        let mut child = command.spawn().map_err(|_| not_started())?;
        let stdin = child.stdin.take();
        // Written beside the reading, or both sides could wait for the other with full pipes.
        let output = std::thread::scope(|scope| {
            scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input)));
            child.wait_with_output()
        })?;
        if output.status.success() {
            return Ok(Ok(output.stdout));
        }
        let said = [output.stdout, output.stderr].map(|text| String::from_utf8_lossy(&text).into_owned()).concat();
        Ok(Err(CoreErrorText(said)))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command
            .args(["--no-pager", "--no-replace-objects", "-c", "core.hooksPath=/dev/null", "-c", "push.gpgSign=false"])
            .args(["-c", "push.followTags=false", "-c", "gc.autoDetach=false", "-c", "maintenance.auto=false"])
            .args(["-c", "fetch.fsckObjects=true", "-c", "fetch.recurseSubmodules=false"])
            // A server that stops answering doesn't hold the next round up for good.
            .args(["-c", "http.lowSpeedLimit=500", "-c", "http.lowSpeedTime=30"])
            .arg("--git-dir=.")
            .args(args)
            .current_dir(&self.folder)
            .env("LC_ALL", "C")
            // Nobody is there to answer a question.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
            .env("GIT_SSH_COMMAND", ssh())
            // Not the person's name and address: the repository doesn't need them.
            .env("GIT_AUTHOR_NAME", "Mugen")
            .env("GIT_AUTHOR_EMAIL", "mugen@localhost")
            .env("GIT_COMMITTER_NAME", "Mugen")
            .env("GIT_COMMITTER_EMAIL", "mugen@localhost")
            .env("TZ", "UTC")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// What Git said, in words for people.
    fn explain(&self, said: &CoreErrorText) -> CoreError {
        let place = host(&self.address);
        let text = said.0.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
        CoreError::invalid(if has(&["host key verification failed"]) {
            format!("This computer doesn't know {place} yet. Connect to it once with ssh, then try again.")
        } else if has(&["could not read username", "authentication failed", "permission denied (", "error: 401"]) {
            format!("Git isn't signed in to {place} on this computer. Sign in the way you do for your own code.")
        } else if has(&[
            "error: 403",
            "hook declined",
            "write access",
            "read-only",
            "protected branch",
            "not allowed to push",
        ]) || (has(&["permission to", "permission denied", "insufficient permission"]) && has(&["denied"]))
        {
            format!("You can't write to this repository on {place}. Ask whoever owns it for access.")
        } else if has(&["not found", "does not exist", "does not appear to be a git repository", "no such"]) {
            format!("This repository isn't on {place}, or you don't have access to it.")
        } else if has(&["could not resolve", "unable to access", "timed out", "connection", "unreachable", "hung up"]) {
            format!("{NO_CONNECTION}{place}. Mugen tries again.")
        } else {
            let last = said.0.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("it failed");
            format!("Git said: {}", last.trim_start_matches("fatal: "))
        })
    }

    // MARK: Reading

    /// The files of a commit that Mugen knows, and nothing else that may be in there.
    fn read_tree(&self, tip: &str) -> Result<Tree, CoreError> {
        let listed = self.git(&["ls-tree", "-r", "-l", "-z", "--full-tree", tip], &[])??;
        let mut files = Files::new();
        for line in listed.split('\0') {
            let Some((about, path)) = line.split_once('\t') else { continue };
            let about: Vec<&str> = about.split_whitespace().collect();
            let [mode, "blob", id, size] = about[..] else { continue };
            let Ok(size) = size.parse::<u64>() else { continue };
            if mode == "100644" && size <= largest(path) && is_ours(path) {
                files.insert(path.into(), (id.into(), size));
            }
        }
        Ok(Tree { tip: tip.into(), files })
    }

    /// Contents by what Git calls them, in the same order. Text that isn't text is left empty.
    fn contents(&self, ids: &[&str]) -> Result<Vec<String>, CoreError> {
        let all = self.raw_contents(ids)?;
        Ok(all.into_iter().map(|content| String::from_utf8(content).unwrap_or_default()).collect())
    }

    fn raw_contents(&self, ids: &[&str]) -> Result<Vec<Vec<u8>>, CoreError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let out = self.run(&["cat-file", "--batch"], (ids.join("\n") + "\n").as_bytes(), None)??;
        let mut out = BufReader::new(out.as_slice());
        let mut all = Vec::with_capacity(ids.len());
        for _ in ids {
            let mut head = String::new();
            out.read_line(&mut head)?;
            let size = head.split_whitespace().nth(2).and_then(|size| size.parse::<usize>().ok());
            let size = size.ok_or_else(|| CoreError::invalid("Mugen's copy of the repository is damaged."))?;
            let mut content = vec![0; size + 1];
            out.read_exact(&mut content)?;
            content.pop();
            all.push(content);
        }
        Ok(all)
    }

    /// Gets what's new, and puts back what someone took away. Of the member list that's up to entry
    /// `sure`, which was checked here: one that someone made up may well be taken away.
    fn refresh(&self, sure: u64) -> Result<(), CoreError> {
        for _ in 0..TRIES {
            let known = self.tree.borrow().clone();
            let wanted = format!("+{BRANCH}:{FETCHED}");
            // Whoever comes later needs what's there now, not how it came about.
            let depth: &[&str] = if known.tip.is_empty() { &["--depth=1"] } else { &[] };
            let fetch = ["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"];
            let args: Vec<&str> = fetch.iter().chain(depth).copied().chain(["--", &self.address, &wanted]).collect();
            let tip = match self.git(&args, &[])? {
                Ok(_) => self.git(&["rev-parse", "--verify", FETCHED], &[])??,
                Err(said) if said.0.contains("couldn't find remote ref") => String::new(),
                Err(said) => return Err(self.explain(&said)),
            };
            if tip == known.tip {
                return Ok(());
            }
            let there = if tip.is_empty() { Tree::default() } else { self.read_tree(&tip)? };
            let mut lost = lost(&known.files, &there.files, sure);
            // A newer Mugen may say so there.
            if let Some((id, _)) = there.files.get("mugen.json")
                && format_of(&self.contents(&[id])?.concat()).is_some_and(|format| format > FORMAT)
            {
                lost.retain(|(path, _)| path != "mugen.json");
            }
            if lost.is_empty() {
                return self.know(there);
            }
            let commit = self.commit(&there, &lost)?;
            if let Pushed::Done = self.push(&commit)? {
                return self.know(self.read_tree(&commit)?);
            }
        }
        Err(busy())
    }

    fn know(&self, tree: Tree) -> Result<(), CoreError> {
        if !tree.tip.is_empty() {
            self.git(&["update-ref", KNOWN, &tree.tip], &[])??;
        }
        self.tree.replace(tree);
        Ok(())
    }

    // MARK: Writing

    /// A commit with these files on top of what's there.
    fn commit(&self, on: &Tree, files: &[(String, String)]) -> Result<String, CoreError> {
        let index = self.folder.join(format!("index-{}", crate::db::new_id()));
        let in_index = |args: &[&str], input: &[u8]| -> Result<String, CoreError> {
            let out = self.run(args, input, Some(&index))??;
            Ok(String::from_utf8_lossy(&out).trim_end().to_string())
        };
        in_index(&["read-tree", if on.tip.is_empty() { "--empty" } else { &on.tip }], &[])?;
        let lines: String = files.iter().map(|(path, id)| format!("100644 {id}\t{path}\n")).collect();
        in_index(&["update-index", "--add", "--replace", "--index-info"], lines.as_bytes())?;
        let tree = in_index(&["write-tree"], &[])?;
        let _ = std::fs::remove_file(&index);
        let mut args = vec!["commit-tree", &tree, "-m", "Mugen"];
        if !on.tip.is_empty() {
            args.extend(["-p", &on.tip]);
        }
        Ok(self.git(&args, &[])??)
    }

    fn push(&self, commit: &str) -> Result<Pushed, CoreError> {
        let wanted = format!("{commit}:{BRANCH}");
        let push = ["push", "--porcelain", "--no-verify", "--recurse-submodules=no", "--", &self.address, &wanted];
        match self.git(&push, &[])? {
            Ok(_) => Ok(Pushed::Done),
            // The last two are two pushes in the same moment.
            Err(said)
                if ["(fetch first)", "(non-fast-forward)", "cannot lock ref", "failed to update ref"]
                    .iter()
                    .any(|word| said.0.contains(word)) =>
            {
                Ok(Pushed::Late)
            }
            Err(said) => Err(self.explain(&said)),
        }
    }

    /// Stores the files `make` wants to add to what's there. `None` from it stops with its answer.
    fn store(
        &self,
        sure: u64,
        make: impl Fn(&Tree) -> Result<Result<Vec<(String, Vec<u8>)>, Put>, CoreError>,
    ) -> Result<Put, CoreError> {
        for _ in 0..TRIES {
            let on = self.tree.borrow().clone();
            let files = match make(&on)? {
                Ok(files) => files,
                Err(put) => return Ok(put),
            };
            let mut ids = Vec::new();
            for (path, content) in files {
                ids.push((path, self.git(&["hash-object", "-w", "--stdin"], &content)??));
            }
            let commit = self.commit(&on, &ids)?;
            if let Pushed::Done = self.push(&commit)? {
                self.know(self.read_tree(&commit)?)?;
                // Now and then Git packs what has piled up in the copy.
                let _ = self.git(&["gc", "--auto", "--quiet"], &[])?;
                return Ok(Put::Stored);
            }
            self.refresh(sure)?;
        }
        Err(busy())
    }

    fn read(&self, path: &str) -> Result<Option<String>, CoreError> {
        let id = self.tree.borrow().files.get(path).map(|(id, _)| id.clone());
        Ok(match id {
            Some(id) => self.contents(&[&id])?.pop(),
            None => None,
        })
    }

    fn read_all(&self, folder: &str) -> Result<Vec<String>, CoreError> {
        let tree = self.tree.borrow();
        let ids: Vec<&str> =
            tree.files.iter().filter(|(path, _)| path.starts_with(folder)).map(|(_, (id, _))| id.as_str()).collect();
        self.contents(&ids)
    }

    /// Whether this repository holds the project, in a format this version knows.
    fn check(&self, number: &str) -> Result<(), CoreError> {
        let Some(about) = self.read("mugen.json")? else {
            if self.tree.borrow().tip.is_empty() {
                return Ok(());
            }
            return Err(CoreError::invalid("This repository holds something else, not a project shared with Mugen."));
        };
        match format_of(&about) {
            Some(FORMAT) => {}
            Some(format) if format > FORMAT => {
                return Err(CoreError::invalid("This project is stored by a newer Mugen. Update Mugen here."));
            }
            _ => {
                return Err(CoreError::invalid(
                    "This repository holds something else, not a project shared with Mugen.",
                ));
            }
        }
        // Someone who joins doesn't know the number yet; the link tells whether the list is right.
        let about: Value = serde_json::from_str(&about).unwrap_or_default();
        if !number.is_empty() && about["project"] != number {
            return Err(CoreError::invalid("Another project is in this repository."));
        }
        Ok(())
    }
}

impl Route for GitRoute {
    /// The one call that asks the network: the others read what this found.
    fn entries(&self, number: &str, from: u64) -> Result<Vec<String>, CoreError> {
        self.refresh(from)?;
        self.check(number)?;
        let tree = self.tree.borrow();
        let ids: Vec<&str> =
            (from..).map_while(|n| tree.files.get(&entry_path(n))).map(|(id, _)| id.as_str()).collect();
        self.contents(&ids)
    }

    fn add_entry(&self, number: &str, n: u64, entry: &str) -> Result<Put, CoreError> {
        self.store(n.saturating_sub(1), |tree| {
            let path = entry_path(n);
            if tree.files.contains_key(&path) {
                let same = self.read(&path)?.as_deref() == Some(entry);
                return Ok(Err(if same { Put::Stored } else { Put::Behind }));
            }
            if n > 0 && !tree.files.contains_key(&entry_path(n - 1)) {
                return Ok(Err(Put::Behind));
            }
            let mut files = vec![(path, entry.into())];
            if n == 0 {
                if !tree.tip.is_empty() {
                    return Err(CoreError::invalid("There is something in this repository already."));
                }
                files.push(("README.md".into(), README.into()));
                files.push((
                    "mugen.json".into(),
                    format!("{:#}\n", json!({"format": FORMAT, "project": number})).into(),
                ));
            }
            Ok(Ok(files))
        })
    }

    fn send(&self, _: &str, head: u64, text: &str) -> Result<Put, CoreError> {
        let about = batch::about(text).ok_or_else(crypto::unreadable)?;
        let path = batch_path(&about.by, about.n);
        self.store(head, |tree| {
            if tree.files.contains_key(&path) {
                if self.read(&path)?.as_deref() == Some(text) {
                    return Ok(Err(Put::Stored));
                }
                return Err(CoreError::invalid("Other changes are stored in the place of these."));
            }
            if tree.files.contains_key(&entry_path(head + 1)) || !tree.files.contains_key(&entry_path(head)) {
                return Ok(Err(Put::Behind));
            }
            Ok(Ok(vec![(path.clone(), text.into())]))
        })
    }

    fn receive(&self, _: &str, place: &str) -> Result<Page, CoreError> {
        let mut place: BTreeMap<String, u64> = serde_json::from_str(place).unwrap_or_default();
        let tree = self.tree.borrow();
        let (mut ids, mut bytes, mut more) = (Vec::new(), 0, false);
        for (path, (id, size)) in tree.files.iter().filter(|(path, _)| path.starts_with("changes/")) {
            let Some((by, n)) = batch_of(path) else { continue };
            let after = place.entry(by.to_string()).or_default();
            if n <= *after {
                continue;
            }
            if ids.len() == PAGE || (bytes + size > PAGE_BYTES && !ids.is_empty()) {
                more = true;
                break;
            }
            *after = n;
            bytes += size;
            ids.push(id.as_str());
        }
        Ok(Page { batches: self.contents(&ids)?, place: json!(place).to_string(), more })
    }

    fn copy(&self, _: &str) -> Result<Option<String>, CoreError> {
        // The one made with the newest member list has a key for everyone in it.
        let copies = self.read_all("base/")?;
        Ok(copies.into_iter().filter_map(|text| Some((batch::about(&text)?.entry, text))).max().map(|(_, text)| text))
    }

    fn put_copy(&self, _: &str, copy: &str) -> Result<(), CoreError> {
        let about = batch::about(copy).ok_or_else(crypto::unreadable)?;
        self.store(0, |_| Ok(Ok(vec![(format!("base/{}.json", about.by), copy.into())]))).map(|_| ())
    }

    fn requests(&self, _: &str) -> Result<Vec<String>, CoreError> {
        self.refresh(0)?;
        self.read_all("requests/")
    }

    fn put_request(&self, _: &str, request: &str) -> Result<(), CoreError> {
        let by = super::invite::asks(request).ok_or_else(crypto::unreadable)?;
        let path = format!("requests/{by}.json");
        self.store(0, |_| {
            let same = self.read(&path)?.as_deref() == Some(request);
            Ok(if same { Err(Put::Stored) } else { Ok(vec![(path.clone(), request.into())]) })
        })
        .map(|_| ())
    }

    fn put_files(&self, _: &str, files: &[(String, Vec<u8>)]) -> Result<(), CoreError> {
        self.store(0, |tree| {
            let new = files.iter().map(|(name, sealed)| (file_path(name), sealed));
            let new: Vec<_> = new.filter(|(path, _)| !tree.files.contains_key(path)).collect();
            if new.is_empty() {
                return Ok(Err(Put::Stored));
            }
            Ok(Ok(new.into_iter().map(|(path, sealed)| (path, sealed.clone())).collect()))
        })
        .map(|_| ())
    }

    fn file(&self, _: &str, name: &str) -> Result<Option<Vec<u8>>, CoreError> {
        let id = self.tree.borrow().files.get(&file_path(name)).map(|(id, _)| id.clone());
        Ok(match id {
            Some(id) => self.raw_contents(&[&id])?.pop(),
            None => None,
        })
    }
}

/// What Git printed when it failed.
#[derive(Debug)]
struct CoreErrorText(String);

impl From<CoreErrorText> for CoreError {
    fn from(said: CoreErrorText) -> Self {
        let last = said.0.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("it failed");
        Self::invalid(format!("Git said: {}", last.trim_start_matches("fatal: ")))
    }
}

fn not_started() -> CoreError {
    CoreError::invalid("Git could not be started. Install Git and try again.")
}

fn busy() -> CoreError {
    CoreError::invalid(BUSY)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// MARK: Names of files

fn entry_path(n: u64) -> String {
    format!("members/{n:08}.json")
}

/// A thousand to a folder: Git writes a folder's whole list anew with every file added to it.
fn batch_path(by: &str, n: u64) -> String {
    format!("changes/{by}/{:05}/{n:08}.json", n / 1000)
}

fn batch_of(path: &str) -> Option<(&str, u64)> {
    let parts: Vec<&str> = path.split('/').collect();
    let ["changes", by, _, file] = parts[..] else { return None };
    let n = file.strip_suffix(".json")?.parse().ok()?;
    (crate::clock::is_device_id(by) && batch_path(by, n) == path).then_some((by, n))
}

/// In 256 folders, for the same reason.
fn file_path(name: &str) -> String {
    format!("files/{}/{name}", name.get(..2).unwrap_or_default())
}

fn is_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    files::is_name(name) && file_path(name) == path
}

fn largest(path: &str) -> u64 {
    if path.starts_with("files/") { files::MAX_STORED_FILE } else { MAX_FILE }
}

fn is_ours(path: &str) -> bool {
    let of_computer = |folder: &str| {
        let id = path.strip_prefix(folder).and_then(|file| file.strip_suffix(".json"));
        id.is_some_and(crate::clock::is_device_id)
    };
    let entry = path.strip_prefix("members/").and_then(|file| file.strip_suffix(".json"));
    path == "mugen.json"
        || entry.and_then(|n| n.parse().ok()).is_some_and(|n| entry_path(n) == path)
        || batch_of(path).is_some()
        || of_computer("base/")
        || of_computer("requests/")
        || is_file(path)
}

fn format_of(about: &str) -> Option<u64> {
    serde_json::from_str::<Value>(about).ok()?["format"].as_u64()
}

/// Files that were here and aren't there any more, or are others now. Batches and attachments never change, and
/// starting copies are replaced by their own computer. An entry with other content stays as it is:
/// two versions of the member list are for people to know about. Whoever asks to join does so again.
fn lost(known: &Files, there: &Files, sure: u64) -> Vec<(String, String)> {
    let is_lost = |path: &str, id: &str| match there.get(path) {
        None if path.starts_with("members/") => path <= entry_path(sure).as_str(),
        None => !path.starts_with("requests/"),
        Some((other, _)) => {
            other != id && (path.starts_with("changes/") || path.starts_with("files/") || path == "mugen.json")
        }
    };
    known.iter().filter(|(path, (id, _))| is_lost(path, id)).map(|(path, (id, _))| (path.clone(), id.clone())).collect()
}

// MARK: Addresses

/// An address Git may be asked for. An invitation brings one from somebody else, so it's held to
/// what can't start a program or point back into this computer's network shares.
pub fn checked_address(address: &str) -> Result<String, CoreError> {
    let address = address.trim();
    let refused = |reason: &str| Err(CoreError::invalid(reason));
    if address.is_empty() || address.starts_with('-') || address.chars().any(|c| c.is_control() || c == ' ') {
        return refused("That isn't the address of a Git repository.");
    }
    if let Some(rest) = address.strip_prefix("https://") {
        if rest.split('/').next().is_some_and(|host| host.contains('@')) {
            return refused("Leave the name and password out of the address: it's in every invitation.");
        }
        return Ok(address.into());
    }
    if let Some(rest) = address.strip_prefix("ssh://") {
        let host = rest.split('/').next().unwrap_or_default();
        let (user, host) = host.rsplit_once('@').unwrap_or(("", host));
        if user.contains(':') {
            return refused("Leave the password out of the address: it's in every invitation.");
        }
        return if host.is_empty() || host.starts_with('-') || user.starts_with('-') {
            refused("That isn't the address of a Git repository.")
        } else {
            Ok(address.into())
        };
    }
    if Path::new(address).is_absolute() && !address.starts_with("//") && !address.starts_with("\\\\") {
        return Ok(address.into());
    }
    // git@example.org:team/board.git
    match address.split_once(':') {
        Some((host, path))
            if host.len() > 1
                && !path.is_empty()
                && !path.starts_with([':', '/'])
                && host.chars().all(|c| c.is_ascii_alphanumeric() || "@.-_".contains(c)) =>
        {
            Ok(address.into())
        }
        _ => refused("Use an address like https://… or git@example.org:team/board.git."),
    }
}

/// Where a repository is, for people.
fn host(address: &str) -> String {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("ssh://"));
    if rest.is_none() && Path::new(address).is_absolute() {
        return address.into();
    }
    let host = rest.unwrap_or(address).split(['/', ':']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default().into()
}

/// `owner/name` of a repository on github.com.
pub(super) fn on_github(address: &str) -> Option<&str> {
    let starts = ["https://github.com/", "ssh://git@github.com/", "git@github.com:"];
    let path = starts.iter().find_map(|start| address.strip_prefix(start))?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    path.split_once('/').is_some_and(|(owner, name)| word(owner) && word(name)).then_some(path)
}

/// The person's own ssh, told not to ask anything. Another program than ssh is left as it is.
fn quiet_ssh(own: Option<String>) -> String {
    let own = own.filter(|own| !own.trim().is_empty()).unwrap_or_else(|| "ssh".into());
    let program = own.split_whitespace().next().unwrap_or_default().trim_matches(['"', '\'']).to_lowercase();
    if program.ends_with("ssh") || program.ends_with("ssh.exe") {
        format!("{own} -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=15")
    } else {
        own
    }
}

/// How this person's Git starts ssh.
fn ssh() -> &'static str {
    static SSH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SSH.get_or_init(|| {
        let set = |name: &str| std::env::var(name).ok().filter(|own| !own.is_empty());
        let configured = || {
            let out = Command::new("git")
                .args(["config", "--global", "core.sshCommand"])
                .stdin(Stdio::null())
                .output()
                .ok()?;
            out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        };
        let own = set("GIT_SSH_COMMAND").or_else(configured).or_else(|| set("GIT_SSH").map(|own| format!("\"{own}\"")));
        quiet_ssh(own)
    })
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
