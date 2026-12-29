use std::collections::BTreeSet;
use std::sync::Arc;

use super::super::StorageKey;
use super::super::circle::{Circle, circle};
use super::*;
use crate::model::{
    Cycle, ItemLink, Lane, LinkKind, Module, OutsideLink, Pin, PinKind, Priority, Project, TaskItem, TaskLabel,
    TaskStatus,
};
use crate::people::{Member, Profile};
use crate::store::{IN_MEMORY, ProjectStore};

const CANARY: &str = "PRIVATE-CANARY";

/// The same "random" run every time; a failure names its seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % below.max(1)
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        if from.is_empty() { None } else { from.get(self.roll(from.len())) }
    }
}

fn store(name: &str) -> Arc<ProjectStore> {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_actor("");
    store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
    store
}

fn lane(store: &ProjectStore, project_id: &str, status: TaskStatus) -> Lane {
    store.lanes(project_id.into()).unwrap().into_iter().find(|lane| lane.status == status).unwrap()
}

fn task(store: &ProjectStore, project_id: &str, title: &str) -> TaskItem {
    store.create_task(lane(store, project_id, TaskStatus::Todo).id, title.into(), false).unwrap()
}

fn circle_in(store: &ProjectStore, project_id: &str) -> Circle {
    circle(&store.connection(), project_id).unwrap().unwrap()
}

/// What this store's computer is called in the project.
fn computer(store: &ProjectStore, project_id: &str) -> String {
    circle_in(store, project_id).me
}

// The boundary by itself, without encryption, to see what passes it.

fn outgoing(store: &ProjectStore, project_id: &str, limit: u32) -> Batch {
    let circle = circle_in(store, project_id);
    let conn = store.connection();
    db::in_write(&conn, || going_out(&conn, &circle, limit)).unwrap()
}

fn receive(store: &ProjectStore, project_id: &str, from: &str, lines: &[Value]) -> Result<Summary, CoreError> {
    let circle = circle_in(store, project_id);
    let conn = store.connection();
    db::in_write(&conn, || coming_in(&conn, &circle, from, lines, false))
}

fn copy_of(store: &ProjectStore, project_id: &str) -> Vec<Value> {
    let circle = circle_in(store, project_id);
    let conn = store.connection();
    db::in_write(&conn, || starting_copy(&conn, &circle)).unwrap().lines
}

/// Sends everything that is waiting, a few changes at a time, and returns the lines.
fn send(from: &ProjectStore, to: &ProjectStore, project_id: &str, limit: u32) -> (Vec<Value>, Summary) {
    let (mut all, mut total) = (Vec::new(), Summary::default());
    loop {
        let before = shared(&from.connection(), project_id).unwrap().place;
        let batch = outgoing(from, project_id, limit);
        let summary = receive(to, project_id, &computer(from, project_id), &batch.lines).unwrap();
        // The way it's kept while a batch is on its way.
        let kept = Batch::from_told(batch.told()).unwrap();
        sent(&from.connection(), project_id, &kept).unwrap();
        total.applied += summary.applied;
        total.refused += summary.refused;
        total.refusals.extend(summary.refusals);
        all.extend(batch.lines);
        if shared(&from.connection(), project_id).unwrap().place == before {
            return (all, total);
        }
    }
}

/// Ama's store with a shared "Launch", and Ben's after he joined.
fn pair() -> (Arc<ProjectStore>, Arc<ProjectStore>, Project) {
    let (ama, ben) = (store("Ama"), store("Ben"));
    let project = ama.create_project("Launch".into()).unwrap();
    task(&ama, &project.id, "First");
    join(&ama, &ben, &project.id);
    // Ben's name, from letting him in and from himself.
    send(&ama, &ben, &project.id, 1000);
    send(&ben, &ama, &project.id, 1000);
    (ama, ben, project)
}

/// Lets `other` in the real way, and returns what is in the copy they got.
fn join(owner: &ProjectStore, other: &ProjectStore, project_id: &str) -> Vec<Value> {
    let key = StorageKey::test();
    if owner.sharing(project_id).unwrap().is_none() {
        owner.share_start(project_id, &key).unwrap();
    }
    let number = owner.sharing(project_id).unwrap().unwrap().number;
    let invitation = owner.share_invite(&number, &key, "somewhere", None).unwrap();
    owner.share_take(&number, &[invitation.entry]).unwrap();
    let entries = |store: &ProjectStore| -> Vec<String> {
        let conn = store.connection();
        let mut statement = conn.prepare("SELECT entry FROM share_entry WHERE number = ?1 ORDER BY n").unwrap();
        statement.query_map([&number], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let asked = other.share_ask(&invitation.link, &entries(owner), &key).unwrap();
    let entry = owner.share_let_in(&number, &key, &asked.request, None).unwrap();
    for store in [owner, other] {
        store.share_take(&number, std::slice::from_ref(&entry)).unwrap();
    }
    let copy = copy_of(owner, project_id);
    let sealed = owner.share_copy(&number, &key).unwrap();
    match other.share_receive(&number, &key, &sealed).unwrap() {
        super::super::Received::Applied(summary) => assert_eq!(summary.refusals, [], "the starting copy"),
        other => panic!("{other:?}"),
    }
    copy
}

/// Moves a task to the top of another project's To Do. Only an import can change a task's project
/// today, so there is no call for it.
pub(in crate::share) fn move_task(store: &ProjectStore, id: &str, project_id: &str) {
    let to = lane(store, project_id, TaskStatus::Todo);
    let conn = store.connection();
    let saved = db::task(&conn, id).unwrap();
    db::set_task_labels(&conn, id, &[]).unwrap();
    let number = db::take_task_number(&conn, project_id).unwrap();
    let moved =
        TaskItem { project_id: project_id.into(), lane_id: to.id, module_id: None, cycle_id: None, number, ..saved };
    let mut order = vec![id.to_string()];
    order.extend(db::task_ids_in_lane(&conn, &moved.lane_id).unwrap());
    db::upsert_task(&conn, &moved.with_status(TaskStatus::Todo)).unwrap();
    db::set_task_order(&conn, &order).unwrap();
}

fn titles(store: &ProjectStore, project_id: &str) -> BTreeSet<String> {
    store.tasks(project_id.into()).unwrap().into_iter().map(|task| task.title).collect()
}

/// A project with the word in every place a person can write in.
fn private_project(store: &ProjectStore, index: usize) -> Project {
    let word = |what: &str| format!("{CANARY} {what} {index}");
    let project = store.create_project(word("project")).unwrap();
    let id = project.id.clone();
    store.update_project(Project { notes: word("notes"), ..project.clone() }).unwrap();
    let label = store.create_label(id.clone(), word("label"), "red".into()).unwrap();
    let module = store.create_module(id.clone(), word("module"), word("about")).unwrap();
    store.create_lane(id.clone(), word("lane"), TaskStatus::Doing).unwrap();
    store.create_cycle(id.clone(), word("cycle"), "2026-01-01".into(), "2026-01-08".into()).unwrap();
    let person = store.add_member(id.clone(), format!("{CANARY} {index}")).unwrap();
    for number in 0..4 {
        let made = task(store, &id, &word(&format!("task {number}")));
        let edited = TaskItem { notes: word("task notes"), module_id: Some(module.id.clone()), ..made.clone() };
        store.update_task(edited).unwrap();
        store.set_task_labels(made.id.clone(), vec![label.id.clone()]).unwrap();
        store.set_assignee(made.id.clone(), Some(person.id.clone())).unwrap();
        store
            .create_item_link(made.id.clone(), LinkKind::Evidence, None, Some(format!("https://x.org/{CANARY}")))
            .unwrap();
    }
    project
}

/// Everything in the store that isn't the shared project's.
fn everything_else(store: &ProjectStore, project_id: &str) -> Vec<String> {
    let conn = store.connection();
    let mut found = Vec::new();
    let tasks = "(SELECT id FROM task WHERE project_id != ?1)";
    for (table, filter) in [
        ("project", "id != ?1".to_string()),
        ("lane", "project_id != ?1".into()),
        ("label", "project_id != ?1".into()),
        ("cycle", "project_id != ?1".into()),
        ("module", "project_id != ?1".into()),
        ("member", "project_id != ?1".into()),
        ("member_device", "project_id != ?1".into()),
        ("task", "project_id != ?1".into()),
        ("pin", "?1 = ?1".into()),
        ("outside_link", "?1 = ?1".into()),
        ("profile", "?1 = ?1".into()),
        ("project_repository", "?1 = ?1".into()),
        ("entity_change", "project_id != ?1".into()),
        ("change_feed", "project_id != ?1".into()),
        ("waiting_line", "?1 = ?1".into()),
        ("task_label", format!("task_id IN {tasks} AND ?1 = ?1")),
        ("task_assignee", format!("task_id IN {tasks} AND ?1 = ?1")),
        ("task_change", format!("task_id IN {tasks} AND ?1 = ?1")),
        ("item_link", format!("source_item IN {tasks} OR target_item IN {tasks}")),
        ("field_clock", format!("entity IN ('task', 'assignee') AND entity_id IN {tasks}")),
    ] {
        let mut statement = conn.prepare(&format!("SELECT * FROM {table} WHERE {filter}")).unwrap();
        let columns = statement.column_count();
        let rows = statement
            .query_map([project_id], |row| {
                let cells: Vec<String> = (0..columns).map(|at| format!("{:?}", row.get_ref(at).unwrap())).collect();
                Ok(format!("{table}: {}", cells.join(", ")))
            })
            .unwrap();
        let mut rows: Vec<String> = rows.map(Result::unwrap).collect();
        rows.sort();
        found.extend(rows);
    }
    found
}

/// The project's board as people see it, without what may differ from device to device.
fn board(store: &ProjectStore, project_id: &str) -> Vec<String> {
    let mut seen = Vec::new();
    for lane in store.lanes(project_id.into()).unwrap() {
        seen.push(format!("lane {} {:?}", lane.name, lane.status));
        let mut tasks = store.tasks(project_id.into()).unwrap();
        tasks.retain(|task| task.lane_id == lane.id);
        for task in tasks {
            let mut labels = task.label_ids.clone();
            labels.sort();
            seen.push(format!(
                "  {} {} | {} | {:?} | {labels:?} | {:?} | {:?}",
                task.number, task.title, task.notes, task.priority, task.module_id, task.assignee_id
            ));
        }
    }
    seen
}

/// Hundreds of random edits across private and shared projects: nothing private is ever sent.
#[test]
fn nothing_private_is_ever_sent() {
    for seed in 1..=4u64 {
        let mut dice = Dice(seed);
        let (ama, ben) = (store("Ama"), store("Ben"));
        let mut private: Vec<Project> = (0..2).map(|index| private_project(&ama, index)).collect();
        let shared_project = ama.create_project("Launch".into()).unwrap();
        let id = shared_project.id.clone();
        private.push(private_project(&ama, 2));
        let bug = ama.create_label(id.clone(), "Bug".into(), "red".into()).unwrap();
        let module = ama.create_module(id.clone(), "Site".into(), String::new()).unwrap();
        for number in 0..6 {
            task(&ama, &id, &format!("Shared {number}"));
        }
        let mut sent = join(&ama, &ben, &id);

        for step in 0..350 {
            let project = if dice.roll(3) == 0 { id.clone() } else { dice.pick(&private).unwrap().id.clone() };
            let is_private = project != id;
            let text = if is_private { format!("{CANARY} {step}") } else { format!("Plain {step}") };
            let tasks = ama.tasks(project.clone()).unwrap();
            let chosen = dice.pick(&tasks).cloned();
            match (dice.roll(14), chosen) {
                (0 | 1, _) => drop(task(&ama, &project, &text)),
                (2, Some(chosen)) => drop(ama.update_task(TaskItem { title: text, ..chosen }).unwrap()),
                (3, Some(chosen)) => drop(ama.update_task(TaskItem { notes: text, ..chosen }).unwrap()),
                (4, Some(chosen)) => {
                    let lanes = ama.lanes(project).unwrap();
                    ama.move_task(chosen.id, dice.pick(&lanes).unwrap().id.clone(), 0).unwrap();
                }
                (5, Some(chosen)) => {
                    // Only a task's words from before it was shared are private; it's renamed first,
                    // the way someone would who means to share it.
                    let to = if is_private { id.clone() } else { dice.pick(&private).unwrap().id.clone() };
                    if is_private {
                        for link in ama.item_links(Some(chosen.id.clone())).unwrap() {
                            if link.kind == LinkKind::Evidence {
                                ama.delete_item_link(link.id).unwrap();
                            }
                        }
                        let title = format!("Moved {step}");
                        ama.update_task(TaskItem { title, notes: String::new(), ..chosen.clone() }).unwrap();
                    }
                    ama.set_assignee(chosen.id.clone(), None).unwrap();
                    move_task(&ama, &chosen.id, &to);
                    if !is_private {
                        let kept = ama.task(chosen.id).unwrap().unwrap();
                        ama.update_task(TaskItem { title: format!("{CANARY} now {step}"), ..kept }).unwrap();
                    }
                }
                (6, Some(chosen)) => ama.delete_task(chosen.id).unwrap(),
                (7, Some(chosen)) => drop(ama.archive_task(chosen.id).unwrap()),
                (8, Some(chosen)) => {
                    let other = ama.tasks(dice.pick(&private).unwrap().id.clone()).unwrap();
                    if let Some(other) = dice.pick(&other) {
                        let _ = ama.create_item_link(chosen.id, LinkKind::Blocks, Some(other.id.clone()), None);
                    }
                }
                (9, Some(chosen)) => {
                    let path = Some(format!("/home/ama/{CANARY}/notes.txt"));
                    let _ = ama.create_item_link(chosen.id, LinkKind::Evidence, None, path);
                }
                (10, Some(chosen)) => drop(ama.pin_item(PinKind::Task, chosen.id)),
                (11, Some(chosen)) if !is_private => {
                    ama.set_task_labels(chosen.id.clone(), vec![bug.id.clone()]).unwrap();
                    ama.assign_to_me(chosen.id.clone()).unwrap();
                    let module_id = Some(module.id.clone());
                    ama.update_task(TaskItem { module_id, ..ama.task(chosen.id).unwrap().unwrap() }).unwrap();
                }
                (12, Some(chosen)) if !is_private => {
                    if let Some(other) = dice.pick(&tasks) {
                        let _ = ama.create_item_link(chosen.id, LinkKind::Relates, Some(other.id.clone()), None);
                    }
                }
                (13, _) if is_private => {
                    drop(ama.create_label(project, format!("{CANARY} {step}"), "red".into()).unwrap());
                }
                _ => {}
            }
            if dice.roll(12) == 0 {
                // Now and then a batch gets lost on the way and is asked for again.
                if dice.roll(3) == 0 {
                    outgoing(&ama, &id, 50);
                }
                let limit = 1 + dice.roll(40) as u32;
                let (lines, summary) = send(&ama, &ben, &id, limit);
                assert_eq!(summary.refusals, [], "seed {seed}, step {step}");
                sent.extend(lines);
            }
        }
        sent.extend(send(&ama, &ben, &id, 100).0);
        sent.extend(copy_of(&ama, &id));

        let device = ama.device().unwrap();
        let mut hidden: Vec<String> = private.iter().map(|project| project.id.clone()).collect();
        for project in &private {
            hidden.extend(ama.lanes(project.id.clone()).unwrap().into_iter().map(|row| row.id));
            hidden.extend(ama.labels(project.id.clone()).unwrap().into_iter().map(|row| row.id));
            hidden.extend(ama.modules(project.id.clone()).unwrap().into_iter().map(|row| row.id));
            hidden.extend(ama.members(Some(project.id.clone())).unwrap().into_iter().map(|row| row.id));
        }
        for line in &sent {
            let text = line.to_string();
            assert!(!text.contains(CANARY), "seed {seed} sent {text}");
            assert!(!text.contains("/home/"), "seed {seed} sent a path: {text}");
            assert!(line.get("seq").is_none() && line.get("old").is_none(), "seed {seed}: {text}");
            assert!(!text.contains(&device), "seed {seed} named this computer: {text}");
            for id in &hidden {
                assert!(!text.contains(id.as_str()), "seed {seed} named a private row: {text}");
            }
        }
        assert_eq!(board(&ama, &id), board(&ben, &id), "seed {seed}");
        // Someone who joins at the end sees the same board.
        let eve = store("Eve");
        join(&ama, &eve, &id);
        assert_eq!(board(&ama, &id), board(&eve, &id), "seed {seed}");
    }
}

/// Lines made to reach outside the shared project, from someone who is in it.
#[test]
fn hostile_lines_change_nothing_outside_the_project() {
    let (ama, ben, project) = pair();
    let private = private_project(&ama, 0);
    let mine = ama.tasks(private.id.clone()).unwrap();
    let (secret, other) = (mine[0].clone(), mine[1].clone());
    let ours = ama.tasks(project.id.clone()).unwrap()[0].clone();
    let secret_lane = lane(&ama, &private.id, TaskStatus::Todo);
    let secret_label = ama.labels(private.id.clone()).unwrap()[0].clone();
    let secret_module = ama.modules(private.id.clone()).unwrap()[0].clone();
    let secret_member = ama.members(Some(private.id.clone())).unwrap()[0].clone();
    let secret_link = ama.item_links(Some(secret.id.clone())).unwrap()[0].clone();
    ama.pin_item(PinKind::Task, secret.id.clone()).unwrap();
    let our_label = ama.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
    let our_lane = lane(&ama, &project.id, TaskStatus::Todo);
    // A private link between the two boards, which the others must not be able to use.
    ama.create_item_link(ours.id.clone(), LinkKind::Relates, Some(secret.id.clone()), None).unwrap();

    let device = computer(&ben, &project.id);
    let mut wall = db::now_millis() + 1000;
    let mut line = |entity: &str, id: &str, claims: &str, op: &str, field: &str, new: Value| {
        wall += 1;
        let clock = format!("{wall:013}-0000-{device}");
        json!({"id": clock, "clock": clock, "at": 1, "device": device, "actor": "", "entity": entity,
               "entity_id": id, "project_id": claims, "op": op, "field": field, "new": new, "old": CANARY,
               "member": secret_member.id})
    };
    let row = |value: Value| value;
    let new_task = |id: &str, project_id: &str, lane_id: &str| {
        json!({"id": id, "project_id": project_id, "lane_id": lane_id, "number": 1, "title": "Hostile",
               "status": "todo", "priority": "none", "sort_order": 0, "created_at": 1})
    };
    let p = project.id.as_str();
    let evil = json!("Hostile");
    let mut lines = Vec::new();
    // Naming the shared project, about rows of the private one; then naming the private one outright.
    for claims in [p, private.id.as_str()] {
        lines.extend([
            line("task", &secret.id, claims, "set", "title", evil.clone()),
            line("task", &secret.id, claims, "archive", "", Value::Null),
            line("task", &secret.id, claims, "delete", "", Value::Null),
            line("task", &secret.id, claims, "create", "", new_task(&secret.id, p, &our_lane.id)),
            line("task", "new-1", claims, "create", "", new_task("new-1", &private.id, &secret_lane.id)),
            line("lane", &secret_lane.id, claims, "set", "name", evil.clone()),
            line("lane", &secret_lane.id, claims, "order", "tasks", json!([other.id, secret.id])),
            line("lane", &secret_lane.id, claims, "delete", "", Value::Null),
            line("label", &secret_label.id, claims, "set", "name", evil.clone()),
            line("label", &secret_label.id, claims, "set", "project_id", json!(p)),
            line("label", &secret_label.id, claims, "delete", "", Value::Null),
            line("module", &secret_module.id, claims, "set", "name", evil.clone()),
            line("module", &secret_module.id, claims, "archive", "", Value::Null),
            line("member", &secret_member.id, claims, "set", "name", evil.clone()),
            line("member", &secret_member.id, claims, "delete", "", Value::Null),
            line("assignee", &secret.id, claims, "set", "member_id", Value::Null),
            line("link", &secret_link.id, claims, "delete", "", Value::Null),
            line("project", &private.id, claims, "set", "name", evil.clone()),
            line("project", &private.id, claims, "archive", "", Value::Null),
            line("project", &private.id, claims, "delete", "", Value::Null),
            line("project", &private.id, claims, "order", "lanes", json!([secret_lane.id])),
        ]);
    }
    lines.extend([
        // Rows of the shared project made to point into the private one, or to move there.
        line("task", &ours.id, p, "set", "project_id", json!(private.id)),
        line("task", &ours.id, p, "set", "lane_id", json!(secret_lane.id)),
        line("task", &ours.id, p, "set", "module_id", json!(secret_module.id)),
        line("task", &ours.id, p, "set", "label_ids", json!([secret_label.id])),
        line("assignee", &ours.id, p, "set", "member_id", json!(secret_member.id)),
        line("label", &our_label.id, p, "set", "project_id", json!(private.id)),
        line("lane", &our_lane.id, p, "set", "project_id", json!(private.id)),
        line(
            "link",
            "new-2",
            p,
            "create",
            "",
            row(json!({"id": "new-2", "source_item": ours.id, "kind": "blocks", "target_item": secret.id, "created_at": 1})),
        ),
        line(
            "link",
            "new-3",
            p,
            "create",
            "",
            row(json!({"id": "new-3", "source_item": secret.id, "kind": "blocks", "target_item": ours.id, "created_at": 1})),
        ),
        // What is personal, and what says something about one computer.
        line("project", "", p, "order", "projects", json!([p, private.id])),
        line("project", p, p, "order", "pins", json!([])),
        line("project", p, p, "archive", "", Value::Null),
        line("project", p, p, "delete", "", Value::Null),
        line("project", p, p, "set", "theme_mode", json!("dark")),
        line("project", p, p, "set", "key", json!("éééé")),
        line("task", &ours.id, p, "set", "agent", json!("claude")),
        line(
            "pin",
            "new-4",
            p,
            "create",
            "",
            row(json!({"id": "new-4", "project_id": p, "kind": "task", "item_id": ours.id, "sort_order": 0})),
        ),
        line(
            "outside",
            "new-5",
            p,
            "create",
            "",
            row(json!({"id": "new-5", "task_id": ours.id, "connector": "github", "outside_id": "o/r#1", "created_at": 1})),
        ),
        line(
            "link",
            "new-6",
            p,
            "create",
            "",
            row(json!({"id": "new-6", "source_item": ours.id, "kind": "evidence", "target_ref": "file:///etc/passwd", "created_at": 1})),
        ),
        // Another project of its own.
        line("project", "new-7", p, "create", "", json!({"id": "new-7", "name": "Hostile", "key": "HOST", "sort_order": 0, "created_at": 1})),
    ]);
    // An id that isn't the sender's own, another device's name, and no sense at all.
    let mut borrowed = line("task", &ours.id, p, "set", "title", evil.clone());
    borrowed["id"] = json!(format!("{}:1", ama.device().unwrap()));
    let mut posing = line("task", &ours.id, p, "set", "title", evil.clone());
    posing["device"] = json!("0123456789abcdef");
    posing["clock"] = json!(format!("{:013}-0000-0123456789abcdef", db::now_millis()));
    lines.extend([borrowed, posing, json!("nonsense"), json!({"id": 1}), Value::Null]);

    let before = everything_else(&ama, p);
    let theirs = board(&ama, p);
    let summary = receive(&ama, p, &device, &lines).unwrap();
    assert_eq!(everything_else(&ama, p), before);
    assert_eq!(board(&ama, p), theirs);
    assert_eq!((summary.applied, summary.older, summary.refused as usize), (0, 0, lines.len()), "{summary:#?}");

    // The reasons are kept, and say nothing about what is private.
    let conn = ama.connection();
    let kept: Vec<String> = conn
        .prepare("SELECT entity || ' ' || entity_id || ' ' || field || ' ' || old_value || new_value || old_raw || new_raw || ' ' || reason FROM entity_change WHERE project_id = ?1 AND outcome = 'refused'")
        .unwrap()
        .query_map([p], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(kept.len() > 50, "{}", kept.len());
    for text in kept.iter().chain(summary.refusals.iter().map(|refusal| &refusal.reason)) {
        assert!(!text.contains(CANARY), "{text}");
    }
    let entry: i64 =
        conn.query_row("SELECT MAX(seq) FROM entity_change WHERE outcome = 'refused'", [], |row| row.get(0)).unwrap();
    drop(conn);
    assert!(ama.restore_change(format!("e{entry}")).is_err(), "there is nothing in it to bring back");
    // A private row and one that doesn't exist can't be told apart.
    let real = line(
        "link",
        "a",
        p,
        "create",
        "",
        json!({"id": "a", "source_item": ours.id, "kind": "blocks", "target_item": secret.id, "created_at": 1}),
    );
    let made_up = line(
        "link",
        "b",
        p,
        "create",
        "",
        json!({"id": "b", "source_item": ours.id, "kind": "blocks", "target_item": "nothing", "created_at": 1}),
    );
    let reasons = receive(&ama, p, &device, &[real, made_up]).unwrap().refusals;
    assert_eq!(reasons[0].reason, reasons[1].reason);
}

#[test]
fn a_task_that_moves_in_comes_without_its_past_and_one_that_moves_out_just_goes() {
    let (ama, ben, project) = pair();
    let private = private_project(&ama, 0);
    let secret = ama.tasks(private.id.clone()).unwrap()[0].clone();
    ama.update_task(TaskItem { title: "Ready to share".into(), notes: "Words for all".into(), ..secret.clone() })
        .unwrap();
    for link in ama.item_links(Some(secret.id.clone())).unwrap() {
        ama.delete_item_link(link.id).unwrap();
    }
    assert!(outgoing(&ama, &project.id, 1000).lines.is_empty(), "private edits make no lines");
    move_task(&ama, &secret.id, &project.id);
    ama.update_task(TaskItem { priority: Priority::High, ..ama.task(secret.id.clone()).unwrap().unwrap() }).unwrap();

    let (lines, summary) = send(&ama, &ben, &project.id, 1000);
    assert_eq!(summary.refusals, []);
    assert!(!lines.iter().any(|line| line.to_string().contains(CANARY)), "{lines:#?}");
    let there = ben.task(secret.id.clone()).unwrap().unwrap();
    assert_eq!((there.title.as_str(), there.priority), ("Ready to share", Priority::High));
    let past = ben.task_history(secret.id.clone()).unwrap();
    assert_eq!(past.iter().map(|change| change.field.as_str()).collect::<Vec<_>>(), ["created"], "{past:#?}");

    move_task(&ama, &secret.id, &private.id);
    ama.update_task(TaskItem { title: format!("{CANARY} again"), ..ama.task(secret.id.clone()).unwrap().unwrap() })
        .unwrap();
    let (lines, _) = send(&ama, &ben, &project.id, 1000);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert_eq!(lines[0]["op"], "delete");
    assert!(!lines[0].to_string().contains(&private.id));
    assert_eq!(titles(&ben, &project.id), BTreeSet::from(["First".to_string()]));
    // Ben still has his copy; what he does to it doesn't reach the private task.
    ben.restore_task(secret.id.clone()).unwrap();
    ben.update_task(TaskItem { title: "Mine now".into(), ..ben.task(secret.id.clone()).unwrap().unwrap() }).unwrap();
    assert!(send(&ben, &ama, &project.id, 1000).1.refused > 0);
    assert_eq!(ama.task(secret.id.clone()).unwrap().unwrap().title, format!("{CANARY} again"));

    // And back again.
    ama.update_task(TaskItem { title: "Back".into(), ..ama.task(secret.id.clone()).unwrap().unwrap() }).unwrap();
    move_task(&ama, &secret.id, &project.id);
    assert_eq!(send(&ama, &ben, &project.id, 1000).1.refusals, []);
    assert_eq!(titles(&ben, &project.id), BTreeSet::from(["First".to_string(), "Back".to_string()]));
}

#[test]
fn labels_cleared_while_a_task_was_away_are_cleared_for_everyone() {
    let (ama, ben, project) = pair();
    let private = private_project(&ama, 0);
    let bug = ama.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
    let id = ama.tasks(project.id.clone()).unwrap()[0].id.clone();
    ama.set_task_labels(id.clone(), vec![bug.id]).unwrap();
    send(&ama, &ben, &project.id, 1000);
    assert_eq!(ben.task(id.clone()).unwrap().unwrap().label_ids.len(), 1);
    move_task(&ama, &id, &private.id);
    move_task(&ama, &id, &project.id);
    send(&ama, &ben, &project.id, 1000);
    assert!(ben.task(id).unwrap().unwrap().label_ids.is_empty());
}

#[test]
fn a_task_that_left_before_it_was_ever_sent_isn_t_mentioned() {
    let (ama, _, project) = pair();
    let private = private_project(&ama, 0);
    let made = task(&ama, &project.id, "Changed my mind");
    let kept = task(&ama, &project.id, "Stays");
    ama.move_task(made.id.clone(), made.lane_id.clone(), 0).unwrap();
    move_task(&ama, &made.id, &private.id);
    let sent = outgoing(&ama, &project.id, 1000).lines;
    assert!(sent.iter().any(|line| line["entity_id"] == kept.id));
    assert!(sent.iter().any(|line| line["op"] == "order"), "{sent:#?}");
    assert!(!sent.iter().any(|line| line.to_string().contains(&made.id)), "{sent:#?}");
}

#[test]
fn what_is_personal_or_about_this_computer_stays() {
    let (ama, ben, project) = pair();
    let id = ama.tasks(project.id.clone()).unwrap()[0].id.clone();
    let theme =
        Project { theme_colors: vec!["#123456".into()], theme_grain: 40, ..ama.projects(true).unwrap()[0].clone() };
    ama.update_project(theme).unwrap();
    ama.set_project_repository(project.id.clone(), None).unwrap();
    ama.claim_task(id.clone(), "claude".into(), None, false).unwrap();
    ama.pin_item(PinKind::Task, id.clone()).unwrap();
    ama.connect_task(id.clone(), "github".into(), "ama/secret#1".into(), String::new()).unwrap();
    ama.log_time(id.clone(), 60, "secret hour".into()).unwrap();
    let child = task(&ama, &project.id, "Child");
    ama.update_task(TaskItem { parent_id: Some(id.clone()), ..child.clone() }).unwrap();
    let mut sent = send(&ama, &ben, &project.id, 1000).0;
    sent.extend(copy_of(&ama, &project.id));
    for line in &sent {
        let kind = kind(line["entity"].as_str().unwrap()).unwrap();
        for field in line["new"].as_object().into_iter().flat_map(|row| row.keys()).filter(|_| line["op"] == "create") {
            let place = kind.entity == "project" && field == "sort_order";
            assert!(kind.travels(field) || place, "{} {field}", kind.entity);
        }
        let text = line.to_string();
        for word in ["#123456", "claude", "github", "secret"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
    }
    assert_eq!(ben.task(id.clone()).unwrap().unwrap().agent, "");
    assert_eq!(ben.time_entries(id).unwrap(), []);
    assert_eq!(ben.task(child.id.clone()).unwrap().unwrap().parent_id, None);
    // An edit from the other side doesn't clear it here either.
    let theirs = ben.task(child.id.clone()).unwrap().unwrap();
    ben.update_task(TaskItem { title: "Renamed".into(), ..theirs }).unwrap();
    send(&ben, &ama, &project.id, 1000);
    let mine = ama.task(child.id).unwrap().unwrap();
    assert_eq!((mine.title.as_str(), mine.parent_id.is_some()), ("Renamed", true));
}

#[test]
fn links_travel_only_when_both_ends_do() {
    let (ama, ben, project) = pair();
    let private = private_project(&ama, 0);
    let ours = ama.tasks(project.id.clone()).unwrap()[0].clone();
    let secret = ama.tasks(private.id.clone()).unwrap()[0].clone();
    let link = |kind, target: Option<&str>, at: Option<&str>| {
        ama.create_item_link(ours.id.clone(), kind, target.map(Into::into), at.map(Into::into)).unwrap()
    };
    link(LinkKind::Blocks, Some(&secret.id), None);
    link(LinkKind::Evidence, None, Some("/home/ama/secret.txt"));
    link(LinkKind::Evidence, None, Some("https://example.org/plan"));
    let (lines, _) = send(&ama, &ben, &project.id, 1000);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let there = ben.item_links(Some(ours.id.clone())).unwrap();
    assert_eq!(there[0].target_ref.as_deref(), Some("https://example.org/plan"));

    // The private end moves in: now the link can follow.
    ama.update_task(TaskItem { title: "Other end".into(), ..secret.clone() }).unwrap();
    move_task(&ama, &secret.id, &project.id);
    assert_eq!(send(&ama, &ben, &project.id, 1000).1.refusals, []);
    assert!(ben.item_links(Some(ours.id)).unwrap().iter().any(|link| link.target_item.as_ref() == Some(&secret.id)));
}

#[test]
fn a_project_older_than_the_feed_is_shared_whole() {
    let (ama, ben) = (store("Ama"), store("Ben"));
    let project = ama.create_project("Old".into()).unwrap();
    let bug = ama.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
    let made = task(&ama, &project.id, "Written before the feed");
    ama.set_task_labels(made.id.clone(), vec![bug.id.clone()]).unwrap();
    ama.assign_to_me(made.id.clone()).unwrap();
    ama.connection().execute_batch("DELETE FROM change_feed; DELETE FROM field_clock;").unwrap();
    join(&ama, &ben, &project.id);
    assert_eq!(board(&ama, &project.id), board(&ben, &project.id));
    assert_eq!(ben.task(made.id.clone()).unwrap().unwrap().label_ids, [bug.id]);
    // Both can go on from there.
    ben.update_task(TaskItem { title: "Edited by Ben".into(), ..ben.task(made.id.clone()).unwrap().unwrap() }).unwrap();
    assert_eq!(send(&ben, &ama, &project.id, 1000).1.refusals, []);
    assert_eq!(ama.task(made.id).unwrap().unwrap().title, "Edited by Ben");
}

#[test]
fn a_starting_copy_merges_with_older_edits_the_same_way_everywhere() {
    let (ama, ben, project) = pair();
    let id = ama.tasks(project.id.clone()).unwrap()[0].id.clone();
    // Ben changes the title offline; later Ama changes the notes, and Eve joins from her copy.
    ben.update_task(TaskItem { title: "Ben's title".into(), ..ben.task(id.clone()).unwrap().unwrap() }).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3));
    ama.update_task(TaskItem { notes: "Ama's notes".into(), ..ama.task(id.clone()).unwrap().unwrap() }).unwrap();
    let eve = store("Eve");
    join(&ama, &eve, &project.id);
    let batch = outgoing(&ben, &project.id, 100);
    for store in [&ama, &eve] {
        receive(store, &project.id, &computer(&ben, &project.id), &batch.lines).unwrap();
        let task = store.task(id.clone()).unwrap().unwrap();
        assert_eq!((task.title.as_str(), task.notes.as_str()), ("Ben's title", "Ama's notes"));
    }
    // The copy again, to someone who has it all, changes nothing and leaves no trace in History.
    let before = ben.task_history(id.clone()).unwrap().len();
    send(&ama, &ben, &project.id, 100);
    let after = ben.task_history(id.clone()).unwrap().len();
    assert_eq!(after, before + 1, "the notes");
    let summary = receive(&ben, &project.id, &computer(&ama, &project.id), &copy_of(&ama, &project.id)).unwrap();
    assert_eq!((summary.applied, summary.older, summary.refused), (0, 0, 0), "{summary:?}");
    assert_eq!(ben.task_history(id).unwrap().len(), after);
}

#[test]
fn a_batch_that_got_lost_is_sent_again_with_what_changed_since() {
    let (ama, ben, project) = pair();
    let private = private_project(&ama, 0);
    let secret = ama.tasks(private.id.clone()).unwrap()[0].clone();
    ama.update_task(TaskItem { title: "One".into(), notes: String::new(), ..secret.clone() }).unwrap();
    move_task(&ama, &secret.id, &project.id);
    let lost = outgoing(&ama, &project.id, 1000);
    // It did arrive, only the answer didn't.
    let device = computer(&ama, &project.id);
    receive(&ben, &project.id, &device, &lost.lines).unwrap();
    ama.update_task(TaskItem { title: "Two".into(), ..ama.task(secret.id.clone()).unwrap().unwrap() }).unwrap();
    assert_eq!(send(&ama, &ben, &project.id, 1000).1.refusals, []);
    assert_eq!(ben.task(secret.id).unwrap().unwrap().title, "Two");
}

#[test]
fn a_project_put_away_or_deleted_here_stays_with_the_others() {
    let (ama, ben, project) = pair();
    ama.update_project(Project { archived: true, theme_grain: 40, ..ama.projects(true).unwrap()[0].clone() }).unwrap();
    assert!(outgoing(&ama, &project.id, 100).lines.is_empty());
    ama.delete_project(project.id.clone()).unwrap();
    assert!(outgoing(&ama, &project.id, 100).lines.is_empty());
    assert_eq!(titles(&ben, &project.id).len(), 1);
    // It doesn't come back by itself either.
    let copy = copy_of(&ben, &project.id);
    assert!(receive(&ama, &project.id, &computer(&ben, &project.id), &copy).is_err());
    assert!(ama.projects(true).unwrap().is_empty());
}

#[test]
fn a_key_that_is_taken_here_doesn_t_show() {
    let (ama, ben) = (store("Ama"), store("Ben"));
    let own = ben.create_project("Launch".into()).unwrap();
    let project = ama.create_project("Launch".into()).unwrap();
    join(&ama, &ben, &project.id);
    let here = ben.projects(true).unwrap().into_iter().find(|here| here.id == project.id).unwrap();
    assert_ne!(here.key, own.key);
    let copy = copy_of(&ben, &project.id);
    assert_eq!(copy[0]["new"]["key"], json!(project.key));
    assert_eq!(copy[0]["new"]["sort_order"], json!(0));
}

#[test]
fn lines_from_a_newer_version_wait_behind_the_boundary() {
    let (ama, ben, project) = pair();
    let device = computer(&ben, &project.id);
    let clock = format!("{:013}-0000-{device}", db::now_millis());
    let id = ama.tasks(project.id.clone()).unwrap()[0].id.clone();
    let line = |entity: &str, field: &str, project_id: &str, part: &str| {
        json!({"id": format!("{clock}{part}"), "clock": clock, "device": device, "entity": entity, "entity_id": id,
               "project_id": project_id, "op": "set", "field": field, "new": "x"})
    };
    let lines = [
        line("reaction", "text", &project.id, "a"),
        line("task", "mood", &project.id, "b"),
        line("reaction", "text", "elsewhere", "c"),
    ];
    assert_eq!(receive(&ama, &project.id, &device, &lines).unwrap().refused, 3);
    let count = |table: &str| -> i64 {
        ama.connection().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap()
    };
    assert_eq!((count("share_waiting"), count("waiting_line")), (2, 0));

    // As after an update: a line that waited is judged like any other, never just applied.
    let private = private_project(&ama, 0);
    let secret = ama.tasks(private.id.clone()).unwrap()[0].clone();
    let mut kept = line("task", "title", &project.id, "d");
    kept["entity_id"] = json!(secret.id);
    ama.connection()
        .execute(
            "INSERT INTO share_waiting (project_id, id, line) VALUES (?1, 'd', ?2)",
            params![project.id, kept.to_string()],
        )
        .unwrap();
    receive(&ama, &project.id, &device, &[]).unwrap();
    assert_eq!(ama.task(secret.id).unwrap().unwrap().title, secret.title);
    assert_eq!(count("share_waiting"), 2);
    // The connector's way in doesn't look at them.
    ama.apply_changes(&[]).unwrap();
    assert_eq!(count("share_waiting"), 2);
}

#[test]
fn a_comment_is_changed_only_by_whoever_wrote_it() {
    let (ama, ben, project) = pair();
    let first = ama.tasks(project.id.clone()).unwrap()[0].id.clone();
    let hers = ama.add_comment(first.clone(), "Hers".into()).unwrap();
    let his = ben.add_comment(first.clone(), "His".into()).unwrap();
    send(&ama, &ben, &project.id, 1000);
    let (written, _) = send(&ben, &ama, &project.id, 1000);
    let from = computer(&ben, &project.id);
    // Each as Ben's computer would send it, had someone changed his Mugen.
    let forged = |n: u32, id: &str, op: &str, field: &str, new: Value| {
        let clock = format!("{:013}-{n:04}-{from}", db::now_millis() + 1000);
        json!({"id": clock, "clock": clock, "at": 1, "device": from, "entity": "comment", "entity_id": id,
               "project_id": project.id, "op": op, "field": field, "new": new})
    };
    let mut row = written.iter().find(|line| line["entity"] == "comment").unwrap()["new"].clone();
    row["id"] = json!("new");
    let with = |field: &str, value: &str| {
        let mut row = row.clone();
        row[field] = json!(value);
        row
    };
    let other = ama.create_project("Private".into()).unwrap();
    let private = task(&ama, &other.id, CANARY).id;
    let refused = [
        forged(1, &hers.id, "set", "text", json!("Changed")),
        forged(2, &hers.id, "delete", "", Value::Null),
        forged(3, "new", "create", "", with("member_id", &hers.member_id)),
        forged(4, "new", "create", "", with("member_id", "")),
        forged(5, "new", "create", "", with("task_id", &private)),
        forged(6, "new", "create", "", with("task_id", "nothing")),
        forged(7, "new", "create", "", with("project_id", &other.id)),
        forged(8, "new", "create", "", with("text", " ")),
        forged(9, &his.id, "set", "member_id", json!(hers.member_id)),
        forged(10, &his.id, "set", "created_at", json!(1)),
    ];
    let count = refused.len() as u32;
    let summary = receive(&ama, &project.id, &from, &refused).unwrap();
    assert_eq!((summary.refused, summary.applied), (count, 0), "{summary:?}");
    // A delete of one that isn't here yet waits, so nobody can keep a comment from arriving.
    let summary = receive(&ama, &project.id, &from, &[forged(11, "later", "delete", "", Value::Null)]).unwrap();
    assert_eq!((summary.refused, summary.applied, summary.skipped), (0, 0, 1));
    // In any order: two written in the same millisecond go by their ids, which are random.
    let texts: BTreeSet<String> = ama.comments(first).unwrap().into_iter().map(|one| one.text).collect();
    assert_eq!(texts, ["Hers", "His"].map(String::from).into());
    // An agent's name is one short line.
    let odd = forged(12, "new", "create", "", with("actor", &format!("a\n{}", "b".repeat(500))));
    assert_eq!(receive(&ama, &project.id, &from, &[odd]).unwrap().applied, 1);
    let actor = crate::comments::row(&ama.connection(), "new").unwrap().actor;
    assert_eq!((actor.len(), actor.contains('\n')), (MAX_ACTOR, false));
}

#[test]
fn comments_from_before_a_task_moved_in_stay_home() {
    let (ama, ben, project) = pair();
    let other = ama.create_project("Private".into()).unwrap();
    let moving = task(&ama, &other.id, "Moving");
    ama.add_comment(moving.id.clone(), CANARY.into()).unwrap();
    move_task(&ama, &moving.id, &project.id);
    let said = ama.add_comment(moving.id.clone(), "Here now".into()).unwrap();
    let (lines, summary) = send(&ama, &ben, &project.id, 1000);
    assert_eq!(summary.refusals, []);
    assert!(!json!(lines).to_string().contains(CANARY));
    assert!(!json!(copy_of(&ama, &project.id)).to_string().contains(CANARY));
    assert_eq!(ama.comments(moving.id.clone()).unwrap().len(), 2);
    let here = ben.comments(moving.id.clone()).unwrap();
    assert_eq!((here.len(), here[0].text.as_str()), (1, "Here now"));
    // It leaves again: what is said there isn't for Ben, and he loses nothing that was said here.
    move_task(&ama, &moving.id, &other.id);
    ama.add_comment(moving.id.clone(), CANARY.into()).unwrap();
    ama.edit_comment(said.id, format!("{CANARY} too")).unwrap();
    let (lines, _) = send(&ama, &ben, &project.id, 1000);
    assert!(!json!(lines).to_string().contains(CANARY));
}

/// Fails when a kind or a field is added without deciding whether others may see it.
#[test]
fn every_kind_and_field_is_decided_on() {
    let mut kinds: Vec<&str> = KINDS.iter().map(|kind| kind.entity).chain(HOME_KINDS).collect();
    let mut known = apply::KINDS.to_vec();
    kinds.sort_unstable();
    known.sort_unstable();
    assert_eq!(kinds, known, "decide in share/scope.rs whether this kind of item travels");

    let store = store("Ama");
    let project = store.create_project("Launch".into()).unwrap();
    let mut item = task(&store, &project.id, "One");
    item.assignee_id = Some("someone".into());
    let id = String::new;
    let rows = [
        ("project", apply::to_map::<Project>(&project)),
        ("lane", apply::to_map::<Lane>(&lane(&store, &project.id, TaskStatus::Todo))),
        ("label", apply::to_map(&TaskLabel { id: id(), project_id: id(), name: id(), color: id(), sort_order: 0 })),
        (
            "cycle",
            apply::to_map(&Cycle {
                id: id(),
                project_id: id(),
                name: id(),
                start_date: id(),
                end_date: id(),
                sort_order: 0,
            }),
        ),
        (
            "module",
            apply::to_map(&Module {
                id: id(),
                project_id: id(),
                name: id(),
                description: id(),
                sort_order: 0,
                archived: false,
            }),
        ),
        ("member", apply::to_map::<Member>(&store.members(None).unwrap()[0])),
        ("task", apply::to_map::<TaskItem>(&item)),
        ("assignee", apply::row_map(&store.connection(), "assignee", &item.id).unwrap()),
        (
            "comment",
            apply::to_map(&crate::comments::CommentRow {
                id: id(),
                project_id: id(),
                task_id: id(),
                member_id: id(),
                actor: id(),
                text: id(),
                created_at: 0,
                edited_at: None,
            }),
        ),
        (
            "attachment",
            apply::to_map(&files::FileRow {
                id: id(),
                task_id: id(),
                filename: id(),
                storage_key: id(),
                size_bytes: 0,
                created_at: 0,
                file: id(),
                key: id(),
                hash: id(),
            }),
        ),
        (
            "link",
            apply::to_map(&ItemLink {
                id: id(),
                source_item: id(),
                kind: LinkKind::Blocks,
                target_item: None,
                target_ref: None,
                created_at: 0,
            }),
        ),
    ];
    assert_eq!(rows.len(), KINDS.len());
    for (entity, row) in rows {
        let kind = kind(entity).unwrap();
        for field in row.keys() {
            let lists = [kind.fixed, kind.open, kind.home];
            let times = lists.iter().filter(|list| list.contains(&field.as_str())).count();
            assert_eq!(times, 1, "decide in share/scope.rs whether {entity}.{field} travels");
        }
        for field in kind.fixed.iter().chain(kind.open) {
            assert!(row.contains_key(*field), "{entity} has no field {field}");
        }
    }
    // The kinds that stay home are still what they were when that was decided.
    let _: (Option<Pin>, Option<OutsideLink>) = (None, None);
}

#[test]
fn late_repeat_does_not_reopen_or_overwrite_an_edited_occurrence() {
    let (a, b, p) = pair();
    let mut first = task(&a, &p.id, "Repeat");
    first.repeat_rule = Some("daily".into());
    a.update_task(first.clone()).unwrap();
    send(&a, &b, &p.id, 1000);
    let occurrence =
        |s: &ProjectStore| s.tasks(p.id.clone()).unwrap().into_iter().find(|t| t.repeat_rule.is_some()).unwrap();
    a.set_task_status(first.id.clone(), TaskStatus::Done).unwrap();
    let mut second = occurrence(&a);
    second.notes = "changed before the late copy".into();
    a.update_task(second.clone()).unwrap();
    a.set_task_status(second.id.clone(), TaskStatus::Done).unwrap();
    b.set_task_status(first.id.clone(), TaskStatus::Done).unwrap();
    assert_eq!(occurrence(&b).id, second.id);
    assert_eq!(send(&b, &a, &p.id, 1000).1.refusals, []);
    assert_eq!(send(&a, &b, &p.id, 1000).1.refusals, []);
    for s in [&a, &b] {
        let saved = s.task(second.id.clone()).unwrap().unwrap();
        assert_eq!(saved.notes, second.notes);
        assert_eq!(saved.status, TaskStatus::Done);
        assert_eq!(saved.repeat_rule, None);
        assert_eq!(s.tasks(p.id.clone()).unwrap().len(), 4);
    }
    assert_eq!(occurrence(&a).id, occurrence(&b).id);
    assert_eq!(a.task(second.id.clone()).unwrap().unwrap().created_at, b.task(second.id).unwrap().unwrap().created_at);
    assert_eq!(board(&a, &p.id), board(&b, &p.id));
}
#[test]
fn different_offline_days_keep_one_open_occurrence() {
    let (a, b, p) = pair();
    let mut first = task(&a, &p.id, "Repeat");
    first.repeat_rule = Some("daily".into());
    a.update_task(first.clone()).unwrap();
    send(&a, &b, &p.id, 1000);
    let mut other = first.clone();
    other.due_date = Some("2099-01-01".into());
    b.update_task(other).unwrap();
    a.set_task_status(first.id.clone(), TaskStatus::Done).unwrap();
    b.set_task_status(first.id, TaskStatus::Done).unwrap();
    assert_eq!(send(&a, &b, &p.id, 1000).1.refusals, []);
    assert_eq!(send(&b, &a, &p.id, 1000).1.refusals, []);
    send(&a, &b, &p.id, 1000);
    for s in [&a, &b] {
        assert_eq!(s.tasks(p.id.clone()).unwrap().iter().filter(|t| t.repeat_rule.is_some()).count(), 1);
        assert_eq!(s.archived_tasks(p.id.clone()).unwrap().len(), 1);
    }
    assert_eq!(board(&a, &p.id), board(&b, &p.id));
}

#[test]
fn map_moves_travel_as_one_field_and_tidy_clears_them() {
    let (a, b, p) = pair();
    let t = a.tasks(p.id.clone()).unwrap().remove(0);
    let step = |s: &ProjectStore, op: &str| s.dependencies(p.id.clone(), op.into(), 0., 0., 900., 700.).unwrap();
    step(&a, "move-right");
    std::thread::sleep(std::time::Duration::from_millis(4));
    step(&b, "move-down");
    let wanted = b.task(t.id.clone()).unwrap().unwrap().map_position.unwrap();
    send(&b, &a, &p.id, 1000);
    send(&a, &b, &p.id, 1000);
    assert_eq!(a.task(t.id.clone()).unwrap().unwrap().map_position, Some(wanted));
    step(&a, "tidy");
    send(&a, &b, &p.id, 1000);
    assert_eq!(b.task(t.id).unwrap().unwrap().map_position, None);
}
