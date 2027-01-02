//! Linking a project to a repository on GitHub, and bringing in its open issues. Nothing is written
//! before the person has seen the preview; then all of it is, in one transaction.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::Value;

use super::auth::{GitHub, SignIn};
use super::people;
use super::sync::{Agreed, in_one_write, label_ids};
use crate::error::CoreError;
use crate::model::{Project, TaskItem, TaskKind, TaskStatus};
use crate::store::ProjectStore;

/// The name issue links are kept under (`OutsideLink::connector`).
pub const CONNECTOR: &str = "github";
pub(super) const PAGE: usize = 100;
/// Where a person chooses which repositories Mugen may reach.
pub const INSTALL: &str = "https://github.com/apps/mugenboard/installations/new";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Repository {
    /// `owner/name`, spelled as GitHub spells it.
    pub name: String,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub number: i64,
    pub title: String,
    pub body: String,
    pub labels: Vec<Label>,
    /// Who has it, by their names on GitHub.
    pub people: Vec<String>,
    pub url: String,
    pub updated_at: String,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    /// GitHub's color, six hex digits.
    pub color: String,
}

/// What an import would bring in.
#[derive(Debug)]
pub struct Preview {
    pub repository: String,
    /// Open issues that no task is tied to, oldest first.
    pub issues: Vec<Issue>,
    /// Open issues left out because a task has them already.
    pub already_linked: usize,
}

impl Issue {
    /// The task type its labels say: `bug`, `enhancement` or `feature`, otherwise a plain task.
    pub fn kind(&self) -> TaskKind {
        let has = |name: &str| self.labels.iter().any(|label| label.name.eq_ignore_ascii_case(name));
        if has("bug") {
            TaskKind::Bug
        } else if has("enhancement") || has("feature") {
            TaskKind::Feature
        } else {
            TaskKind::Task
        }
    }

    /// `None` for a pull request, which GitHub lists among the issues.
    pub(super) fn read(value: &Value) -> Option<Issue> {
        if value.get("pull_request").is_some_and(|field| !field.is_null()) {
            return None;
        }
        let text = |value: &Value, name: &str| value[name].as_str().unwrap_or_default().to_string();
        let labels = value["labels"].as_array().into_iter().flatten();
        Some(Issue {
            number: value["number"].as_i64()?,
            title: text(value, "title").trim().to_string(),
            // GitHub's own editor writes Windows line ends.
            body: text(value, "body").replace("\r\n", "\n"),
            labels: labels
                .map(|label| Label { name: text(label, "name").trim().to_string(), color: text(label, "color") })
                .filter(|label| !label.name.is_empty())
                .collect(),
            people: value["assignees"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|person| text(person, "login"))
                .filter(|login| !login.is_empty())
                .collect(),
            url: text(value, "html_url"),
            updated_at: text(value, "updated_at"),
            closed: value["state"] == "closed",
        })
    }

    /// What both sides hold right after the import, for telling later who changed what.
    fn agreed(&self) -> String {
        Agreed::with(self).to_text()
    }
}

impl GitHub {
    /// The repositories the sign-in can reach, by name.
    pub fn repositories(&self) -> Result<Vec<Repository>, CoreError> {
        let mut found = Vec::new();
        match self.account()?.map(|account| account.sign_in) {
            // The app reaches what it was installed on, one account or organization at a time.
            Some(SignIn::App) => {
                for installation in self.pages("/user/installations?", "installations")? {
                    if let Some(id) = installation["id"].as_i64() {
                        found.extend(self.pages(&format!("/user/installations/{id}/repositories?"), "repositories")?);
                    }
                }
            }
            _ => found = self.pages("/user/repos?", "")?,
        }
        let mut repositories: Vec<Repository> = found.iter().filter_map(repository).collect();
        repositories.sort_by_key(|repository| repository.name.to_lowercase());
        repositories.dedup();
        Ok(repositories)
    }

    /// Ties `project` to a repository, after asking GitHub for it. Returns it as GitHub spells it.
    pub fn link(&self, store: &ProjectStore, project: &Project, name: &str) -> Result<Repository, CoreError> {
        let found = self.reach(name)?;
        self.keep_link(store, project, &found)?;
        Ok(found)
    }

    /// Makes a project of its own for a repository, named after it, and links the two. Nothing is made
    /// when the repository can't be reached, or a project here follows it already.
    pub fn add_project(&self, store: &ProjectStore, name: &str) -> Result<Project, CoreError> {
        let found = self.reach(name)?;
        for project in store.projects(false)? {
            if store.github_repository(&project.id)?.is_some_and(|linked| linked.eq_ignore_ascii_case(&found.name)) {
                return Err(CoreError::invalid(format!("{} is linked to {} already.", found.name, project.name)));
            }
        }
        let short = found.name.rsplit('/').next().unwrap_or(&found.name);
        let project = store.create_project(short.into())?;
        if let Err(error) = self.keep_link(store, &project, &found) {
            store.delete_project(project.id)?;
            return Err(error);
        }
        Ok(project)
    }

    /// The repository by this name, when it's there, may be used, and has issues.
    fn reach(&self, name: &str) -> Result<Repository, CoreError> {
        let name = repository_name(name)?;
        let answer = self.get(&format!("/repos/{name}"))?;
        match answer.status {
            200 => {}
            301 | 307 | 308 => {
                return Err(CoreError::invalid(format!("{name} has moved or was renamed. Use its new name.")));
            }
            403 | 404 => {
                return Err(CoreError::invalid(format!(
                    "Mugen can't reach {name}. Check the name, and that Mugen may use it: {INSTALL}"
                )));
            }
            _ => return Err(answer.refused()),
        }
        let found = repository(&answer.body).ok_or_else(|| answer.refused())?;
        if answer.body["has_issues"].as_bool() == Some(false) {
            return Err(CoreError::invalid(format!("Issues are turned off for {}.", found.name)));
        }
        Ok(found)
    }

    fn keep_link(&self, store: &ProjectStore, project: &Project, found: &Repository) -> Result<(), CoreError> {
        let before = store.github_repository(&project.id)?;
        store.set_github_repository(&project.id, Some(&found.name))?;
        if !before.is_some_and(|before| before.eq_ignore_ascii_case(&found.name)) {
            // In someone else's repository, a person's own notes stay here until they say otherwise.
            let owner = found.name.split('/').next().unwrap_or_default();
            let is_own = self.account()?.is_some_and(|account| account.login.eq_ignore_ascii_case(owner));
            people::set_sends_all(store, &project.id, is_own)?;
        }
        Ok(())
    }

    /// The open issues an import would bring in: all of them, or those with any of `labels`.
    pub fn preview(&self, store: &ProjectStore, project: &Project, labels: &[String]) -> Result<Preview, CoreError> {
        let repository = store.github_repository(&project.id)?.ok_or_else(|| {
            CoreError::invalid(format!(
                "{key} isn't linked to a repository. Run `mugen github link {key} owner/name` first.",
                key = project.key
            ))
        })?;
        let path = format!("/repos/{repository}/issues?state=open&sort=created&direction=asc&");
        let wanted = |issue: &Issue| {
            labels.is_empty() || issue.labels.iter().any(|label| labels.iter().any(|name| same_name(name, &label.name)))
        };
        // An issue opened or closed between two pages can shift one onto both.
        let mut seen = HashSet::new();
        let issues: Vec<Issue> = self
            .pages(&path, "")?
            .iter()
            .filter_map(Issue::read)
            .filter(|issue| wanted(issue) && seen.insert(issue.number))
            .collect();
        let linked = linked(store)?;
        let found = issues.len();
        let issues: Vec<Issue> =
            issues.into_iter().filter(|issue| !linked.contains(&outside_id(&repository, issue.number))).collect();
        Ok(Preview { repository, already_linked: found - issues.len(), issues })
    }

    /// Every item of a list that comes in pages, at `path` (ending in `?` or `&`). The items are in
    /// the field `key`, or are the answer itself when it's empty.
    pub(super) fn pages(&self, path: &str, key: &str) -> Result<Vec<Value>, CoreError> {
        Ok(self.pages_if_changed(path, key, "")?.map(|(items, _)| items).unwrap_or_default())
    }

    /// `pages`, or `None` while `etag` still names the list as it is. A list on one page comes with
    /// the etag to ask with next time; a longer one has none, since only its first page would count.
    pub(super) fn pages_if_changed(
        &self,
        path: &str,
        key: &str,
        etag: &str,
    ) -> Result<Option<(Vec<Value>, String)>, CoreError> {
        let mut all = Vec::new();
        for page in 1.. {
            let address = format!("{path}per_page={PAGE}&page={page}");
            let known = if page == 1 { etag } else { "" };
            let mut answer = self.ask(|http, token| http.get_if_changed(&address, token, known))?;
            if answer.status == 304 {
                return Ok(None);
            }
            if answer.status == 404 {
                return Err(CoreError::invalid(format!(
                    "GitHub can't find that any more, or Mugen may no longer use it: {INSTALL}"
                )));
            }
            let list = if key.is_empty() { answer.body.take() } else { answer.body[key].take() };
            let (200, Value::Array(items)) = (answer.status, list) else { return Err(answer.refused()) };
            let last = items.len() < PAGE;
            all.extend(items);
            if last {
                return Ok(Some((all, if page == 1 { answer.etag } else { String::new() })));
            }
        }
        Ok(None)
    }
}

/// Makes a task of each issue, in the first To Do lane, tied to its issue. All of them or none.
/// An issue that got a task since the preview is left out. The transaction is on the store's one
/// connection, so an app with other work going on gives this a store of its own.
pub fn import(
    store: &ProjectStore,
    project: &Project,
    repository: &str,
    issues: &[Issue],
) -> Result<Vec<TaskItem>, CoreError> {
    add(store, project, repository, issues, "")
}

/// `import`, where the signed-in account is known to be `me`.
pub(super) fn add(
    store: &ProjectStore,
    project: &Project,
    repository: &str,
    issues: &[Issue],
    me: &str,
) -> Result<Vec<TaskItem>, CoreError> {
    if project.archived {
        return Err(CoreError::invalid(format!("{} is archived. Restore it first.", project.key)));
    }
    in_one_write(store, || create_all(store, project, repository, issues, me))
}

fn create_all(
    store: &ProjectStore,
    project: &Project,
    repository: &str,
    issues: &[Issue],
    me: &str,
) -> Result<Vec<TaskItem>, CoreError> {
    let lanes = store.lanes(project.id.clone())?;
    let lane = lanes
        .iter()
        .find(|lane| lane.status == TaskStatus::Todo)
        .or_else(|| lanes.iter().find(|lane| lane.status == TaskStatus::Backlog))
        .ok_or_else(|| CoreError::invalid(format!("{} has no To Do lane.", project.key)))?;
    let linked = linked(store)?;
    let mut tasks = Vec::with_capacity(issues.len());
    for issue in issues {
        let id = outside_id(repository, issue.number);
        if linked.contains(&id) {
            continue;
        }
        let mut task = store.create_task(lane.id.clone(), issue.title.clone(), false)?;
        task.notes = issue.body.clone();
        task.kind = issue.kind();
        let mut task = store.update_task(task)?;
        let names: Vec<String> = issue.labels.iter().map(|label| label.name.clone()).collect();
        let ids = label_ids(store, project, &names, &issue.labels)?;
        if !ids.is_empty() {
            task = store.set_task_labels(task.id, ids)?;
        }
        store.connect_task(task.id.clone(), CONNECTOR.into(), id, issue.url.clone())?;
        store.set_outside_state(task.id.clone(), CONNECTOR.into(), issue.agreed())?;
        people::keep(store, &task.id, &issue.people, me)?;
        tasks.push(task);
    }
    if !tasks.is_empty() {
        // An issue may have changed between the preview and now: the next sync looks from the
        // oldest of them on.
        super::sync::start_over(&store.connection(), &project.id)?;
    }
    Ok(tasks)
}

/// `owner/repo#24`, how a task names its issue.
pub fn outside_id(repository: &str, number: i64) -> String {
    format!("{repository}#{number}")
}

pub(super) fn linked(store: &ProjectStore) -> Result<HashSet<String>, CoreError> {
    let links = store.outside_links(None, Some(CONNECTOR.into()))?;
    Ok(links.into_iter().map(|link| link.outside_id).collect())
}

fn repository(value: &Value) -> Option<Repository> {
    let name = repository_name(value["full_name"].as_str()?).ok()?;
    Some(Repository { name, private: value["private"].as_bool().unwrap_or_default() })
}

/// `owner/name`, also from the repository's address. Only what GitHub allows in a name gets through,
/// since it becomes part of the address asked for.
fn repository_name(text: &str) -> Result<String, CoreError> {
    let name = text.trim().trim_start_matches("https://github.com/").trim_end_matches('/').trim_end_matches(".git");
    let part = |part: &str| {
        !part.is_empty()
            && !part.chars().all(|c| c == '.')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    match name.split('/').collect::<Vec<_>>()[..] {
        [owner, repository] if part(owner) && part(repository) => Ok(name.to_string()),
        _ => Err(CoreError::invalid(format!("'{}' isn't a repository. Write it as owner/name.", text.trim()))),
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Mugen's label color closest to GitHub's, by hue.
pub(super) fn nearest_color(hex: &str) -> &'static str {
    let Some(rgb) = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6) else { return "gray" };
    let [r, g, b] = [rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255].map(|part| f64::from(part) / 255.0);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let spread = high - low;
    if spread < 0.12 {
        return "gray";
    }
    let sixth = if high == r {
        ((g - b) / spread).rem_euclid(6.0)
    } else if high == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    match sixth * 60.0 {
        hue if hue < 14.0 => "red",
        hue if hue < 42.0 => "orange",
        hue if hue < 68.0 => "yellow",
        hue if hue < 160.0 => "green",
        hue if hue < 192.0 => "teal",
        hue if hue < 224.0 => "blue",
        hue if hue < 250.0 => "indigo",
        hue if hue < 292.0 => "purple",
        hue if hue < 340.0 => "pink",
        _ => "red",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::super::testing::{signed_in, stand_in};
    use super::*;

    fn board() -> (Arc<ProjectStore>, Project) {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Web".into()).unwrap();
        (store, project)
    }

    fn issue(number: i64, labels: &[&str]) -> Value {
        let labels: Vec<Value> = labels.iter().map(|name| json!({ "name": name, "color": "d73a4a" })).collect();
        json!({ "number": number, "title": format!("Issue {number}"), "body": "One\r\nTwo", "labels": labels,
                "html_url": format!("https://github.com/ama/site/issues/{number}"), "updated_at": "2026-12-01T10:00:00Z" })
    }

    fn linked_board() -> (Arc<ProjectStore>, Project) {
        let (store, project) = board();
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
        (store, project)
    }

    #[test]
    fn linking_keeps_githubs_spelling_and_says_what_is_wrong() {
        let (store, project) = board();
        let (url, asked) = stand_in(vec![
            (200, json!({ "full_name": "Ama/Site", "private": true, "has_issues": true })),
            (404, json!({ "message": "Not Found" })),
            (301, json!({ "message": "Moved Permanently" })),
            (200, json!({ "full_name": "ama/old", "private": false, "has_issues": false })),
        ]);
        let github = signed_in(&url);
        let linked = github.link(&store, &project, " https://github.com/ama/site/ ").unwrap();
        assert_eq!(linked, Repository { name: "Ama/Site".into(), private: true });
        assert_eq!(store.github_repository(&project.id).unwrap().as_deref(), Some("Ama/Site"));
        assert!(asked.lock().unwrap()[0].starts_with("GET /repos/ama/site "));
        for says in ["can't reach", "renamed", "turned off"] {
            let error = github.link(&store, &project, "ama/old").unwrap_err().to_string();
            assert!(error.contains(says), "{error}");
        }
        // None of them reach the network, or change the link.
        for name in ["", "site", "a/b/c", "../user", "ama/..", "ama/si te", "ama/site?x=1", "ama/site#1"] {
            assert!(github.link(&store, &project, name).unwrap_err().to_string().contains("owner/name"), "{name}");
        }
        assert_eq!(store.github_repository(&project.id).unwrap().as_deref(), Some("Ama/Site"));
    }

    #[test]
    fn a_repository_belongs_to_one_project() {
        let (store, project) = linked_board();
        let other = store.create_project("App".into()).unwrap();
        let error = store.set_github_repository(&other.id, Some("AMA/site")).unwrap_err().to_string();
        assert!(error.contains("WEB"), "{error}");
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
        store.set_github_repository(&project.id, None).unwrap();
        store.set_github_repository(&other.id, Some("ama/site")).unwrap();
        store.delete_project(other.id).unwrap();
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
    }

    #[test]
    fn the_app_lists_the_repositories_of_every_installation() {
        let repo = |name: &str| json!({ "full_name": name, "private": false });
        let (url, _) = stand_in(vec![
            (200, json!({ "installations": [{ "id": 1 }, { "id": 2 }] })),
            (200, json!({ "repositories": [repo("ama/site")] })),
            (200, json!({ "repositories": [repo("club/App"), repo("Club/api")] })),
        ]);
        let names: Vec<String> = signed_in(&url).repositories().unwrap().into_iter().map(|found| found.name).collect();
        assert_eq!(names, ["ama/site", "Club/api", "club/App"]);
    }

    #[test]
    fn the_preview_reads_every_page_and_leaves_out_pull_requests() {
        let (store, project) = linked_board();
        let mut first: Vec<Value> = (1..=100).map(|number| issue(number, &[])).collect();
        first[4]["pull_request"] = json!({ "url": "x" });
        // Issue 100 again: something closed between the two pages.
        let (url, asked) = stand_in(vec![(200, json!(first)), (200, json!([issue(100, &[]), issue(101, &["Bug"])]))]);
        let preview = signed_in(&url).preview(&store, &project, &[]).unwrap();
        assert_eq!(preview.issues.len(), 100);
        assert!(!preview.issues.iter().any(|issue| issue.number == 5));
        assert_eq!(preview.issues.last().unwrap().kind(), TaskKind::Bug);
        assert!(asked.lock().unwrap()[1].contains("page=2"));
        assert!(store.tasks(project.id).unwrap().is_empty());
    }

    #[test]
    fn importing_twice_makes_nothing_twice() {
        let (store, project) = linked_board();
        store.create_label(project.id.clone(), "bug".into(), "pink".into()).unwrap();
        let page = json!([issue(7, &["Bug", "À faire 🎯"]), issue(9, &["enhancement"]), issue(12, &[])]);
        let mut empty = issue(15, &[]);
        empty["body"] = Value::Null;
        let mut later = page.clone();
        later.as_array_mut().unwrap().push(empty);
        let (url, _) = stand_in(vec![(200, page), (200, later)]);
        let github = signed_in(&url);

        let preview = github.preview(&store, &project, &[]).unwrap();
        let tasks = import(&store, &project, &preview.repository, &preview.issues).unwrap();
        assert_eq!(
            tasks.iter().map(|task| task.kind).collect::<Vec<_>>(),
            [TaskKind::Bug, TaskKind::Feature, TaskKind::Task]
        );
        assert_eq!((tasks[0].title.as_str(), tasks[0].notes.as_str()), ("Issue 7", "One\nTwo"));
        assert_eq!(tasks[0].status, TaskStatus::Todo);
        assert_eq!(tasks[0].label_ids.len(), 2);
        let labels = store.labels(project.id.clone()).unwrap();
        assert_eq!(labels.iter().filter(|label| label.name.eq_ignore_ascii_case("bug")).count(), 1);
        assert!(labels.iter().any(|label| label.name == "À faire 🎯" && label.color == "red"));
        let link = store.outside_link("github".into(), "ama/site#7".into()).unwrap().unwrap();
        assert_eq!((link.task_id, link.url.as_str()), (tasks[0].id.clone(), "https://github.com/ama/site/issues/7"));
        let agreed: Value = serde_json::from_str(&link.agreed).unwrap();
        assert_eq!((&agreed["state"], &agreed["labels"][0]), (&json!("open"), &json!("Bug")));

        // The same issues handed over again, as when two imports run at once.
        assert!(import(&store, &project, "ama/site", &preview.issues).unwrap().is_empty());
        let again = github.preview(&store, &project, &[]).unwrap();
        assert_eq!((again.already_linked, again.issues.len()), (3, 1));
        assert_eq!(import(&store, &project, "ama/site", &again.issues).unwrap()[0].notes, "");
        assert_eq!(store.tasks(project.id).unwrap().len(), 4);
    }

    #[test]
    fn three_hundred_issues_come_in_at_once_and_only_once() {
        let (store, project) = linked_board();
        let page = |from: i64| (200, json!((from..from + 100).map(|n| issue(n, &["bug"])).collect::<Vec<_>>()));
        let pages = || vec![page(1), page(101), page(201), (200, json!([]))];
        let (url, _) = stand_in([pages(), pages()].concat());
        let github = signed_in(&url);
        let preview = github.preview(&store, &project, &[]).unwrap();
        assert_eq!(import(&store, &project, &preview.repository, &preview.issues).unwrap().len(), 300);
        let again = github.preview(&store, &project, &[]).unwrap();
        assert_eq!((again.already_linked, again.issues.len()), (300, 0));
        assert_eq!(store.tasks(project.id).unwrap().len(), 300);
    }

    #[test]
    fn an_archived_task_keeps_its_issue_from_coming_back() {
        let (store, project) = linked_board();
        let (url, _) = stand_in(vec![(200, json!([issue(7, &[])])), (200, json!([issue(7, &[])]))]);
        let github = signed_in(&url);
        let preview = github.preview(&store, &project, &[]).unwrap();
        let task = import(&store, &project, "ama/site", &preview.issues).unwrap().remove(0);
        store.archive_task(task.id).unwrap();
        assert!(github.preview(&store, &project, &[]).unwrap().issues.is_empty());
    }

    #[test]
    fn a_failure_halfway_leaves_nothing_behind() {
        let (store, project) = linked_board();
        let good = Issue::read(&issue(1, &["Design"])).unwrap();
        let bad = Issue { number: 2, title: "  ".into(), ..good.clone() };
        assert!(import(&store, &project, "ama/site", &[good.clone(), bad]).is_err());
        assert!(store.tasks(project.id.clone()).unwrap().is_empty());
        assert!(store.labels(project.id.clone()).unwrap().is_empty());
        // The numbers weren't used up either, and the store still takes writes.
        assert_eq!(import(&store, &project, "ama/site", &[good]).unwrap()[0].number, 1);
    }

    #[test]
    fn labels_choose_what_comes_in() {
        let (store, project) = linked_board();
        let page = json!([issue(1, &["bug"]), issue(2, &["Docs"]), issue(3, &["other"]), issue(4, &[])]);
        let (url, _) = stand_in(vec![(200, page)]);
        let preview = signed_in(&url).preview(&store, &project, &["Bug".into(), "docs".into()]).unwrap();
        assert_eq!(preview.issues.iter().map(|issue| issue.number).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_limit_or_a_broken_page_stops_the_preview() {
        let (store, project) = linked_board();
        let full: Vec<Value> = (1..=100).map(|number| issue(number, &[])).collect();
        let (url, _) = stand_in(vec![
            (200, json!(full)),
            (502, Value::Null),
            (404, json!({ "message": "Not Found" })),
            (403, json!({ "message": "API rate limit exceeded" })),
        ]);
        let github = signed_in(&url);
        for says in ["502", "can't find", "rate limit", "slow down"] {
            let error = github.preview(&store, &project, &[]).unwrap_err().to_string();
            assert!(error.contains(says), "{error}");
        }
    }

    #[test]
    fn colors_come_close() {
        for (hex, name) in [
            ("d73a4a", "red"),
            ("a2eeef", "teal"),
            ("0075ca", "blue"),
            ("7057ff", "indigo"),
            ("cfd3d7", "gray"),
            ("e4e669", "yellow"),
            ("008672", "teal"),
            ("0e8a16", "green"),
            ("d93f0b", "orange"),
            ("d876e3", "pink"),
            ("", "gray"),
            ("zzzzzz", "gray"),
        ] {
            assert_eq!(nearest_color(hex), name, "{hex}");
        }
    }
}
