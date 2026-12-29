use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};

use super::super::batch;
use super::*;
use crate::model::{Priority, TaskItem, TaskStatus};
use crate::people::Profile;

pub(in crate::share) fn key() -> StorageKey {
    StorageKey::test()
}

/// Kept in memory, the way a Git repository would: only the batches of one computer are in order.
/// Loses requests and answers when told to.
#[derive(Default)]
pub(in crate::share) struct Memory {
    entries: RefCell<Vec<String>>,
    batches: RefCell<BTreeMap<String, Vec<String>>>,
    copy: RefCell<Option<String>>,
    pub(in crate::share) files: RefCell<BTreeMap<String, Vec<u8>>>,
    requests: RefCell<Vec<String>>,
    dice: Cell<u64>,
    /// One call in so many fails, 0 for none.
    pub(in crate::share) fails: Cell<usize>,
    /// Batches of this computer can't be seen.
    hidden: RefCell<String>,
}

impl Memory {
    fn roll(&self, below: usize) -> usize {
        let next = self.dice.get().wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.dice.set(next);
        (next >> 33) as usize % below.max(1)
    }

    /// A lost request never does its work, a lost answer does.
    fn call<T>(&self, work: impl FnOnce() -> T) -> Result<T, CoreError> {
        let fails = self.fails.get();
        let lost = || CoreError::Storage { message: "No connection.".into() };
        if fails > 0 && self.roll(fails) == 0 {
            if self.roll(2) == 0 {
                work();
            }
            return Err(lost());
        }
        Ok(work())
    }
}

impl Route for Memory {
    fn entries(&self, _: &str, from: u64) -> Result<Vec<String>, CoreError> {
        self.call(|| self.entries.borrow().iter().skip(from as usize).cloned().collect())
    }

    fn add_entry(&self, _: &str, n: u64, entry: &str) -> Result<Put, CoreError> {
        self.call(|| {
            let mut entries = self.entries.borrow_mut();
            if entries.get(n as usize).is_some_and(|there| there == entry) {
                return Put::Stored;
            }
            if entries.len() as u64 != n {
                return Put::Behind;
            }
            entries.push(entry.into());
            Put::Stored
        })
    }

    fn send(&self, _: &str, head: u64, text: &str) -> Result<Put, CoreError> {
        self.call(|| {
            let mut all = self.batches.borrow_mut();
            let of_one = all.entry(batch::sender(text).unwrap()).or_default();
            if of_one.iter().any(|there| there == text) {
                return Put::Stored;
            }
            if self.entries.borrow().len() as u64 != head + 1 {
                return Put::Behind;
            }
            of_one.push(text.into());
            Put::Stored
        })
    }

    fn receive(&self, _: &str, place: &str) -> Result<Page, CoreError> {
        self.call(|| {
            let mut places: BTreeMap<String, usize> = serde_json::from_str(place).unwrap_or_default();
            let all = self.batches.borrow();
            let mut senders: Vec<&String> = all.keys().filter(|id| **id != *self.hidden.borrow()).collect();
            for at in (1..senders.len()).rev() {
                senders.swap(at, self.roll(at + 1));
            }
            let mut page = Page::default();
            for id in senders {
                let from = places.entry(id.clone()).or_default();
                let new: Vec<String> = all[id].iter().skip(*from).take(2).cloned().collect();
                *from += new.len();
                page.more |= all[id].len() > *from;
                page.batches.extend(new);
            }
            page.place = json!(places).to_string();
            page
        })
    }

    fn copy(&self, _: &str) -> Result<Option<String>, CoreError> {
        self.call(|| self.copy.borrow().clone())
    }

    fn put_copy(&self, _: &str, copy: &str) -> Result<(), CoreError> {
        self.call(|| drop(self.copy.replace(Some(copy.into()))))
    }

    fn requests(&self, _: &str) -> Result<Vec<String>, CoreError> {
        self.call(|| self.requests.borrow().clone())
    }

    fn put_request(&self, _: &str, request: &str) -> Result<(), CoreError> {
        self.call(|| {
            let mut requests = self.requests.borrow_mut();
            if !requests.iter().any(|there| there == request) {
                requests.push(request.into());
            }
        })
    }

    fn put_files(&self, _: &str, files: &[(String, Vec<u8>)]) -> Result<(), CoreError> {
        self.call(|| {
            for (name, sealed) in files {
                self.files.borrow_mut().entry(name.clone()).or_insert_with(|| sealed.clone());
            }
        })
    }

    fn file(&self, _: &str, name: &str) -> Result<Option<Vec<u8>>, CoreError> {
        self.call(|| self.files.borrow().get(name).cloned())
    }
}

/// A folder for stores in files, gone with the test.
pub(in crate::share) struct Folder(PathBuf);

impl Folder {
    pub(in crate::share) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("mugen-sync-{}", db::new_id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(in crate::share) fn open(&self, name: &str) -> Arc<ProjectStore> {
        // Each has a folder of its own, since the lock is beside the store.
        let store = ProjectStore::open(self.0.join(name).join("store.sqlite").to_string_lossy().into()).unwrap();
        store.connection().execute_batch("PRAGMA synchronous = OFF").unwrap();
        store.set_actor("");
        if store.profile().unwrap().name.is_empty() {
            store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
        }
        store
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(in crate::share) fn engine<'a>(
    store: &'a ProjectStore,
    key: &'a StorageKey,
    route: &'a Memory,
    number: &str,
) -> Engine<'a> {
    Engine { store, storage: key, route, number: number.into() }
}

pub(in crate::share) fn add_task(store: &ProjectStore, project_id: &str, title: &str) -> TaskItem {
    let lanes = store.lanes(project_id.into()).unwrap();
    let lane = lanes.iter().find(|lane| lane.status == TaskStatus::Todo).unwrap_or(&lanes[0]).clone();
    store.create_task(lane.id, title.into(), false).unwrap()
}

pub(in crate::share) fn attach(
    store: &ProjectStore,
    task: &str,
    name: &str,
    content: &str,
) -> crate::model::Attachment {
    let from = std::path::PathBuf::from(store.connection().path().unwrap()).with_file_name("to-attach");
    std::fs::write(&from, content).unwrap();
    store.add_attachment(task.into(), from.to_string_lossy().into(), Some(name.into())).unwrap()
}

fn rename(store: &ProjectStore, id: &str, title: &str) {
    let task = store.task(id.into()).unwrap().unwrap();
    store.update_task(TaskItem { title: title.into(), ..task }).unwrap();
}

pub(in crate::share) fn board(store: &ProjectStore, project_id: &str) -> Vec<String> {
    board_without(store, project_id, &[])
}

/// The board as people see it: lanes and tasks in their order, with everything on them. `deleted`
/// tasks are gone where that was done, and archived elsewhere.
fn board_without(store: &ProjectStore, project_id: &str, deleted: &[String]) -> Vec<String> {
    let mut seen = Vec::new();
    let tasks = store.tasks(project_id.into()).unwrap();
    for lane in store.lanes(project_id.into()).unwrap() {
        seen.push(format!("lane {} {:?}", lane.name, lane.status));
        for task in tasks.iter().filter(|task| task.lane_id == lane.id) {
            let mut labels = task.label_ids.clone();
            labels.sort();
            seen.push(format!(
                "  {} {} | {} | {:?} | {labels:?} | {:?} | {:?}",
                task.number, task.title, task.notes, task.priority, task.assignee_id, task.module_id
            ));
            for one in store.comments(task.id.clone()).unwrap() {
                seen.push(format!("    {}: {} {:?}", one.who, one.text, one.edited_at));
            }
            for one in store.attachments(task.id.clone()).unwrap() {
                let content = std::fs::read_to_string(store.attachment_path(one.id).unwrap());
                seen.push(format!("    file {}: {:?}", one.filename, content.ok()));
            }
        }
    }
    let archived = store.archived_tasks(project_id.into()).unwrap();
    let archived = archived.into_iter().filter(|task| !deleted.contains(&task.id));
    let mut archived: Vec<String> =
        archived.map(|task| format!("archived {} {} {}", task.number, task.title, task.notes)).collect();
    archived.sort();
    seen.extend(archived);
    let mut labels: Vec<_> = store.labels(project_id.into()).unwrap().into_iter().map(|one| one.name).collect();
    labels.extend(store.modules(project_id.into()).unwrap().into_iter().map(|one| one.name));
    labels.sort();
    seen.extend(labels);
    for person in store.members(Some(project_id.into())).unwrap() {
        seen.push(format!("person {} {} {:?}", person.id, person.name, person.state));
    }
    seen
}

/// Says only what differs.
fn assert_same(one: &[String], other: &[String], who: &str) {
    let only = |these: &[String], those: &[String]| -> Vec<String> {
        these.iter().filter(|line| !those.contains(line)).cloned().collect()
    };
    assert!(one == other, "{who}: {:#?} against {:#?}, or in another order", only(one, other), only(other, one));
}

/// Lets `new` in, the way people would.
pub(in crate::share) fn join(owner: &Engine, new: &ProjectStore, key: &StorageKey, route: &Memory) {
    let link = owner.invite("somewhere", None).unwrap();
    let (joined, code) = Engine::join(new, key, route, &owner.number, &link, |_| Ok(())).unwrap();
    let asking = owner.asking().unwrap();
    let one = asking.iter().find(|one| one.code == code).unwrap();
    owner.let_in(&one.request, None).unwrap();
    let report = joined.round().unwrap();
    assert_eq!((report.trouble.as_str(), report.refused.as_slice()), ("", [].as_slice()));
}

/// Ama's project "Launch", shared with Ben and Eve, on stores in files.
pub(in crate::share) fn three(folder: &Folder, route: &Memory) -> (String, String) {
    let key = key();
    let ama = folder.open("Ama");
    let project = ama.create_project("Launch".into()).unwrap();
    add_task(&ama, &project.id, "First");
    ama.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
    let number = ama.share_start(&project.id, &key).unwrap().number;
    let owner = engine(&ama, &key, route, &number);
    for name in ["Ben", "Eve"] {
        join(&owner, &folder.open(name), &key, route);
    }
    (project.id, number)
}

const NAMES: [&str; 3] = ["Ama", "Ben", "Eve"];

/// Rounds until nothing is left to send or get.
pub(in crate::share) fn settle(folder: &Folder, route: &Memory, number: &str, seed: u64) {
    route.fails.set(0);
    let key = key();
    for _ in 0..10 {
        let mut quiet = true;
        for name in NAMES {
            let store = folder.open(name);
            let report = engine(&store, &key, route, number).round().unwrap();
            assert_eq!((&*report.trouble, &*report.refused), ("", &[][..]), "seed {seed}, {name}");
            quiet &= report.sent == 0 && report.received == 0;
        }
        if quiet {
            return;
        }
    }
    panic!("seed {seed}: they never stop telling each other something");
}

/// Three boards, random edits, lost and doubled batches, and restarts in the middle.
fn everyone_ends_the_same(seeds: std::ops::RangeInclusive<u64>) {
    for seed in seeds {
        let (folder, route, key) = (Folder::new(), Memory::default(), key());
        route.dice.set(seed);
        let (project, number) = three(&folder, &route);
        let mut stores = NAMES.map(|name| folder.open(name));
        let mut deleted = Vec::new();
        for step in 0..200 {
            let at = route.roll(3);
            let store = &stores[at];
            let tasks = store.tasks(project.clone()).unwrap();
            let task = tasks.get(route.roll(tasks.len())).cloned();
            let text = format!("{} {step}", NAMES[at]);
            match (route.roll(26), task) {
                (0 | 1, _) => drop(add_task(store, &project, &text)),
                (2 | 3, Some(task)) => drop(store.update_task(TaskItem { title: text, ..task }).unwrap()),
                (4, Some(task)) => drop(store.update_task(TaskItem { notes: text, ..task }).unwrap()),
                (5, Some(task)) => {
                    drop(store.update_task(TaskItem { priority: Priority::High, ..task }).unwrap());
                }
                (6 | 7, Some(task)) => {
                    let lanes = store.lanes(project.clone()).unwrap();
                    let lane = &lanes[route.roll(lanes.len())];
                    store.move_task(task.id, lane.id.clone(), route.roll(3) as u32).unwrap();
                }
                (8, Some(task)) => drop(store.assign_to_me(task.id).unwrap()),
                (9, Some(task)) => {
                    let labels = store.labels(project.clone()).unwrap();
                    let label = labels.get(route.roll(labels.len())).map(|label| label.id.clone());
                    let new = if task.label_ids.is_empty() { label.into_iter().collect() } else { Vec::new() };
                    store.set_task_labels(task.id, new).unwrap();
                }
                (10, Some(task)) => drop(store.archive_task(task.id).unwrap()),
                (11, Some(task)) => {
                    deleted.push(task.id.clone());
                    store.delete_task(task.id).unwrap();
                }
                (12, _) => {
                    let done = store.archived_tasks(project.clone()).unwrap();
                    if let Some(task) = done.first() {
                        store.restore_task(task.id.clone()).unwrap();
                    }
                }
                (13, _) => drop(store.create_label(project.clone(), text, "red".into()).unwrap()),
                (14, _) => drop(store.create_module(project.clone(), text, String::new()).unwrap()),
                (15, Some(task)) => {
                    let modules = store.modules(project.clone()).unwrap();
                    let module_id = modules.get(route.roll(modules.len())).map(|module| module.id.clone());
                    drop(store.update_task(TaskItem { module_id, ..task }).unwrap());
                }
                (16, _) if route.roll(2) == 0 => {
                    if let Some(label) = store.labels(project.clone()).unwrap().last() {
                        store.delete_label(label.id.clone()).unwrap();
                    }
                }
                (17, _) if route.roll(2) == 0 => {
                    if let Some(module) = store.modules(project.clone()).unwrap().last() {
                        store.delete_module(module.id.clone()).unwrap();
                    }
                }
                (23 | 24, Some(task)) => drop(attach(store, &task.id, &format!("{text}.txt"), &text)),
                (25, Some(task)) => {
                    if let Some(one) = store.attachments(task.id).unwrap().last() {
                        store.remove_attachment(one.id.clone()).unwrap();
                    }
                }
                (19 | 20, Some(task)) => drop(store.add_comment(task.id, format!("{text} for @Ben")).unwrap()),
                (21 | 22, Some(task)) => {
                    let mine = store.comments(task.id).unwrap().into_iter().rfind(|one| one.is_mine);
                    match mine {
                        Some(one) if route.roll(3) == 0 => store.delete_comment(one.id).unwrap(),
                        Some(one) => drop(store.edit_comment(one.id, text).unwrap()),
                        None => {}
                    }
                }
                (18, _) => {
                    let lanes = store.lanes(project.clone()).unwrap();
                    if lanes.len() < 5 || route.roll(3) > 0 {
                        store.create_lane(project.clone(), text, TaskStatus::Doing).unwrap();
                    } else {
                        let lane = &lanes[1 + route.roll(lanes.len() - 1)];
                        let to = lanes.iter().find(|other| other.id != lane.id).unwrap();
                        store.delete_lane(lane.id.clone(), to.id.clone()).unwrap();
                    }
                }
                _ => {}
            }
            if route.roll(4) == 0 {
                route.fails.set(6);
                if let Ok(report) = engine(store, &key, &route, &number).round() {
                    assert_eq!(report.refused, [""; 0], "seed {seed}");
                }
                route.fails.set(0);
            }
            if route.roll(10) == 0 {
                stores[at] = folder.open(NAMES[at]);
            }
        }
        settle(&folder, &route, &number, seed);
        let boards = stores.each_ref().map(|store| board_without(store, &project, &deleted));
        assert_same(&boards[0], &boards[1], &format!("seed {seed}: Ama and Ben"));
        assert_same(&boards[0], &boards[2], &format!("seed {seed}: Ama and Eve"));
        // Whoever joins now sees the same.
        let zoe = folder.open("Zoe");
        join(&engine(&stores[0], &key, &route, &number), &zoe, &key, &route);
        settle(&folder, &route, &number, seed);
        let zoes = board_without(&zoe, &project, &deleted);
        assert_same(&board_without(&stores[0], &project, &deleted), &zoes, &format!("seed {seed}: Zoe"));
        for store in &stores {
            let status = store.share_status(&project).unwrap().unwrap();
            assert!(status.up_to_date(), "seed {seed}: {status:?}");
        }
    }
}

// In parts, so they run side by side.
#[test]
fn everyone_ends_the_same_1() {
    everyone_ends_the_same(1..=3);
}

#[test]
fn everyone_ends_the_same_2() {
    everyone_ends_the_same(4..=6);
}

#[test]
fn everyone_ends_the_same_3() {
    everyone_ends_the_same(7..=9);
}

/// `SEEDS=100-140 cargo test --lib more_seeds -- --ignored` looks further.
#[test]
#[ignore = "takes long"]
fn more_seeds() {
    let seeds = std::env::var("SEEDS").unwrap_or_default();
    let (from, to) = seeds.split_once('-').expect("SEEDS=from-to");
    everyone_ends_the_same(from.parse().unwrap()..=to.parse().unwrap());
}

/// Ama and Ben with a task "First", both up to date.
fn pair(route: &Memory) -> (Folder, String, String, String) {
    let folder = Folder::new();
    let (project, number) = three(&folder, route);
    settle(&folder, route, &number, 0);
    let first = folder.open("Ama").tasks(project.clone()).unwrap()[0].id.clone();
    (folder, project, number, first)
}

#[test]
fn a_task_deleted_and_edited_at_once_is_archived_with_the_edit() {
    let route = Memory::default();
    let (folder, project, number, first) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let task = ama.task(first.clone()).unwrap().unwrap();
    ama.update_task(TaskItem { notes: "Only Ama knows".into(), ..task }).unwrap();
    ama.delete_task(first.clone()).unwrap();
    rename(&ben, &first, "Ben's title");
    settle(&folder, &route, &number, 0);
    assert!(ama.task(first.clone()).unwrap().is_none());
    for store in [&ben, &eve] {
        assert!(store.tasks(project.clone()).unwrap().is_empty());
        let kept = &store.archived_tasks(project.clone()).unwrap()[0];
        assert_eq!((kept.title.as_str(), kept.notes.as_str()), ("Ben's title", "Only Ama knows"));
    }
    // Brought back, it's back for Ama too, whole.
    eve.restore_task(first.clone()).unwrap();
    settle(&folder, &route, &number, 0);
    for store in [&ama, &ben, &eve] {
        let back = &store.tasks(project.clone()).unwrap()[0];
        assert_eq!((back.title.as_str(), back.notes.as_str()), ("Ben's title", "Only Ama knows"));
    }
}

#[test]
fn an_edit_from_before_a_delete_is_there_when_the_task_comes_back() {
    let route = Memory::default();
    let (folder, project, number, first) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    rename(&ama, &first, "Ama's title");
    ama.delete_task(first.clone()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    // Ben knows of neither, and what he sends has the old title.
    ben.archive_task(first.clone()).unwrap();
    ben.restore_task(first.clone()).unwrap();
    engine(&ben, &key(), &route, &number).round().unwrap();
    settle(&folder, &route, &number, 0);
    for store in [&ama, &ben, &eve] {
        assert_eq!(store.tasks(project.clone()).unwrap()[0].title, "Ama's title");
    }
}

#[test]
fn a_task_put_in_a_deleted_lane_is_in_the_backlog() {
    let route = Memory::default();
    let (folder, project, number, first) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let lane = ama.create_lane(project.clone(), "Review".into(), TaskStatus::Doing).unwrap();
    settle(&folder, &route, &number, 0);
    let lanes = ama.lanes(project.clone()).unwrap();
    let todo = lanes.iter().find(|lane| lane.status == TaskStatus::Todo).unwrap();
    ama.delete_lane(lane.id.clone(), todo.id.clone()).unwrap();
    ben.move_task(first.clone(), lane.id.clone(), 0).unwrap();
    let new = ben.create_task(lane.id.clone(), "Made there".into(), false).unwrap();
    settle(&folder, &route, &number, 0);
    for store in [&ama, &ben, &eve] {
        assert!(store.lanes(project.clone()).unwrap().iter().all(|other| other.id != lane.id));
        for id in [&first, &new.id] {
            assert_eq!(store.task(id.clone()).unwrap().unwrap().status, TaskStatus::Backlog);
        }
    }
}

#[test]
fn a_deleted_label_or_module_is_on_no_task() {
    let route = Memory::default();
    let (folder, project, number, first) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let label = ama.labels(project.clone()).unwrap()[0].id.clone();
    let module = ama.create_module(project.clone(), "Launch".into(), String::new()).unwrap();
    settle(&folder, &route, &number, 0);
    ama.delete_label(label.clone()).unwrap();
    ama.delete_module(module.id.clone()).unwrap();
    ben.set_task_labels(first.clone(), vec![label]).unwrap();
    let task = ben.task(first.clone()).unwrap().unwrap();
    ben.update_task(TaskItem { module_id: Some(module.id.clone()), title: "Kept".into(), ..task }).unwrap();
    ben.update_module(crate::model::Module { name: "Renamed".into(), ..module }).unwrap();
    settle(&folder, &route, &number, 0);
    for store in [&ama, &ben, &eve] {
        let task = store.task(first.clone()).unwrap().unwrap();
        assert_eq!((task.title.as_str(), task.label_ids.len(), task.module_id), ("Kept", 0, None));
        assert!(
            store.modules(project.clone()).unwrap().is_empty() && store.labels(project.clone()).unwrap().is_empty()
        );
    }
}

#[test]
fn the_older_of_two_tasks_with_one_number_keeps_it() {
    let route = Memory::default();
    let (folder, project, number, _) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let older = add_task(&ama, &project, "By Ama");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let newer = add_task(&ben, &project, "By Ben");
    assert_eq!(older.number, newer.number);
    let numbers = |store: &ProjectStore| {
        [&older, &newer].map(|task| store.task(task.id.clone()).unwrap().map(|task| task.number))
    };
    engine(&ben, &key(), &route, &number).round().unwrap();
    engine(&ama, &key(), &route, &number).round().unwrap();
    // Ben's computer gave the number out twice, so only that one corrects it.
    assert_eq!(numbers(&ama), [Some(older.number), Some(older.number)]);
    engine(&ben, &key(), &route, &number).round().unwrap();
    assert_eq!(numbers(&ben), [Some(older.number), Some(older.number + 1)]);
    settle(&folder, &route, &number, 0);
    assert_eq!((numbers(&ama), numbers(&eve)), (numbers(&ben), numbers(&ben)));
}

#[test]
fn a_change_waits_for_the_one_it_builds_on() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let made = add_task(&ama, &project, "By Ama");
    engine(&ama, &key, &route, &number).round().unwrap();
    engine(&ben, &key, &route, &number).round().unwrap();
    rename(&ben, &made.id, "And by Ben");
    engine(&ben, &key, &route, &number).round().unwrap();
    // Eve gets Ben's batch first.
    let computer = saved(&ama.connection(), &number).unwrap().computer;
    route.hidden.replace(computer);
    let report = engine(&eve, &key, &route, &number).round().unwrap();
    assert!(report.trouble.contains("haven't arrived") && report.refused.is_empty(), "{report:?}");
    assert!(!eve.share_status(&project).unwrap().unwrap().up_to_date());
    // What she makes still goes out.
    add_task(&eve, &project, "By Eve");
    assert_eq!(engine(&eve, &key, &route, &number).round().unwrap().sent, 1);
    route.hidden.replace(String::new());
    let report = engine(&eve, &key, &route, &number).round().unwrap();
    assert_eq!((report.trouble.as_str(), report.refused.len()), ("", 0));
    assert_eq!(eve.task(made.id).unwrap().unwrap().title, "And by Ben");
}

#[test]
fn a_bad_batch_is_passed_over_and_said_once() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let [ama, ben, _] = NAMES.map(|name| folder.open(name));
    let forged = {
        let conn = ben.connection();
        let state = saved(&conn, &number).unwrap();
        json!({"by": state.computer, "header": "AAAA", "contents": "AAAA", "signature": "AAAA"}).to_string()
    };
    let stranger = json!({"by": "0123456789abcdef", "header": "AAAA", "contents": "AAAA", "signature": "AAAA"});
    route.batches.borrow_mut().insert("x".into(), vec![forged, stranger.to_string(), "nonsense".into()]);
    add_task(&ben, &project, "Still arrives");
    engine(&ben, &key, &route, &number).round().unwrap();
    let mut refused = Vec::new();
    for _ in 0..3 {
        let report = engine(&ama, &key, &route, &number).round().unwrap();
        assert_eq!(report.trouble, "");
        refused.extend(report.refused);
    }
    assert_eq!(refused.len(), 3, "{refused:#?}");
    assert!(refused.iter().any(|reason| reason.starts_with("Ben: ")), "{refused:#?}");
    assert!(ama.tasks(project).unwrap().iter().any(|task| task.title == "Still arrives"));
}

#[test]
fn status_says_what_waits_and_why() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let ama = folder.open("Ama");
    let line = |store: &ProjectStore| {
        let status = store.share_status(&project).unwrap().unwrap();
        (status.waiting, status.line(status.checked + 5 * MINUTE))
    };
    assert_eq!(line(&ama), (0, "Up to date. Checked 5 minutes ago.".into()));
    let other = ama.create_project("Private".into()).unwrap();
    add_task(&ama, &other.id, "Nobody's business");
    let first = ama.tasks(project.clone()).unwrap()[0].id.clone();
    rename(&ama, &first, "One");
    assert_eq!(line(&ama).0, 1);
    route.fails.set(1);
    assert!(engine(&ama, &key, &route, &number).round().is_err());
    assert_eq!(line(&ama), (1, "1 change waits to be sent. No connection. Last checked: 5 minutes ago.".into()));
    let args = |words: &[&str]| words.iter().map(ToString::to_string).collect::<Vec<_>>();
    let shown = super::super::command::run(&ama, "", &args(&["status"])).unwrap();
    assert_eq!((shown.as_array().unwrap().len(), &shown[0]["waiting"]), (1, &json!(1)), "{shown}");
    assert!(super::super::command::run(&ama, "", &args(&["status", &other.key])).is_err());
    route.fails.set(0);
    engine(&ama, &key, &route, &number).round().unwrap();
    assert!(ama.share_status(&project).unwrap().unwrap().up_to_date());
}

#[test]
fn a_place_that_forgot_part_of_the_list_gets_nothing() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let ama = folder.open("Ama");
    add_task(&ama, &project, "Waits");
    let sent = route.batches.borrow().clone();
    route.entries.borrow_mut().truncate(2);
    assert!(engine(&ama, &key, &route, &number).round().is_err());
    assert_eq!(*route.batches.borrow(), sent);
    // An older entry in the place of the newest is no better.
    let all = saved(&ama.connection(), &number).unwrap().members.head() as usize;
    let old = route.entries.borrow()[1].clone();
    route.entries.borrow_mut().resize(all + 1, old);
    assert!(engine(&ama, &key, &route, &number).round().is_err());
    assert_eq!(*route.batches.borrow(), sent);
    let status = ama.share_status(&project).unwrap().unwrap();
    assert!(status.waiting > 0 && status.trouble.contains("isn't the one"), "{status:?}");
}

#[test]
fn someone_let_in_gets_the_project_even_if_the_copy_got_lost() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    let (ama, zoe) = (folder.open("Ama"), folder.open("Zoe"));
    let owner = engine(&ama, &key, &route, &number);
    let link = owner.invite("somewhere", None).unwrap();
    let (joined, _) = Engine::join(&zoe, &key, &route, &number, &link, |_| Ok(())).unwrap();
    assert!(joined.round().unwrap().trouble.contains("Waiting for an owner"));
    // Ama's Mugen stops right after her decision was stored.
    let request = owner.asking().unwrap()[0].request.clone();
    let entry = ama.share_let_in(&number, &key, &request, None).unwrap();
    let n = saved(&ama.connection(), &number).unwrap().members.head() + 1;
    route.add_entry(&number, n, &entry).unwrap();
    // The copy that's there was made for Eve.
    assert!(joined.round().unwrap().trouble.contains("on its way") || !zoe.projects(true).unwrap().is_empty());
    folder.open("Ama");
    owner.round().unwrap();
    assert_eq!(joined.round().unwrap().trouble, "");
    settle(&folder, &route, &number, 0);
    joined.round().unwrap();
    assert_eq!(board(&ama, &project), board(&zoe, &project));
    // Someone who was turned down hears it.
    let link = owner.invite("somewhere", None).unwrap();
    let late = folder.open("Late");
    let (asked, _) = Engine::join(&late, &key, &route, &number, &link, |_| Ok(())).unwrap();
    owner.cancel(&ama.sharing(&project).unwrap().unwrap().invitations[0].id).unwrap();
    assert!(asked.round().unwrap().trouble.contains("used or cancelled"));
}

#[test]
fn whoever_is_out_hears_it_and_a_new_key_is_made() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    // Ben leaves; Ama's Mugen makes the new key by itself.
    let me = ben.sharing(&project).unwrap().unwrap().me.unwrap();
    engine(&ben, &key, &route, &number).remove_person(&me).unwrap();
    assert!(engine(&ben, &key, &route, &number).round().unwrap().trouble.contains("no longer"));
    engine(&ama, &key, &route, &number).round().unwrap();
    assert!(!ama.sharing(&project).unwrap().unwrap().needs_key);
    add_task(&ama, &project, "After Ben");
    engine(&ama, &key, &route, &number).round().unwrap();
    engine(&eve, &key, &route, &number).round().unwrap();
    assert!(eve.tasks(project.clone()).unwrap().iter().any(|task| task.title == "After Ben"));
    assert!(!ben.tasks(project).unwrap().iter().any(|task| task.title == "After Ben"));
}

#[test]
fn a_newer_mugen_can_share_with_an_older_one() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (project, number) = three(&folder, &route);
    settle(&folder, &route, &number, 0);
    let [ama, ben, _] = NAMES.map(|name| folder.open(name));
    let first = ama.tasks(project.clone()).unwrap()[0].id.clone();
    // Ben's Mugen knows reactions. Ama's doesn't.
    let line = {
        let conn = ben.connection();
        let me = saved(&conn, &number).unwrap().computer;
        let clock = format!("{:013}-0000-{me}", db::now_millis());
        json!({"id": clock, "clock": clock, "at": 1, "device": me, "entity": "reaction", "entity_id": first,
               "project_id": project, "op": "create", "new": {"text": "Hello"}})
    };
    let conn = ama.connection();
    let circle = circle::circle(&conn, &project).unwrap().unwrap();
    let from = line["device"].as_str().unwrap().to_string();
    db::in_write(&conn, || scope::coming_in(&conn, &circle, &from, std::slice::from_ref(&line), false)).unwrap();
    drop(conn);
    // Zoe gets the project from Ama, and with it what Ama couldn't read.
    let zoe = folder.open("Zoe");
    join(&engine(&ama, &key, &route, &number), &zoe, &key, &route);
    let kept: Vec<Value> = scope::all_waiting(&zoe.connection(), &project).unwrap();
    assert_eq!(kept, [line]);
}

#[test]
fn one_engine_at_a_time() {
    let (folder, route, key) = (Folder::new(), Memory::default(), key());
    let (_, number) = three(&folder, &route);
    let (ama, again) = (folder.open("Ama"), folder.open("Ama"));
    let first = engine(&ama, &key, &route, &number);
    let held = first.lock(false).unwrap();
    assert!(engine(&again, &key, &route, &number).round().is_err());
    // Someone presses Let In just as the app syncs by itself: it takes its turn.
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(PATIENCE / 4);
            drop(held);
        });
        engine(&again, &key, &route, &number).round().unwrap();
    });
}

#[test]
fn a_comment_is_its_authors_and_comes_back_with_its_task() {
    let route = Memory::default();
    let (folder, project, number, first) = pair(&route);
    let [ama, ben, eve] = NAMES.map(|name| folder.open(name));
    let hello = ama.add_comment(first.clone(), "Hello @Ben".into()).unwrap();
    let gone = ben.add_comment(first.clone(), "Never mind".into()).unwrap();
    settle(&folder, &route, &number, 0);
    let told = ben.inbox_to_tell().unwrap();
    assert_eq!((told.len(), told[0].what.as_str(), told[0].text.as_str()), (1, "mentioned you", "Hello @Ben"));
    assert!(ben.inbox_to_tell().unwrap().is_empty() && eve.inbox_to_tell().unwrap().is_empty());
    assert!(ben.edit_comment(hello.id.clone(), "Mine now".into()).is_err());
    assert!(ben.delete_comment(hello.id.clone()).is_err());

    // Ama deletes the task. What is written and changed meanwhile waits for it there.
    ama.edit_comment(hello.id.clone(), "Hello again".into()).unwrap();
    ama.delete_task(first.clone()).unwrap();
    ben.delete_comment(gone.id.clone()).unwrap();
    let late = eve.add_comment(first.clone(), "Still here?".into()).unwrap();
    eve.edit_comment(late.id, "Is this still here?".into()).unwrap();
    settle(&folder, &route, &number, 0);
    ben.restore_task(first.clone()).unwrap();
    settle(&folder, &route, &number, 0);
    for store in [&ama, &ben, &eve] {
        let texts: Vec<(String, String)> =
            store.comments(first.clone()).unwrap().into_iter().map(|one| (one.who, one.text)).collect();
        let expected = [("Ama", "Hello again"), ("Eve", "Is this still here?")];
        assert_eq!(texts, expected.map(|(who, text)| (who.to_string(), text.to_string())));
    }
    // Nobody hears of a comment on a task they never knew.
    let brief = add_task(&ben, &project, "Never sent");
    ben.add_comment(brief.id.clone(), "Nor this".into()).unwrap();
    ben.delete_task(brief.id).unwrap();
    settle(&folder, &route, &number, 0);
    // Whoever joins gets them all, and none of it is for them.
    let zoe = folder.open("Zoe");
    join(&engine(&ama, &key(), &route, &number), &zoe, &key(), &route);
    settle(&folder, &route, &number, 0);
    engine(&zoe, &key(), &route, &number).round().unwrap();
    assert_eq!(zoe.comments(first).unwrap().len(), 2);
    assert_eq!(
        zoe.inbox().unwrap(),
        crate::comments::Inbox { through: zoe.inbox().unwrap().through, ..Default::default() }
    );
    assert_eq!(zoe.tasks(project).unwrap().len(), 1);
}
