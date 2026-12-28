use std::path::PathBuf;

use super::*;
use crate::github::http::Http;
use crate::model::{TaskItem, TaskStatus};
use crate::people::Profile;

/// A folder with an empty bare repository, where a Git host would be.
struct World(PathBuf);

struct Person {
    store: Arc<ProjectStore>,
    app: Arc<SharingHub>,
}

fn git(folder: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").current_dir(folder).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().into()
}

impl World {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("mugen-share-app-{}", db::new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "--quiet", "--bare", "--initial-branch=main", "remote.git"]);
        Self(folder)
    }

    fn address(&self) -> String {
        self.0.join("remote.git").to_string_lossy().into()
    }

    fn person(&self, name: &str) -> Person {
        let own = self.0.join(name);
        let path = own.join("store.sqlite").to_string_lossy().to_string();
        let store = ProjectStore::open(path.clone()).unwrap();
        store.set_actor("");
        store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
        let hub = ShareHub::at(&own, Http::new("http://127.0.0.1:9", "http://127.0.0.1:9", false));
        Person { app: SharingHub::with(hub, store.clone(), path), store }
    }

    /// Ama's "Launch" with one task, shared with Ben.
    fn two(&self) -> (Person, Person, String, TaskItem) {
        let (ama, ben) = (self.person("Ama"), self.person("Ben"));
        let project = ama.store.create_project("Launch".into()).unwrap().id;
        let lanes = ama.store.lanes(project.clone()).unwrap();
        let lane = lanes.into_iter().find(|lane| lane.status == TaskStatus::Todo).unwrap();
        let task = ama.store.create_task(lane.id, "First".into(), false).unwrap();
        ama.app.share(project.clone(), self.address()).unwrap();
        let link = ama.app.invite(project.clone(), false).unwrap();
        let code = ben.app.join(link).unwrap();
        ama.app.let_in(project.clone(), code, None).unwrap();
        ben.sync();
        (ama, ben, project, task)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Person {
    fn only(&self) -> SharedProject {
        let mut all = self.app.projects().unwrap();
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    fn sync(&self) {
        self.app.sync(self.only().number).unwrap();
    }

    fn edit(&self, id: &str, change: impl FnOnce(TaskItem) -> TaskItem) {
        let task = self.store.task(id.into()).unwrap().unwrap();
        self.store.update_task(change(task)).unwrap();
    }

    fn title(&self, id: &str) -> String {
        self.store.task(id.into()).unwrap().unwrap().title
    }

    fn rename(&self, id: &str, title: &str) {
        self.edit(id, |task| TaskItem { title: title.into(), ..task });
    }

    fn clashes(&self, id: &str) -> Vec<SharingClash> {
        self.app.clashes(id.into()).unwrap()
    }
}

#[test]
fn from_sharing_to_joining_every_step_says_where_it_stands() {
    let world = World::new();
    let (ama, ben) = (world.person("Ama"), world.person("Ben"));
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    assert!(ama.app.projects().unwrap().is_empty() && ama.app.people(project.clone()).unwrap().is_none());

    // Checking writes nothing, there or here.
    ama.app.check(world.address()).unwrap();
    assert_eq!(git(&world.0.join("remote.git"), &["for-each-ref"]), "");
    assert_eq!(std::fs::read_dir(world.0.join("Ama/sharing")).unwrap().count(), 0);
    ama.app.share(project.clone(), world.address()).unwrap();
    let mine = ama.only();
    assert_eq!((mine.state, mine.is_owner, mine.is_out), (SharingState::UpToDate, true, false));
    // Checking the repository of a shared project mustn't take its copy away.
    assert!(ama.app.check(world.address()).unwrap_err().to_string().contains("Another project"));
    ama.sync();

    let link = ama.app.invite(project.clone(), false).unwrap();
    let about = read_sharing_link(&link).unwrap();
    assert_eq!((&*about.project, &*about.from, about.address), ("Launch", "Ama", world.address()));
    assert!(ben.app.projects().unwrap().is_empty(), "looking at a link joins nothing");
    let code = ben.app.join(link).unwrap();
    ben.sync();
    let asked = ben.only();
    assert_eq!((asked.state, asked.project_id), (SharingState::Joining, None));
    assert_eq!((&*asked.name, &*asked.from, &asked.code), ("Launch", "Ama", &code));

    let before = ama.app.generation();
    let asking = ama.app.look(project.clone()).unwrap();
    assert_eq!((asking.len(), &asking[0].code, &*asking[0].name), (1, &code, "Ben"));
    assert_eq!((ama.only().asking, ama.app.requests(project.clone()).unwrap()), (1, asking));
    assert!(ama.app.generation() > before);
    ama.app.let_in(project.clone(), code, None).unwrap();
    assert_eq!(ama.only().asking, 0);
    ben.sync();
    let arrived = ben.only();
    assert_eq!((arrived.state, arrived.project_id.as_deref()), (SharingState::UpToDate, Some(&*project)));
    assert_eq!((arrived.people.len(), arrived.is_owner), (2, false));
    let people = ama.app.people(project).unwrap().unwrap();
    assert_eq!((people.people.len(), people.invitations.len()), (2, 0));
    assert!(people.people.iter().any(|one| one.is_me && one.is_owner && one.computers == 1));
}

#[test]
fn an_invitation_or_a_request_can_be_taken_back() {
    let world = World::new();
    let (ama, ben) = (world.person("Ama"), world.person("Ben"));
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    ama.app.share(project.clone(), world.address()).unwrap();
    let link = ama.app.invite(project.clone(), false).unwrap();
    let code = ben.app.join(link).unwrap();
    assert_eq!(ama.app.look(project.clone()).unwrap().len(), 1);
    let open = ama.app.people(project.clone()).unwrap().unwrap().invitations;
    assert_eq!((open.len(), open[0].person.as_ref()), (1, None));
    assert!(open[0].ends.starts_with("Ends in "), "{}", open[0].ends);
    ama.app.cancel_invitation(project.clone(), open[0].id.clone()).unwrap();
    assert!(ama.app.people(project.clone()).unwrap().unwrap().invitations.is_empty());
    assert!(ama.app.let_in(project.clone(), code, None).is_err());

    ben.app.forget_request(ben.only().number).unwrap();
    assert!(ben.app.projects().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(world.0.join("Ben/sharing")).unwrap().count(), 0);

    // One for another computer of the same person says so.
    ama.app.invite(project.clone(), true).unwrap();
    let people = ama.app.people(project).unwrap().unwrap();
    assert_eq!(people.invitations[0].person.as_ref(), Some(&people.people[0].id));
}

/// Another computer of one's own needs no owner, and nobody is shown what they can't answer.
#[test]
fn everyone_adds_their_own_computers_and_only_owners_other_people() {
    let world = World::new();
    let (ama, ben, project, _) = world.two();
    let (laptop, kofi) = (world.person("Ben's laptop"), world.person("Kofi"));
    assert!(ben.app.invite(project.clone(), false).is_err(), "only an owner invites someone else");

    let link = ama.app.invite(project.clone(), false).unwrap();
    kofi.app.join(link).unwrap();
    assert!(ben.app.look(project.clone()).unwrap().is_empty(), "Kofi isn't Ben's to let in");
    assert_eq!(ben.only().asking, 0);
    assert!(ben.app.people(project.clone()).unwrap().unwrap().invitations.is_empty());
    assert_eq!(ama.app.look(project.clone()).unwrap().len(), 1);

    let link = ben.app.invite(project.clone(), true).unwrap();
    let me = ben.app.people(project.clone()).unwrap().unwrap();
    let mine = me.people.iter().find(|person| person.is_me).unwrap();
    assert_eq!(me.invitations.iter().map(|open| open.person.clone()).collect::<Vec<_>>(), [Some(mine.id.clone())]);
    let code = laptop.app.join(link).unwrap();
    let asking = ben.app.look(project.clone()).unwrap();
    assert_eq!(asking.iter().map(|one| &one.code).collect::<Vec<_>>(), [&code]);
    assert_eq!(ben.only().asking, 1);
    ben.app.let_in(project.clone(), code, None).unwrap();
    laptop.sync();
    assert_eq!(laptop.only().project_id, Some(project.clone()));
    let people = ben.app.people(project).unwrap().unwrap().people;
    assert_eq!(people.iter().find(|person| person.is_me).unwrap().computers, 2);
}

#[test]
fn leaving_keeps_a_copy_or_takes_the_project_along() {
    for delete in [false, true] {
        let world = World::new();
        let (ama, ben, project, _) = world.two();
        ben.app.leave(project.clone(), delete).unwrap();
        assert!(ben.app.projects().unwrap().is_empty());
        assert_eq!(ben.store.projects(true).unwrap().iter().any(|one| one.id == project), !delete);
        ama.sync();
        // Nobody else loses anything.
        assert_eq!(ama.store.tasks(project.clone()).unwrap().len(), 1);
        assert_eq!(ama.only().people.len(), 1);
    }
}

#[test]
fn whoever_was_removed_hears_it_and_can_still_stop_here() {
    let world = World::new();
    let (ama, ben, project, _) = world.two();
    let me = ben.app.people(project.clone()).unwrap().unwrap().people.into_iter().find(|one| one.is_me).unwrap();
    ama.app.remove(project.clone(), me.id).unwrap();
    ben.sync();
    let out = ben.only();
    assert_eq!((out.state, out.is_out), (SharingState::Attention, true));
    ben.app.stop_here(project.clone(), false).unwrap();
    assert!(ben.app.projects().unwrap().is_empty());
    assert_eq!(ben.store.tasks(project).unwrap().len(), 1);
}

#[test]
fn a_missing_connection_is_calm_and_a_missing_repository_is_not() {
    let status = |trouble: &str| Status { waiting: 0, checked: 1, trouble: trouble.into() };
    assert_eq!(state(&status("Can't reach github.com. Mugen tries again."), true, None), SharingState::Offline);
    assert_eq!(state(&status(super::super::git::BUSY), true, None), SharingState::Waiting);
    assert_eq!(state(&status("Git isn't signed in to github.com."), true, None), SharingState::Attention);
    let world = World::new();
    let (ama, _, _, task) = world.two();
    ama.rename(&task.id, "Not sent");
    assert_eq!((ama.only().state, ama.only().waiting > 0), (SharingState::Waiting, true));
    std::fs::rename(world.0.join("remote.git"), world.0.join("away.git")).unwrap();
    assert!(ama.app.sync(ama.only().number).is_err());
    assert_eq!(ama.only().state, SharingState::Attention);
    assert!(ama.only().line.contains("access"), "{}", ama.only().line);
}

#[test]
fn both_hear_of_an_edit_that_met_another() {
    let world = World::new();
    let (ama, ben, _, task) = world.two();
    // Neither saw the other's. Ben's is newer, and Ama's wasn't sent yet when it came.
    ama.rename(&task.id, "By Ama");
    std::thread::sleep(std::time::Duration::from_millis(5));
    // Made with the command: it's still Ben who did it.
    ben.store.set_actor("cli");
    ben.rename(&task.id, "By Ben");
    ben.sync();
    assert_eq!(ben.clashes(&task.id), []);
    ama.sync();
    ben.sync();
    assert_eq!((ama.title(&task.id), ben.title(&task.id)), ("By Ben".into(), "By Ben".into()));
    let clash = |who: &str, mine: &str, theirs: &str, mine_counts| SharingClash {
        field: "title".into(),
        who: who.into(),
        mine: mine.into(),
        theirs: theirs.into(),
        mine_counts,
    };
    assert_eq!(ama.clashes(&task.id), [clash("Ben", "By Ama", "By Ben", false)]);

    // Ama takes hers back, as an edit like any other.
    ama.app.settle_clash(task.id.clone(), "title".into(), true).unwrap();
    assert_eq!((ama.title(&task.id), ama.clashes(&task.id)), ("By Ama".into(), vec![]));
    ama.sync();
    ben.sync();
    assert_eq!(ben.title(&task.id), "By Ama");
    assert_eq!(ben.clashes(&task.id), [], "Ama had seen Ben's, so nothing met");
}

#[test]
fn an_edit_that_won_shows_what_it_won_over() {
    let world = World::new();
    let (ama, ben, _, task) = world.two();
    ben.rename(&task.id, "By Ben");
    std::thread::sleep(std::time::Duration::from_millis(5));
    ama.rename(&task.id, "By Ama");
    ben.sync();
    ama.sync();
    assert_eq!(ama.title(&task.id), "By Ama");
    let found = ama.clashes(&task.id);
    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].mine, &*found[0].theirs, found[0].mine_counts), ("By Ama", "By Ben", true));
    // Keeping it as it is changes nothing for anyone.
    ama.app.settle_clash(task.id.clone(), "title".into(), false).unwrap();
    assert_eq!((ama.title(&task.id), ama.clashes(&task.id).len()), ("By Ama".into(), 0));
}

#[test]
fn edits_one_after_the_other_and_equal_ones_do_not_meet() {
    let world = World::new();
    let (ama, ben, _, task) = world.two();
    ama.rename(&task.id, "One");
    ama.sync();
    ben.sync();
    ben.rename(&task.id, "Two");
    ben.sync();
    ama.sync();
    assert_eq!((ama.title(&task.id), ama.clashes(&task.id)), ("Two".into(), vec![]));
    // Different fields, and the same value twice.
    ama.rename(&task.id, "Same");
    ama.edit(&task.id, |one| TaskItem { notes: "By Ama".into(), ..one });
    ben.rename(&task.id, "Same");
    ben.sync();
    ama.sync();
    ben.sync();
    assert_eq!((ama.clashes(&task.id), ben.clashes(&task.id)), (vec![], vec![]));
    assert_eq!(ben.store.task(task.id.clone()).unwrap().unwrap().notes, "By Ama");
}

#[test]
fn a_later_edit_settles_it() {
    let world = World::new();
    let (ama, ben, _, task) = world.two();
    ama.rename(&task.id, "By Ama");
    std::thread::sleep(std::time::Duration::from_millis(5));
    ben.rename(&task.id, "By Ben");
    ben.sync();
    ama.sync();
    assert_eq!(ama.clashes(&task.id).len(), 1);
    ama.rename(&task.id, "Both");
    assert_eq!(ama.clashes(&task.id), []);
}

#[test]
fn what_met_stays_on_this_computer() {
    let world = World::new();
    let (ama, ben, project, task) = world.two();
    ama.rename(&task.id, "By Ama");
    std::thread::sleep(std::time::Duration::from_millis(5));
    ben.rename(&task.id, "By Ben");
    ben.sync();
    ama.sync();
    let feed = |one: &Person| one.store.latest_change().unwrap();
    let before = feed(&ama);
    ama.app.settle_clash(task.id.clone(), "title".into(), false).unwrap();
    assert_eq!(feed(&ama), before);
    assert!(!ama.store.export_json().unwrap().contains("clash"));
    ama.app.stop_here(project, false).unwrap();
    let left: i64 = ama.store.connection().query_row("SELECT COUNT(*) FROM share_clash", [], |row| row.get(0)).unwrap();
    assert_eq!(left, 0);
}

#[test]
fn the_watcher_syncs_by_itself_and_notices_who_asks() {
    let world = World::new();
    let (ama, ben, project, task) = world.two();
    let hub = ShareHub::at(&world.0.join("Ama"), Http::new("http://127.0.0.1:9", "http://127.0.0.1:9", false));
    let (key, requests) = (hub.storage().unwrap(), Requests::default());
    let numbers = ama.store.shared_numbers().unwrap();
    let round = || super::super::watch::round(&ama.store, &key, &hub, &requests, &numbers).unwrap();
    ben.rename(&task.id, "By Ben");
    ben.sync();
    assert!(round());
    assert_eq!(ama.title(&task.id), "By Ben");
    round();
    assert!(!round(), "nothing happens, so it slows down");
    let link = ama.app.invite(project.clone(), false).unwrap();
    let code = world.person("Eve").app.join(link).unwrap();
    assert!(round());
    assert_eq!(requests.of(&project).iter().map(|one| one.code.clone()).collect::<Vec<_>>(), [code]);
}

#[test]
fn what_is_shared_is_said_with_the_number_of_tasks() {
    let world = World::new();
    let ama = world.person("Ama");
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    let lane = ama.store.lanes(project.clone()).unwrap().remove(0).id;
    let said = || ama.app.what_is_shared(project.clone()).unwrap();
    assert!(said().contains("its tasks, their notes"));
    ama.store.create_task(lane.clone(), "One".into(), false).unwrap();
    assert!(said().contains("1 task, its notes"));
    ama.store.create_task(lane, "Two".into(), false).unwrap();
    assert!(said().contains("2 tasks, their notes") && said().contains("none of your other projects"));
    assert!(said().contains("Attached files go along"));
}

/// Joining brings the whole board, which isn't news. What happens after that is, for both.
#[test]
fn after_joining_only_what_the_others_do_is_news() {
    let world = World::new();
    let (ama, ben, project, task) = world.two();
    let sum = |person: &Person| person.store.news(project.clone()).unwrap().summary;
    assert_eq!((sum(&ama), sum(&ben)), (String::new(), String::new()));
    let lanes = ben.store.lanes(project.clone()).unwrap();
    let done = lanes.into_iter().find(|lane| lane.status == TaskStatus::Done).unwrap();
    ben.store.move_task(task.id.clone(), done.id, 0).unwrap();
    ben.sync();
    ama.sync();
    assert_eq!((sum(&ama), sum(&ben)), ("Ben finished 1 task.".into(), String::new()));
    ama.store.see_task(task.id.clone()).unwrap();
    ama.sync();
    ben.sync();
    assert_eq!((sum(&ama), sum(&ben)), (String::new(), String::new()), "nobody hears who read what");
}
