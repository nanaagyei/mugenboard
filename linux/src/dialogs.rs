//! Everything that opens over the window: prompts, the work item and project forms, Settings,
//! the Ctrl K bar, export, and import.

pub(crate) mod agents;
mod connector_settings;
pub(crate) mod github;
pub(crate) mod links;
pub(crate) mod people;
pub(crate) mod planning;
mod providers;
pub(crate) mod quick;
pub(crate) mod review;
pub(crate) mod share;

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use openboard_core::{ImportMode, NewProject, Project, TaskItem, TaskStatus, ThemeMode};

use crate::due::{DueField, Leaving};
use crate::ui::{self, Glyph, Item, Rgb};
use crate::{A, FilterUse, View, pickers};

/// The accent colors of Settings, as in the Mac app.
const ACCENTS: [&str; 10] =
    ["system", "indigo", "blue", "purple", "pink", "red", "orange", "green", "teal", "graphite"];

/// What a row of the Ctrl K bar does.
type Run = Rc<dyn Fn()>;
/// A command of the Ctrl K bar: title, shortcut, action.
type Command = (&'static str, &'static str, fn(&A));

/// A modal window on the page colors; Escape closes it.
pub(crate) fn modal(app: &A, title: &str, width: i32) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::builder()
        .transient_for(&app.win)
        .modal(true)
        .title(title)
        .default_width(width)
        .resizable(false)
        .build();
    window.add_css_class("ob-dialog-ob");
    let body = ui::vbox(10);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    window.set_child(Some(&body));
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape
            && let Some(window) = weak.upgrade()
        {
            window.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    (window, body)
}

pub(crate) fn field(title: &str, value: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = ui::hbox(10);
    let label = ui::lbl(title, "dim");
    label.set_width_chars(10);
    row.append(&label);
    value.set_hexpand(true);
    row.append(value);
    row
}

/// Cancel and the main button, right-aligned.
pub(crate) fn buttons(window: &gtk::Window, action: &str, f: impl Fn() + 'static) -> gtk::Box {
    let row = ui::hbox(8);
    row.set_margin_top(6);
    row.append(&ui::spacer());
    let weak = window.downgrade();
    row.append(&ui::text_button("Cancel", "pill", move || {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    }));
    row.append(&ui::text_button(action, "pill primary", f));
    row
}

pub fn confirm(app: &A, message: &str, detail: &str, action: &str, f: impl Fn() + 'static) {
    ask(&app.win, message, detail, action, f);
}

/// `confirm`, over another window than the main one.
fn ask(window: &impl IsA<gtk::Window>, message: &str, detail: &str, action: &str, f: impl Fn() + 'static) {
    let dialog = gtk::AlertDialog::builder()
        .message(message)
        .detail(detail)
        .buttons(["Cancel", action])
        .cancel_button(0)
        .default_button(0)
        .modal(true)
        .build();
    dialog.choose(Some(window), gio::Cancellable::NONE, move |choice| {
        if choice == Ok(1) {
            f();
        }
    });
}

/// Asks what happens to the open subtasks of an item before `go` finishes or archives it.
pub fn open_subtasks(app: &A, id: &str, count: usize, archives: bool, go: impl Fn(&A) -> bool + 'static) {
    let Some(task) = app.store.task(id.into()).ok().flatten() else { return };
    let (message, detail, all) = subtasks_question(&task.title, count, archives);
    let dialog = gtk::AlertDialog::builder()
        .message(message)
        .detail(detail)
        .buttons(["Cancel", "Leave Open", all])
        .cancel_button(0)
        .default_button(0)
        .modal(true)
        .build();
    let app = app.clone();
    dialog.choose(Some(&app.win.clone()), gio::Cancellable::NONE, move |choice| {
        match choice {
            Ok(1) => {
                go(&app);
            }
            Ok(2) if go(&app) => {
                app.act(app.store.close_subtasks(task.id.clone()));
            }
            Ok(2) => {}
            // A menu in the panel may show the lane that wasn't taken.
            _ => crate::panel::redraw(&app),
        }
    });
}

fn subtasks_question(title: &str, count: usize, archives: bool) -> (String, String, &'static str) {
    let verb = if archives { "Archive" } else { "Finish" };
    let detail = match count {
        1 => "It has 1 subtask that isn’t done.".to_string(),
        _ => format!("It has {count} subtasks that aren’t done."),
    };
    let all = match (archives, count) {
        (true, 1) => "Archive It Too",
        (true, _) => "Archive Them Too",
        (false, 1) => "Finish It Too",
        (false, _) => "Finish Them Too",
    };
    (format!("{verb} “{title}”?"), detail, all)
}

#[test]
fn the_question_about_open_subtasks_counts_them() {
    let (message, detail, all) = subtasks_question("Checkout", 1, false);
    assert_eq!(
        (message.as_str(), detail.as_str(), all),
        ("Finish “Checkout”?", "It has 1 subtask that isn’t done.", "Finish It Too")
    );
    let (message, detail, all) = subtasks_question("Checkout", 3, true);
    assert_eq!(
        (message.as_str(), detail.as_str(), all),
        ("Archive “Checkout”?", "It has 3 subtasks that aren’t done.", "Archive Them Too")
    );
}

/// Asks for one line of text; empty answers are dropped.
pub fn prompt(app: &A, title: &str, initial: &str, f: impl Fn(String) + 'static) {
    prompt_over(app, &app.win, title, "", initial, f);
}

/// `prompt`, over another window than the main one, with a line that says what it's for.
fn prompt_over(
    app: &A,
    parent: &impl IsA<gtk::Window>,
    title: &str,
    detail: &str,
    initial: &str,
    f: impl Fn(String) + 'static,
) {
    let (window, body) = modal(app, title, 360);
    window.set_transient_for(Some(parent));
    if !detail.is_empty() {
        body.append(&ui::wrapped(detail, "dim", 46));
    }
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    body.append(&entry);
    let (weak, field) = (window.downgrade(), entry.clone());
    let submit = Rc::new(move || {
        let text = field.text().trim().to_string();
        if let Some(window) = weak.upgrade() {
            window.close();
        }
        if !text.is_empty() {
            f(text);
        }
    });
    let on_enter = submit.clone();
    entry.connect_activate(move |_| on_enter());
    body.append(&buttons(&window, "OK", move || submit()));
    window.present();
}

/// Asks for a view's name and which projects it is for. `save` gets both, and its answer shows in the
/// window, which stays open when a name is refused.
pub fn name_view(app: &A, projects: &[&str], save: impl Fn(String, u32) -> Result<(), String> + 'static) {
    let (window, body) = modal(app, "Save view", 380);
    body.append(&ui::wrapped("Keeps the filter that is on, under Views in the sidebar.", "dim", 46));
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some("My bugs"));
    body.append(&name);
    let choice = gtk::DropDown::from_strings(projects);
    choice.set_tooltip_text(Some("Which projects the view shows"));
    if projects.len() > 1 {
        body.append(&choice);
    } else {
        let why = "For this project: its labels, modules, and people aren’t in the others.";
        body.append(&ui::wrapped(why, "dim small", 46));
    }
    let problem = ui::wrapped("", "warn", 46);
    problem.set_visible(false);
    body.append(&problem);
    let (weak, field) = (window.downgrade(), name.clone());
    let submit = Rc::new(move || match save(field.text().trim().to_string(), choice.selected()) {
        Ok(()) => {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        }
        Err(why) => {
            problem.set_text(&why);
            problem.set_visible(true);
        }
    });
    let on_enter = submit.clone();
    name.connect_activate(move |_| on_enter());
    body.append(&buttons(&window, "Save", move || submit()));
    window.present();
}

/// The New work item form. `lane` picks the lane; without one it is the first To Do lane.
pub fn new_task(app: &A, lane: Option<String>) {
    task_form(app, lane, None);
}

/// The same form on an existing item. Nothing is saved before Save, and only what was changed in
/// the form is, so an edit an agent makes meanwhile to another field stays.
pub fn edit_task(app: &A, id: &str) {
    // A panel field saves as it loses the focus: let it, so the form starts from what was typed.
    gtk::prelude::GtkWindowExt::set_focus(&app.win, None::<&gtk::Widget>);
    match app.store.task(id.to_string()) {
        Ok(Some(task)) => task_form(app, None, Some(task)),
        Ok(None) => app.refresh(),
        Err(error) => app.error(&error.to_string()),
    }
}

pub fn edit_selected(app: &A) {
    let selected = app.st.borrow().selected.clone();
    if let Some(id) = selected {
        edit_task(app, &id);
    }
}

/// `labels` with the ones checked and unchecked in a form that started from `base`.
fn edited_labels(now: &[String], base: &[String], chosen: &[String]) -> Vec<String> {
    let mut labels: Vec<String> = now.iter().filter(|id| chosen.contains(id) || !base.contains(id)).cloned().collect();
    labels.extend(chosen.iter().filter(|id| !base.contains(id) && !now.contains(id)).cloned());
    labels
}

fn task_form(app: &A, lane: Option<String>, editing: Option<TaskItem>) {
    let (lanes, modules, labels, people, seed_module, seed_labels, seed_person, (seed_kind, seed_priority)) = {
        let s = app.st.borrow();
        let (seed_module, seed_labels) = match &editing {
            Some(task) => (task.module_id.clone(), task.label_ids.clone()),
            None => s.filter.assign_context(&s.modules, &s.labels),
        };
        let project = editing.as_ref().map_or(&s.pid, |task| &task.project_id);
        let people: Vec<_> = crate::people::active(&s.people, project).cloned().collect();
        let seed_person = match &editing {
            Some(task) => task.assignee_id.clone(),
            None => s.filter.assignee(&people),
        };
        let start = editing.as_ref().map_or_else(|| s.filter.start_as(), |task| (task.kind, task.priority));
        (s.lanes.clone(), s.modules.clone(), s.labels.clone(), people, seed_module, seed_labels, seed_person, start)
    };
    if lanes.is_empty() {
        app.error("Create a project first.");
        return;
    }
    let heading = if editing.is_some() { "Edit work item" } else { "New work item" };
    let (window, body) = modal(app, heading, if editing.is_some() { 640 } else { 520 });
    let title = gtk::Entry::new();
    title.set_placeholder_text(Some("Title"));
    body.append(&title);
    let notes = gtk::TextView::new();
    let tools = crate::markdown::attach(app, &notes, editing.as_ref().map(|task| task.id.as_str()));
    tools.set_halign(gtk::Align::End);
    body.append(&tools);
    notes.set_wrap_mode(gtk::WrapMode::WordChar);
    notes.add_css_class("ob-notes");
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(if editing.is_some() { 220 } else { 110 })
        .max_content_height(360)
        .propagate_natural_height(true)
        .child(&notes)
        .build();
    body.append(&scroller);

    let lane = editing.as_ref().map(|task| task.lane_id.clone()).or(lane);
    let lane_at = lane
        .and_then(|id| lanes.iter().position(|l| l.id == id))
        .or_else(|| lanes.iter().position(|l| l.status == TaskStatus::Todo))
        .unwrap_or(0);
    let lane_names: Vec<&str> = lanes.iter().map(|l| l.name.as_str()).collect();
    let lane_menu = gtk::DropDown::from_strings(&lane_names);
    lane_menu.set_selected(lane_at as u32);
    body.append(&field("Status", &lane_menu));
    let kinds: Vec<&str> = ui::KINDS.iter().map(|k| ui::kind_title(*k)).collect();
    let kind_menu = gtk::DropDown::from_strings(&kinds);
    body.append(&field("Type", &kind_menu));
    let prios: Vec<&str> = ui::PRIOS.iter().map(|p| ui::prio_title(*p)).collect();
    let prio_menu = gtk::DropDown::from_strings(&prios);
    kind_menu.set_selected(ui::KINDS.iter().position(|k| *k == seed_kind).unwrap_or(0) as u32);
    prio_menu.set_selected(ui::PRIOS.iter().position(|p| *p == seed_priority).unwrap_or(ui::PRIOS.len() - 1) as u32);
    body.append(&field("Priority", &prio_menu));
    let mut person_names = vec!["Unassigned"];
    person_names.extend(people.iter().map(|m| m.name.as_str()));
    let person_menu = gtk::DropDown::from_strings(&person_names);
    let person_at =
        seed_person.as_ref().and_then(|id| people.iter().position(|m| &m.id == id)).map_or(0, |at| at as u32 + 1);
    person_menu.set_selected(person_at);
    if people.len() > 1 || seed_person.is_some() {
        body.append(&field("Assignee", &person_menu));
    }
    let mut module_names = vec!["None"];
    module_names.extend(modules.iter().map(|m| m.name.as_str()));
    let module_menu = gtk::DropDown::from_strings(&module_names);
    let module_at =
        seed_module.as_ref().and_then(|id| modules.iter().position(|m| &m.id == id)).map_or(0, |at| at as u32 + 1);
    module_menu.set_selected(module_at);
    body.append(&field("Module", &module_menu));
    let mut label_checks = Vec::new();
    if !labels.is_empty() {
        // Wraps: a project can have more labels than fit on one line.
        let label_row = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(6)
            .column_spacing(8)
            .build();
        for label in &labels {
            let check = gtk::CheckButton::with_label(&label.name);
            check.set_active(seed_labels.contains(&label.id));
            label_row.append(&check);
            label_checks.push((label.id.clone(), check));
        }
        body.append(&field("Labels", &label_row));
    }
    let due = DueField::new(editing.as_ref().and_then(|t| t.due_date.as_deref()), Leaving::Keep, |_| {});
    body.append(&field("Due date", &due.row));
    let (repeat, rule) = crate::due::repeat(editing.as_ref().and_then(|t| t.repeat_rule.clone()), |_| {});
    if editing.as_ref().is_none_or(|t| t.status != TaskStatus::Done) {
        body.append(&field("Repeat", &repeat));
    }
    if editing.is_none() {
        let open = lanes.iter().map(|l| l.status != TaskStatus::Done).collect::<Vec<_>>();
        let update =
            move |menu: &gtk::DropDown| repeat.set_sensitive(open.get(menu.selected() as usize) == Some(&true));
        update(&lane_menu);
        lane_menu.connect_selected_notify(update);
    }
    if let Some(task) = &editing {
        title.set_text(&task.title);
        notes.buffer().set_text(&task.notes);
    }

    let action = if editing.is_some() { "Save" } else { "Create" };
    let (a, weak, title_field) = (app.clone(), window.downgrade(), title.clone());
    let submit = Rc::new(move || {
        // Checked first, so a wrong date leaves no half-made item behind.
        let Ok(due_date) = due.value() else { return };
        let lane = &lanes[(lane_menu.selected() as usize).min(lanes.len() - 1)];
        let base = match &editing {
            Some(task) => task.clone(),
            None => match a.act(a.store.create_task(lane.id.clone(), title_field.text().to_string(), false)) {
                Some(created) => created,
                None => return,
            },
        };
        let buffer = notes.buffer();
        let edited = TaskItem {
            title: if editing.is_some() { title_field.text().trim().to_string() } else { base.title.clone() },
            notes: buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string(),
            kind: ui::KINDS[(kind_menu.selected() as usize).min(3)],
            priority: ui::PRIOS[(prio_menu.selected() as usize).min(4)],
            // Left alone, it stays, also when it's a module the menu can't list (an archived one).
            module_id: match module_menu.selected() {
                at if editing.is_some() && at == module_at => base.module_id.clone(),
                at => (at as usize).checked_sub(1).and_then(|i| modules.get(i)).map(|m| m.id.clone()),
            },
            due_date,
            repeat_rule: if editing.is_none() && lane.status == TaskStatus::Done {
                None
            } else {
                rule.borrow().clone()
            },
            ..base.clone()
        };
        let mut task = base.clone();
        if edited != base {
            match a.act(a.store.update_task_from(base.clone(), edited)) {
                Some(updated) => task = updated,
                // Refused (an empty title, say): the form stays open. A new item exists already.
                None if editing.is_some() => return,
                None => {}
            }
        }
        let chosen: Vec<String> =
            label_checks.iter().filter(|(_, check)| check.is_active()).map(|(id, _)| id.clone()).collect();
        let labels = edited_labels(&task.label_ids, &base.label_ids, &chosen);
        if labels != task.label_ids
            && let Some(labeled) = a.act(a.store.set_task_labels(task.id.clone(), labels))
        {
            task = labeled;
        }
        let person = (person_menu.selected() as usize).checked_sub(1).and_then(|i| people.get(i)).map(|m| m.id.clone());
        let to_me = people.iter().any(|m| m.is_me && Some(&m.id) == person.as_ref());
        if to_me && editing.is_some() && person != task.assignee_id {
            // Someone may have its issue on GitHub: this asks.
            people::to_me(&a, &task.id);
        } else if (editing.is_none() || person_menu.selected() != person_at)
            && person != task.assignee_id
            && let Some(assigned) = a.act(a.store.set_assignee(task.id.clone(), person))
        {
            task = assigned;
        }
        if lane.id != base.lane_id
            && let Some(moved) = a.act(a.store.move_task(task.id.clone(), lane.id.clone(), 0))
        {
            task = moved;
        }
        let keep_filter = {
            let s = a.st.borrow();
            !s.filter.is_active()
                || a.store
                    .filter_tasks(Some(task.project_id.clone()), s.filter.clone())
                    .is_ok_and(|ids| ids.contains(&task.id))
        };
        if keep_filter {
            a.select(Some(task.id));
        } else {
            a.open_task(&task);
        }
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    let on_enter = submit.clone();
    title.connect_activate(move |_| on_enter());
    body.append(&buttons(&window, action, move || submit()));
    window.present();
}

/// Links a project to a local Git working tree, for commit ids. An empty path unlinks it.
pub fn link_repository(app: &A, parent: Option<&gtk::Window>, project: &Project) {
    let current = match app.store.project_repository(project.id.clone()) {
        Ok(path) => path.unwrap_or_default(),
        Err(error) => return app.error(&error.to_string()),
    };
    let (window, body) = modal(app, "Git repository", 480);
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }
    let path = gtk::Entry::new();
    path.set_text(&current);
    path.set_placeholder_text(Some("/path/to/repository"));
    path.set_hexpand(true);
    let row = ui::hbox(8);
    row.append(&path);
    let (weak, entry) = (window.downgrade(), path.clone());
    row.append(&ui::text_button("Choose…", "pill", move || {
        let dialog = gtk::FileDialog::builder().title("Choose a repository").build();
        let entry = entry.clone();
        dialog.select_folder(weak.upgrade().as_ref(), gio::Cancellable::NONE, move |folder| {
            if let Some(folder) = folder.ok().and_then(|f| f.path()) {
                entry.set_text(&folder.to_string_lossy());
            }
        });
    }));
    body.append(&row);
    body.append(&ui::lbl("Kept on this computer only. Leave it empty to unlink.", "dim small"));
    let problem = ui::lbl("", "small problem");
    problem.set_ellipsize(gtk::pango::EllipsizeMode::None);
    problem.set_wrap(true);
    problem.set_max_width_chars(60);
    problem.set_visible(false);
    body.append(&problem);
    let (a, pid, weak, entry) = (app.clone(), project.id.clone(), window.downgrade(), path.clone());
    let save = Rc::new(move || {
        let text = entry.text().trim().to_string();
        match a.store.set_project_repository(pid.clone(), (!text.is_empty()).then_some(text)) {
            Ok(()) => {
                a.refresh();
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            }
            Err(error) => {
                problem.set_text(&error.to_string());
                problem.set_visible(true);
            }
        }
    });
    let on_enter = save.clone();
    path.connect_activate(move |_| on_enter());
    body.append(&buttons(&window, "Save", move || save()));
    window.present();
}

/// The icon picker for a stored project: every pick saves at once.
pub fn change_icon(app: &A, anchor: &impl IsA<gtk::Widget>, side: gtk::PositionType, project: &Project) {
    let (a, pid) = (app.clone(), project.id.clone());
    pickers::icon_picker(anchor, side, &project.icon, move |icon| {
        // The project as it is now: its name or theme may have changed while the picker was open.
        let stored = a.st.borrow().projects.iter().find(|p| p.id == pid).cloned();
        if let Some(stored) = stored {
            a.act(a.store.update_project(Project { icon: icon.to_string(), ..stored }));
        }
    });
}

/// The theme editor beside the sidebar: the window shows every change, and closing it saves.
pub fn edit_theme(app: &A, project: &Project) {
    let (a, b, pid) = (app.clone(), app.clone(), project.id.clone());
    let anchor = if app.sidebar.is_visible() { &app.sidebar } else { &app.page };
    pickers::theme_editor(
        anchor,
        gtk::PositionType::Right,
        project.clone(),
        move |draft| {
            a.preview.replace(Some(draft.clone()));
            a.restyle();
        },
        move |draft| {
            b.preview.take();
            let stored = b.st.borrow().projects.iter().find(|p| p.id == pid).cloned();
            match (draft, stored) {
                (Some(draft), Some(stored)) => {
                    b.act(b.store.update_project(Project {
                        theme_colors: draft.theme_colors.clone(),
                        theme_mode: draft.theme_mode,
                        theme_intensity: draft.theme_intensity,
                        theme_grain: draft.theme_grain,
                        ..stored
                    }));
                }
                _ => b.restyle(),
            }
        },
    );
}

/// The project form: name, key, icon, and theme. `None` makes a new project, which starts as the
/// Mac app's does: a folder icon, the next color in the rotation, and the theme at half strength.
pub fn edit_project(app: &A, project: Option<Project>) {
    let is_new = project.is_none();
    let (window, body) = modal(app, if is_new { "New project" } else { "Project settings" }, 440);
    let draft = Rc::new(RefCell::new(project.unwrap_or_else(|| Project {
        id: String::new(),
        name: String::new(),
        notes: String::new(),
        archived: false,
        sort_order: 0,
        created_at: 0,
        key: String::new(),
        icon: "folder".into(),
        color: ui::TOKENS[app.st.borrow().projects.len() % ui::TOKENS.len()].into(),
        theme_colors: Vec::new(),
        theme_mode: ThemeMode::Auto,
        theme_intensity: 50,
        theme_grain: 0,
    })));
    let name = gtk::Entry::new();
    name.set_text(&draft.borrow().name);
    let key = gtk::Entry::new();
    key.set_text(&draft.borrow().key);
    key.set_placeholder_text(Some("From the name, like WEB"));
    key.set_max_length(5);
    body.append(&field("Name", &name));
    body.append(&field("Key", &key));

    // Icon and theme open the same pickers as the page; here they change the draft until Save.
    let looks = ui::hbox(8);
    let icon = gtk::Button::new();
    icon.set_child(Some(&ui::project_icon(&draft.borrow().icon, 24)));
    icon.add_css_class("ob-pill");
    icon.set_tooltip_text(Some("Change Icon…"));
    let d = draft.clone();
    icon.connect_clicked(move |button| {
        let (d, shown) = (d.clone(), button.clone());
        let current = d.borrow().icon.clone();
        pickers::icon_picker(button, gtk::PositionType::Bottom, &current, move |picked| {
            d.borrow_mut().icon = picked.to_string();
            shown.set_child(Some(&ui::project_icon(picked, 24)));
        });
    });
    looks.append(&icon);
    let theme = gtk::Button::with_label("Edit Theme…");
    theme.add_css_class("ob-pill");
    let (a, d) = (app.clone(), draft.clone());
    theme.connect_clicked(move |button| {
        let (a, d) = (a.clone(), d.clone());
        let current = d.borrow().clone();
        pickers::theme_editor(
            button,
            gtk::PositionType::Right,
            current,
            move |edited| {
                {
                    let mut d = d.borrow_mut();
                    d.theme_colors = edited.theme_colors.clone();
                    (d.theme_mode, d.theme_intensity, d.theme_grain) =
                        (edited.theme_mode, edited.theme_intensity, edited.theme_grain);
                }
                a.preview.replace(Some(d.borrow().clone()));
                a.restyle();
            },
            |_| {},
        );
    });
    looks.append(&theme);
    looks.append(&ui::spacer());
    body.append(&field("Look", &looks));

    if !is_new {
        body.append(&field("People", &people::project_row(app, &window, &draft.borrow())));
        repositories(app, &window, &body, &draft.borrow());
    }

    // The window shows the draft's theme while the form is open, saved or not.
    let a = app.clone();
    window.connect_close_request(move |_| {
        a.preview.take();
        a.restyle();
        glib::Propagation::Proceed
    });

    let (a, weak, name_field) = (app.clone(), window.downgrade(), name.clone());
    let save = Rc::new(move || {
        let draft =
            Project { name: name_field.text().to_string(), key: key.text().to_string(), ..draft.borrow().clone() };
        let saved = if is_new {
            a.store.create_project_from(NewProject {
                name: draft.name,
                key: draft.key,
                icon: draft.icon,
                color: draft.color,
                theme_colors: draft.theme_colors,
                theme_mode: draft.theme_mode,
                theme_intensity: draft.theme_intensity,
                theme_grain: draft.theme_grain,
            })
        } else {
            a.store.update_project(draft)
        };
        if let Some(saved) = a.act(saved) {
            a.open_project(&saved.id);
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        }
    });
    let on_enter = save.clone();
    name.connect_activate(move |_| on_enter());
    body.append(&buttons(&window, if is_new { "Create" } else { "Save" }, move || save()));
    window.present();
}

/// The project's folder on this computer, its repository on GitHub, and its agent. All save at once,
/// the first two in windows of their own; those rows read them again when the settings come back to the front.
fn repositories(app: &A, window: &gtk::Window, body: &gtk::Box, project: &Project) {
    let (folder, github) = (ui::lbl("", ""), ui::lbl("", ""));
    for (title, value, action) in [("Folder", &folder, "Choose…"), ("GitHub", &github, "Set Up…")] {
        value.set_hexpand(true);
        let row = ui::hbox(8);
        row.append(value);
        let (a, p, weak) = (app.clone(), project.clone(), window.downgrade());
        row.append(&ui::text_button(action, "pill", move || {
            let parent = weak.upgrade();
            if title == "Folder" {
                link_repository(&a, parent.as_ref(), &p);
            } else {
                github::repository(&a, parent.as_ref(), &p);
            }
        }));
        body.append(&field(title, &row));
    }
    let agent = ui::hbox(8);
    let choice = agents::project_choice(app, project);
    choice.set_hexpand(true);
    agent.append(&choice);
    let (a, p, weak) = (app.clone(), project.clone(), window.downgrade());
    agent.append(&ui::button(
        &ui::lbl("Brief…", ""),
        "pill",
        "Lines of your own for every agent’s brief",
        move || {
            if let Some(parent) = weak.upgrade() {
                agents::project_lines(&a, &parent, &p);
            }
        },
    ));
    let (a, p, weak) = (app.clone(), project.clone(), window.downgrade());
    agent.append(&ui::button(&ui::lbl("Checks…", ""), "pill", "Commands that check an agent’s work", move || {
        if let Some(parent) = weak.upgrade() {
            agents::project_checks(&a, &parent, &p);
        }
    }));
    body.append(&field("Agent", &agent));
    let (a, pid) = (app.clone(), project.id.clone());
    let read = move || {
        let path = a.store.project_repository(pid.clone()).ok().flatten();
        folder.set_text(path.as_deref().unwrap_or("None"));
        folder.set_tooltip_text(path.as_deref());
        let name = a.store.github_repository(&pid).ok().flatten();
        github.set_text(name.as_deref().unwrap_or("Not linked"));
    };
    read();
    window.connect_is_active_notify(move |_| read());
}

/// The one project menu, for the page header and a right-click on a project in the bottom bar.
pub fn project_items(app: &A, project: &Project) -> Vec<Item> {
    let mut items = Vec::new();
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Change Icon…", move || {
        let anchor = if a.sidebar.is_visible() { &a.sidebar } else { &a.page };
        change_icon(&a, anchor, gtk::PositionType::Right, &p);
    }));
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Edit Theme…", move || edit_theme(&a, &p)));
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Project Settings…", move || edit_project(&a, Some(p.clone()))));
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Git repository…", move || link_repository(&a, None, &p)));
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("GitHub…", move || github::repository(&a, None, &p)));
    let is_shared = crate::sharing::of(&app.st.borrow(), &project.id).is_some();
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("People…", move || people::manage(&a, None, &p)));
    let (a, p) = (app.clone(), project.clone());
    if is_shared {
        items.push(ui::item("Leave project…", move || share::leave(&a, None, &p)));
    } else {
        items.push(ui::item("Share project…", move || share::share(&a, None, &p)));
    }
    let (at, count) = {
        let s = app.st.borrow();
        (s.projects.iter().position(|p| p.id == project.id).unwrap_or(0), s.projects.len())
    };
    for (title, to) in [("Move left", at.wrapping_sub(1)), ("Move right", at + 1)] {
        if to < count {
            let (a, pid) = (app.clone(), project.id.clone());
            items.push(ui::item(title, move || {
                a.act(a.store.move_project(pid.clone(), to as u32));
            }));
        }
    }
    let (a, pid) = (app.clone(), project.id.clone());
    items.push(ui::item("Archived work items", move || {
        a.open_project(&pid);
        a.go(View::Archived);
    }));
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Export project…", move || export(&a, Some(p.clone()))));
    let (a, pid) = (app.clone(), project.id.clone());
    items.push(ui::item("Archive project", move || {
        a.act(a.store.set_project_archived(pid.clone(), true));
    }));
    // A shared one is left, so that the others hear of it.
    if is_shared {
        return items;
    }
    let (a, p) = (app.clone(), project.clone());
    items.push(ui::item("Delete project…", move || {
        let (b, pid) = (a.clone(), p.id.clone());
        confirm(
            &a,
            &format!("Delete “{}”?", p.name),
            "The project and all of its work items are deleted. This can't be undone.",
            "Delete",
            move || {
                b.act(b.store.delete_project(pid.clone()));
            },
        );
    }));
    items
}

fn connectors(app: &A, parent: &gtk::Window) {
    use openboard_core::connector::app::ConnectorHub;

    let (window, body) = modal(app, "Connectors", 460);
    window.set_transient_for(Some(parent));
    let hub = ConnectorHub::new(app.store.clone(), app.store_path.clone());
    let rows = ui::vbox(12);
    match hub.list() {
        Err(error) => rows.append(&ui::wrapped(&error.to_string(), "dim", 48)),
        Ok(list) if list.is_empty() => {
            rows.append(&ui::wrapped("No connectors installed. Add one with mugen connector add FOLDER.", "dim", 48))
        }
        Ok(list) => {
            for item in list {
                let row = ui::hbox(8);
                let details = ui::vbox(3);
                details.set_hexpand(true);
                let state = if item.enabled { "Enabled" } else { "Disabled" };
                details.append(&ui::lbl(&format!("{} · {state}", item.name), "strong"));
                let message =
                    if item.missing.is_empty() { item.attention } else { format!("Needs {}", item.missing.join(", ")) };
                let status = ui::wrapped(&message, "dim small", 32);
                status.set_visible(!message.is_empty());
                details.append(&status);
                row.append(&details);
                let run = gtk::Button::with_label("Run now");
                run.set_sensitive(item.enabled && item.missing.is_empty() && item.mode != "always");
                run.set_valign(gtk::Align::Center);
                let store = app.store_path.clone();
                run.connect_clicked(move |button| {
                    status.set_visible(true);
                    let Ok(exe) = std::env::current_exe() else {
                        status.set_text("Cannot locate Mugen.");
                        return;
                    };
                    // Use the same CLI and store as the desktop app, without starting a scheduler.
                    let process = gio::Subprocess::newv(
                        &[
                            exe.as_os_str(),
                            "--store".as_ref(),
                            store.as_ref(),
                            "connector".as_ref(),
                            "run".as_ref(),
                            item.id.as_ref(),
                        ],
                        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
                    );
                    let process = match process {
                        Ok(process) => process,
                        Err(error) => {
                            status.set_text(&error.to_string());
                            return;
                        }
                    };
                    status.set_text("Running…");
                    button.set_sensitive(false);
                    let (status, button) = (status.clone(), button.clone());
                    glib::spawn_future_local(async move {
                        let ok = process.wait_check_future().await.is_ok();
                        status.set_text(if ok { "Completed" } else { "Run failed. Check the connector log." });
                        button.set_sensitive(true);
                    });
                });
                row.append(&run);
                rows.append(&row);
            }
        }
    }
    body.append(
        &gtk::ScrolledWindow::builder()
            .child(&rows)
            .propagate_natural_height(true)
            .max_content_height(360)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
    );
    window.present();
}

pub fn shortcut(app: &A, on: bool) {
    app.portal.take();
    if !on {
        app.shortcut_status.set_text("");
        return;
    }
    app.shortcut_status.set_text("Asking the desktop…");
    let label = app.shortcut_status.clone();
    let (weak, turned_down) = (Rc::downgrade(app), Rc::downgrade(app));
    app.portal.replace(Some(crate::shortcuts::Portal::start(
        move |s| label.set_text(&s),
        move |token| {
            if let Some(app) = weak.upgrade() {
                quick::global(&app, token)
            }
        },
        move |why| {
            let Some(app) = turned_down.upgrade() else { return };
            app.st.borrow_mut().shortcut = false;
            app.save_settings();
            if let Some(switch) = app.shortcut_switch.upgrade() {
                switch.set_active(false);
            }
            app.portal.take();
            app.shortcut_status.set_text(why);
        },
    )));
}

pub fn settings(app: &A) {
    let (window, body) = modal(app, "Settings", 440);
    let (appearance, accent) = {
        let s = app.st.borrow();
        (s.appearance, s.accent.clone())
    };
    body.append(&field("You", &people::me_row(app, &window)));
    let look = gtk::DropDown::from_strings(&["System", "Light", "Dark"]);
    look.set_selected(appearance.min(2) as u32);
    let a = app.clone();
    look.connect_selected_notify(move |look| {
        a.st.borrow_mut().appearance = look.selected() as u8;
        a.save_settings();
        a.refresh();
    });
    body.append(&field("Appearance", &look));
    let row = ui::vbox(4);
    let toggle = gtk::Switch::builder().halign(gtk::Align::Start).active(app.st.borrow().shortcut).build();
    row.append(&toggle);
    row.append(&ui::wrapped("From any app while Mugen is open.", "dim small", 42));
    let status = ui::wrapped("", "dim small", 42);
    app.shortcut_status.bind_property("label", &status, "label").sync_create().build();
    app.shortcut_status
        .bind_property("label", &status, "visible")
        .transform_to(|_, text: &str| Some(!text.is_empty()))
        .sync_create()
        .build();
    row.append(&status);
    let a = app.clone();
    toggle.connect_active_notify(move |t| {
        let on = t.is_active();
        a.st.borrow_mut().shortcut = on;
        a.save_settings();
        shortcut(&a, on)
    });
    app.shortcut_switch.set(Some(&toggle));
    body.append(&field("Quick Add", &row));

    // The Mac app's accent choices as dots; the first follows the desktop's accent color.
    let accents = ui::hbox(2);
    let dots: Rc<RefCell<Vec<(&str, gtk::Button)>>> = Rc::default();
    for choice in ACCENTS {
        let color = if choice == "system" { app.system_accent() } else { Rgb::token(choice) };
        let tip = if choice == "system" { "Use the desktop's accent color" } else { choice };
        let (a, all) = (app.clone(), dots.clone());
        let dot = ui::button(&ui::glyph(Glyph::Dot(color), 22), "bare accent", tip, move || {
            a.st.borrow_mut().accent = choice.into();
            a.save_settings();
            a.refresh();
            for (name, dot) in all.borrow().iter() {
                if *name == choice { dot.add_css_class("ob-on") } else { dot.remove_css_class("ob-on") }
            }
        });
        if choice == accent {
            dot.add_css_class("ob-on");
        }
        accents.append(&dot);
        dots.borrow_mut().push((choice, dot));
    }
    body.append(&field("Accent", &accents));

    // The app icons the binary carries: choosing one writes it where launchers look.
    let names: Vec<&str> = crate::assets::ICONS.iter().map(|(name, _)| *name).collect();
    let current = app.st.borrow().icon.clone();
    let wanted = if current.is_empty() { crate::assets::DEFAULT_ICON } else { &current };
    let choice = gtk::DropDown::from_strings(&names);
    choice.set_selected(names.iter().position(|name| *name == wanted).unwrap_or(0) as u32);
    choice.set_tooltip_text(Some("Launchers may show the new icon only after you log in again."));
    let a = app.clone();
    choice.connect_selected_notify(move |choice| {
        let Some(name) = names.get(choice.selected() as usize) else { return };
        match crate::assets::set_icon(name) {
            Ok(()) => {
                a.st.borrow_mut().icon = name.to_string();
                a.save_settings();
                a.refresh();
            }
            Err(error) => a.error(&format!("Couldn't write {}: {error}", crate::assets::icon_path().display())),
        }
    });
    body.append(&field("App icon", &choice));

    let data = ui::hbox(8);
    let a = app.clone();
    data.append(&ui::text_button("Export everything…", "pill", move || export(&a, None)));
    let a = app.clone();
    data.append(&ui::text_button("Import…", "pill", move || import(&a)));
    body.append(&field("Data", &data));
    body.append(&field("GitHub", &github::account(app, &window)));
    let (a, parent) = (app.clone(), window.downgrade());
    body.append(&field(
        "Agents",
        &ui::text_button("Manage…", "pill", move || {
            if let Some(parent) = parent.upgrade() {
                agents::agents(&a, &parent);
            }
        }),
    ));
    let (a, parent) = (app.clone(), window.downgrade());
    body.append(&field(
        "Connectors",
        &ui::text_button("Manage…", "pill", move || {
            if let Some(parent) = parent.upgrade() {
                connectors(&a, &parent);
            }
        }),
    ));
    let folders = ui::hbox(8);
    for (label, folder) in [("Data folder", app.data_folder().to_owned()), ("Backups folder", app.backups())] {
        let parent = window.downgrade();
        folders.append(&ui::text_button(label, "pill", move || {
            let Some(parent) = parent.upgrade() else { return };
            if !folder.is_dir() {
                gtk::AlertDialog::builder()
                    .message("Folder unavailable")
                    .detail(folder.display().to_string())
                    .build()
                    .show(Some(&parent));
                return;
            }
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&folder)));
            glib::spawn_future_local(async move {
                if let Err(error) = launcher.launch_future(Some(&parent)).await {
                    gtk::AlertDialog::builder()
                        .message("Couldn’t open folder")
                        .detail(error.to_string())
                        .build()
                        .show(Some(&parent));
                }
            });
        }));
    }
    body.append(&field("Updates", &crate::updates::settings(app, &window)));
    body.append(&field("Command", &crate::updates::command()));
    let tell = gtk::CheckButton::with_label("Notify me about my Inbox");
    tell.set_active(app.st.borrow().notify);
    tell.set_tooltip_text(Some(
        "In shared projects: when someone mentions you, comments on your items or after you, or assigns one to you",
    ));
    let a = app.clone();
    tell.connect_toggled(move |tell| {
        a.st.borrow_mut().notify = tell.is_active();
        a.save_settings();
    });
    body.append(&tell);
    body.append(&crate::reminders::morning(app));
    let images = gtk::CheckButton::with_label("Show images from the web in notes");
    images.set_active(app.store.web_images_allowed().unwrap_or(false));
    images.set_tooltip_text(Some(
        "Mugen loads them from the sites they are on, which can see your internet address, and keeps them on this \
         computer. GitHub is sent your sign-in only for images it refuses without it.",
    ));
    let a = app.clone();
    images.connect_toggled(move |images| {
        a.act(a.store.allow_web_images(images.is_active()));
    });
    body.append(&images);
    body.append(&field("Open", &folders));
    let path = ui::wrapped(&app.store_path, "dim small", 48);
    path.set_selectable(true);
    body.append(&path);
    body.append(&ui::lbl("A JSON backup is written to Backups beside it once a day.", "dim small"));
    let files = gtk::CheckButton::with_label("Include attachments in backups");
    files.set_active(app.st.borrow().back_up_files);
    files.set_tooltip_text(Some(
        "Also copies your attached files to the Backups folder, so importing a backup brings back files you deleted. \
         The copy of a deleted file is kept until the last backup that includes it is removed.",
    ));
    let a = app.clone();
    files.connect_toggled(move |files| {
        a.st.borrow_mut().back_up_files = files.is_active();
        a.save_settings();
    });
    body.append(&files);

    let archived: Vec<Project> =
        app.store.projects(true).unwrap_or_default().into_iter().filter(|p| p.archived).collect();
    if !archived.is_empty() {
        body.append(&ui::lbl("Archived projects", "strong"));
    }
    for project in archived {
        let row = ui::hbox(8);
        let name = ui::lbl(&project.name, "");
        name.set_hexpand(true);
        row.append(&name);
        let (a, target) = (app.clone(), row.clone());
        row.append(&ui::text_button("Restore", "pill", move || {
            if a.act(a.store.set_project_archived(project.id.clone(), false)).is_some() {
                target.set_visible(false);
            }
        }));
        body.append(&row);
    }
    window.present();
}

pub fn export(app: &A, project: Option<Project>) {
    let name = project.as_ref().map(|p| format!("Mugen {}.json", p.key)).unwrap_or("Mugen.json".into());
    let dialog = gtk::FileDialog::builder().title("Export").initial_name(name).build();
    let a = app.clone();
    dialog.save(Some(&app.win), gio::Cancellable::NONE, move |file| {
        let Some(path) = file.ok().and_then(|f| f.path()) else { return };
        let json = match &project {
            Some(p) => a.store.export_project_json(p.id.clone()),
            None => a.store.export_json(),
        };
        match json {
            Ok(json) => {
                if let Err(error) = std::fs::write(&path, json) {
                    a.error(&format!("Couldn't write {}: {error}", path.display()));
                }
            }
            Err(error) => a.error(&error.to_string()),
        }
    });
}

pub fn import(app: &A) {
    let dialog = gtk::FileDialog::builder().title("Import").build();
    let a = app.clone();
    dialog.open(Some(&app.win), gio::Cancellable::NONE, move |file| {
        let Some(path) = file.ok().and_then(|f| f.path()) else { return };
        let json = match std::fs::read_to_string(&path) {
            Ok(json) => json,
            Err(error) => return a.error(&format!("Couldn't read {}: {error}", path.display())),
        };
        let ask = gtk::AlertDialog::builder()
            .message("Import this file?")
            .detail(
                "Merge adds its items and overwrites items with the same id. Replace deletes everything here first.",
            )
            .buttons(["Cancel", "Merge", "Replace everything"])
            .cancel_button(0)
            .default_button(1)
            .modal(true)
            .build();
        let b = a.clone();
        ask.choose(Some(&a.win), gio::Cancellable::NONE, move |choice| {
            let mode = match choice {
                Ok(1) => ImportMode::Merge,
                Ok(2) => ImportMode::Replace,
                _ => return,
            };
            // Replace can't be undone from the app: keep what was here first, or don't replace.
            if mode == ImportMode::Replace && !b.write_backup("before import") {
                return b.error("Couldn't write a backup first, so nothing was replaced.");
            }
            if let Some(summary) = b.act(b.store.import_json(json.clone(), mode)) {
                let mut done = format!("Imported {} projects and {} work items.", summary.projects, summary.tasks);
                match b.store.restore_attachments(path.to_string_lossy().into_owned()) {
                    Ok(files) if files.missing > 0 => {
                        done += &format!(" Attached files that couldn't be found: {}.", files.missing);
                    }
                    Ok(_) => {}
                    Err(error) => done += &format!(" Some attached files couldn't be brought back: {error}"),
                }
                b.refresh();
                b.error(&done);
            }
        });
    });
}

/// The Ctrl K bar: searches every project, and runs commands.
pub fn palette(app: &A) {
    let window = gtk::Window::builder().transient_for(&app.win).modal(true).decorated(false).default_width(560).build();
    window.add_css_class("ob-dialog-ob");
    let body = ui::vbox(6);
    body.set_margin_top(10);
    body.set_margin_bottom(10);
    body.set_margin_start(10);
    body.set_margin_end(10);
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Search work items, projects, and commands"));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Browse);
    body.append(&entry);
    body.append(&list);
    window.set_child(Some(&body));

    let actions: Rc<RefCell<Vec<Run>>> = Rc::default();
    let fill = {
        let (a, list, actions) = (app.clone(), list.clone(), actions.clone());
        move |query: &str| {
            list.remove_all();
            let mut rows: Vec<(gtk::Widget, String, String, Run)> = Vec::new();
            let query = query.trim();
            if !query.is_empty() {
                let found = a.store.search(query.to_string(), 12).unwrap_or_default();
                let projects = a.st.borrow().projects.clone();
                for project in found.projects {
                    let (b, pid) = (a.clone(), project.id.clone());
                    rows.push((
                        ui::project_tile(&project, 16).upcast(),
                        project.name.clone(),
                        "Project".into(),
                        Rc::new(move || b.open_project(&pid)),
                    ));
                }
                for task in found.tasks {
                    let key = projects.iter().find(|p| p.id == task.project_id).map(|p| p.key.as_str()).unwrap_or("");
                    let b = a.clone();
                    rows.push((
                        ui::glyph(Glyph::Kind(task.kind), 16).upcast(),
                        task.title.clone(),
                        format!("{key}-{}", task.number),
                        Rc::new(move || b.open_task(&task)),
                    ));
                }
                for module in found.modules {
                    let b = a.clone();
                    rows.push((
                        ui::icon("cube").upcast(),
                        module.name.clone(),
                        "Module".into(),
                        Rc::new(move || {
                            b.open_project(&module.project_id);
                            b.show_items(crate::Filter::module(&module.id));
                        }),
                    ));
                }
            }
            for view in a.store.views(None).unwrap_or_default() {
                if !query.is_empty() && view.name.to_lowercase().contains(&query.to_lowercase()) {
                    let (b, name) = (a.clone(), view.name.clone());
                    let open: Run = Rc::new(move || crate::views::show(&b, &view));
                    rows.push((ui::icon("filter").upcast(), name, "View".into(), open));
                }
            }
            let commands: [Command; 33] = [
                ("Work item links", "Ctrl L", links::show),
                ("New work item", "Ctrl N", |a| new_task(a, None)),
                ("Quick Add", "Ctrl Alt N", quick::show),
                ("Edit work item", "Ctrl O", edit_selected),
                ("Show or fold subtasks on the card", "Ctrl J", |a| a.unfold_selected()),
                ("Hide or show subtasks on the board", "Ctrl H", |a| a.toggle_subtask_cards()),
                ("Assign to me", "Ctrl Shift M", people::assign_selected_to_me),
                ("Assign…", "Ctrl Shift A", people::assign_selected),
                ("People in this project…", "", people::manage_current),
                ("Share this project…", "", |a| {
                    if let Some(project) = a.project() {
                        share::share(a, None, &project);
                    }
                }),
                ("Join a shared project…", "", |a| share::join(a, "")),
                ("Sharing guide", "", share::show_guide),
                ("New project", "Ctrl Shift N", |a| edit_project(a, None)),
                ("Add a project from GitHub…", "", github::add_project),
                ("Go to Home", "Ctrl 0", |a| a.go(View::Home)),
                ("Go to Agents", "Ctrl Shift J", |a| a.go(View::Agents)),
                ("Dependencies", "Ctrl 6", |a| a.go(View::Dependencies)),
                ("Planning Helpers…", "Ctrl 7", planning::open),
                ("Show inbox", "Ctrl Shift B", |a| a.show_inbox()),
                ("Show activity", "Ctrl Shift R", |a| a.show_activity()),
                ("Save view…", "Ctrl Shift V", crate::views::save),
                ("Review the agent’s work", "Ctrl Shift Y", review::show_selected),
                ("Add to the agents’ queue…", "Ctrl Shift Q", crate::queue::add_selected),
                ("Start or pause the agents’ queue", "", crate::queue::go_or_pause),
                ("Weekly limits…", "Ctrl Shift L", crate::usage::set_limits),
                ("Show as Kanban", "", |a| a.set_list(false)),
                ("Show as List", "", |a| a.set_list(true)),
                ("Hide or show the sidebar", "Ctrl S", |a| a.toggle_sidebar()),
                ("Settings", "Ctrl ,", settings),
                ("Configure connectors…", "", connector_settings::show),
                ("GitHub repository…", "", |a| {
                    if let Some(project) = a.project() {
                        github::repository(a, None, &project);
                    }
                }),
                ("Export everything…", "Ctrl Shift E", |a| export(a, None)),
                ("Import…", "Ctrl Shift I", import),
            ];
            let wanted = query.to_lowercase();
            for (title, shortcut, run) in commands {
                if title.to_lowercase().contains(&wanted) {
                    let b = a.clone();
                    rows.push((ui::icon("chevron").upcast(), title.into(), shortcut.into(), Rc::new(move || run(&b))));
                }
            }
            let mut runs = Vec::new();
            for (icon, title, trailing, run) in rows {
                let row = ui::hbox(10);
                row.set_margin_top(5);
                row.set_margin_bottom(5);
                row.set_margin_start(6);
                row.set_margin_end(6);
                row.append(&icon);
                let label = ui::lbl(&title, "");
                label.set_hexpand(true);
                row.append(&label);
                row.append(&ui::lbl(&trailing, "dim small"));
                list.append(&row);
                runs.push(run);
            }
            actions.replace(runs);
            list.select_row(list.row_at_index(0).as_ref());
        }
    };
    fill("");
    let refill = fill.clone();
    entry.connect_changed(move |entry| refill(&entry.text()));

    let run = {
        let (weak, list, actions) = (window.downgrade(), list.clone(), actions.clone());
        Rc::new(move || {
            let index = list.selected_row().map(|row| row.index()).unwrap_or(0) as usize;
            let action = actions.borrow().get(index).cloned();
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            if let Some(action) = action {
                action();
            }
        })
    };
    let on_enter = run.clone();
    entry.connect_activate(move |_| on_enter());
    let on_click = run.clone();
    list.connect_row_activated(move |_, _| on_click());

    // Up and Down move the selection while the caret stays in the field.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, rows) = (window.downgrade(), list.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        let step = match key {
            gdk::Key::Escape => {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::Down => 1,
            gdk::Key::Up => -1,
            _ => return glib::Propagation::Proceed,
        };
        let at = rows.selected_row().map(|row| row.index()).unwrap_or(0);
        if let Some(row) = rows.row_at_index(at + step) {
            rows.select_row(Some(&row));
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    window.present();
}

#[cfg(test)]
mod tests {
    use super::edited_labels;

    #[test]
    fn a_form_changes_only_the_labels_it_touched() {
        let ids = |text: &str| text.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        // The form started from bug and design, dropped design, and added docs; an agent added perf.
        assert_eq!(edited_labels(&ids("bug design perf"), &ids("bug design"), &ids("bug docs")), ids("bug perf docs"));
        assert_eq!(edited_labels(&ids("bug perf"), &ids("bug"), &ids("bug")), ids("bug perf"));
        // An agent removed bug meanwhile, and the form left it alone.
        assert_eq!(edited_labels(&ids("perf"), &ids("bug"), &ids("bug")), ids("perf"));
    }
}
