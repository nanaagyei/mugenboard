//! GitHub as an app shows it: one object the Mac and Windows apps call, and the words its screens share with
//! the Linux app. Calls that reach GitHub or run Git take their time and open a store of their
//! own (`GitHub::sync` says why); an app makes them off its main thread.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use super::import::{self, CONNECTOR, INSTALL, Issue, Preview};
use super::people;
use super::pulls::{self, PullRequest, PullState};
use super::sync::{self, Report, is_disconnected};
use super::{DeviceCode, GitHub, Poll, SignIn};
use crate::error::CoreError;
use crate::model::{Project, TaskItem};
use crate::store::ProjectStore;
use crate::worktree;

/// A failure without what is for the command only, and what would help.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubProblem {
    pub message: String,
    /// Mugen may not use the repository: offer `access_url`.
    pub needs_access: bool,
    pub needs_sign_in: bool,
}

/// Reads a failure of the core for a screen.
#[uniffi::export]
pub fn explain_github_problem(message: &str) -> GitHubProblem {
    let needs_sign_in = message.contains("ign in") || message.contains("isn't connected");
    let message = message.split(" Run `mugen").next().unwrap_or_default();
    let (message, needs_access) = match message.strip_suffix(INSTALL) {
        Some(text) => (format!("{}.", text.trim_end_matches([':', ' ', '.'])), true),
        None => (message.to_string(), false),
    };
    GitHubProblem { message, needs_access, needs_sign_in }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubAccount {
    pub login: String,
    /// Signed in through the `gh` command, which has no list of chosen repositories.
    pub uses_gh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubCode {
    pub code: String,
    pub url: String,
    /// Seconds.
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubRepository {
    pub name: String,
    pub is_private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubIssue {
    pub number: i64,
    pub title: String,
    pub labels: Vec<String>,
    /// Who has it on GitHub.
    pub people: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubPreview {
    pub repository: String,
    pub issues: Vec<GitHubIssue>,
    /// Open issues left out because a task has them already.
    pub already_linked: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubLink {
    pub repository: String,
    /// Why the last sync failed, or nothing.
    pub problem: Option<GitHubProblem>,
    /// New open issues become work items by themselves.
    pub adds_new: bool,
    /// Title and notes go to GitHub too, and not only status, labels, and who has it.
    pub sends_all: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitHubPullState {
    Draft,
    Open,
    ChangesRequested,
    Approved,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubPull {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub state: GitHubPullState,
}

/// What a task has on GitHub and in Git. Tasks without any of it aren't listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record, serde::Serialize)]
pub struct GitHubTask {
    /// `#24`, or empty.
    pub issue: String,
    pub issue_url: String,
    /// The issue was deleted, moved, or went out of reach.
    pub is_disconnected: bool,
    pub pull: Option<GitHubPull>,
    /// Empty until work was started.
    pub branch: String,
    /// The branch's folder, empty when it was removed.
    pub folder: String,
    /// Who has the issue on GitHub, by their names there.
    pub people: Vec<String>,
    /// The signed-in account is one of them.
    pub is_mine: bool,
    /// The person took it here, but isn't on the issue: someone else was first, or they may not.
    pub is_held: bool,
    /// Title or notes differ from the issue's, and stay here until the person sends them.
    pub has_own_words: bool,
}

/// What a sync did, a line each, for the person who asked for it.
pub fn told(report: &Report) -> Vec<String> {
    let items = |count: usize| if count == 1 { "1 work item".to_string() } else { format!("{count} work items") };
    let mut lines = Vec::new();
    if !report.added.is_empty() {
        let new =
            if report.added.len() == 1 { "1 new issue".into() } else { format!("{} new issues", report.added.len()) };
        lines.push(format!("{new} added from GitHub."));
    }
    if !report.received.is_empty() {
        lines.push(format!("{} updated from GitHub.", items(report.received.len())));
    }
    if !report.sent.is_empty() {
        lines.push(format!("{} sent to GitHub.", items(report.sent.len())));
    }
    if !report.finished.is_empty() {
        lines.push(format!("Moved to Done after a merge: {}.", report.finished.join(", ")));
    }
    if !report.disconnected.is_empty() {
        lines.push(format!("Issue gone or out of reach: {}.", report.disconnected.join(", ")));
    }
    if !report.local_pictures.is_empty() {
        lines.push(format!("Has a picture that is only on this computer: {}.", report.local_pictures.join(", ")));
    }
    lines.extend(report.problems.iter().map(|problem| explain_github_problem(problem).message));
    lines
}

/// The names of every label on the issues, once each, in order.
pub fn label_names(issues: &[Issue]) -> Vec<String> {
    let mut names: Vec<String> = issues.iter().flat_map(|i| &i.labels).map(|label| label.name.clone()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

#[derive(uniffi::Object)]
pub struct GitHubHub {
    github: GitHub,
    /// Only read, and only for what is quick.
    store: Arc<ProjectStore>,
    path: String,
    /// The code being waited for. It holds a secret, so it stays on this side.
    code: Mutex<Option<Arc<DeviceCode>>>,
    /// The issues last shown for each project, which an import takes from by number.
    previews: Mutex<HashMap<String, Preview>>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl GitHubHub {
    pub(crate) fn with(github: GitHub, store: Arc<ProjectStore>, path: String) -> Arc<Self> {
        Arc::new(GitHubHub { github, store, path, code: Mutex::default(), previews: Mutex::default() })
    }

    fn own_store(&self) -> Result<Arc<ProjectStore>, CoreError> {
        ProjectStore::open(self.path.clone())
    }
}

fn project_of(store: &ProjectStore, id: &str) -> Result<Project, CoreError> {
    store.projects(true)?.into_iter().find(|project| project.id == id).ok_or_else(|| CoreError::not_found(id))
}

fn task_of(store: &ProjectStore, id: String) -> Result<(TaskItem, Project), CoreError> {
    let task = store.task(id.clone())?.ok_or_else(|| CoreError::not_found(&id))?;
    let project = project_of(store, &task.project_id)?;
    Ok((task, project))
}

#[uniffi::export]
impl GitHubHub {
    #[uniffi::constructor]
    pub fn new(store: Arc<ProjectStore>, store_path: String) -> Arc<Self> {
        Self::with(GitHub::for_store(&store_path), store, store_path)
    }

    /// Where a person chooses which repositories Mugen may use.
    pub fn access_url(&self) -> String {
        INSTALL.into()
    }

    // Off the main thread from here: these read the password store, reach GitHub, or run Git.

    pub fn account(&self) -> Result<Option<GitHubAccount>, CoreError> {
        let account = self.github.account()?;
        Ok(account.map(|account| GitHubAccount { login: account.login, uses_gh: account.sign_in == SignIn::Gh }))
    }

    /// Asks for a code to enter on GitHub. A new one takes the place of the last.
    pub fn begin_sign_in(&self) -> Result<GitHubCode, CoreError> {
        let code = Arc::new(self.github.begin()?);
        let shown = GitHubCode {
            code: code.code.clone(),
            url: code.url.clone(),
            expires_in: code.expires_in,
            interval: code.interval,
        };
        *lock(&self.code) = Some(code);
        Ok(shown)
    }

    /// Seconds to wait before asking again, or nothing once someone is signed in.
    pub fn poll_sign_in(&self) -> Result<Option<u64>, CoreError> {
        let code = lock(&self.code).clone().ok_or_else(|| CoreError::invalid("Ask for a code first."))?;
        Ok(match self.github.poll(&code)? {
            Poll::Waiting(seconds) => Some(seconds),
            Poll::SignedIn(_) => {
                *lock(&self.code) = None;
                None
            }
        })
    }

    pub fn sign_in_with_gh(&self) -> Result<(), CoreError> {
        self.github.sign_in_with_gh().map(|_| ())
    }

    pub fn sign_out(&self) -> Result<(), CoreError> {
        self.github.sign_out()
    }

    pub fn repositories(&self) -> Result<Vec<GitHubRepository>, CoreError> {
        let found = self.github.repositories()?;
        Ok(found.into_iter().map(|found| GitHubRepository { name: found.name, is_private: found.private }).collect())
    }

    pub fn link(&self, project_id: String, repository: String) -> Result<(), CoreError> {
        let store = self.own_store()?;
        self.github.link(&store, &project_of(&store, &project_id)?, &repository).map(|_| ())
    }

    /// Makes a project for a repository and links them. Returns the project's id.
    pub fn add_project(&self, repository: String) -> Result<String, CoreError> {
        let store = self.own_store()?;
        self.github.add_project(&store, &repository).map(|project| project.id)
    }

    pub fn preview(&self, project_id: String) -> Result<GitHubPreview, CoreError> {
        let store = self.own_store()?;
        let preview = self.github.preview(&store, &project_of(&store, &project_id)?, &[])?;
        let shown = GitHubPreview {
            repository: preview.repository.clone(),
            issues: preview
                .issues
                .iter()
                .map(|issue| GitHubIssue {
                    people: issue.people.clone(),
                    number: issue.number,
                    title: issue.title.clone(),
                    labels: issue.labels.iter().map(|label| label.name.clone()).collect(),
                })
                .collect(),
            already_linked: preview.already_linked as u32,
        };
        lock(&self.previews).insert(project_id, preview);
        Ok(shown)
    }

    /// Imports the issues with these numbers from the last preview, all or none. Returns how many.
    pub fn import_issues(&self, project_id: String, numbers: Vec<i64>) -> Result<u32, CoreError> {
        let (repository, issues) = {
            let previews = lock(&self.previews);
            let preview = previews.get(&project_id).ok_or_else(|| CoreError::invalid("Load the issues first."))?;
            let wanted = preview.issues.iter().filter(|issue| numbers.contains(&issue.number)).cloned();
            (preview.repository.clone(), wanted.collect::<Vec<Issue>>())
        };
        let store = self.own_store()?;
        let project = project_of(&store, &project_id)?;
        if store.github_repository(&project_id)?.as_deref() != Some(repository.as_str()) {
            return Err(CoreError::invalid("The project's repository changed. Load the issues again."));
        }
        let made = import::import(&store, &project, &repository, &issues)?;
        lock(&self.previews).remove(&project_id);
        Ok(made.len() as u32)
    }

    /// Whether new open issues become work items by themselves. The next sync brings in all that are open.
    pub fn set_adds_new(&self, project_id: String, on: bool) -> Result<(), CoreError> {
        people::set_adds_new(&self.store, &project_id, on)
    }

    /// Whether title and notes go to GitHub too, or only status, labels, and who has it.
    pub fn set_sends_all(&self, project_id: String, on: bool) -> Result<(), CoreError> {
        people::set_sends_all(&self.store, &project_id, on)
    }

    /// Assigns a task to the person here. When others have its issue it returns them and changes nothing,
    /// unless the person wants to `join` them. Quick; sync afterwards, so GitHub knows at once.
    pub fn assign_me(&self, task_id: String, join: bool) -> Result<Vec<String>, CoreError> {
        people::assign_me(&self.store, &task_id, join)
    }

    /// Sends a task's title and notes to its issue.
    pub fn send_words(&self, task_id: String) -> Result<(), CoreError> {
        let store = self.own_store()?;
        let (task, project) = task_of(&store, task_id)?;
        self.github.send_words(&store, &project, &task)
    }

    /// Gives a task its issue's title and notes again.
    pub fn use_github_words(&self, task_id: String) -> Result<(), CoreError> {
        let store = self.own_store()?;
        let (task, project) = task_of(&store, task_id)?;
        self.github.use_github_words(&store, &project, &task)
    }

    /// Syncs now. Returns what it did, a line each; nothing when both sides were the same already.
    pub fn sync_now(&self, project_id: String) -> Result<Vec<String>, CoreError> {
        let store = self.own_store()?;
        self.github.sync(&store, &project_of(&store, &project_id)?, true).map(|report| told(&report))
    }

    pub fn create_issue(&self, task_id: String) -> Result<(), CoreError> {
        let store = self.own_store()?;
        let (task, project) = task_of(&store, task_id)?;
        self.github.create_issue(&store, &project, &task).map(|_| ())
    }

    /// Makes the branch and its folder, and moves the task to In Progress. Returns the folder.
    pub fn start_work(&self, task_id: String, branch: String, offline: bool) -> Result<String, CoreError> {
        let store = self.own_store()?;
        let (task, project) = task_of(&store, task_id)?;
        Ok(worktree::start(&store, &project, &task, Some(&branch), offline)?.folder)
    }

    // Quick: these only read the store, or write one row of it.

    pub fn suggested_branch(&self, task_id: String) -> Result<String, CoreError> {
        let (task, project) = task_of(&self.store, task_id)?;
        worktree::branch_for(&self.store, &project, &task)
    }

    pub fn unlink(&self, project_id: String) -> Result<(), CoreError> {
        self.store.set_github_repository(&project_id, None)
    }

    pub fn repository_link(&self, project_id: String) -> Result<Option<GitHubLink>, CoreError> {
        let Some(repository) = self.store.github_repository(&project_id)? else { return Ok(None) };
        let problem = sync::problem(&self.store, &project_id)?;
        let problem = (!problem.is_empty()).then(|| explain_github_problem(&problem));
        let people::Choices { adds_new, sends_all } = people::choices(&self.store, &project_id)?;
        Ok(Some(GitHubLink { repository, problem, adds_new, sends_all }))
    }

    /// Every task that has an issue, a pull request, or a branch, by id. Pull requests are read for
    /// these projects only.
    pub fn tasks(&self, project_ids: Vec<String>) -> Result<HashMap<String, GitHubTask>, CoreError> {
        let mut found: HashMap<String, GitHubTask> = HashMap::new();
        let links = self.store.outside_links(None, Some(CONNECTOR.into()))?;
        let links: HashMap<String, _> = links.into_iter().map(|link| (link.task_id.clone(), link)).collect();
        for link in links.values() {
            let task = found.entry(link.task_id.clone()).or_default();
            task.is_disconnected = is_disconnected(link);
            task.issue =
                link.outside_id.rsplit_once('#').map_or(link.outside_id.clone(), |(_, number)| format!("#{number}"));
            task.issue_url = link.url.clone();
            task.is_held = sync::is_held(link);
        }
        for (id, holders) in people::holders(&self.store.connection())? {
            let task = found.entry(id).or_default();
            task.is_mine = holders.iter().any(|holder| holder.is_me);
            task.people = holders.into_iter().map(|holder| holder.login).collect();
        }
        for (id, work) in worktree::all(&self.store)? {
            let task = found.entry(id).or_default();
            (task.branch, task.folder) = (work.branch, work.folder);
        }
        for project in project_ids {
            if people::choices(&self.store, &project).is_ok_and(|choices| !choices.sends_all) {
                for task in self.store.tasks(project.clone())? {
                    if let Some(link) = links.get(&task.id) {
                        found.entry(task.id.clone()).or_default().has_own_words = sync::has_own_words(link, &task);
                    }
                }
            }
            for (id, pull) in pulls::pull_requests(&self.store, &project)? {
                found.entry(id).or_default().pull = Some(shown(pull));
            }
        }
        Ok(found)
    }
}

fn shown(pull: PullRequest) -> GitHubPull {
    GitHubPull {
        number: pull.number,
        title: pull.title,
        url: pull.url,
        state: match pull.state {
            PullState::Draft => GitHubPullState::Draft,
            PullState::Open => GitHubPullState::Open,
            PullState::ChangesRequested => GitHubPullState::ChangesRequested,
            PullState::Approved => GitHubPullState::Approved,
            PullState::Merged => GitHubPullState::Merged,
            PullState::Closed => GitHubPullState::Closed,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{FakeGitHub, signed_in};
    use super::*;

    #[test]
    fn a_screen_gets_the_message_and_what_would_help() {
        let lost = explain_github_problem(&format!("Mugen can't reach ama/site any more: {INSTALL}"));
        assert_eq!((lost.message.as_str(), lost.needs_access), ("Mugen can't reach ama/site any more.", true));
        let signed_out = explain_github_problem("GitHub isn't connected. Run `mugen github login` first.");
        assert_eq!((signed_out.message.as_str(), signed_out.needs_sign_in), ("GitHub isn't connected.", true));
        assert!(explain_github_problem("GitHub no longer accepts this sign-in. Sign in again.").needs_sign_in);
        let offline = explain_github_problem("Couldn't reach GitHub. Check the internet connection.");
        assert!(!offline.needs_sign_in && !offline.needs_access);
    }

    #[test]
    fn an_app_links_imports_syncs_and_reads_it_back() {
        let folder = std::env::temp_dir().join(format!("openboard-hub-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("board.sqlite").to_string_lossy().into_owned();
        let store = ProjectStore::open(path.clone()).unwrap();
        let project = store.create_project("Website".into()).unwrap();
        let fake = FakeGitHub::new();
        let numbers = [("Header", "bug"), ("Footer", "docs"), ("Menu", "bug")]
            .map(|(title, label)| fake.repo().add(title, "", &[label]));
        let hub = GitHubHub::with(signed_in(&fake.url), store.clone(), path);

        assert!(hub.import_issues(project.id.clone(), vec![1]).is_err(), "nothing was shown yet");
        assert_eq!(hub.repository_link(project.id.clone()).unwrap(), None);
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
        let shown = hub.preview(project.id.clone()).unwrap();
        assert_eq!(shown.issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), numbers);
        assert_eq!(shown.issues[0].labels, ["bug"]);
        assert_eq!(hub.import_issues(project.id.clone(), vec![numbers[0], numbers[2]]).unwrap(), 2);
        assert!(hub.import_issues(project.id.clone(), vec![2]).is_err(), "each preview is imported once");

        let mut titles: Vec<String> = store.tasks(project.id.clone()).unwrap().into_iter().map(|t| t.title).collect();
        titles.sort();
        assert_eq!(titles, ["Header", "Menu"]);
        fake.repo().edit(numbers[0], serde_json::json!({ "title": "Header, fixed" }));
        assert_eq!(hub.sync_now(project.id.clone()).unwrap(), ["1 work item updated from GitHub."]);

        let tasks = hub.tasks(vec![project.id.clone()]).unwrap();
        assert_eq!(tasks.len(), 2);
        assert!(tasks.values().any(|task| task.issue == "#1" && task.issue_url.ends_with("/issues/1")));
        let id = tasks.iter().find(|(_, task)| task.issue == "#1").unwrap().0.clone();
        assert_eq!(hub.suggested_branch(id).unwrap(), "fix/1-header-fixed");
        assert_eq!(hub.repository_link(project.id.clone()).unwrap().unwrap().problem, None);
        hub.unlink(project.id.clone()).unwrap();
        assert_eq!(hub.repository_link(project.id).unwrap(), None);
        let _ = std::fs::remove_dir_all(folder);
    }
}
