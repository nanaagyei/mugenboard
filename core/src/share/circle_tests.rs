use std::sync::Arc;

use super::*;
use crate::model::{Project, TaskItem, TaskStatus};
use crate::people::Profile;
use crate::store::IN_MEMORY;

fn key() -> StorageKey {
    StorageKey::test()
}

fn store(name: &str) -> Arc<ProjectStore> {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_actor("");
    store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
    store
}

fn add_task(store: &ProjectStore, project_id: &str, title: &str) -> TaskItem {
    let lanes = store.lanes(project_id.into()).unwrap();
    let lane = lanes.into_iter().find(|lane| lane.status == TaskStatus::Todo).unwrap();
    store.create_task(lane.id, title.into(), false).unwrap()
}

fn rename(store: &ProjectStore, id: &str, title: &str) {
    let task = store.task(id.into()).unwrap().unwrap();
    store.update_task(TaskItem { title: title.into(), ..task }).unwrap();
}

fn title(store: &ProjectStore, id: &str) -> String {
    store.task(id.into()).unwrap().unwrap().title
}

/// What people see of the project, in one text.
fn board(store: &ProjectStore, project_id: &str) -> String {
    let mut tasks: Vec<_> = store
        .tasks(project_id.into())
        .unwrap()
        .into_iter()
        .map(|task| format!("{} {} {:?} {:?}", task.id, task.title, task.lane_id, task.assignee_id))
        .collect();
    tasks.sort();
    let people = store.members(Some(project_id.into())).unwrap().into_iter();
    let people: Vec<_> = people.map(|one| format!("{} {} {} {:?}", one.id, one.name, one.icon, one.state)).collect();
    format!("{tasks:#?}{people:#?}")
}

/// The place that stores a shared project. It can't read anything, takes an entry only after the
/// newest one, and takes no batch from someone who hasn't seen the whole list.
#[derive(Default)]
struct Route {
    number: String,
    entries: Vec<String>,
    copies: Vec<String>,
    batches: Vec<String>,
}

impl Route {
    fn start(owner: &ProjectStore, project_id: &str) -> Self {
        let started = owner.share_start(project_id, &key()).unwrap();
        Self { number: started.number, entries: vec![started.entry], ..Self::default() }
    }

    /// Stores an entry made by someone who had read everything.
    fn put(&mut self, by: &ProjectStore, entry: String) {
        self.entries.push(entry);
        by.share_take(&self.number, &self.entries).unwrap();
    }

    /// Reads the list and every batch. Returns what was refused.
    fn read(&self, store: &ProjectStore) -> Vec<String> {
        store.share_take(&self.number, &self.entries).unwrap();
        let mut refused = Vec::new();
        for text in self.copies.iter().chain(&self.batches) {
            match store.share_receive(&self.number, &key(), text) {
                Ok(Received::Applied(summary)) => refused.extend(summary.refusals.into_iter().map(|one| one.reason)),
                Ok(Received::Known) => {}
                Ok(Received::Refused(reason)) => refused.push(reason),
                Ok(Received::Missing) => refused.push("Something before it is missing.".into()),
                Ok(other) => panic!("{other:?}"),
                Err(error) => refused.push(error.to_string()),
            }
        }
        refused
    }

    /// Sends what is waiting, after reading.
    fn write(&mut self, store: &ProjectStore) {
        assert_eq!(self.read(store), [""; 0]);
        while let Some(batch) = store.share_next(&self.number, &key(), 100).unwrap() {
            self.batches.push(batch);
            store.share_stored(&self.number).unwrap();
        }
    }

    fn sync(&mut self, stores: &[&ProjectStore]) {
        for store in stores {
            self.write(store);
        }
        for store in stores {
            assert_eq!(self.read(store), [""; 0]);
        }
    }

    fn invite(&mut self, by: &ProjectStore, person: Option<String>) -> String {
        let invitation = by.share_invite(&self.number, &key(), "somewhere", person).unwrap();
        self.put(by, invitation.entry);
        invitation.link
    }

    fn join(&mut self, by: &ProjectStore, new: &ProjectStore, person: Option<String>) {
        let link = self.invite(by, person);
        let asked = new.share_ask(&link, &self.entries, &key()).unwrap();
        self.let_in(by, new, &asked.request, None);
    }

    fn let_in(&mut self, by: &ProjectStore, new: &ProjectStore, request: &str, member: Option<String>) {
        let entry = by.share_let_in(&self.number, &key(), request, member).unwrap();
        self.put(by, entry);
        self.copies = vec![by.share_copy(&self.number, &key()).unwrap()];
        assert_eq!(self.read(new), [""; 0]);
    }

    fn remove(&mut self, by: &ProjectStore, person: &str) {
        let entry = by.share_remove_person(&self.number, &key(), person).unwrap();
        self.put(by, entry);
    }
}

fn me(store: &ProjectStore, project_id: &str) -> String {
    store.sharing(project_id).unwrap().unwrap().me.unwrap()
}

fn launch() -> (Arc<ProjectStore>, Arc<ProjectStore>, Project, TaskItem, Route) {
    let (ama, ben) = (store("Ama"), store("Ben"));
    let project = ama.create_project("Launch".into()).unwrap();
    let task = add_task(&ama, &project.id, "First");
    let mut route = Route::start(&ama, &project.id);
    route.join(&ama, &ben, None);
    (ama, ben, project, task, route)
}

#[test]
fn people_join_work_together_and_leave() {
    let (ama, ben, project, task, mut route) = launch();
    let eve = store("Eve");
    route.join(&ama, &eve, None);
    route.sync(&[&ama, &ben, &eve]);
    rename(&ben, &task.id, "By Ben");
    ben.assign_to_me(task.id.clone()).unwrap();
    add_task(&eve, &project.id, "By Eve");
    route.sync(&[&ama, &ben, &eve]);
    assert_eq!(board(&ama, &project.id), board(&ben, &project.id));
    assert_eq!(board(&ama, &project.id), board(&eve, &project.id));
    assert_eq!(ama.members(Some(project.id.clone())).unwrap().len(), 3);
    let history = ama.task_history(task.id.clone()).unwrap();
    assert!(history.iter().any(|change| change.new_value == "By Ben" && change.who == "Ben"), "{history:#?}");
    let (ama_id, ben_id) = (ama.device().unwrap(), ben.device().unwrap());
    let mut stored = 0;
    for text in route.entries.iter().chain(&route.copies).chain(&route.batches) {
        stored += text.len();
        // What is written as text there is looked at the way someone who wants to know would.
        let parts: serde_json::Value = serde_json::from_str(text).unwrap();
        let parts = parts.as_object().unwrap().values().filter_map(|part| crypto::bytes(part.as_str()?).ok());
        for readable in parts.chain([text.clone().into_bytes()]) {
            // In quotes, since three letters turn up in random text sooner or later.
            for word in ["Launch", "By Ben", "\"Ama\"", "\"Ben\"", &project.id, &ama_id, &ben_id] {
                let found = readable.windows(word.len()).any(|at| at == word.as_bytes());
                assert!(!found, "{word} is readable where the project is stored");
            }
        }
    }
    println!("{stored} characters stored");

    // Ben is taken out: his open task is free again, and he reads nothing new.
    let ben_id = me(&ben, &project.id);
    route.remove(&ama, &ben_id);
    rename(&ama, &task.id, "After Ben");
    route.sync(&[&ama, &eve]);
    assert_eq!(title(&eve, &task.id), "After Ben");
    assert_eq!(eve.task(task.id.clone()).unwrap().unwrap().assignee_id, None);
    assert_eq!(board(&ama, &project.id), board(&eve, &project.id));
    assert!(!route.read(&ben).is_empty());
    assert_eq!(title(&ben, &task.id), "By Ben");
    rename(&ben, &task.id, "Still here");
    assert!(ben.share_next(&route.number, &key(), 100).is_err());
    assert_eq!(ben.sharing(&project.id).unwrap().unwrap().me, None);
    let there = eve.members(Some(project.id.clone())).unwrap().into_iter().find(|one| one.id == ben_id).unwrap();
    assert_eq!((there.name.as_str(), there.state), ("Ben", MemberState::Removed));
}

#[test]
fn a_joined_person_is_changed_only_by_themselves() {
    let (ama, ben, project, _, mut route) = launch();
    route.sync(&[&ama, &ben]);
    let ben_id = me(&ben, &project.id);
    let row = ama.members(Some(project.id.clone())).unwrap().into_iter().find(|one| one.id == ben_id).unwrap();
    assert!(ama.update_member(Member { name: "Benny".into(), ..row.clone() }).is_err());
    assert!(ama.remove_member(ben_id.clone()).is_err() && ama.set_me(ben_id.clone()).is_err());
    let typed = ama.add_member(project.id.clone(), "Zoe".into()).unwrap();
    assert!(ama.set_me(typed.id.clone()).is_err(), "Ama is herself here");
    // Past the checks, by a changed Mugen: it neither goes out nor comes in.
    people::upsert_member(&ama.connection(), &Member { name: "Benny".into(), ..row.clone() }).unwrap();
    let batch = {
        let conn = ama.connection();
        let circle = circle(&conn, &project.id).unwrap().unwrap();
        db::in_write(&conn, || scope::going_out(&conn, &circle, 100)).unwrap()
    };
    assert!(!batch.lines.iter().any(|line| line["entity_id"] == ben_id), "{:#?}", batch.lines);
    let conn = ben.connection();
    let mut circle = circle(&conn, &project.id).unwrap().unwrap();
    let from = ama.sharing(&project.id).unwrap().unwrap().people.into_iter().find(|one| one.id != ben_id).unwrap();
    let clock = format!("{:013}-0000-{}", db::now_millis() + 1000, from.computers[0]);
    let line = |entity: &str, id: &str, op: &str, field: &str, new: Value| {
        serde_json::json!({"id": format!("{clock}/{entity}{op}{field}"), "clock": clock, "at": 1, "actor": "",
            "device": from.computers[0], "entity": entity, "entity_id": id, "project_id": project.id, "op": op,
            "field": field, "new": new, "member": ben_id})
    };
    let taken_over = serde_json::json!({"id": ben_id, "project_id": project.id, "name": "Benny", "created_at": 1});
    let lines = [
        line("member", &ben_id, "set", "name", "Benny".into()),
        line("member", &ben_id, "set", "state", "removed".into()),
        line("member", &ben_id, "delete", "", Value::Null),
        line("member", &ben_id, "create", "", taken_over),
        line("project", &project.id, "set", "notes", "Not by Ben".into()),
    ];
    let summary = db::in_write(&conn, || scope::coming_in(&conn, &circle, &from.computers[0], &lines, false)).unwrap();
    assert_eq!((summary.refused, summary.skipped, summary.applied), (3, 1, 1), "{summary:#?}");
    assert_eq!(people::member(&conn, &ben_id).unwrap().name, "Ben");
    // The line said Ben made it. The signature says Ama did.
    let author: String = conn
        .query_row("SELECT member_id FROM change_member WHERE kind = 'feed' ORDER BY seq DESC LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(author, from.id);
    // Someone who was only typed in is everyone's to change.
    circle.people.remove(&ben_id);
    let mut last = line("member", &ben_id, "set", "name", "Benny".into());
    last["id"] = format!("{clock}/again").into();
    let summary = db::in_write(&conn, || scope::coming_in(&conn, &circle, &from.computers[0], &[last], false)).unwrap();
    assert_eq!(summary.applied, 1);
    drop(conn);

    // One's own name goes everywhere.
    ben.set_profile(Profile { name: "Benjamin".into(), icon: "🌍".into(), ..Profile::default() }).unwrap();
    route.sync(&[&ben, &ama]);
    let row = ama.members(Some(project.id.clone())).unwrap().into_iter().find(|one| one.id == ben_id).unwrap();
    assert_eq!((row.name.as_str(), row.icon.as_str()), ("Benjamin", "🌍"));
}

/// Two edits in the same millisecond: the ids that decide aren't the same at home and elsewhere.
#[test]
fn edits_in_the_same_moment_end_the_same_way_everywhere() {
    for round in 0..12 {
        let (ama, ben, project, task, mut route) = launch();
        let eve = store("Eve");
        route.join(&ama, &eve, None);
        route.sync(&[&ama, &ben, &eve]);
        let wall = db::now_millis() + 60_000;
        for store in [&ama, &ben] {
            let last = format!("{wall:013}-0005-{}", store.device().unwrap());
            store.connection().execute("UPDATE device SET clock = ?1", [last]).unwrap();
        }
        rename(&ama, &task.id, "Ama's");
        rename(&ben, &task.id, "Ben's");
        // Neither saw the other's before writing.
        let from_ama = ama.share_next(&route.number, &key(), 100).unwrap().unwrap();
        let from_ben = ben.share_next(&route.number, &key(), 100).unwrap().unwrap();
        route.batches.extend([from_ama, from_ben]);
        for store in [&ama, &ben, &eve] {
            assert_eq!(route.read(store), [""; 0]);
        }
        let titles = [&ama, &ben, &eve].map(|store| title(store, &task.id));
        assert!(titles.iter().all(|title| *title == titles[0]), "round {round}: {titles:?}");
        // Whoever joins from a copy sees the same, and so does a second look at everything.
        let zoe = store("Zoe");
        route.join(&ama, &zoe, None);
        route.sync(&[&ama, &ben, &eve, &zoe]);
        assert_eq!(board(&ama, &project.id), board(&zoe, &project.id), "round {round}");
        assert_eq!(board(&ama, &project.id), board(&ben, &project.id), "round {round}");
    }
}

#[test]
fn two_projects_dont_show_that_they_are_on_one_computer() {
    let ama = store("Ama");
    let mut ids = Vec::new();
    for name in ["One", "Two"] {
        let project = ama.create_project(name.into()).unwrap();
        Route::start(&ama, &project.id);
        let sharing = ama.sharing(&project.id).unwrap().unwrap();
        ids.extend([sharing.number, sharing.people[0].id.clone(), sharing.people[0].computers[0].clone()]);
    }
    let all: std::collections::BTreeSet<_> = ids.iter().chain([&ama.device().unwrap()]).cloned().collect();
    assert_eq!(all.len(), 7, "{ids:?}");
}

#[test]
fn an_owner_sees_who_asks_and_decides() {
    let (ama, _, project, _, mut route) = launch();
    let (zoe, thief) = (store("Zoe"), store("Zoe"));
    let link = route.invite(&ama, None);
    assert_eq!(ProjectStore::share_address(&link).unwrap(), "somewhere");
    let asked = zoe.share_ask(&link, &route.entries, &key()).unwrap();
    assert_eq!(zoe.share_ask(&link, &route.entries, &key()).unwrap().code, asked.code, "asking twice is the same");
    let asking = |requests: &[&str]| {
        let requests: Vec<String> = requests.iter().map(ToString::to_string).collect();
        ama.share_asking(&route.number, &key(), &requests).unwrap()
    };
    let one = asking(&[&asked.request, "nonsense"]);
    assert_eq!((one.len(), one[0].name.as_str(), &one[0].code), (1, "Zoe", &asked.code));
    assert!(!one[0].contested && !one[0].expired);
    let other = thief.share_ask(&link, &route.entries, &key()).unwrap();
    let both = asking(&[&asked.request, &other.request]);
    assert!(both.iter().all(|one| one.contested) && both[0].code != both[1].code);

    // Before anyone lets her in she can read nothing, not even with everything that is stored.
    zoe.share_take(&route.number, &route.entries).unwrap();
    for text in route.copies.iter().chain(&route.batches) {
        assert!(matches!(zoe.share_receive(&route.number, &key(), text), Ok(Received::Refused(_))));
    }
    // Ama had written her name down before. Zoe becomes that person.
    let typed = ama.add_member(project.id.clone(), "Zoe M.".into()).unwrap();
    route.let_in(&ama, &zoe, &asked.request, Some(typed.id.clone()));
    assert_eq!(me(&zoe, &project.id), typed.id);
    // The invitation is used up.
    assert!(ama.share_let_in(&route.number, &key(), &other.request, None).is_err());
    assert!(ama.share_asking(&route.number, &key(), &[other.request]).unwrap().is_empty());
    assert!(store("Late").share_ask(&link, &route.entries, &key()).is_err());

    // A cancelled one is no better, and one that has ended says so.
    let link = route.invite(&ama, None);
    let asked = thief.share_ask(&link, &route.entries, &key()).unwrap();
    let open = ama.sharing(&project.id).unwrap().unwrap().invitations[0].id.clone();
    let entry = ama.share_cancel(&route.number, &key(), &open).unwrap();
    route.put(&ama, entry);
    assert!(ama.share_let_in(&route.number, &key(), &asked.request, None).is_err());
}

#[test]
fn an_invitation_ends_by_the_owners_clock() {
    let (ama, _, _, _, mut route) = launch();
    let zoe = store("Zoe");
    let link = Link::new(saved(&ama.connection(), &route.number).unwrap().first, "somewhere", "", "").unwrap();
    let entry = {
        let conn = ama.connection();
        let saved = saved(&conn, &route.number).unwrap();
        let keys = key().open(&route.number, &saved.keys).unwrap();
        saved.members.write(&keys, Change::Invite { id: link.id(), person: None, ends: 1 }).unwrap()
    };
    route.put(&ama, entry);
    let asked = zoe.share_ask(&link.write(), &route.entries, &key()).unwrap();
    assert!(ama.share_asking(&route.number, &key(), std::slice::from_ref(&asked.request)).unwrap()[0].expired);
    assert!(ama.share_let_in(&route.number, &key(), &asked.request, None).is_err());
}

#[test]
fn a_second_computer_is_the_same_person() {
    let (ama, ben, project, _, mut route) = launch();
    let laptop = store("Ben");
    let ben_id = me(&ben, &project.id);
    route.read(&ben);
    route.join(&ben, &laptop, Some(ben_id.clone()));
    assert_eq!(me(&laptop, &project.id), ben_id);
    route.sync(&[&ama, &ben, &laptop]);
    assert_eq!(ama.members(Some(project.id.clone())).unwrap().len(), 2);
    // It's lost. Ben, who is no owner, takes it out himself, and stays in.
    let lost = circle(&laptop.connection(), &project.id).unwrap().unwrap().me;
    let entry = ben.share_remove_computer(&route.number, &key(), &lost).unwrap();
    route.put(&ben, entry);
    add_task(&ben, &project.id, "Later");
    route.sync(&[&ben, &ama]);
    assert!(!route.read(&laptop).is_empty());
    assert_eq!(laptop.tasks(project.id.clone()).unwrap().len(), 1);
    assert!(ama.members(Some(project.id)).unwrap().iter().all(Member::active));
}

#[test]
fn whoever_leaves_is_out_and_an_owner_makes_the_new_key() {
    let (ama, ben, project, task, mut route) = launch();
    ben.assign_to_me(task.id.clone()).unwrap();
    route.sync(&[&ama, &ben]);
    let ben_id = me(&ben, &project.id);
    route.remove(&ben, &ben_id);
    ben.share_stop(&project.id).unwrap();
    assert!(ben.sharing(&project.id).unwrap().is_none());
    assert_eq!(ben.tasks(project.id.clone()).unwrap().len(), 1, "he keeps what he has");
    route.read(&ama);
    assert!(ama.sharing(&project.id).unwrap().unwrap().needs_key);
    let entry = ama.share_new_key(&route.number, &key()).unwrap();
    route.put(&ama, entry);
    assert!(!ama.sharing(&project.id).unwrap().unwrap().needs_key);
    assert_eq!(ama.task(task.id).unwrap().unwrap().assignee_id, None);
}

#[test]
fn a_batch_whose_answer_got_lost_counts_once() {
    let (ama, ben, project, task, mut route) = launch();
    route.sync(&[&ama, &ben]);
    rename(&ama, &task.id, "One");
    let batch = ama.share_next(&route.number, &key(), 100).unwrap().unwrap();
    rename(&ama, &task.id, "Two");
    assert_eq!(ama.share_next(&route.number, &key(), 100).unwrap().as_ref(), Some(&batch), "the same until stored");
    // It was stored; Ama finds out by reading.
    route.batches.push(batch);
    route.sync(&[&ama, &ben]);
    assert_eq!(title(&ben, &task.id), "Two");
    assert!(ama.share_next(&route.number, &key(), 100).unwrap().is_none());

    // Her data comes back from an old backup: it no longer knows what it sent.
    let seen = "UPDATE share_seen SET seen = ?1 WHERE computer = (SELECT computer FROM share_circle)";
    ama.connection().execute(seen, [write_json(&Seen::default()).unwrap()]).unwrap();
    assert!(route.read(&ama).iter().any(|reason| reason.contains("older than what this computer sent")));
    assert_eq!(board(&ama, &project.id), board(&ben, &project.id));
}

#[test]
fn changes_made_before_a_removal_was_seen_go_out_with_the_new_key() {
    let (ama, ben, project, task, mut route) = launch();
    let eve = store("Eve");
    route.join(&ama, &eve, None);
    route.sync(&[&ama, &ben, &eve]);
    rename(&eve, &task.id, "Eve's secret plan");
    let old = eve.share_next(&route.number, &key(), 100).unwrap().unwrap();
    route.remove(&ama, &me(&ben, &project.id));
    // The storing place refuses it: Eve hadn't seen the newest list.
    eve.share_not_stored(&route.number).unwrap();
    eve.share_take(&route.number, &route.entries).unwrap();
    let new = eve.share_next(&route.number, &key(), 100).unwrap().unwrap();
    assert_ne!(old, new);
    eve.share_stored(&route.number).unwrap();
    route.batches.push(new);
    assert_eq!(route.read(&ama), [""; 0]);
    assert_eq!(title(&ama, &task.id), "Eve's secret plan");
    assert!(!route.read(&ben).is_empty());
    assert_eq!(title(&ben, &task.id), "First");
}

#[test]
fn a_list_that_doesnt_add_up_stops_sending() {
    let (ama, ben, project, task, mut route) = launch();
    route.sync(&[&ama, &ben]);
    // The storing place shows Ben another list than the one Ama wrote on.
    let shown = ama.share_invite(&route.number, &key(), "somewhere", None).unwrap().entry;
    let hidden = ama.share_invite(&route.number, &key(), "somewhere", None).unwrap().entry;
    ben.share_take(&route.number, &[shown]).unwrap();
    assert!(ben.share_take(&route.number, &[hidden]).is_err());
    rename(&ben, &task.id, "Kept here");
    assert!(ben.share_next(&route.number, &key(), 100).is_err());
    assert_ne!(ben.sharing(&project.id).unwrap().unwrap().problem, "");
    assert_eq!(title(&ben, &task.id), "Kept here", "the board stays usable");
}

#[test]
fn only_an_owner_hands_out_the_project() {
    let (ama, ben, project, _, mut route) = launch();
    let zoe = store("Zoe");
    let link = route.invite(&ama, None);
    let asked = zoe.share_ask(&link, &route.entries, &key()).unwrap();
    route.read(&ben);
    assert!(ben.share_asking(&route.number, &key(), std::slice::from_ref(&asked.request)).unwrap().is_empty());
    assert!(ben.share_let_in(&route.number, &key(), &asked.request, None).is_err());
    let entry = ama.share_let_in(&route.number, &key(), &asked.request, None).unwrap();
    route.put(&ama, entry);
    ben.share_take(&route.number, &route.entries).unwrap();
    zoe.share_take(&route.number, &route.entries).unwrap();
    add_task(&ama, &project.id, "Early");
    let early = ama.share_next(&route.number, &key(), 100).unwrap().unwrap();
    assert_eq!(zoe.share_receive(&route.number, &key(), &early).unwrap(), Received::NoProject);
    let from_ama = ama.share_copy(&route.number, &key()).unwrap();
    // Ben has all there is to know, and is still no owner.
    ben.share_receive(&route.number, &key(), &early).unwrap();
    ama.share_stored(&route.number).unwrap();
    let mut all = Route { number: route.number.clone(), entries: route.entries.clone(), ..Route::default() };
    all.batches.push(early.clone());
    all.sync(&[&ama, &ben]);
    let from_ben = ben.share_copy(&route.number, &key()).unwrap();
    let reason = zoe.share_receive(&route.number, &key(), &from_ben).unwrap_err().to_string();
    assert!(reason.contains("Only an owner"), "{reason}");
    // An owner who hands out something else under this project's name.
    let forged = {
        let conn = ama.connection();
        let saved = saved(&conn, &route.number).unwrap();
        let keys = key().open(&route.number, &saved.keys).unwrap();
        let circle = Circle { project_id: "another".into(), ..saved.circle().unwrap() };
        let copy = Copy {
            project_id: circle.project_id,
            seen: BTreeMap::new(),
            lines: Vec::new(),
            place: String::new(),
            waiting: Vec::new(),
        };
        let contents = write_json(&copy).unwrap();
        batch::seal(&saved.members, &keys, Kind::Copy, &Seen::default(), contents.as_bytes()).unwrap().0
    };
    let reason = zoe.share_receive(&route.number, &key(), &forged).unwrap_err().to_string();
    assert!(reason.contains("another project"), "{reason}");
    assert!(zoe.projects(true).unwrap().is_empty());
    assert!(matches!(zoe.share_receive(&route.number, &key(), &from_ama).unwrap(), Received::Applied(_)));
    assert_eq!(zoe.share_receive(&route.number, &key(), &from_ama).unwrap(), Received::Known);
    assert!(matches!(zoe.share_receive(&route.number, &key(), &early).unwrap(), Received::Applied(_)));
    assert_eq!(zoe.tasks(project.id).unwrap().len(), 2);
}

#[test]
fn without_the_storage_key_the_file_opens_nothing() {
    let (ama, _, project, _, route) = launch();
    let folder = std::env::temp_dir().join(format!("mugen-share-{}", db::new_id()));
    let other = StorageKey::load(&crate::connector::secrets::Secrets::File(folder.join("secrets.json"))).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    add_task(&ama, &project.id, "x");
    assert!(ama.share_next(&route.number, &other, 100).is_err());
    assert!(ama.share_next(&route.number, &key(), 100).unwrap().is_some());
}
