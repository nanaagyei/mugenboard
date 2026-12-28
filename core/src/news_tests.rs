use std::sync::Arc;

use super::*;
use crate::model::{Priority, Project};
use crate::people::Profile;
use crate::store::IN_MEMORY;
use crate::transfer::ImportMode;

struct Person(Arc<ProjectStore>);

impl std::ops::Deref for Person {
    type Target = ProjectStore;
    fn deref(&self) -> &ProjectStore {
        &self.0
    }
}

fn person(name: &str) -> Person {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
    Person(store)
}

impl Person {
    fn add(&self, project: &Project, title: &str) -> TaskItem {
        self.create_task(self.lane(project, TaskStatus::Todo), title.into(), false).unwrap()
    }

    fn lane(&self, project: &Project, status: TaskStatus) -> String {
        self.lanes(project.id.clone()).unwrap().into_iter().find(|lane| lane.status == status).unwrap().id
    }

    fn move_to(&self, project: &Project, task: &TaskItem, status: TaskStatus) {
        self.move_task(task.id.clone(), self.lane(project, status), 0).unwrap();
    }

    fn edit(&self, task: &TaskItem, change: impl FnOnce(&mut TaskItem)) {
        let mut edited = self.task(task.id.clone()).unwrap().unwrap();
        change(&mut edited);
        self.update_task(edited).unwrap();
    }

    fn get(&self, from: &Person) {
        self.apply_changes(&from.changes_for(0, 100_000, &self.device().unwrap(), "").unwrap()).unwrap();
    }

    fn told(&self, project: &Project) -> Vec<String> {
        let news = self.news(project.id.clone()).unwrap();
        news.entries.iter().map(|one| format!("{}: {} {}", one.title, one.who, one.what)).collect()
    }

    fn sum(&self, project: &Project) -> String {
        self.news(project.id.clone()).unwrap().summary
    }

    fn see(&self, project: &Project) {
        let through = self.news(project.id.clone()).unwrap().through;
        self.see_news(project.id.clone(), through).unwrap();
    }
}

/// Ama's and Ben's board with one task, which both have looked at.
fn two() -> (Person, Person, Project, TaskItem) {
    let (ama, ben) = (person("Ama"), person("Ben"));
    let project = ama.create_project("Website".into()).unwrap();
    let task = ama.add(&project, "First");
    ben.get(&ama);
    // What was there before the first look isn't news.
    assert_eq!((ben.sum(&project), ben.told(&project).len()), (String::new(), 0));
    ben.add(&project, "Hello");
    ama.news(project.id.clone()).unwrap();
    ama.get(&ben);
    ama.see(&project);
    (ama, ben, project, task)
}

#[test]
fn what_others_did_is_news_until_it_is_seen() {
    let (ama, ben, web, first) = two();
    let more: Vec<TaskItem> = ["One", "Two"].iter().map(|title| ben.add(&web, title)).collect();
    ben.move_to(&web, &first, TaskStatus::Done);
    ben.edit(&more[0], |task| task.notes = "How".into());
    assert_eq!(ben.sum(&web), "", "one's own changes are no news");
    ama.get(&ben);
    assert_eq!(ama.sum(&web), "Ben finished 1 task and added 2.");
    let mut told = ama.told(&web);
    told.sort();
    assert_eq!(told, ["First: Ben finished it", "One: Ben added it", "Two: Ben added it"]);
    let entry = ama.news(web.id.clone()).unwrap().entries.into_iter().find(|one| one.title == "First").unwrap();
    assert_eq!((entry.name.as_str(), entry.is_here), ("WEB-1", true));

    // What arrives after the list was read stays.
    let through = ama.news(web.id.clone()).unwrap().through;
    ben.edit(&more[1], |task| task.priority = Priority::High);
    ama.get(&ben);
    ama.see_news(web.id.clone(), through).unwrap();
    assert_eq!(ama.told(&web), ["Two: Ben set the priority to high"]);
    ama.see_news(web.id.clone(), through - 1).unwrap();
    ama.see(&web);
    ama.see_news(web.id.clone(), 0).unwrap();
    assert!(ama.told(&web).is_empty(), "it never goes back");
    // A mark past the end would hide what comes next.
    ama.see_news(web.id.clone(), i64::MAX).unwrap();
    ben.edit(&more[1], |task| task.priority = Priority::Low);
    ama.get(&ben);
    assert_eq!(ama.told(&web).len(), 1);
}

#[test]
fn opening_a_task_takes_it_off_the_news() {
    let (ama, ben, web, first) = two();
    let other = ben.add(&web, "Other");
    ben.edit(&first, |task| task.title = "First of all".into());
    ama.get(&ben);
    assert_eq!(ama.sum(&web), "Ben added 1 task and changed 1.");
    ama.see_task(first.id.clone()).unwrap();
    assert_eq!(ama.told(&web), ["Other: Ben added it"]);
    ben.edit(&first, |task| task.notes = "More".into());
    ama.get(&ben);
    assert!(ama.told(&web).contains(&"First of all: Ben changed the notes".to_string()));

    // Opening one without news writes nothing: every write makes other windows load again.
    ama.see(&web);
    let marks = |store: &Person| -> i64 {
        store.connection().query_row("SELECT COALESCE(SUM(seq), 0) FROM news_seen_task", [], |row| row.get(0)).unwrap()
    };
    let before = marks(&ama);
    ama.see_task(other.id).unwrap();
    ama.see_task(first.id).unwrap();
    assert_eq!(marks(&ama), before);
    assert!(ama.see_task("gone".into()).is_err() && ama.see_news("gone".into(), 1).is_err());
}

#[test]
fn many_small_edits_are_one_line_and_what_was_undone_is_none() {
    let (ama, ben, web, first) = two();
    for title in ["F", "Fi", "Fir"] {
        ben.edit(&first, |task| task.title = title.into());
    }
    ben.edit(&first, |task| task.due_date = Some("2027-03-03".into()));
    ben.move_to(&web, &first, TaskStatus::Doing);
    ama.get(&ben);
    assert_eq!(ama.told(&web), ["Fir: Ben renamed it, set the due date to Mar 3, 2027, and moved it to In Progress"]);

    // Ama's newer edit counts, so Ben's isn't how it is.
    ama.edit(&first, |task| task.title = "First".into());
    ama.edit(&first, |task| task.due_date = None);
    assert_eq!(ama.told(&web), ["First: Ben moved it to In Progress"]);

    ben.archive_task(first.id.clone()).unwrap();
    ama.get(&ben);
    assert_eq!(ama.sum(&web), "Ben archived 1 task.");
    ben.restore_task(first.id.clone()).unwrap();
    ama.get(&ben);
    assert_eq!(ama.told(&web), ["First: Ben moved it to In Progress and brought it back"]);

    // Someone who never saw a task needn't hear that it's gone.
    let passing = ben.add(&web, "Passing");
    ama.get(&ben);
    ben.delete_task(passing.id).unwrap();
    ama.get(&ben);
    assert_eq!(ama.told(&web), ["First: Ben moved it to In Progress and brought it back"]);
    ben.delete_task(first.id).unwrap();
    ama.get(&ben);
    let gone = ama.news(web.id.clone()).unwrap();
    assert_eq!((gone.summary.as_str(), gone.entries.len()), ("Ben deleted 1 task.", 1));
    assert_eq!((gone.entries[0].name.as_str(), gone.entries[0].is_here), ("WEB-1", false));
}

#[test]
fn each_person_has_a_sentence_and_agents_work_for_someone() {
    let (ama, ben, web, first) = two();
    let cleo = person("Cleo");
    cleo.get(&ama);
    cleo.set_actor("claude");
    cleo.edit(&first, |task| task.notes = "x".into());
    cleo.add(&web, "Cleo's");
    cleo.add(&web, "Another");
    let me = ben.members(Some(web.id.clone())).unwrap().into_iter().find(|member| member.is_me).unwrap();
    ben.set_assignee(first.id.clone(), Some(me.id.clone())).unwrap();
    ama.get(&cleo);
    ama.get(&ben);
    assert_eq!(ama.sum(&web), "Cleo added 2 tasks and changed 1. Ben changed 1.");
    assert!(ama.told(&web).contains(&"First: Ben took it".to_string()));
    // Another edit by someone here is no reason to hear of it.
    ama.set_assignee(first.id.clone(), None).unwrap();
    assert_eq!(ama.sum(&web), "Cleo added 2 tasks and changed 1.");

    // The other computer of the same person makes no news.
    let laptop = person("Ama");
    laptop.get(&ama);
    laptop.add(&web, "From the laptop");
    ama.get(&laptop);
    assert_eq!(ama.sum(&web), "Cleo added 2 tasks and changed 1.");

    let all = ama.activity(web.id.clone(), None, None, 100).unwrap();
    assert!(all.before.is_none());
    let claude = all.entries.iter().find(|one| one.title == "Cleo's").unwrap();
    assert_eq!((claude.who.as_str(), claude.what.as_str()), ("Claude for Cleo", "added it"));
}

#[test]
fn activity_has_everyone_newest_first_in_parts() {
    let (ama, ben, web, first) = two();
    ben.move_to(&web, &first, TaskStatus::Done);
    ama.get(&ben);
    ama.move_to(&web, &first, TaskStatus::Todo);
    ama.edit(&first, |task| task.notes = "Not yet".into());
    // An hour and more later it's another entry.
    ama.edit(&first, |task| task.title = "First again".into());
    let last = "UPDATE change_feed SET at = at + 7200000 WHERE seq = (SELECT MAX(seq) FROM change_feed)";
    ama.connection().execute(last, []).unwrap();
    let all = ama.activity(web.id.clone(), None, None, 100).unwrap().entries;
    let told: Vec<String> = all.iter().map(|one| format!("{} {}", one.who, one.what)).collect();
    assert_eq!(told[0], "Ama renamed it");
    assert!(told.contains(&"Ama moved it to To Do and changed the notes".into()), "{told:?}");
    assert!(told.contains(&"Ben finished it".into()), "what was undone since happened too");
    assert!(all.windows(2).all(|two| two[0].at >= two[1].at));

    let bens = ben.members(Some(web.id.clone())).unwrap().into_iter().find(|member| member.is_me).unwrap().id;
    let only = ama.activity(web.id.clone(), Some(bens.clone()), None, 100).unwrap().entries;
    assert!(!only.is_empty() && only.iter().all(|one| one.member_id == bens));

    let (mut before, mut read) = (None, 0);
    loop {
        let part = ama.activity(web.id.clone(), None, before, 1).unwrap();
        assert_eq!(part.entries.len(), 1);
        read += 1;
        before = part.before;
        if before.is_none() {
            break;
        }
    }
    assert_eq!(read, 6);
}

#[test]
fn how_far_someone_looked_stays_here() {
    let (ama, ben, web, first) = two();
    ben.edit(&first, |task| task.notes = "x".into());
    ama.get(&ben);
    ama.see_task(first.id).unwrap();
    ama.see(&web);
    assert!(!ama.export_json().unwrap().contains("news"));
    let lines = serde_json::to_string(&ama.changes_for(0, 100_000, "", "").unwrap()).unwrap();
    assert!(!lines.contains("news"));
    // A board that was brought in whole starts without news.
    let copy = person("Dan");
    copy.import_json(ama.export_json().unwrap(), ImportMode::Merge).unwrap();
    assert_eq!(copy.sum(&web), "");
}
