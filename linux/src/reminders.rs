//! Reminders for due dates: the notifications, and where to say when they come. What is due, and that
//! each is told once, comes from the core.

use std::cell::Cell;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::TaskItem;
use openboard_core::reminders::{ReminderSettings, TaskReminder, parse_time, time_text};

use crate::{A, App, Tab, View, ui};

/// What a click on a notification or one of its buttons does, as application actions.
pub const ACTIONS: [&str; 3] = ["show-task", "finish-task", "postpone-task"];
const NINE: u32 = 9 * 60;

/// Shows what is due to be told now.
pub fn tell(app: &App) {
    let Some(application) = app.win.application() else { return };
    for reminder in app.store.reminders_to_tell().unwrap_or_default() {
        let note = gio::Notification::new(&reminder.title);
        // Some desktops read markup here.
        note.set_body(Some(&reminder.body.replace('<', "‹")));
        let id = reminder.task_id.to_variant();
        note.set_default_action_and_target_value("app.show-task", Some(&id));
        note.add_button_with_target_value("Open", "app.show-task", Some(&id));
        if !reminder.task_id.is_empty() {
            note.add_button_with_target_value("Done", "app.finish-task", Some(&id));
        }
        if reminder.can_postpone {
            note.add_button_with_target_value("Tomorrow", "app.postpone-task", Some(&id));
        }
        // One for each task, so a newer one takes the place of the last.
        application.send_notification(Some(&format!("due-{}", reminder.task_id)), &note);
    }
}

/// What the person chose on a notification, for an item by its id. Without one it's about several.
pub fn act(app: &A, action: &str, task_id: &str) {
    let task = app.store.task(task_id.into()).ok().flatten().filter(|task| task.archived_at.is_none());
    match (action, task) {
        ("finish-task", Some(task)) => {
            app.act(app.store.set_task_status(task.id, openboard_core::TaskStatus::Done));
        }
        ("postpone-task", Some(task)) => {
            app.act(app.store.postpone_task(task.id));
        }
        (_, task) => show(app, task),
    }
}

/// Opens an item on its board, or Home when it's gone or there are several.
fn show(app: &A, task: Option<TaskItem>) {
    {
        let mut s = app.st.borrow_mut();
        let task = task.filter(|task| s.projects.iter().any(|project| project.id == task.project_id));
        s.view = if task.is_some() { View::Items } else { View::Home };
        if let Some(task) = task {
            if s.pid != task.project_id {
                (s.pid, s.filter, s.activity_of) = (task.project_id, Default::default(), None);
            }
            s.selected = Some(task.id);
            s.tab = Tab::Details;
        }
    }
    app.save_settings();
    app.refresh();
}

/// A time as `HH:MM`, saved on Enter and on leaving the field. One that can't be read goes back.
fn time_field(minute: u32, save: impl Fn(u32) + 'static) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_text(&time_text(minute));
    entry.set_placeholder_text(Some("HH:MM"));
    entry.set_tooltip_text(Some("A time, like 08:30"));
    entry.update_property(&[gtk::accessible::Property::Label("Time")]);
    entry.set_width_chars(6);
    entry.set_max_width_chars(6);
    entry.set_valign(gtk::Align::Center);
    let saved = Cell::new(minute);
    let commit = Rc::new(move |entry: &gtk::Entry| {
        let new = parse_time(&entry.text()).unwrap_or(saved.get());
        entry.set_text(&time_text(new));
        if saved.replace(new) != new {
            save(new);
        }
    });
    let on_enter = commit.clone();
    entry.connect_activate(move |entry| on_enter(entry));
    let focus = gtk::EventControllerFocus::new();
    let field = entry.downgrade();
    focus.connect_leave(move |_| {
        if let Some(entry) = field.upgrade() {
            commit(&entry);
        }
    });
    entry.add_controller(focus);
    entry
}

/// When to be reminded of an item that has a due date.
pub fn choice(app: &A, task_id: &str, reminder: Option<&TaskReminder>) -> gtk::Box {
    let row = ui::hbox(6);
    let menu = gtk::DropDown::from_strings(&["Off", "On the day", "The day before"]);
    menu.set_selected(reminder.map_or(0, |reminder| reminder.days_before + 1));
    menu.set_valign(gtk::Align::Center);
    let minute = reminder.map_or(NINE, |reminder| reminder.minute);
    let (a, id) = (app.clone(), task_id.to_string());
    let set = move |days_before, minute| {
        a.act(a.store.set_task_reminder(TaskReminder { task_id: id.clone(), days_before, minute }));
    };
    if let Some(reminder) = reminder {
        let (set, days_before) = (set.clone(), reminder.days_before);
        row.append(&time_field(minute, move |minute| set(days_before, minute)));
    }
    let (a, id) = (app.clone(), task_id.to_string());
    menu.connect_selected_notify(move |menu| match menu.selected() {
        0 => {
            a.act(a.store.remove_task_reminder(id.clone()));
        }
        chosen => set(chosen - 1, minute),
    });
    row.append(&menu);
    row
}

/// The switch in Settings for the notification each morning, and its time.
pub fn morning(app: &A) -> gtk::Box {
    let settings = app.store.reminder_settings().unwrap_or(ReminderSettings { is_on: false, minute: NINE });
    let row = ui::hbox(8);
    let on = gtk::CheckButton::with_label("Remind me each morning of what is due");
    on.set_active(settings.is_on);
    on.set_tooltip_text(Some(
        "One notification with what is due today and late, while Mugen is open. None when nothing is.",
    ));
    let (a, check) = (app.clone(), on.downgrade());
    let time = time_field(settings.minute, move |minute| {
        let is_on = check.upgrade().is_some_and(|check| check.is_active());
        a.act(a.store.set_reminder_settings(ReminderSettings { is_on, minute }));
    });
    time.set_sensitive(settings.is_on);
    let (a, field) = (app.clone(), time.clone());
    on.connect_toggled(move |on| {
        field.set_sensitive(on.is_active());
        let minute = parse_time(&field.text()).unwrap_or(NINE);
        a.act(a.store.set_reminder_settings(ReminderSettings { is_on: on.is_active(), minute }));
    });
    row.append(&on);
    row.append(&time);
    row
}
