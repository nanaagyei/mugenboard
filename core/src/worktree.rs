//! Start Work: a branch for a task in a folder of its own (a Git worktree) beside the repository, so
//! the files open there are left alone. Nothing here pushes, or touches uncommitted work.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::error::CoreError;
use crate::git::{attempt, succeed};
use crate::github::import::CONNECTOR;
use crate::model::{AgentSession, Project, TaskItem, TaskKind, TaskStatus};
use crate::store::ProjectStore;

/// About how long a suggested branch name gets.
const NAME_LENGTH: usize = 50;

/// The branch of a task and where it is checked out on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Work {
    pub branch: String,
    /// Empty after its folder was removed.
    pub folder: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Started {
    pub branch: String,
    pub folder: String,
    /// False when the branch had a folder already, which is then used as it is.
    pub created: bool,
}

/// What removing a task's folder would do.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Removal {
    pub branch: String,
    pub folder: String,
    pub removed: bool,
    /// Files Git ignores (`.env`, `node_modules/`), which go with the folder.
    pub ignored: Vec<String>,
}

/// The branch and folder kept for a task, if work on it was started here.
pub fn work(store: &ProjectStore, task_id: &str) -> Result<Option<Work>, CoreError> {
    let connection = store.connection();
    let row = connection.query_row("SELECT branch, folder FROM task_work WHERE task_id = ?1", [task_id], |row| {
        Ok(Work { branch: row.get(0)?, folder: row.get(1)? })
    });
    Ok(row.optional()?)
}

fn save(store: &ProjectStore, task_id: &str, branch: &str, folder: &str) -> Result<(), CoreError> {
    store.connection().execute(
        "INSERT INTO task_work (task_id, branch, folder) VALUES (?1, ?2, ?3)
         ON CONFLICT (task_id) DO UPDATE SET branch = excluded.branch, folder = excluded.folder
         WHERE branch <> excluded.branch OR folder <> excluded.folder",
        params![task_id, branch, folder],
    )?;
    Ok(())
}

/// `work` of every task, by id.
pub(crate) fn all(store: &ProjectStore) -> Result<HashMap<String, Work>, CoreError> {
    let connection = store.connection();
    let mut statement = connection.prepare("SELECT task_id, branch, folder FROM task_work")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, Work { branch: row.get(1)?, folder: row.get(2)? })))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// `feat/31-dark-mode`: the task's type, its issue's number (its own id without one), its title.
pub fn suggested_branch(store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<String, CoreError> {
    let prefix = match task.kind {
        TaskKind::Feature => "feat",
        TaskKind::Bug => "fix",
        TaskKind::Improvement => "enhance",
        TaskKind::Task => "chore",
    };
    let links = store.outside_links(Some(task.id.clone()), Some(CONNECTOR.into()))?;
    let issue = links.first().and_then(|link| link.outside_id.rsplit_once('#')).map(|(_, number)| number.to_string());
    let number = issue
        .filter(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
        .unwrap_or_else(|| format!("{}-{}", project.key, task.number));
    let start = format!("{prefix}/{number}");
    let title = short_title(&task.title, NAME_LENGTH.saturating_sub(start.len() + 1));
    Ok(if title.is_empty() { start } else { format!("{start}-{title}") })
}

/// Lowercase words with dashes, ending at a word within `length`. Letters lose their accents; what
/// has no plain letter for it is left out, so a title in another script gives an empty text.
fn short_title(title: &str, length: usize) -> String {
    let mut words: Vec<String> = vec![String::new()];
    for letter in title.chars().flat_map(char::to_lowercase) {
        let plain = match letter {
            'a'..='z' | '0'..='9' => letter,
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ę' | 'ě' | 'ɛ' => 'e',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ŋ' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ɔ' => 'o',
            'ś' | 'š' | 'ş' => 's',
            'ù'..='ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            'ł' => 'l',
            // "don't" is one word; so is a letter with its accent written after it.
            '\'' | '’' | '\u{300}'..='\u{36f}' => continue,
            _ => {
                words.push(String::new());
                continue;
            }
        };
        if let Some(word) = words.last_mut() {
            word.push(plain);
        }
    }
    let mut short = String::new();
    for word in words.iter().filter(|word| !word.is_empty()) {
        if short.is_empty() {
            short.extend(word.chars().take(length));
        } else if short.len() + 1 + word.len() <= length {
            short = format!("{short}-{word}");
        } else {
            break;
        }
    }
    short
}

/// The branch the task's own was started from, when it wasn't the default one.
pub(crate) fn built_on(store: &ProjectStore, task_id: &str) -> Result<Option<String>, CoreError> {
    let connection = store.connection();
    let row = connection.query_row("SELECT branch FROM work_base WHERE task_id = ?1", [task_id], |row| row.get(0));
    Ok(row.optional()?)
}

/// This device only, like `task_work`.
pub(crate) fn create_base_table(connection: &rusqlite::Connection) -> Result<(), CoreError> {
    connection.execute_batch(
        "CREATE TABLE work_base (
            task_id TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
            branch TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Makes the task's branch and its folder, or finds the ones it has, and moves the task to In
/// Progress. `branch` overrides the suggested name; `offline` skips fetching and branches from what
/// is already here.
pub fn start(
    store: &ProjectStore,
    project: &Project,
    task: &TaskItem,
    branch: Option<&str>,
    offline: bool,
) -> Result<Started, CoreError> {
    start_on(store, project, task, branch, None, offline)
}

/// `start`, with a branch that is new beginning at the end of `on`, so the two are a stack. One that
/// is there already stays as it is.
pub(crate) fn start_on(
    store: &ProjectStore,
    project: &Project,
    task: &TaskItem,
    branch: Option<&str>,
    on: Option<&str>,
    offline: bool,
) -> Result<Started, CoreError> {
    if task.archived_at.is_some() {
        return Err(CoreError::invalid("This item is archived. Restore it first."));
    }
    let repository = store.project_repository(project.id.clone())?.ok_or_else(|| {
        CoreError::invalid(format!(
            "{key} has no local repository. Link one with `mugen repository {key} /path/to/repo` first.",
            key = project.key
        ))
    })?;
    let lane = store
        .lanes(project.id.clone())?
        .into_iter()
        .find(|lane| lane.status == TaskStatus::Doing)
        .ok_or_else(|| CoreError::invalid(format!("{} has no In Progress lane.", project.key)))?;
    let known = work(store, &task.id)?;
    let branch = match (branch.map(str::trim).filter(|name| !name.is_empty()), &known) {
        (Some(name), Some(known)) if name != known.branch && !known.folder.is_empty() => {
            return Err(CoreError::invalid(format!(
                "Work on this item was started on {} in {}. Remove that folder first to use another branch.",
                known.branch, known.folder
            )));
        }
        (Some(name), _) => name.to_string(),
        (None, Some(known)) => known.branch.clone(),
        (None, None) => suggested_branch(store, project, task)?,
    };
    check_name(&repository, &branch)?;

    let started = match folder_of(&repository, &branch)? {
        Some(folder) => Started { branch, folder, created: false },
        None => {
            let (started, is_new) = add(&repository, branch, on, offline)?;
            if is_new {
                let connection = store.connection();
                match on {
                    Some(on) => connection.execute(
                        "INSERT OR REPLACE INTO work_base (task_id, branch) VALUES (?1, ?2)",
                        [&task.id, on],
                    )?,
                    None => connection.execute("DELETE FROM work_base WHERE task_id = ?1", [&task.id])?,
                };
            }
            started
        }
    };
    save(store, &task.id, &started.branch, &started.folder)?;
    if known.is_none_or(|known| known.branch != started.branch) {
        // A branch that was there before may have a pull request already.
        crate::github::pulls::look_again(&store.connection(), &project.id)?;
    }
    if task.status != TaskStatus::Doing {
        store.move_task(task.id.clone(), lane.id, 0)?;
    }
    Ok(started)
}

/// Removes the task's folder and keeps its branch. Refused while something in it exists nowhere
/// else. Without `confirmed` it only says what would go.
pub fn remove(store: &ProjectStore, project: &Project, task: &TaskItem, confirmed: bool) -> Result<Removal, CoreError> {
    let work = work(store, &task.id)?
        .filter(|work| !work.folder.is_empty())
        .ok_or_else(|| CoreError::invalid("This item has no folder of its own on this computer."))?;
    if matches!(task.agent_session, AgentSession::Working | AgentSession::Blocked) {
        return Err(CoreError::invalid(format!("{} is still working on this item. Release it first.", task.agent)));
    }
    let mut removal =
        Removal { branch: work.branch.clone(), folder: work.folder.clone(), removed: false, ignored: Vec::new() };
    if !Path::new(&work.folder).exists() {
        save(store, &task.id, &work.branch, "")?;
        return Ok(Removal { removed: true, ..removal });
    }
    let status = succeed(&work.folder, &["status", "--porcelain", "--ignored", "--untracked-files=normal"])?;
    let (ignored, changed): (Vec<&str>, Vec<&str>) = status.lines().partition(|line| line.starts_with("!! "));
    if !changed.is_empty() {
        let names: Vec<&str> = changed.iter().take(5).filter_map(|line| line.get(3..)).collect();
        let more = if changed.len() > 5 { ", …" } else { "" };
        return Err(CoreError::invalid(format!(
            "{} has {}: {}{more}. Commit or discard them first.",
            work.folder,
            count(changed.len(), "uncommitted change"),
            names.join(", ")
        )));
    }
    let unpushed = unpushed(&work.folder)?;
    if unpushed > 0 {
        return Err(CoreError::invalid(format!(
            "{} has {} that {} nowhere else. Push the branch first.",
            work.branch,
            count(unpushed, "commit"),
            if unpushed == 1 { "is" } else { "are" }
        )));
    }
    removal.ignored = ignored.iter().filter_map(|line| line.get(3..)).map(str::to_string).collect();
    if confirmed {
        // Run from the repository, since Git won't remove the folder it stands in. Without --force
        // it checks for changes itself once more.
        let repository = store.project_repository(project.id.clone())?.unwrap_or_else(|| work.folder.clone());
        succeed(&repository, &["worktree", "remove", "--", &work.folder])?;
        save(store, &task.id, &work.branch, "")?;
        removal.removed = true;
    }
    Ok(removal)
}

/// Removes the task's folder with what isn't committed in it. The branch stays, with its commits.
/// Only after the person was told what goes.
pub(crate) fn discard(store: &ProjectStore, project: &Project, task: &TaskItem, folder: &str) -> Result<(), CoreError> {
    let work = work(store, &task.id)?.filter(|work| !work.folder.is_empty() && work.folder == folder);
    let work = work.ok_or_else(|| CoreError::invalid(format!("{folder} isn't this item's folder any more.")))?;
    if Path::new(folder).exists() {
        let repository = store
            .project_repository(project.id.clone())?
            .ok_or_else(|| CoreError::invalid("Choose the project's local folder in Project Settings first."))?;
        // Git refuses a folder that isn't one of the repository's extra ones, its own above all.
        succeed(&repository, &["worktree", "remove", "--force", "--", folder])?;
    }
    save(store, &task.id, &work.branch, "")
}

/// Commits in the folder that no remote has, nor, without a remote, the default branch.
fn unpushed(folder: &str) -> Result<usize, CoreError> {
    let mut args = vec!["rev-list", "--count", "HEAD", "--not", "--remotes"];
    let base = if remote(folder)?.is_none() { local_default(folder)? } else { None };
    args.extend(base.as_deref());
    succeed(folder, &args)?.parse().map_err(|_| CoreError::invalid("Git returned an unexpected answer."))
}

fn check_name(repository: &str, branch: &str) -> Result<(), CoreError> {
    let good = !branch.starts_with('-')
        && branch != "HEAD"
        && attempt(repository, &["check-ref-format", &format!("refs/heads/{branch}")])?.is_ok();
    if good { Ok(()) } else { Err(CoreError::invalid(format!("'{branch}' can't be a branch name. Choose another."))) }
}

/// Every folder of the repository and the branch in it.
fn folders(repository: &str) -> Result<Vec<(String, String)>, CoreError> {
    let list = succeed(repository, &["worktree", "list", "--porcelain"])?;
    let mut found = Vec::new();
    let mut folder = "";
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            folder = path;
        } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
            found.push((folder.to_string(), branch.to_string()));
        }
    }
    Ok(found)
}

/// The folder a branch is checked out in, when it is still there.
fn folder_of(repository: &str, branch: &str) -> Result<Option<String>, CoreError> {
    let found = folders(repository)?.into_iter().find(|(_, name)| name == branch);
    Ok(found.map(|(folder, _)| folder).filter(|folder| Path::new(folder).exists()))
}

/// And whether the branch is new, on this computer and on the remote.
fn add(repository: &str, branch: String, on: Option<&str>, offline: bool) -> Result<(Started, bool), CoreError> {
    let folder = new_folder(repository, &branch)?;
    let path = folder.to_str().ok_or_else(|| CoreError::invalid("The folder's path can't be written as text."))?;
    let remote = remote(repository)?;
    if let Some(remote) = remote.as_deref().filter(|_| !offline)
        && let Err(said) = attempt(repository, &["fetch", "--quiet", "--", remote])?
    {
        return Err(CoreError::invalid(format!(
            "Couldn't get the newest commits from {remote}. Try again, or start from what is already \
             here (--offline). Git said: {said}"
        )));
    }
    let has = |name: &str| -> Result<bool, CoreError> {
        Ok(attempt(repository, &["show-ref", "--verify", "--quiet", name])?.is_ok())
    };
    let theirs = remote.as_ref().map(|remote| format!("{remote}/{branch}"));
    let theirs = match theirs {
        Some(name) if has(&format!("refs/remotes/{name}"))? => Some(name),
        _ => None,
    };
    let mut is_new = false;
    if has(&format!("refs/heads/{branch}"))? {
        // --force: Git may still count a folder that was deleted by hand. One that exists was found
        // before this.
        succeed(repository, &["worktree", "add", "--quiet", "--force", "--", path, &branch])?;
    } else if let Some(theirs) = theirs {
        succeed(repository, &["worktree", "add", "--quiet", "--track", "-b", &branch, "--", path, &theirs])?;
    } else if let Some(on) = on {
        is_new = true;
        let on = format!("refs/heads/{on}");
        succeed(repository, &["worktree", "add", "--quiet", "--no-track", "-b", &branch, "--", path, &on])?;
    } else {
        is_new = true;
        let base = match &remote {
            Some(remote) => remote_default(repository, remote, offline)?,
            None => None,
        };
        let base = match base {
            Some(base) => base,
            None => local_default(repository)?.unwrap_or_else(|| "HEAD".into()),
        };
        // --no-track: a plain push must not aim at the default branch.
        succeed(repository, &["worktree", "add", "--quiet", "--no-track", "-b", &branch, "--", path, &base])?;
    }
    // As Git writes it, so it is the same text when it's found again.
    let folder = folder_of(repository, &branch)?.unwrap_or_else(|| path.to_string());
    Ok((Started { branch, folder, created: true }, is_new))
}

/// The branch work on this task was started on, or the one `start` would suggest.
pub fn branch_for(store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<String, CoreError> {
    match work(store, &task.id)? {
        Some(work) if !work.branch.is_empty() => Ok(work.branch),
        _ => suggested_branch(store, project, task),
    }
}

/// The folder `start` uses for this branch: where it is checked out, or where it will be made.
pub fn folder_for(store: &ProjectStore, project: &Project, branch: &str) -> Result<String, CoreError> {
    let repository = store.project_repository(project.id.clone())?.ok_or_else(|| {
        CoreError::invalid(format!("{} has no folder on this computer. Choose one in Project Settings.", project.key))
    })?;
    check_name(&repository, branch)?;
    match folder_of(&repository, branch)? {
        Some(folder) => Ok(folder),
        None => Ok(new_folder(&repository, branch)?.to_string_lossy().into_owned()),
    }
}

/// `<repository>.worktrees/<branch with dashes>`, beside the repository.
fn new_folder(repository: &str, branch: &str) -> Result<PathBuf, CoreError> {
    let repository = Path::new(repository);
    let name = repository
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CoreError::invalid("The repository's folder has no name."))?;
    let flat: String = branch.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect();
    let folder = repository.with_file_name(format!("{name}.worktrees")).join(flat);
    let taken = match std::fs::read_dir(&folder) {
        Ok(mut entries) => entries.next().is_some(),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    };
    if taken {
        return Err(CoreError::invalid(format!(
            "{} exists already and isn't this branch's folder. Move it away, or choose another branch name.",
            folder.display()
        )));
    }
    Ok(folder)
}

/// `origin`, or the first remote when there is none of that name.
fn remote(repository: &str) -> Result<Option<String>, CoreError> {
    let list = succeed(repository, &["remote"])?;
    let origin = list.lines().find(|name| *name == "origin");
    Ok(origin.or_else(|| list.lines().next()).map(str::to_string))
}

/// The commit a task's branch in `folder` began at: where it left the branch it builds on while that
/// isn't merged, else the default one.
pub(crate) fn base_of(store: &ProjectStore, task_id: &str, folder: &str) -> Result<String, CoreError> {
    if let Some(on) = built_on(store, task_id)?
        && !is_merged(folder, &on)?
        && let Ok(base) = attempt(folder, &["merge-base", "HEAD", &format!("refs/heads/{on}")])?
    {
        return Ok(base);
    }
    began_at(folder)
}

/// Whether the default branch has all of this one, as far as this computer knows. A branch that is
/// gone counts: there is nothing left to build on.
pub(crate) fn is_merged(repository: &str, branch: &str) -> Result<bool, CoreError> {
    let branch = format!("refs/heads/{branch}");
    if attempt(repository, &["show-ref", "--verify", "--quiet", &branch])?.is_err() {
        return Ok(true);
    }
    let theirs = match remote(repository)? {
        Some(remote) => remote_default(repository, &remote, true)?.map(|name| format!("refs/remotes/{name}")),
        None => None,
    };
    let ours = local_default(repository)?.map(|name| format!("refs/heads/{name}"));
    for default in theirs.into_iter().chain(ours) {
        if contains(repository, &default, &branch)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `newer` has every commit of `older`.
pub(crate) fn contains(repository: &str, newer: &str, older: &str) -> Result<bool, CoreError> {
    Ok(attempt(repository, &["merge-base", "--is-ancestor", older, newer])?.is_ok())
}

/// How many commits of the branch the one in `folder` doesn't have.
pub(crate) fn missing_from(folder: &str, branch: &str) -> Result<usize, CoreError> {
    let range = format!("HEAD..refs/heads/{branch}");
    succeed(folder, &["rev-list", "--count", &range, "--"])?
        .parse()
        .map_err(|_| CoreError::invalid("Git returned an unexpected answer."))
}

/// The commit the branch in `folder` began at: where it left the default branch, or its newest commit
/// when that can't be told.
pub(crate) fn began_at(folder: &str) -> Result<String, CoreError> {
    let default = match remote(folder)? {
        Some(remote) => remote_default(folder, &remote, true)?,
        None => local_default(folder)?,
    };
    if let Some(default) = default
        && let Ok(base) = attempt(folder, &["merge-base", "HEAD", &default])?
    {
        return Ok(base);
    }
    succeed(folder, &["rev-parse", "HEAD"])
}

/// `origin/main`, whatever the default branch is called there.
fn remote_default(repository: &str, remote: &str, offline: bool) -> Result<Option<String>, CoreError> {
    let head = format!("refs/remotes/{remote}/HEAD");
    let mut names = Vec::new();
    if !offline && let Ok(answer) = attempt(repository, &["ls-remote", "--symref", "--", remote, "HEAD"])? {
        let line = answer.lines().find_map(|line| line.strip_prefix("ref: refs/heads/")?.split('\t').next());
        names.extend(line.map(|name| format!("{remote}/{name}")));
    }
    names.extend(attempt(repository, &["symbolic-ref", "--quiet", "--short", &head])?.ok());
    names.extend(["main", "master"].map(|name| format!("{remote}/{name}")));
    first_existing(repository, "refs/remotes", names)
}

/// The default branch of a repository without a remote, as far as that can be told.
fn local_default(repository: &str) -> Result<Option<String>, CoreError> {
    first_existing(repository, "refs/heads", ["main", "master"].map(str::to_string).to_vec())
}

fn first_existing(repository: &str, under: &str, names: Vec<String>) -> Result<Option<String>, CoreError> {
    for name in names {
        if attempt(repository, &["show-ref", "--verify", "--quiet", &format!("{under}/{name}")])?.is_ok() {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::git::test_repository;

    /// A board linked to a repository called `site`, alone in a folder of its own.
    struct Desk {
        root: PathBuf,
        repository: String,
        store: Arc<ProjectStore>,
        project: Project,
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn git(path: &str, args: &[&str]) -> String {
        let mut all =
            vec!["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];
        all.extend(args);
        succeed(path, &all).unwrap()
    }

    impl Desk {
        fn new() -> Desk {
            let root = std::env::temp_dir().join(format!("openboard-work-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            // macOS reaches its temporary folder through a link; Windows would add a prefix Git can't read.
            let root = if cfg!(windows) { root } else { root.canonicalize().unwrap() };
            let site = root.join("site");
            std::fs::rename(test_repository().0, &site).unwrap();
            let site = site.to_str().unwrap().to_string();
            git(&site, &["branch", "-M", "main"]);
            let store = ProjectStore::open(":memory:".into()).unwrap();
            let project = store.create_project("Web".into()).unwrap();
            store.set_project_repository(project.id.clone(), Some(site)).unwrap();
            let repository = store.project_repository(project.id.clone()).unwrap().unwrap();
            Desk { root, repository, store, project }
        }

        /// The same with a remote, `origin`, whose default branch is `trunk`.
        fn with_remote() -> Desk {
            let desk = Desk::new();
            let origin = desk.root.join("origin.git");
            let origin = origin.to_str().unwrap();
            git(&desk.repository, &["init", "--quiet", "--bare", "--initial-branch=trunk", origin]);
            git(&desk.repository, &["branch", "-M", "trunk"]);
            git(&desk.repository, &["remote", "add", "origin", origin]);
            git(&desk.repository, &["push", "--quiet", "origin", "trunk"]);
            desk
        }

        fn task(&self, title: &str, kind: TaskKind) -> TaskItem {
            let lanes = self.store.lanes(self.project.id.clone()).unwrap();
            let todo = lanes.into_iter().find(|lane| lane.status == TaskStatus::Todo).unwrap();
            let task = self.store.create_task(todo.id, title.into(), false).unwrap();
            self.store.update_task(TaskItem { kind, ..task }).unwrap()
        }

        fn start(&self, task: &TaskItem, branch: Option<&str>, offline: bool) -> Result<Started, CoreError> {
            start(&self.store, &self.project, &self.now(task), branch, offline)
        }

        fn remove(&self, task: &TaskItem, confirmed: bool) -> Result<Removal, CoreError> {
            remove(&self.store, &self.project, &self.now(task), confirmed)
        }

        fn now(&self, task: &TaskItem) -> TaskItem {
            self.store.task(task.id.clone()).unwrap().unwrap()
        }
    }

    fn write(folder: &str, name: &str, text: &str) {
        std::fs::write(Path::new(folder).join(name), text).unwrap();
    }

    #[test]
    fn a_branch_on_another_shows_only_its_own_changes_until_that_is_merged() {
        let desk = Desk::new();
        let (wall, roof) = (desk.task("Wall", TaskKind::Task), desk.task("Roof", TaskKind::Task));
        let first = desk.start(&wall, None, true).unwrap();
        let commit = |folder: &str, name: &str| {
            write(folder, name, name);
            git(folder, &["add", "."]);
            git(folder, &["commit", "--quiet", "-m", name]);
            git(folder, &["rev-parse", "HEAD"])
        };
        let bricks = commit(&first.folder, "bricks");
        assert!(!is_merged(&desk.repository, &first.branch).unwrap());
        let on = Some(first.branch.as_str());
        let second = start_on(&desk.store, &desk.project, &desk.now(&roof), None, on, true).unwrap();
        assert!(Path::new(&second.folder).join("bricks").exists());
        commit(&second.folder, "tiles");
        let base = || base_of(&desk.store, &roof.id, &second.folder).unwrap();
        assert_eq!(base(), bricks, "the wall's changes aren't the roof's");
        assert_eq!(missing_from(&second.folder, &first.branch).unwrap(), 0);
        commit(&first.folder, "window");
        assert_eq!(missing_from(&second.folder, &first.branch).unwrap(), 1);
        assert_eq!(base(), bricks);
        // Started again, it stays the stack it was.
        assert!(!desk.start(&roof, None, true).unwrap().created);
        assert_eq!(built_on(&desk.store, &roof.id).unwrap().as_deref(), on);
        git(&desk.repository, &["merge", "--quiet", "--no-edit", &first.branch]);
        assert!(is_merged(&desk.repository, &first.branch).unwrap());
        assert_eq!(base(), bricks, "both ways of looking agree after the merge");
        assert!(is_merged(&desk.repository, "never-was").unwrap());
    }

    #[test]
    fn names_follow_the_type_the_issue_and_the_title() {
        let desk = Desk::new();
        let name = |title: &str, kind| suggested_branch(&desk.store, &desk.project, &desk.task(title, kind)).unwrap();
        assert_eq!(name("Dark mode", TaskKind::Feature), "feat/WEB-1-dark-mode");
        assert_eq!(name("Don't drop  the À-côté!", TaskKind::Bug), "fix/WEB-2-dont-drop-the-a-cote");
        assert_eq!(name("Faster search", TaskKind::Improvement), "enhance/WEB-3-faster-search");
        assert_eq!(name("!!! ???", TaskKind::Task), "chore/WEB-4");
        assert_eq!(name("深色模式", TaskKind::Task), "chore/WEB-5");
        assert_eq!(name("Sɛ ɔbɛba", TaskKind::Task), "chore/WEB-6-se-obeba");
        let long = name(&"several words in a row ".repeat(20), TaskKind::Bug);
        assert_eq!(long, "fix/WEB-7-several-words-in-a-row-several-words-in");
        assert!(long.len() <= NAME_LENGTH);
        assert_eq!(name(&"x".repeat(300), TaskKind::Bug).len(), NAME_LENGTH);

        let task = desk.task("Header overlap", TaskKind::Bug);
        desk.store.connect_task(task.id.clone(), "github".into(), "ama/site#24".into(), String::new()).unwrap();
        assert_eq!(suggested_branch(&desk.store, &desk.project, &task).unwrap(), "fix/24-header-overlap");
    }

    #[test]
    fn starting_leaves_open_files_alone_and_moves_the_task() {
        let desk = Desk::new();
        write(&desk.repository, "draft.txt", "not saved anywhere");
        git(&desk.repository, &["checkout", "--quiet", "-b", "my-own"]);
        let task = desk.task("Dark mode", TaskKind::Feature);
        let started = desk.start(&task, None, false).unwrap();
        assert!(started.created);
        assert_eq!(started.branch, "feat/WEB-1-dark-mode");
        assert!(started.folder.ends_with("/site.worktrees/feat-WEB-1-dark-mode"), "{}", started.folder);
        assert_eq!(git(&started.folder, &["branch", "--show-current"]), started.branch);
        assert_eq!(git(&desk.repository, &["branch", "--show-current"]), "my-own");
        assert_eq!(git(&desk.repository, &["status", "--porcelain"]), "?? draft.txt");
        assert_eq!(desk.now(&task).status, TaskStatus::Doing);
        assert_eq!(work(&desk.store, &task.id).unwrap().unwrap().folder, started.folder);
        // Again: the same folder, nothing new.
        assert_eq!(desk.start(&task, None, false).unwrap(), Started { created: false, ..started });
        assert!(desk.start(&task, Some("other"), false).unwrap_err().to_string().contains("Remove that folder"));
        // Neither is in what is synced or exported.
        let sent: String = desk
            .store
            .connection()
            .query_row("SELECT group_concat(old || new) FROM change_feed", [], |row| row.get(0))
            .unwrap();
        assert!(sent.contains("Dark mode") && !sent.contains("worktrees"));
    }

    #[test]
    fn deep_files_and_spaces_fit_in_the_folder() {
        let mut desk = Desk::new();
        let spaced = desk.root.join("My Projects");
        std::fs::create_dir(&spaced).unwrap();
        let site = spaced.join("web site");
        std::fs::rename(&desk.repository, &site).unwrap();
        desk.store.set_project_repository(desk.project.id.clone(), Some(site.to_str().unwrap().into())).unwrap();
        desk.repository = desk.store.project_repository(desk.project.id.clone()).unwrap().unwrap();
        let deep = ["a-folder-with-a-rather-long-name"; 7].join("/");
        std::fs::create_dir_all(Path::new(&desk.repository).join(&deep)).unwrap();
        write(&desk.repository, &format!("{deep}/page.txt"), "hello");
        git(&desk.repository, &["add", "."]);
        git(&desk.repository, &["commit", "--quiet", "-m", "Deep"]);

        let task = desk.task(&"several words in a row ".repeat(4), TaskKind::Bug);
        let started = desk.start(&task, None, true).unwrap();
        let page = Path::new(&started.folder).join(&deep).join("page.txt");
        assert!(page.to_str().unwrap().len() > 260);
        assert_eq!(std::fs::read_to_string(page).unwrap(), "hello");
        assert!(desk.remove(&task, true).unwrap().removed);
        assert!(!Path::new(&started.folder).exists());
    }

    #[test]
    fn a_remote_gives_its_newest_default_branch() {
        let desk = Desk::with_remote();
        // Someone else pushes; this repository doesn't know yet.
        let other = desk.root.join("other");
        let other = other.to_str().unwrap();
        git(&desk.repository, &["clone", "--quiet", desk.root.join("origin.git").to_str().unwrap(), other]);
        git(other, &["commit", "--quiet", "--allow-empty", "-m", "Newer"]);
        git(other, &["push", "--quiet"]);
        git(other, &["push", "--quiet", "origin", "HEAD:refs/heads/fix/shared"]);
        let newest = git(other, &["rev-parse", "HEAD"]);

        let started = desk.start(&desk.task("Dark mode", TaskKind::Feature), None, false).unwrap();
        assert_eq!(git(&started.folder, &["rev-parse", "HEAD"]), newest);
        assert!(attempt(&started.folder, &["rev-parse", "--abbrev-ref", "@{upstream}"]).unwrap().is_err());
        // A branch someone pushed already is continued, not begun again.
        let shared = desk.start(&desk.task("Shared", TaskKind::Bug), Some("fix/shared"), false).unwrap();
        assert_eq!(git(&shared.folder, &["rev-parse", "--abbrev-ref", "@{upstream}"]), "origin/fix/shared");
        // Nothing was pushed.
        assert_eq!(git(&desk.repository, &["ls-remote", "--heads", "origin"]).lines().count(), 2);
    }

    #[test]
    fn offline_is_offered_and_works() {
        let desk = Desk::with_remote();
        std::fs::rename(desk.root.join("origin.git"), desk.root.join("gone.git")).unwrap();
        let task = desk.task("Dark mode", TaskKind::Feature);
        let error = desk.start(&task, None, false).unwrap_err().to_string();
        assert!(error.contains("--offline"), "{error}");
        assert_eq!(desk.now(&task).status, TaskStatus::Todo);
        assert!(desk.start(&task, None, true).unwrap().created);
    }

    #[test]
    fn existing_branches_and_folders() {
        let desk = Desk::new();
        // A branch without a folder gets one.
        git(&desk.repository, &["branch", "fix/old"]);
        let old = desk.task("Old", TaskKind::Bug);
        let started = desk.start(&old, Some("fix/old"), false).unwrap();
        assert!(started.created);
        // Its folder deleted by hand: made again.
        std::fs::remove_dir_all(&started.folder).unwrap();
        assert!(desk.start(&old, None, false).unwrap().created);
        // Something else sits where the folder would go: left alone.
        let taken = desk.root.join("site.worktrees/fix-new");
        std::fs::create_dir_all(&taken).unwrap();
        write(taken.to_str().unwrap(), "mine.txt", "mine");
        let new = desk.task("New", TaskKind::Bug);
        assert!(desk.start(&new, Some("fix/new"), false).unwrap_err().to_string().contains("exists already"));
        assert_eq!(std::fs::read_to_string(taken.join("mine.txt")).unwrap(), "mine");
        assert_eq!(desk.now(&new).status, TaskStatus::Todo);
        assert!(!git(&desk.repository, &["branch", "--list", "fix/new"]).contains("fix/new"));
    }

    #[test]
    fn bad_names_never_reach_git_as_options() {
        let desk = Desk::new();
        let task = desk.task("Dark mode", TaskKind::Feature);
        for name in ["-f", "--force", "a..b", "a b", "HEAD", "x.lock", "@{-1}", "a~1", "/a", "a/"] {
            let error = desk.start(&task, Some(name), false).unwrap_err().to_string();
            assert!(error.contains("can't be a branch name"), "{name}: {error}");
        }
        assert!(!desk.root.join("site.worktrees").exists());
        desk.store.set_project_repository(desk.project.id.clone(), None).unwrap();
        assert!(desk.start(&task, None, false).unwrap_err().to_string().contains("no local repository"));
    }

    #[test]
    fn a_folder_goes_only_when_nothing_is_lost() {
        let desk = Desk::with_remote();
        let task = desk.task("Dark mode", TaskKind::Feature);
        assert!(desk.remove(&task, true).is_err());
        let folder = desk.start(&task, None, false).unwrap().folder;

        write(&folder, "new.txt", "text");
        let error = desk.remove(&task, true).unwrap_err().to_string();
        assert!(error.contains("1 uncommitted change: new.txt"), "{error}");
        write(&folder, ".gitignore", ".env\n");
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "--quiet", "-m", "Work"]);
        let error = desk.remove(&task, true).unwrap_err().to_string();
        assert!(error.contains("1 commit that is nowhere else"), "{error}");
        git(&folder, &["push", "--quiet", "origin", "HEAD"]);
        write(&folder, ".env", "KEY=1");

        let shown = desk.remove(&task, false).unwrap();
        assert_eq!((shown.removed, shown.ignored), (false, vec![".env".to_string()]));
        assert!(Path::new(&folder).exists());
        desk.store.claim_task(task.id.clone(), "claude".into(), None, false).unwrap();
        assert!(desk.remove(&task, true).unwrap_err().to_string().contains("claude is still working"));
        desk.store.release_task(task.id.clone(), None, None).unwrap();
        assert!(desk.remove(&task, true).unwrap().removed);
        assert!(!Path::new(&folder).exists());
        // The branch stays, and work can go on.
        assert!(desk.start(&task, None, false).unwrap().created);
        assert!(Path::new(&folder).join("new.txt").exists());
    }

    #[test]
    fn without_a_remote_only_merged_work_may_go() {
        let desk = Desk::new();
        let task = desk.task("Dark mode", TaskKind::Feature);
        let started = desk.start(&task, None, false).unwrap();
        git(&started.folder, &["commit", "--quiet", "--allow-empty", "-m", "Work"]);
        assert!(desk.remove(&task, true).is_err());
        git(&desk.repository, &["merge", "--quiet", &started.branch]);
        assert!(desk.remove(&task, true).unwrap().removed);
    }

    #[test]
    fn the_repository_itself_is_never_removed() {
        let desk = Desk::new();
        let task = desk.task("Main", TaskKind::Task);
        let started = desk.start(&task, Some("main"), false).unwrap();
        assert_eq!((started.created, started.folder.as_str()), (false, desk.repository.as_str()));
        assert!(desk.remove(&task, true).is_err());
        assert!(Path::new(&desk.repository).join(".git").exists());
    }
}
