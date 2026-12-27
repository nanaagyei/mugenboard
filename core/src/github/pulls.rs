//! The pull requests of tasks: found by the task's branch or by GitHub's closing words (`Fixes #24`),
//! kept on this device so a card can show one without waiting, and a merged one finishes its task.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use super::auth::GitHub;
use super::import::PAGE;
use super::sync::{OVERLAP_MS, Report, first_lane, github_time, in_one_write, millis};
use crate::error::CoreError;
use crate::model::{Project, TaskItem, TaskStatus};
use crate::store::ProjectStore;

/// The first look goes back this many pages of 100, the most recently changed first.
const FIRST_LOOK: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Draft,
    Open,
    ChangesRequested,
    Approved,
    Merged,
    /// Closed without merging.
    Closed,
}

/// A task's pull request, as it was at the last sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PullRequest {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub state: PullState,
}

impl PullState {
    const ALL: [PullState; 6] =
        [Self::Draft, Self::Open, Self::ChangesRequested, Self::Approved, Self::Merged, Self::Closed];

    fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Open => "open",
            Self::ChangesRequested => "changes_requested",
            Self::Approved => "approved",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }

    fn parse(text: &str) -> PullState {
        Self::ALL.into_iter().find(|state| state.as_str() == text).unwrap_or(Self::Open)
    }
}

/// The pull request to show for each task of the project that has one. Of several, a merged one
/// comes first, then one that's still open, then the task's own branch, then the newest.
pub fn pull_requests(store: &ProjectStore, project_id: &str) -> Result<HashMap<String, PullRequest>, CoreError> {
    let connection = store.connection();
    let mut statement = connection.prepare(
        "SELECT p.task_id, p.number, p.title, p.url, p.state FROM task_pull p JOIN task t ON t.id = p.task_id
         WHERE t.project_id = ?1
         ORDER BY p.state = 'merged', p.state <> 'closed', p.by_branch, p.number",
    )?;
    let rows = statement.query_map([project_id], |row| {
        let state = PullState::parse(&row.get::<_, String>(4)?);
        Ok((row.get(0)?, PullRequest { number: row.get(1)?, title: row.get(2)?, url: row.get(3)?, state }))
    })?;
    // The best comes last and stays.
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Looks at older pull requests again: a new link or branch may belong to one.
pub(crate) fn look_again(connection: &Connection, project_id: &str) -> Result<(), CoreError> {
    connection
        .execute("UPDATE project_github SET pulls_until = '', pulls_etag = '' WHERE project_id = ?1", [project_id])?;
    Ok(())
}

/// What a pull request is matched with.
struct Wanted {
    /// Task ids by branch, and by issue number.
    branches: HashMap<String, Vec<String>>,
    issues: HashMap<i64, String>,
    tasks: HashMap<String, TaskItem>,
}

struct Pull {
    shown: PullRequest,
    branch: String,
    /// The repository it comes from; a fork has another name, a deleted one none.
    from: String,
    body: String,
    merged_at: Option<i64>,
    closed_at: Option<i64>,
}

impl Pull {
    fn read(value: &Value) -> Option<Pull> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let merged_at = value["merged_at"].as_str().and_then(millis);
        let state = if merged_at.is_some() {
            PullState::Merged
        } else if value["state"] == "closed" {
            PullState::Closed
        } else if value["draft"] == true {
            PullState::Draft
        } else {
            PullState::Open
        };
        Some(Pull {
            shown: PullRequest {
                number: value["number"].as_i64()?,
                title: text(&value["title"]),
                url: text(&value["html_url"]),
                state,
            },
            branch: text(&value["head"]["ref"]),
            from: text(&value["head"]["repo"]["full_name"]),
            body: text(&value["body"]),
            merged_at,
            closed_at: value["closed_at"].as_str().and_then(millis),
        })
    }
}

impl GitHub {
    /// Brings the project's pull requests up to date and moves tasks to Done whose own was merged.
    pub(super) fn sync_pulls(
        &self,
        store: &ProjectStore,
        project: &Project,
        repository: &str,
        issues: HashMap<i64, String>,
        report: &mut Report,
    ) -> Result<(), CoreError> {
        let wanted = wanted(store, project, issues)?;
        if wanted.branches.is_empty() && wanted.issues.is_empty() {
            return Ok(());
        }
        let (until, etag): (String, String) = store.connection().query_row(
            "SELECT pulls_until, pulls_etag FROM project_github WHERE project_id = ?1",
            [&project.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some((items, etag)) = self.changed_pulls(repository, &until, &etag)? else { return Ok(()) };
        // A branch of the same name in a stranger's fork is someone else's work; in the person's own
        // fork it's theirs, pushed there because they may not push here.
        let me = self.account()?.map(|account| account.login).unwrap_or_default();
        // Oldest change first, so History reads in order.
        for item in items.iter().rev() {
            let Some(mut pull) = Pull::read(item) else { continue };
            let owner = pull.from.split('/').next().unwrap_or_default();
            let ours =
                pull.from.eq_ignore_ascii_case(repository) || (!me.is_empty() && owner.eq_ignore_ascii_case(&me));
            let mut tasks: HashMap<String, bool> = HashMap::new();
            for number in closing_words(&pull.body, repository) {
                tasks.extend(wanted.issues.get(&number).map(|id| (id.clone(), false)));
            }
            if ours {
                tasks.extend(wanted.branches.get(&pull.branch).into_iter().flatten().map(|id| (id.clone(), true)));
            }
            if !tasks.is_empty() && pull.shown.state == PullState::Open {
                pull.shown.state = self.reviewed(repository, pull.shown.number)?;
            }
            keep(store, project, repository, &pull, &tasks, &wanted.tasks, report)?;
        }
        let newest = items.first().and_then(|item| item["updated_at"].as_str()).unwrap_or_default();
        store.connection().execute(
            "UPDATE project_github SET pulls_until = ?2, pulls_etag = ?3
             WHERE project_id = ?1 AND (pulls_until <> ?2 OR pulls_etag <> ?3)",
            [&project.id, newest.max(until.as_str()), &etag],
        )?;
        Ok(())
    }

    /// Pull requests changed since `until`, the newest change first, or `None` when there are none.
    fn changed_pulls(
        &self,
        repository: &str,
        until: &str,
        etag: &str,
    ) -> Result<Option<(Vec<Value>, String)>, CoreError> {
        let since = millis(until).map(|until| github_time(until - OVERLAP_MS));
        let (mut all, mut seen, mut first_etag) = (Vec::new(), HashSet::new(), String::new());
        for page in 1.. {
            let path =
                format!("/repos/{repository}/pulls?state=all&sort=updated&direction=desc&per_page={PAGE}&page={page}");
            // Any change puts a pull request on the first page, so its etag speaks for all of them.
            let mut answer =
                self.ask(|http, token| http.get_if_changed(&path, token, if page == 1 { etag } else { "" }))?;
            if answer.status == 304 {
                return Ok(None);
            }
            let (200, Value::Array(items)) = (answer.status, answer.body.take()) else { return Err(answer.refused()) };
            if page == 1 {
                first_etag = answer.etag;
            }
            let full = items.len() == PAGE;
            let old = |item: &Value| since.as_deref().is_some_and(|since| item["updated_at"].as_str() < Some(since));
            let reached = items.last().is_none_or(old);
            // One that changes while the pages are read can be on two of them.
            all.extend(items.into_iter().filter(|item| !old(item) && seen.insert(item["number"].as_i64())));
            if !full || reached || (since.is_none() && page == FIRST_LOOK) {
                break;
            }
        }
        Ok(Some((all, first_etag)))
    }

    /// An open pull request's reviews in one word. Each person's last verdict counts.
    fn reviewed(&self, repository: &str, number: i64) -> Result<PullState, CoreError> {
        let mut verdicts: HashMap<String, String> = HashMap::new();
        for review in self.pages(&format!("/repos/{repository}/pulls/{number}/reviews?"), "")? {
            let (person, verdict) = (review["user"]["login"].as_str(), review["state"].as_str().unwrap_or_default());
            if ["APPROVED", "CHANGES_REQUESTED", "DISMISSED"].contains(&verdict) {
                verdicts.insert(person.unwrap_or_default().to_string(), verdict.to_string());
            }
        }
        let any = |verdict: &str| verdicts.values().any(|other| other == verdict);
        Ok(if any("CHANGES_REQUESTED") {
            PullState::ChangesRequested
        } else if any("APPROVED") {
            PullState::Approved
        } else {
            PullState::Open
        })
    }
}

fn wanted(store: &ProjectStore, project: &Project, issues: HashMap<i64, String>) -> Result<Wanted, CoreError> {
    let tasks: HashMap<String, TaskItem> = store
        .tasks(project.id.clone())?
        .into_iter()
        .chain(store.archived_tasks(project.id.clone())?)
        .map(|task| (task.id.clone(), task))
        .collect();
    let mut branches: HashMap<String, Vec<String>> = HashMap::new();
    let connection = store.connection();
    let mut statement = connection.prepare("SELECT branch, task_id FROM task_work")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    for row in rows {
        let (branch, task) = row?;
        if tasks.contains_key(&task) {
            branches.entry(branch).or_default().push(task);
        }
    }
    Ok(Wanted { branches, issues, tasks })
}

/// Saves one pull request for its tasks (`true`: by their branch) and does what its state asks for.
fn keep(
    store: &ProjectStore,
    project: &Project,
    repository: &str,
    pull: &Pull,
    tasks: &HashMap<String, bool>,
    known: &HashMap<String, TaskItem>,
    report: &mut Report,
) -> Result<(), CoreError> {
    let shown = &pull.shown;
    in_one_write(store, || {
        // Its text may have named another issue before.
        let before: Vec<String> = {
            let connection = store.connection();
            let mut statement = connection
                .prepare("SELECT task_id FROM task_pull WHERE repository = ?1 AND number = ?2 AND by_branch = 0")?;
            let rows = statement.query_map(params![repository, shown.number], |row| row.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        for task in before.iter().filter(|task| !tasks.contains_key(*task)) {
            store.connection().execute(
                "DELETE FROM task_pull WHERE task_id = ?1 AND repository = ?2 AND number = ?3",
                params![task, repository, shown.number],
            )?;
        }
        for (task_id, by_branch) in tasks {
            let Some(task) = known.get(task_id) else { continue };
            let saved: Option<(String, bool)> = store
                .connection()
                .query_row(
                    "SELECT state, finished FROM task_pull WHERE task_id = ?1 AND repository = ?2 AND number = ?3",
                    params![task_id, repository, shown.number],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let was = saved.as_ref().map(|(state, _)| PullState::parse(state));
            let mut finished = saved.is_some_and(|(_, finished)| finished);
            // One from before the task was here says nothing about it.
            let since_then = |at: Option<i64>| at.is_some_and(|at| at >= task.created_at);
            if shown.state == PullState::Closed && was != Some(PullState::Closed) && since_then(pull.closed_at) {
                let note = format!("#{} closed without merging", shown.number);
                store.note_change(task_id, "pull request", "", &note, "")?;
            }
            // By its branch only: GitHub closes the issues its words name by itself, and that comes
            // in with the issue. Once per pull request, so a task moved back by hand stays there.
            if shown.state == PullState::Merged && *by_branch && !finished {
                finished = true;
                let now = store.task(task_id.clone())?;
                let open = now.is_some_and(|now| now.status != TaskStatus::Done && now.archived_at.is_none());
                if open && since_then(pull.merged_at) {
                    store.note_change(task_id, "pull request", "", &format!("#{} merged", shown.number), "")?;
                    store.move_task(task_id.clone(), first_lane(store, project, true)?, u32::MAX)?;
                    report.finished.push(format!("{}-{}", project.key, task.number));
                }
            }
            store.connection().execute(
                "INSERT INTO task_pull (task_id, repository, number, title, url, state, by_branch, finished)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (task_id, repository, number) DO UPDATE SET title = excluded.title, url = excluded.url,
                    state = excluded.state, by_branch = excluded.by_branch, finished = excluded.finished
                 WHERE title <> excluded.title OR url <> excluded.url OR state <> excluded.state
                    OR by_branch <> excluded.by_branch OR finished <> excluded.finished",
                params![
                    task_id,
                    repository,
                    shown.number,
                    shown.title,
                    shown.url,
                    shown.state.as_str(),
                    by_branch,
                    finished
                ],
            )?;
        }
        Ok(())
    })
}

/// The issues of `repository` a pull request's text says it closes, in the words GitHub knows:
/// `Fixes #24`, `closes: ama/site#24`, `resolved https://github.com/ama/site/issues/24`.
fn closing_words(text: &str, repository: &str) -> Vec<i64> {
    const WORDS: [&str; 9] = ["close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved"];
    let repository = repository.to_lowercase();
    let text = without_comments(&text.to_lowercase());
    let mut words = text.split_whitespace().peekable();
    let mut found = Vec::new();
    while let Some(word) = words.next() {
        let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
        if !WORDS.contains(&word.strip_suffix(':').unwrap_or(word)) {
            continue;
        }
        let Some(target) = words.peek() else { break };
        let target = target.trim_end_matches(|c: char| !c.is_ascii_digit());
        let number =
            target.strip_prefix('#').or_else(|| target.strip_prefix(&repository)?.strip_prefix('#')).or_else(|| {
                target.strip_prefix("https://github.com/")?.strip_prefix(&repository)?.strip_prefix("/issues/")
            });
        if let Some(number) = number.and_then(|number| number.parse().ok())
            && !found.contains(&number)
        {
            found.push(number);
        }
    }
    found
}

/// Templates often hold an example such as `<!-- Fixes #123 -->`, which GitHub doesn't count.
fn without_comments(text: &str) -> String {
    let mut kept = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        kept.push_str(before);
        kept.push(' ');
        rest = after.split_once("-->").map_or("", |(_, after)| after);
    }
    kept + rest
}

/// The issue numbers of the project's linked tasks, for `sync_pulls`.
pub(super) fn by_issue<T>(links: &HashMap<i64, (TaskItem, T)>) -> HashMap<i64, String> {
    links.iter().map(|(number, (task, _))| (*number, task.id.clone())).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::super::testing::{FakeGitHub, signed_in};
    use super::*;

    const BRANCH: &str = "fix/1-header";

    /// A board whose one task, WEB-1, is issue 1 and has the branch `fix/1-header`.
    struct Desk {
        store: Arc<ProjectStore>,
        project: Project,
        fake: FakeGitHub,
        github: GitHub,
    }

    impl Desk {
        fn new() -> Desk {
            let store = ProjectStore::open(":memory:".into()).unwrap();
            let project = store.create_project("Web".into()).unwrap();
            store.set_github_repository(&project.id, Some("ama/site")).unwrap();
            let fake = FakeGitHub::new();
            let github = signed_in(&fake.url);
            fake.repo().add("Header", "", &[]);
            let found = github.preview(&store, &project, &[]).unwrap();
            super::super::import::import(&store, &project, "ama/site", &found.issues).unwrap();
            let desk = Desk { store, project, fake, github };
            desk.branch(&desk.task(1), BRANCH);
            desk.move_to(&desk.task(1), TaskStatus::Doing);
            desk
        }

        fn branch(&self, task: &TaskItem, branch: &str) {
            let sql = "INSERT INTO task_work (task_id, branch, folder) VALUES (?1, ?2, '')";
            self.store.connection().execute(sql, [&task.id, branch]).unwrap();
        }

        fn task(&self, number: i64) -> TaskItem {
            let mut all = self.store.tasks(self.project.id.clone()).unwrap();
            all.extend(self.store.archived_tasks(self.project.id.clone()).unwrap());
            all.into_iter().find(|task| task.number == number).unwrap()
        }

        fn move_to(&self, task: &TaskItem, status: TaskStatus) {
            let lanes = self.store.lanes(self.project.id.clone()).unwrap();
            let lane = lanes.into_iter().find(|lane| lane.status == status).unwrap();
            self.store.move_task(task.id.clone(), lane.id, 0).unwrap();
        }

        fn sync(&self) -> Report {
            let report = self.github.sync(&self.store, &self.project, false).unwrap();
            assert!(report.problems.is_empty(), "{report:?}");
            report
        }

        /// The number and state shown on a task.
        fn shown(&self, number: i64) -> Option<(i64, PullState)> {
            let all = pull_requests(&self.store, &self.project.id).unwrap();
            all.get(&self.task(number).id).map(|pull| (pull.number, pull.state))
        }

        fn notes(&self) -> Vec<String> {
            let mut changes = self.store.task_history(self.task(1).id).unwrap();
            changes.retain(|change| change.field == "pull request");
            changes.into_iter().map(|change| change.new_value).collect()
        }
    }

    #[test]
    fn a_pull_request_goes_from_draft_to_merged_and_finishes_the_task() {
        let desk = Desk::new();
        desk.sync();
        assert_eq!(desk.shown(1), None);
        let pull = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        desk.fake.repo().edit_pull(pull, json!({ "draft": true }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((pull, PullState::Draft)));
        desk.fake.repo().edit_pull(pull, json!({ "draft": false }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((pull, PullState::Open)));
        for (person, verdict, state) in [
            ("kofi", "CHANGES_REQUESTED", PullState::ChangesRequested),
            ("esi", "APPROVED", PullState::ChangesRequested),
            ("kofi", "COMMENTED", PullState::ChangesRequested),
            ("kofi", "APPROVED", PullState::Approved),
        ] {
            desk.fake.repo().review(pull, person, verdict);
            desk.sync();
            assert_eq!(desk.shown(1), Some((pull, state)), "{person} {verdict}");
        }
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        desk.fake.repo().merge(pull);
        assert_eq!(desk.sync().finished, ["WEB-1"]);
        assert_eq!(desk.shown(1), Some((pull, PullState::Merged)));
        assert_eq!(desk.task(1).status, TaskStatus::Done);
        // The issue is closed in the same round.
        assert_eq!(desk.fake.repo().issue(1)["state"], "closed");
        assert_eq!(desk.notes(), [format!("#{pull} merged")]);
    }

    #[test]
    fn a_task_moved_back_by_hand_stays_until_another_one_merges() {
        let desk = Desk::new();
        let first = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        desk.fake.repo().merge(first);
        desk.sync();
        desk.move_to(&desk.task(1), TaskStatus::Doing);
        desk.sync();
        desk.fake.repo().edit_pull(first, json!({ "title": "Header, renamed later" }));
        assert!(desk.sync().finished.is_empty());
        // Asked for by hand, everything is read again; still not a reason to move it.
        assert!(desk.github.sync(&desk.store, &desk.project, true).unwrap().finished.is_empty());
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        assert_eq!(desk.fake.repo().issue(1)["state"], "open");
        let second = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        desk.fake.repo().merge(second);
        assert_eq!(desk.sync().finished, ["WEB-1"]);
    }

    #[test]
    fn closed_leaves_the_task_and_a_line_and_reopened_shows_again() {
        let desk = Desk::new();
        let pull = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        desk.fake.repo().edit_pull(pull, json!({ "state": "closed", "closed_at": "2031-01-01T00:00:00Z" }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((pull, PullState::Closed)));
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        desk.github.sync(&desk.store, &desk.project, true).unwrap();
        assert_eq!(desk.notes(), [format!("#{pull} closed without merging")]);
        desk.fake.repo().edit_pull(pull, json!({ "state": "open", "closed_at": null }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((pull, PullState::Open)));
    }

    #[test]
    fn of_two_the_open_one_shows_and_a_merged_one_before_it() {
        let desk = Desk::new();
        let (first, second) = {
            let mut repo = desk.fake.repo();
            (repo.open_pull(BRANCH, "ama/site", ""), repo.open_pull(BRANCH, "ama/site", ""))
        };
        desk.sync();
        assert_eq!(desk.shown(1), Some((second, PullState::Open)));
        desk.fake.repo().edit_pull(second, json!({ "state": "closed" }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((first, PullState::Open)));
        let third = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        desk.fake.repo().merge(first);
        desk.sync();
        assert_eq!(desk.shown(1), Some((first, PullState::Merged)));
        assert!(third > first);
    }

    #[test]
    fn a_fork_counts_by_its_words_and_a_strangers_branch_name_doesnt() {
        let desk = Desk::new();
        let stranger = desk.fake.repo().open_pull(BRANCH, "someone/site", "My own thing");
        desk.sync();
        assert_eq!(desk.shown(1), None);
        desk.fake.repo().edit_pull(stranger, json!({ "body": "This fixes #1." }));
        desk.sync();
        assert_eq!(desk.shown(1), Some((stranger, PullState::Open)));
        // GitHub closes the issue the words name, and that finishes the task.
        desk.fake.repo().merge(stranger);
        assert!(desk.sync().finished.is_empty());
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        desk.fake.repo().edit(1, json!({ "state": "closed" }));
        desk.sync();
        assert_eq!(desk.task(1).status, TaskStatus::Done);
        // The words taken out again take it off the task.
        desk.fake.repo().edit_pull(stranger, json!({ "body": "Nothing" }));
        desk.sync();
        assert_eq!(desk.shown(1), None);

        // The person's own fork ("ama" is signed in) works like the repository.
        let desk = Desk::new();
        let own = desk.fake.repo().open_pull(BRANCH, "Ama/site-fork", "");
        desk.fake.repo().merge(own);
        assert_eq!(desk.sync().finished, ["WEB-1"]);
    }

    #[test]
    fn what_merged_before_the_task_came_doesnt_finish_it() {
        let desk = Desk::new();
        desk.fake.repo().clock = -300_000_000;
        let old = desk.fake.repo().open_pull(BRANCH, "ama/site", "Fixes #1");
        desk.fake.repo().merge(old);
        assert!(desk.sync().finished.is_empty());
        assert_eq!(desk.shown(1), Some((old, PullState::Merged)));
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        assert_eq!(desk.fake.repo().issue(1)["state"], "open");
    }

    #[test]
    fn tasks_without_an_issue_work_and_archived_ones_stay_put() {
        let desk = Desk::new();
        let idea = desk.store.create_task(desk.task(1).lane_id, "Idea".into(), false).unwrap();
        desk.branch(&idea, "chore/WEB-2-idea");
        desk.store.archive_task(desk.task(1).id).unwrap();
        let (one, two) = {
            let mut repo = desk.fake.repo();
            (repo.open_pull(BRANCH, "ama/site", ""), repo.open_pull("chore/WEB-2-idea", "ama/site", ""))
        };
        desk.fake.repo().merge(one);
        desk.fake.repo().merge(two);
        assert_eq!(desk.sync().finished, ["WEB-2"]);
        assert_eq!(desk.task(1).status, TaskStatus::Doing);
        assert_eq!(desk.shown(1), Some((one, PullState::Merged)));
    }

    #[test]
    fn a_quiet_round_changes_nothing_and_many_pages_are_read_once() {
        let desk = Desk::new();
        let pull = desk.fake.repo().open_pull(BRANCH, "ama/site", "");
        for number in 0..250 {
            desk.fake.repo().open_pull(&format!("other-{number}"), "ama/site", "");
        }
        desk.sync();
        assert_eq!(desk.shown(1), Some((pull, PullState::Open)));
        desk.sync();
        desk.sync();
        let before = desk.store.connection().total_changes();
        desk.fake.repo().asked.clear();
        desk.sync();
        assert_eq!(desk.fake.repo().asked, ["GET /repos/ama/site/pulls", "GET /repos/ama/site/issues"]);
        // The two are the connection's own note of who writes, which no other one sees.
        assert_eq!(desk.store.connection().total_changes(), before + 2);
        // After a change it reads only as far back as the overlap: two of the three pages, since these
        // are a second apart.
        desk.fake.repo().edit_pull(pull, json!({ "title": "New" }));
        desk.fake.repo().asked.clear();
        desk.sync();
        let asked = std::mem::take(&mut desk.fake.repo().asked);
        assert_eq!(asked.iter().filter(|line| line.ends_with("/pulls")).count(), 2, "{asked:?}");
    }

    #[test]
    fn without_the_right_to_read_them_issues_still_sync() {
        let desk = Desk::new();
        desk.fake.repo().hides_pulls = true;
        desk.fake.repo().edit(1, json!({ "title": "Changed" }));
        assert_eq!(desk.sync().received, ["WEB-1"]);
        let report = desk.github.sync(&desk.store, &desk.project, true).unwrap();
        assert!(report.problems[0].starts_with("Pull requests:"), "{report:?}");
    }

    #[test]
    fn closing_words_are_githubs() {
        let found = |text: &str| closing_words(text, "Ama/Site");
        assert_eq!(found("Fixes #24"), [24]);
        assert_eq!(found("- closes: ama/site#3, and (resolves https://github.com/Ama/site/issues/9)."), [3, 9]);
        assert_eq!(found("Fixed #1, fixes #2\nCLOSE #1"), [1, 2]);
        for none in [
            "#24",
            "See #24",
            "prefix #24",
            "Fixes other/site#24",
            "Fixes the bug in #24",
            "Fixes",
            "Fixes #",
            "<!-- Fixes #24 -->",
            "<!-- Fixes #24",
        ] {
            assert!(found(none).is_empty(), "{none}");
        }
    }
}
