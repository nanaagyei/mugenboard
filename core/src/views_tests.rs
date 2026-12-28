use std::sync::Arc;

use super::*;
use crate::model::{LinkKind, Project};
use crate::people::Profile;
use crate::store::IN_MEMORY;
use crate::transfer::ImportMode;

/// 2026-12-14.
const TODAY: i64 = 20_801;

fn board() -> (Arc<ProjectStore>, Project) {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_actor("");
    let project = store.create_project("Website".into()).unwrap();
    (store, project)
}

fn add(store: &ProjectStore, project: &Project, title: &str, change: impl FnOnce(&mut TaskItem)) -> TaskItem {
    let lane = store.lanes(project.id.clone()).unwrap().remove(1);
    let made = store.create_task(lane.id, title.into(), false).unwrap();
    let mut task = made.clone();
    change(&mut task);
    let labels = task.label_ids.clone();
    let task = store.update_task_from(made, task).unwrap();
    if labels.is_empty() { task } else { store.set_task_labels(task.id, labels).unwrap() }
}

fn titles(store: &ProjectStore, project: Option<&Project>, filter: &TaskFilter) -> Vec<String> {
    let found = passing(&store.connection(), project.map(|one| one.id.as_str()), filter, TODAY).unwrap();
    found.into_iter().map(|task| task.title).collect()
}

fn new_view(project: Option<&Project>, name: &str, filter: TaskFilter) -> SavedView {
    let project_id = project.map(|project| project.id.clone());
    SavedView { id: String::new(), project_id, name: name.into(), filter, is_list: false, is_partial: false }
}

fn urgent() -> TaskFilter {
    TaskFilter { priorities: vec![Priority::Urgent], ..Default::default() }
}

fn names(store: &ProjectStore, project: Option<&Project>) -> Vec<String> {
    let views = store.views(project.map(|project| project.id.clone())).unwrap();
    views.into_iter().map(|view| view.name).collect()
}

#[test]
fn everything_set_must_match_and_any_value_of_a_kind_is_enough() {
    let (store, project) = board();
    let label = |name: &str| store.create_label(project.id.clone(), name.into(), "red".into()).unwrap().id;
    let (red, blue) = (label("Red"), label("Blue"));
    let module = store.create_module(project.id.clone(), "Launch".into(), String::new()).unwrap().id;
    add(&store, &project, "red bug", |task| {
        (task.label_ids, task.kind, task.priority) = (vec![red.clone()], TaskKind::Bug, Priority::High);
    });
    add(&store, &project, "blue bug", |task| {
        (task.label_ids, task.kind, task.module_id) = (vec![blue.clone()], TaskKind::Bug, Some(module.clone()));
    });
    add(&store, &project, "plain", |_| {});
    let find = |filter: TaskFilter| titles(&store, Some(&project), &filter);

    assert_eq!(find(TaskFilter::default()), ["red bug", "blue bug", "plain"]);
    let both = vec![red, blue];
    assert_eq!(find(TaskFilter { label_ids: both.clone(), ..Default::default() }), ["red bug", "blue bug"]);
    let high = vec![Priority::High, Priority::Urgent];
    assert_eq!(find(TaskFilter { label_ids: both, priorities: high, ..Default::default() }), ["red bug"]);
    assert_eq!(find(TaskFilter { module_ids: vec![module], ..Default::default() }), ["blue bug"]);
    assert_eq!(find(TaskFilter { kinds: vec![TaskKind::Task], ..Default::default() }), ["plain"]);
    assert_eq!(find(TaskFilter { statuses: vec![TaskStatus::Todo], ..Default::default() }).len(), 3);
    assert!(find(TaskFilter { statuses: vec![TaskStatus::Doing], ..Default::default() }).is_empty());
}

#[test]
fn due_dates_count_from_today() {
    let (store, project) = board();
    for due in ["2026-12-13", "2026-12-14", "2026-12-20", "2026-12-21", "none"] {
        add(&store, &project, due, |task| task.due_date = Some(due.to_string()).filter(|due| due != "none"));
    }
    let done = add(&store, &project, "done late", |task| task.due_date = Some("2026-12-01".into()));
    let lane = store.lanes(project.id.clone()).unwrap().pop().unwrap();
    store.move_task(done.id, lane.id, 0).unwrap();
    let find =
        |due: &[DueWindow]| titles(&store, Some(&project), &TaskFilter { due: due.to_vec(), ..Default::default() });
    assert_eq!(find(&[DueWindow::Late]), ["2026-12-13"]);
    assert_eq!(find(&[DueWindow::Today]), ["2026-12-14"]);
    assert_eq!(find(&[DueWindow::Week]), ["2026-12-14", "2026-12-20"]);
    assert_eq!(find(&[DueWindow::NoDate]), ["none"]);
    assert_eq!(find(&[DueWindow::Late, DueWindow::Today]), ["2026-12-13", "2026-12-14"]);
}

#[test]
fn words_blocked_and_people() {
    let (store, project) = board();
    store.set_profile(Profile { name: "Ama".into(), ..Default::default() }).unwrap();
    let ben = store.add_member(project.id.clone(), "Ben".into()).unwrap();
    let mine = add(&store, &project, "Fix the HEADER", |task| task.notes = "Überlauf on phones".into());
    let bens = add(&store, &project, "Write texts", |_| {});
    add(&store, &project, "Nobody's", |_| {});
    store.assign_to_me(mine.id.clone()).unwrap();
    store.set_assignee(bens.id.clone(), Some(ben.id.clone())).unwrap();
    store.create_item_link(mine.id.clone(), LinkKind::Blocks, Some(bens.id), None).unwrap();
    let find = |filter: TaskFilter| titles(&store, None, &filter);
    let words = |words: &str| find(TaskFilter { words: words.into(), ..Default::default() });
    let people = |people: &[&str]| {
        find(TaskFilter { people: people.iter().map(|id| id.to_string()).collect(), ..Default::default() })
    };

    assert_eq!(words("header  ÜBERLAUF"), ["Fix the HEADER"]);
    assert_eq!(words(&format!("{}-{}", project.key.to_lowercase(), mine.number)), ["Fix the HEADER"]);
    assert!(words("header texts").is_empty());
    assert_eq!(words("  ").len(), 3);
    assert_eq!(people(&["me"]), ["Fix the HEADER"]);
    assert_eq!(people(&[&ben.id]), ["Write texts"]);
    assert_eq!(people(&["", "me"]), ["Fix the HEADER", "Nobody's"]);
    assert_eq!(find(TaskFilter { blocked: true, ..Default::default() }), ["Write texts"]);
}

#[test]
fn a_view_keeps_its_filter_and_leaves_finished_items_out() {
    let (store, project) = board();
    let open = add(&store, &project, "open", |task| task.priority = Priority::Urgent);
    let done = add(&store, &project, "done", |task| task.priority = Priority::Urgent);
    let archived = add(&store, &project, "archived", |task| task.priority = Priority::Urgent);
    store.archive_task(archived.id).unwrap();
    let lane = store.lanes(project.id.clone()).unwrap().pop().unwrap();
    store.move_task(done.id.clone(), lane.id, 0).unwrap();
    let saved = store.save_view(new_view(Some(&project), " Urgent ", urgent())).unwrap();
    assert_eq!((saved.name.as_str(), &saved.filter, saved.is_partial), ("Urgent", &urgent(), false));
    let shown =
        |id: &str| -> Vec<String> { store.view_tasks(id.into()).unwrap().into_iter().map(|task| task.id).collect() };
    assert_eq!(shown(&saved.id), std::slice::from_ref(&open.id));
    // The board asks for all of them, and hides old finished ones itself.
    assert_eq!(store.filter_tasks(Some(project.id.clone()), urgent()).unwrap(), [open.id, done.id.clone()]);

    let filter = TaskFilter { statuses: vec![TaskStatus::Done], ..urgent() };
    let changed = store.save_view(SavedView { name: "Shipped".into(), filter, is_list: true, ..saved }).unwrap();
    assert!(changed.is_list);
    assert_eq!(shown(&changed.id), [done.id]);
    store.delete_view(changed.id.clone()).unwrap();
    assert!(store.views(None).unwrap().is_empty() && store.view_tasks(changed.id).is_err());
}

#[test]
fn views_need_a_name_of_their_own_and_a_filter() {
    let (store, project) = board();
    let label = store.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap().id;
    store.save_view(new_view(Some(&project), "My bugs", urgent())).unwrap();
    let refused = |view: SavedView| store.save_view(view).unwrap_err().to_string();
    assert!(refused(new_view(Some(&project), "my-BUGS", urgent())).contains("already"));
    assert!(refused(new_view(Some(&project), " ", urgent())).contains("name"));
    assert!(refused(new_view(Some(&project), &"x".repeat(61), urgent())).contains("60"));
    let blank = TaskFilter { words: "  ".into(), ..Default::default() };
    assert!(refused(new_view(Some(&project), "All", blank)).contains("filter"));
    let of_label = TaskFilter { label_ids: vec![label], ..Default::default() };
    assert!(refused(new_view(None, "Bugs", of_label)).contains("one project"));
    let of_somebody = TaskFilter { people: vec!["someone".into()], ..Default::default() };
    assert!(refused(new_view(None, "Ben", of_somebody)).contains("one project"));
    let of_me = TaskFilter { people: vec!["me".into(), String::new()], ..Default::default() };
    store.save_view(new_view(None, "My bugs", of_me)).unwrap();
    // Asked for in a project, its own comes first.
    assert_eq!(named(&store, Some(&project.id), "my bugs").unwrap().project_id, Some(project.id));
    assert!(named(&store, None, "my bugs").unwrap_err().to_string().contains("Name the project"));
    assert!(named(&store, None, "other").unwrap_err().to_string().contains("My bugs"));
}

#[test]
fn a_view_says_when_part_of_it_is_gone() {
    let (store, project) = board();
    let label = store.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
    add(&store, &project, "other", |_| {});
    let filter = TaskFilter { label_ids: vec![label.id.clone()], ..Default::default() };
    let view = store.save_view(new_view(Some(&project), "Bugs", filter)).unwrap();
    store.delete_label(label.id).unwrap();
    let left = store.views(Some(project.id.clone())).unwrap().remove(0);
    assert!(left.is_partial);
    // Not everything at once, as if there were no filter.
    assert!(store.view_tasks(view.id.clone()).unwrap().is_empty());

    // Written by a newer version, with something this one doesn't know.
    let odd = r#"{"due":["someday"]}"#;
    store.connection().execute("UPDATE saved_view SET filter = ?1", [odd]).unwrap();
    assert!(store.views(None).unwrap()[0].is_partial);
}

#[test]
fn views_keep_their_order_and_a_restored_backup_keeps_them() {
    let (store, project) = board();
    let other = store.create_project("Shop".into()).unwrap();
    let [a, b, everywhere, _] =
        [("A", Some(&project)), ("B", Some(&project)), ("Everywhere", None), ("Shop", Some(&other))]
            .map(|(name, of)| store.save_view(new_view(of, name, urgent())).unwrap());
    assert_eq!(names(&store, Some(&project)), ["A", "B", "Everywhere"]);
    store.move_view(b.id, 0).unwrap();
    store.move_view(everywhere.id, 9).unwrap();
    assert_eq!(names(&store, Some(&project)), ["B", "A", "Everywhere"]);
    store.move_view(a.id, 9).unwrap();
    assert_eq!(names(&store, None), ["B", "A", "Shop", "Everywhere"]);

    let backup = store.export_json().unwrap();
    assert!(!backup.contains("Everywhere"), "views are personal");
    store.delete_project(project.id.clone()).unwrap();
    assert_eq!(names(&store, None), ["Shop", "Everywhere"]);
    store.import_json(backup, ImportMode::Replace).unwrap();
    assert_eq!(names(&store, Some(&project)), ["B", "A", "Everywhere"]);
    let feed = store.changes_for(0, 10_000, "", "").unwrap();
    assert!(!feed.iter().any(|line| line.to_string().contains("Everywhere")));
}
