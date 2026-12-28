use std::sync::Arc;

use super::*;
use crate::model::Project;
use crate::people::Profile;
use crate::store::IN_MEMORY;

/// 2026-12-14, a Monday, at midnight.
const MONDAY: i64 = 20_801 * DAY;

fn board() -> (Arc<ProjectStore>, Project) {
    let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
    store.set_actor("");
    let project = store.create_project("Website".into()).unwrap();
    (store, project)
}

fn add(store: &ProjectStore, project: &Project, title: &str, due: &str) -> TaskItem {
    let lane = store.lanes(project.id.clone()).unwrap().into_iter().find(|one| one.status == TaskStatus::Todo);
    let task = store.create_task(lane.unwrap().id, title.into(), false).unwrap();
    plan(store, &task, due)
}

fn plan(store: &ProjectStore, task: &TaskItem, due: &str) -> TaskItem {
    let due_date = Some(due.to_string()).filter(|due| !due.is_empty());
    store.update_task_from(task.clone(), TaskItem { due_date, ..task.clone() }).unwrap()
}

fn turn_on(store: &ProjectStore, minute: u32, now: i64) {
    set_settings(&store.connection(), &ReminderSettings { is_on: true, minute }, now).unwrap();
}

/// Everything was set long before, unless a test says otherwise.
fn tell(store: &ProjectStore, now: i64) -> Vec<(String, String)> {
    tell_since(store, now, 0)
}

fn tell_since(store: &ProjectStore, now: i64, set: i64) -> Vec<(String, String)> {
    let all = to_tell(&store.connection(), now, |_| set).unwrap();
    all.into_iter().map(|one| (one.title, one.body)).collect()
}

fn said(title: &str, body: &str) -> (String, String) {
    (title.into(), body.into())
}

#[test]
fn days_and_dates_agree() {
    assert_eq!((day_of("2026-12-14"), date_of(20_801)), (Some(20_801), "2026-12-14".into()));
    for day in (0..60_000).step_by(17) {
        assert_eq!(day_of(&date_of(day)), Some(day));
    }
}

#[test]
fn a_morning_tells_what_is_due_and_late_once() {
    let (store, project) = board();
    add(&store, &project, "Late", "2026-12-10");
    add(&store, &project, "Today", "2026-12-14");
    add(&store, &project, "Later", "2026-12-15");
    let done = add(&store, &project, "Done", "2026-12-14");
    store.set_task_status(done.id, TaskStatus::Done).unwrap();
    let archived = add(&store, &project, "Archived", "2026-12-14");
    store.archive_task(archived.id).unwrap();

    assert_eq!(tell(&store, MONDAY + 600), [], "it is off until someone turns it on");
    turn_on(&store, 540, MONDAY);
    assert_eq!(tell(&store, MONDAY + 539), []);
    assert_eq!(tell(&store, MONDAY + 540), [said("1 due today, 1 late", "WEB-2 Today\nWEB-1 Late")]);
    assert_eq!(tell(&store, MONDAY + 541), []);
    // The next day, only what is still open.
    assert_eq!(tell(&store, MONDAY + DAY + 545), [said("1 due today, 2 late", "WEB-3 Later\nWEB-2 Today\nWEB-1 Late")]);
}

#[test]
fn a_day_with_nothing_says_nothing_even_when_something_comes_later() {
    let (store, project) = board();
    turn_on(&store, 540, MONDAY);
    assert_eq!(tell(&store, MONDAY + 540), []);
    add(&store, &project, "Quick", "2026-12-14");
    assert_eq!(tell(&store, MONDAY + 600), []);
}

#[test]
fn after_a_holiday_there_is_one_and_not_one_for_each_day() {
    let (store, project) = board();
    turn_on(&store, 540, MONDAY);
    add(&store, &project, "Letter", "2026-12-14");
    let back = MONDAY + 12 * DAY + 1200;
    assert_eq!(tell(&store, back), [said("WEB-1 Letter", "Late, it was due Dec 14, 2026")]);
    assert_eq!(tell(&store, back + 1), []);
}

#[test]
fn clocks_that_change_skip_nothing_and_repeat_nothing() {
    let (store, project) = board();
    add(&store, &project, "Trip", "2026-12-14");
    // 02:30 doesn't exist in the night the clock goes forward: told at 03:00.
    turn_on(&store, 150, MONDAY);
    assert_eq!(tell(&store, MONDAY + 119), []);
    assert_eq!(tell(&store, MONDAY + 180).len(), 1);
    // An hour back, and a flight west into yesterday.
    assert_eq!(tell(&store, MONDAY + 150), []);
    assert_eq!(tell(&store, MONDAY - 60), []);
    // A clock that was wrong by years doesn't keep it quiet for years.
    assert_eq!(tell(&store, MONDAY + 4000 * DAY + 600).len(), 1);
    assert_eq!(tell(&store, MONDAY + DAY + 600).len(), 1);
}

#[test]
fn a_new_time_starts_with_the_next_time_it_comes() {
    let (store, project) = board();
    add(&store, &project, "Trip", "2026-12-14");
    turn_on(&store, 540, MONDAY + 600);
    assert_eq!(tell(&store, MONDAY + 601), [], "nine had passed");
    turn_on(&store, 700, MONDAY + 602);
    assert_eq!(tell(&store, MONDAY + 700).len(), 1);
    // Saving the same again isn't a change.
    turn_on(&store, 700, MONDAY + 100);
    assert_eq!(tell(&store, MONDAY + 701), []);
    assert!(store.set_reminder_settings(ReminderSettings { is_on: true, minute: 1440 }).is_err());
}

fn remind(store: &ProjectStore, task: &TaskItem, days_before: u32, minute: u32) {
    store.set_task_reminder(TaskReminder { task_id: task.id.clone(), days_before, minute }).unwrap();
}

#[test]
fn a_task_can_have_a_time_of_its_own() {
    let (store, project) = board();
    let call = add(&store, &project, "Call", "2026-12-15");
    let pack = add(&store, &project, "Pack", "2026-12-15");
    remind(&store, &call, 0, 840);
    remind(&store, &pack, 1, 1080);
    assert_eq!(tell(&store, MONDAY + 1079), []);
    assert_eq!(tell(&store, MONDAY + 1080), [said("WEB-2 Pack", "Due tomorrow")]);
    assert_eq!(tell(&store, MONDAY + DAY + 840), [said("WEB-1 Call", "Due today")]);
    assert_eq!(tell(&store, MONDAY + DAY + 841), []);
    // It follows the due date.
    plan(&store, &call, "2026-12-17");
    assert_eq!(tell(&store, MONDAY + 3 * DAY + 840), [said("WEB-1 Call", "Due today")]);
}

#[test]
fn a_time_that_had_passed_when_it_was_set_is_not_told() {
    let (store, project) = board();
    let call = add(&store, &project, "Call", "2026-12-14");
    remind(&store, &call, 0, 540);
    assert_eq!(tell_since(&store, MONDAY + 601, MONDAY + 600), []);
    // Tomorrow, on a notification: the day before is already over at this time.
    remind(&store, &call, 1, 540);
    plan(&store, &call, "2026-12-15");
    assert_eq!(tell_since(&store, MONDAY + 602, MONDAY + 601), []);
    assert_eq!(tell(&store, MONDAY + 603), [], "nor later");
}

#[test]
fn a_time_of_its_own_is_quiet_once_it_is_of_no_use() {
    let (store, project) = board();
    let tasks: Vec<_> = ["Over", "Finished", "Undated"]
        .map(|title| add(&store, &project, title, "2026-12-14"))
        .into_iter()
        .inspect(|task| remind(&store, task, 0, 540))
        .collect();
    store.set_task_status(tasks[1].id.clone(), TaskStatus::Done).unwrap();
    plan(&store, &tasks[2], "");
    assert_eq!(tell(&store, MONDAY + DAY + 1), []);
    let refused = |days_before, minute| {
        store.set_task_reminder(TaskReminder { task_id: tasks[0].id.clone(), days_before, minute }).is_err()
    };
    assert!(refused(2, 540) && refused(0, 1440));
    let undated = TaskReminder { task_id: tasks[2].id.clone(), days_before: 0, minute: 1 };
    assert!(store.set_task_reminder(undated).is_err());
    store.remove_task_reminder(tasks[0].id.clone()).unwrap();
    assert_eq!(store.task_reminder(tasks[0].id.clone()).unwrap(), None);
}

#[test]
fn many_at_once_become_one_and_nothing_is_said_twice() {
    let (store, project) = board();
    let tasks: Vec<_> = (1..=5).map(|n| add(&store, &project, &format!("T{n}"), "2026-12-14")).collect();
    remind(&store, &tasks[0], 0, 540);
    turn_on(&store, 540, MONDAY);
    let all = tell(&store, MONDAY + 540);
    assert_eq!(all[0], said("WEB-1 T1", "Due today"));
    assert_eq!(all[1..], [said("4 due today", "WEB-2 T2\nWEB-3 T3\nWEB-4 T4\nand 1 more")]);
    for task in &tasks {
        remind(&store, task, 0, 700);
    }
    assert_eq!(tell(&store, MONDAY + 700), [said("5 due today", "WEB-1 T1\nWEB-2 T2\nWEB-3 T3\nand 2 more")]);
}

#[test]
fn in_a_shared_project_only_what_is_yours() {
    let person = |name: &str| {
        let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
        store.set_actor("");
        store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
        store
    };
    let (ama, ben) = (person("Ama"), person("Ben"));
    let project = ama.create_project("Website".into()).unwrap();
    let get = |to: &ProjectStore, from: &ProjectStore| {
        let lines = from.changes_for(0, 100_000, &to.device().unwrap(), "").unwrap();
        assert_eq!(to.apply_changes(&lines).unwrap().refusals, []);
    };
    add(&ama, &project, "Hers", "2026-12-14");
    let taken = add(&ama, &project, "Taken by Ben", "2026-12-14");
    get(&ben, &ama);
    add(&ben, &project, "His", "2026-12-14");
    let given = add(&ben, &project, "Given to Ama", "2026-12-14");
    ben.assign_to_me(taken.id).unwrap();
    let her = ben.members(Some(project.id.clone())).unwrap().into_iter().find(|one| one.name == "Ama").unwrap();
    ben.set_assignee(given.id, Some(her.id)).unwrap();
    get(&ama, &ben);

    turn_on(&ama, 540, MONDAY);
    assert_eq!(tell(&ama, MONDAY + 540)[0].0, "4 due today", "it isn't shared yet");
    ama.connection()
        .execute(
            "INSERT INTO share_circle (number, project_id, first, computer, keys) VALUES ('n', ?1, '', '', '')",
            [&project.id],
        )
        .unwrap();
    turn_on(&ama, 600, MONDAY);
    let mine = tell(&ama, MONDAY + 600);
    assert_eq!(mine, [said("2 due today", "WEB-1 Hers\nWEB-4 Given to Ama")]);
}

#[test]
fn it_stays_on_this_computer() {
    let (store, project) = board();
    let task = add(&store, &project, "Call", "2026-12-15");
    let before = store.changes_for(0, 1000, "", "").unwrap().len();
    remind(&store, &task, 1, 540);
    store.set_reminder_settings(ReminderSettings { is_on: true, minute: 480 }).unwrap();
    assert_eq!(store.changes_for(0, 1000, "", "").unwrap().len(), before);
    assert!(!store.export_json().unwrap().contains("remind"));
}

#[test]
fn asking_now_uses_this_computers_day() {
    let (store, project) = board();
    let today = local_now().div_euclid(DAY);
    let task = add(&store, &project, "Call", &date_of(today - 1));
    assert_eq!(store.reminders_to_tell().unwrap(), []);
    set_settings(&store.connection(), &ReminderSettings { is_on: true, minute: 0 }, MONDAY - DAY).unwrap();
    store.connection().execute("UPDATE reminder SET day = 0", []).unwrap();
    let told = store.reminders_to_tell().unwrap();
    assert_eq!((told.len(), &told[0].task_id, told[0].can_postpone), (1, &task.id, true));
    assert_eq!(store.reminders_to_tell().unwrap(), []);
    let moved = store.postpone_task(task.id).unwrap();
    assert_eq!(moved.due_date, Some(date_of(local_now().div_euclid(DAY) + 1)));
    // A notification from before it was moved, or finished, is still on the screen.
    let later = plan(&store, &moved, "2999-01-01");
    assert_eq!(store.postpone_task(later.id.clone()).unwrap().due_date, later.due_date);
    let done = store.set_task_status(plan(&store, &later, "2026-01-01").id, TaskStatus::Done).unwrap();
    assert_eq!(store.postpone_task(done.id).unwrap().due_date, done.due_date);
}
