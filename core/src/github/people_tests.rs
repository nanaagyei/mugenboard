use std::sync::Arc;

use serde_json::json;

use super::super::GitHub;
use super::super::app::GitHubHub;
use super::super::import::{self, CONNECTOR};
use super::super::sync::Report;
use super::super::testing::{FakeGitHub, signed_in};
use super::*;
use crate::model::{Project, TaskItem, TaskStatus};
use crate::people::Profile;
use crate::views::TaskFilter;

/// A board linked to `ama/site`, where the signed-in account is `ama`.
struct Board {
    store: Arc<ProjectStore>,
    project: Project,
    fake: FakeGitHub,
    github: GitHub,
}

impl Board {
    fn unnamed() -> Board {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Web".into()).unwrap();
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
        let fake = FakeGitHub::new();
        let github = signed_in(&fake.url);
        Board { store, project, fake, github }
    }

    fn new() -> Board {
        let board = Board::unnamed();
        board.store.set_profile(Profile { name: "Ama".into(), ..Profile::default() }).unwrap();
        board
    }

    /// With one issue, which `people` have, on the board and in step.
    fn with_issue(people: &[&str]) -> Board {
        let board = Board::new();
        board.fake.repo().add("Fix header", "It jumps.", &[]);
        board.fake.repo().assign(1, people);
        board.import();
        board.sync();
        board.fake.repo().writes();
        board
    }

    fn import(&self) {
        let found = self.github.preview(&self.store, &self.project, &[]).unwrap();
        import::import(&self.store, &self.project, "ama/site", &found.issues).unwrap();
    }

    fn sync(&self) -> Report {
        self.github.sync(&self.store, &self.project, false).unwrap()
    }

    fn tasks(&self) -> Vec<TaskItem> {
        let mut tasks = self.store.tasks(self.project.id.clone()).unwrap();
        tasks.sort_by_key(|task| task.number);
        tasks
    }

    fn titles(&self) -> Vec<String> {
        self.tasks().into_iter().map(|task| task.title).collect()
    }

    fn task(&self) -> TaskItem {
        self.tasks().remove(0)
    }

    fn here(&self) -> Vec<String> {
        let id = self.task().id;
        let found = of_task(&self.store.connection(), &id).unwrap();
        found.into_iter().map(|holder| holder.login).collect()
    }

    /// Whether the task is the person's on the board.
    fn is_mine(&self) -> bool {
        let members = self.store.members(None).unwrap();
        let me = members.into_iter().find(|member| member.is_me).map(|member| member.id);
        me.is_some() && self.task().assignee_id == me
    }

    fn there(&self) -> Vec<String> {
        self.fake.repo().people(1)
    }

    fn take(&self, join: bool) -> Vec<String> {
        assign_me(&self.store, &self.task().id, join).unwrap()
    }

    fn give_back(&self) {
        self.store.set_assignee(self.task().id, None).unwrap();
    }

    fn assert_settled(&self) {
        self.fake.repo().writes();
        for _ in 0..2 {
            let report = self.sync();
            assert!(!report.did_something(), "{report:?}");
        }
        assert_eq!(self.fake.repo().writes(), 0);
    }

    fn edit(&self, title: &str, notes: &str) {
        let mut task = self.task();
        (task.title, task.notes) = (title.into(), notes.into());
        self.store.update_task(task).unwrap();
    }
}

#[test]
fn who_has_an_issue_comes_in_and_stays_right() {
    let board = Board::with_issue(&["kofi", "efua"]);
    assert_eq!(board.here(), ["efua", "kofi"]);
    assert!(board.task().assignee_id.is_none());
    board.fake.repo().assign(1, &["efua"]);
    board.sync();
    assert_eq!(board.here(), ["efua"]);
    board.assert_settled();
    // None of it is for other computers, or in an export.
    let feed: i64 = board
        .store
        .connection()
        .query_row("SELECT COUNT(*) FROM change_feed WHERE instr(COALESCE(new, ''), 'efua')", [], |row| row.get(0))
        .unwrap();
    assert_eq!(feed, 0);
}

#[test]
fn free_means_nobody_here_and_nobody_on_github() {
    let board = Board::with_issue(&["kofi"]);
    let lane = board.task().lane_id;
    board.store.create_task(lane, "Free".into(), false).unwrap();
    let filter = TaskFilter { people: vec![String::new()], ..TaskFilter::default() };
    let free = board.store.filter_tasks(Some(board.project.id.clone()), filter).unwrap();
    assert_eq!(free, [board.tasks()[1].id.clone()]);

    let call = |tool: &str, args| crate::agent::call(&board.store, tool, &args).unwrap();
    let listed = call("list_tasks", json!({ "project": "WEB", "assignee": "none" }));
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(call("next_task", json!({ "project": "WEB" }))["title"], "Free");
    assert_eq!(call("get_task", json!({ "id": "WEB-1" }))["github_assignees"], json!(["kofi"]));
    board.fake.repo().assign(1, &[]);
    board.sync();
    assert_eq!(call("next_task", json!({ "project": "WEB" }))["title"], "Fix header");
}

#[test]
fn taking_and_giving_back_changes_only_the_person_here() {
    let board = Board::with_issue(&[]);
    assert!(board.take(false).is_empty());
    assert_eq!(board.sync().sent, ["WEB-1"]);
    assert_eq!(board.there(), ["ama"]);
    board.assert_settled();
    board.fake.repo().assign(1, &["ama", "kofi"]);
    board.sync();
    assert!(board.is_mine());
    board.give_back();
    board.sync();
    assert_eq!(board.there(), ["kofi"]);
    assert_eq!(board.here(), ["kofi"]);
    board.assert_settled();
}

#[test]
fn github_gives_and_takes_it_too() {
    let board = Board::with_issue(&[]);
    board.fake.repo().assign(1, &["Ama"]);
    assert_eq!(board.sync().received, ["WEB-1"]);
    assert!(board.is_mine());
    board.assert_settled();
    board.fake.repo().assign(1, &[]);
    board.sync();
    assert!(!board.is_mine());
    board.assert_settled();
    // One that was theirs when it came in.
    let board = Board::with_issue(&["ama"]);
    assert!(board.is_mine());
    board.assert_settled();
}

#[test]
fn an_issue_someone_has_is_asked_about_first() {
    let board = Board::with_issue(&["kofi"]);
    assert_eq!(board.take(false), ["kofi"]);
    assert!(!board.is_mine());
    assert!(board.take(true).is_empty());
    board.sync();
    assert_eq!(board.there(), ["kofi", "ama"]);
    board.assert_settled();
}

#[test]
fn someone_who_was_quicker_keeps_it_and_the_person_is_told_once() {
    let board = Board::with_issue(&[]);
    board.take(false);
    board.fake.repo().assign(1, &["kofi"]);
    let report = board.sync();
    assert_eq!(report.problems, ["WEB-1: @kofi has this issue already, so you weren't added on GitHub."]);
    assert_eq!(board.there(), ["kofi"]);
    assert_eq!(board.here(), ["kofi"]);
    board.assert_settled();
    let hub = GitHubHub::with(signed_in(&board.fake.url), board.store.clone(), ":memory:".into());
    assert!(hub.tasks(Vec::new()).unwrap()[&board.task().id].is_held);
    // Asked for by hand it's said again.
    assert_eq!(board.github.sync(&board.store, &board.project, true).unwrap().problems.len(), 1);
    // Once they let go, it's the person's.
    board.fake.repo().assign(1, &[]);
    board.sync();
    assert_eq!(board.there(), ["ama"]);
    board.assert_settled();
}

#[test]
fn joining_after_all_is_tried_again() {
    let board = Board::with_issue(&[]);
    board.take(false);
    board.fake.repo().assign(1, &["kofi"]);
    board.sync();
    board.take(true);
    board.sync();
    assert_eq!(board.there(), ["kofi", "ama"]);
    board.assert_settled();
}

#[test]
fn without_write_access_it_says_so_and_doesnt_keep_trying() {
    let board = Board::with_issue(&[]);
    board.fake.repo().drops_people = true;
    board.take(false);
    let problems = board.sync().problems;
    assert!(problems.len() == 1 && problems[0].contains("write access"), "{problems:?}");
    assert!(board.is_mine());
    board.assert_settled();
    // The same for giving back what they can't.
    let board = Board::with_issue(&["ama"]);
    board.fake.repo().drops_people = true;
    board.give_back();
    assert_eq!(board.sync().problems.len(), 1);
    board.assert_settled();
}

#[test]
fn without_a_name_people_show_and_nothing_is_assigned() {
    let board = Board::unnamed();
    board.fake.repo().add("Fix header", "", &[]);
    board.fake.repo().assign(1, &["ama"]);
    board.import();
    board.sync();
    assert_eq!(board.here(), ["ama"]);
    assert!(board.task().assignee_id.is_none());
    board.assert_settled();
}

#[test]
fn another_account_takes_nobody_off() {
    let board = Board::with_issue(&["ama"]);
    let link = board.store.outside_link(CONNECTOR.into(), "ama/site#1".into()).unwrap().unwrap();
    // As an account called `old` left it.
    let agreed = link.agreed.replace("\"login\":\"ama\"", "\"login\":\"old\"");
    assert_ne!(agreed, link.agreed);
    board.store.set_outside_state(link.task_id, CONNECTOR.into(), agreed).unwrap();
    board.fake.repo().edit(1, json!({ "assignees": [{ "login": "old" }] }));
    board.sync();
    assert!(board.is_mine());
    assert!(!board.there().contains(&"ama".to_string()));
}

#[test]
fn every_open_issue_comes_in_once_and_new_ones_follow() {
    let board = Board::new();
    board.fake.repo().add("One", "", &["bug"]);
    board.fake.repo().add("Closed", "", &[]);
    board.fake.repo().edit(2, json!({ "state": "closed" }));
    board.fake.repo().add("A pull request", "", &[]);
    board.fake.repo().edit(3, json!({ "pull_request": { "url": "x" } }));
    assert!(!board.sync().did_something());
    assert!(board.tasks().is_empty());

    set_adds_new(&board.store, &board.project.id, true).unwrap();
    assert_eq!(board.sync().added, ["WEB-1"]);
    board.assert_settled();
    board.fake.repo().add("Two", "", &[]);
    board.fake.repo().assign(4, &["ama"]);
    assert_eq!(board.sync().added, ["WEB-2"]);
    assert_eq!(board.titles(), ["One", "Two"]);
    assert!(board.tasks()[1].assignee_id.is_some());
    board.assert_settled();
    // One that was closed before, opened again.
    board.fake.repo().edit(2, json!({ "state": "open" }));
    board.sync();
    assert_eq!(board.titles(), ["One", "Two", "Closed"]);
    set_adds_new(&board.store, &board.project.id, false).unwrap();
    board.fake.repo().add("Three", "", &[]);
    assert!(board.sync().added.is_empty());
}

#[test]
fn what_was_deleted_stays_away_until_it_is_wanted() {
    let board = Board::new();
    for title in ["One", "Two", "Three"] {
        board.fake.repo().add(title, "", &[]);
    }
    set_adds_new(&board.store, &board.project.id, true).unwrap();
    board.sync();
    board.store.delete_task(board.tasks()[0].id.clone()).unwrap();
    board.store.disconnect_task(board.tasks()[0].id.clone(), CONNECTOR.into()).unwrap();
    board.fake.repo().edit(1, json!({ "title": "One again" }));
    board.fake.repo().edit(2, json!({ "title": "Two again" }));
    set_adds_new(&board.store, &board.project.id, true).unwrap();
    assert!(board.sync().added.is_empty());
    assert_eq!(board.titles(), ["Two", "Three"]);
    // By hand it comes in, and counts like any other from then on.
    board.import();
    assert_eq!(board.tasks().len(), 4);
    assert!(skipped(&board.store).unwrap().is_empty());
}

#[test]
fn a_repository_linked_anew_starts_afresh() {
    let board = Board::new();
    board.fake.repo().add("One", "", &[]);
    set_adds_new(&board.store, &board.project.id, true).unwrap();
    board.sync();
    board.store.delete_project(board.project.id.clone()).unwrap();
    let project = board.store.create_project("Again".into()).unwrap();
    board.store.set_github_repository(&project.id, Some("Ama/Site")).unwrap();
    assert!(!choices(&board.store, &project.id).unwrap().adds_new);
    set_adds_new(&board.store, &project.id, true).unwrap();
    assert_eq!(board.github.sync(&board.store, &project, false).unwrap().added.len(), 1);
}

#[test]
fn own_words_stay_here_and_the_rest_goes() {
    let board = Board::with_issue(&[]);
    set_sends_all(&board.store, &board.project.id, false).unwrap();
    // Not edited here: it follows the issue.
    board.fake.repo().edit(1, json!({ "title": "Fix the header" }));
    board.sync();
    assert_eq!(board.task().title, "Fix the header");

    board.edit("Fix the header", "Ask Kofi about the old client.");
    board.assert_settled();
    board.fake.repo().edit(1, json!({ "body": "It jumps on phones." }));
    board.sync();
    assert_eq!(board.task().notes, "Ask Kofi about the old client.");
    assert_eq!(board.fake.repo().issue(1)["body"], "It jumps on phones.");
    board.assert_settled();

    board.take(false);
    let lanes = board.store.lanes(board.project.id.clone()).unwrap();
    let done = lanes.into_iter().find(|lane| lane.status == TaskStatus::Done).unwrap();
    board.store.move_task(board.task().id, done.id, 0).unwrap();
    board.sync();
    assert_eq!(board.fake.repo().issue(1)["state"], "closed");
    assert_eq!(board.there(), ["ama"]);
    assert_eq!(board.fake.repo().issue(1)["body"], "It jumps on phones.");
    board.assert_settled();
}

#[test]
fn own_words_can_be_sent_or_dropped() {
    let board = Board::with_issue(&[]);
    set_sends_all(&board.store, &board.project.id, false).unwrap();
    let differs = || {
        let link = board.store.outside_link(CONNECTOR.into(), "ama/site#1".into()).unwrap().unwrap();
        super::super::sync::has_own_words(&link, &board.task())
    };
    board.edit("Mine", "My notes.");
    board.sync();
    assert!(differs());
    board.github.send_words(&board.store, &board.project, &board.task()).unwrap();
    assert!(!differs());
    assert_eq!(board.fake.repo().issue(1)["title"], "Mine");
    board.sync();
    board.assert_settled();

    board.edit("Other", "Other notes.");
    board.github.use_github_words(&board.store, &board.project, &board.task()).unwrap();
    assert_eq!((board.task().title.as_str(), board.task().notes.as_str()), ("Mine", "My notes."));
    assert!(!differs());
    board.assert_settled();
}

#[test]
fn only_the_owners_repository_gets_everything() {
    let store = ProjectStore::open(":memory:".into()).unwrap();
    let project = store.create_project("Web".into()).unwrap();
    let repo = |name: &str| (200, json!({ "full_name": name, "private": true, "has_issues": true }));
    let (url, _) = super::super::testing::stand_in(vec![repo("Ama/site"), repo("club/site"), repo("club/site")]);
    let github = signed_in(&url);
    let sends_all = || choices(&store, &project.id).unwrap().sends_all;
    github.link(&store, &project, "ama/site").unwrap();
    assert!(sends_all());
    github.link(&store, &project, "club/site").unwrap();
    assert!(!sends_all());
    // Linking the same one again keeps what was chosen since.
    set_sends_all(&store, &project.id, true).unwrap();
    github.link(&store, &project, "club/site").unwrap();
    assert!(sends_all());
}

#[test]
fn a_board_from_before_keeps_sending_and_is_read_again() {
    let path = std::env::temp_dir().join(format!("openboard-people-{}.sqlite", uuid::Uuid::new_v4()));
    let path = path.to_string_lossy().into_owned();
    let store = ProjectStore::open(path.clone()).unwrap();
    let project = store.create_project("Web".into()).unwrap();
    store.set_github_repository(&project.id, Some("ama/site")).unwrap();
    store
        .connection()
        .execute_batch(
            "UPDATE project_github SET read_until = '2030-01-01T00:00:00Z', etag = 'x';
             DROP TRIGGER github_link_gone; DROP TRIGGER github_link_made;
             DROP TABLE github_assignee; DROP TABLE github_skipped;
             ALTER TABLE project_github DROP COLUMN adds_new; ALTER TABLE project_github DROP COLUMN sends_all;",
        )
        .unwrap();
    create_tables(&store.connection()).unwrap();
    assert_eq!(choices(&store, &project.id).unwrap(), Choices { adds_new: false, sends_all: true });
    let read: String =
        store.connection().query_row("SELECT read_until FROM project_github", [], |row| row.get(0)).unwrap();
    assert_eq!(read, "");
    drop(store);
    let _ = std::fs::remove_file(path);
}

#[test]
fn the_apps_see_it_all() {
    let board = Board::with_issue(&["ama", "kofi"]);
    let hub = GitHubHub::with(signed_in(&board.fake.url), board.store.clone(), ":memory:".into());
    let shown = |hub: &GitHubHub| hub.tasks(vec![board.project.id.clone()]).unwrap().remove(&board.task().id).unwrap();
    let task = shown(&hub);
    // The person here comes last: a card has room for one name, and theirs is its assignee already.
    assert_eq!((task.people, task.is_mine, task.has_own_words), (vec!["kofi".into(), "ama".into()], true, false));
    hub.set_sends_all(board.project.id.clone(), false).unwrap();
    hub.set_adds_new(board.project.id.clone(), true).unwrap();
    board.edit("Mine", "");
    assert!(shown(&hub).has_own_words);
    let link = hub.repository_link(board.project.id.clone()).unwrap().unwrap();
    assert!(link.adds_new && !link.sends_all);
}

#[test]
fn an_issue_that_is_being_made_of_a_task_doesnt_come_in_as_another() {
    let board = Board::new();
    let lane = board.store.lanes(board.project.id.clone()).unwrap().remove(1).id;
    let task = board.store.create_task(lane, "Fix header".into(), false).unwrap();
    board.fake.repo().hang_up = true;
    assert!(board.github.create_issue(&board.store, &board.project, &task).is_err());
    assert_eq!(board.fake.repo().issues.len(), 1);
    set_adds_new(&board.store, &board.project.id, true).unwrap();
    assert!(board.sync().added.is_empty());
    board.github.create_issue(&board.store, &board.project, &task).unwrap();
    board.sync();
    assert_eq!((board.tasks().len(), board.fake.repo().issues.len()), (1, 1));
}

#[test]
fn a_repository_becomes_a_project_of_its_own() {
    let store = ProjectStore::open(":memory:".into()).unwrap();
    let repo = |name: &str, issues: bool| (200, json!({ "full_name": name, "private": true, "has_issues": issues }));
    let gone = (404, json!({ "message": "Not Found" }));
    let (url, _) = super::super::testing::stand_in(vec![
        repo("club/Team-Site", true),
        repo("club/Team-Site", true),
        gone,
        repo("club/quiet", false),
    ]);
    let github = signed_in(&url);
    let project = github.add_project(&store, "club/team-site").unwrap();
    assert_eq!(project.name, "Team-Site");
    assert_eq!(store.github_repository(&project.id).unwrap().as_deref(), Some("club/Team-Site"));
    // Someone else's repository: what is written here stays here, as with any other link to it.
    assert!(!choices(&store, &project.id).unwrap().sends_all);
    let again = github.add_project(&store, "club/team-site").unwrap_err().to_string();
    assert!(again.contains("club/Team-Site is linked to Team-Site already."), "{again}");
    assert!(github.add_project(&store, "club/gone").is_err());
    assert!(github.add_project(&store, "club/quiet").is_err());
    assert_eq!(store.projects(true).unwrap().len(), 1);
}
