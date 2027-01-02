//! The page beside the sidebar: Home, and a project's Overview, Work items (Kanban or List),
//! Modules, Labels, and archived items.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use openboard_core::agents::AgentRunState;
use openboard_core::github::pulls::PullRequest;
use openboard_core::views::DueWindow;
use openboard_core::{AgentSession, Lane, OutsideLink, PinKind, Priority, Project, SwimlaneMove, TaskItem, TaskStatus};

use crate::ui::{self, Glyph, Item, Rgb};
use crate::{A, Filter, FilterUse, State, View, dialogs};

pub fn build(app: &A) {
    ui::clear(&app.page);
    let s = app.st.borrow();
    let page = ui::vbox(0);
    page.add_css_class("ob-page");
    if !s.sidebar_shown() {
        page.add_css_class("ob-full");
    }
    page.set_vexpand(true);
    let project = s.projects.iter().find(|p| p.id == s.pid);
    match (s.view, project) {
        (View::Home, _) => page.append(&home(app, &s)),
        (View::Agents, _) => page.append(&crate::runs::page(app, &s)),
        (View::Inbox, _) => page.append(&crate::inbox::page(app, &s)),
        (View::Saved, _) => page.append(&crate::views::page(app, &s)),
        (_, None) => page.append(&welcome(app)),
        (View::Overview, Some(p)) => shell(&page, app, p, "grid", "Overview", None, overview(&s)),
        (View::Items, Some(p)) => {
            let body = if s.list { list(app, &s, p) } else { board(app, &s, p) };
            shell(&page, app, p, "layers", "Work items", Some(items_bar(app, &s)), body)
        }
        (View::Modules, Some(p)) => {
            let a = app.clone();
            let add = ui::text_button("New module", "pill primary", move || {
                let b = a.clone();
                dialogs::prompt(&a, "New module", "", move |name| {
                    let pid = b.st.borrow().pid.clone();
                    b.act(b.store.create_module(pid, name, String::new()));
                });
            });
            let bar = bar("cube", "Modules", s.modules.len(), vec![add.upcast()]);
            shell(&page, app, p, "cube", "Modules", Some(bar), modules(app, &s))
        }
        (View::Labels, Some(p)) => {
            let a = app.clone();
            let add = ui::text_button("New label", "pill primary", move || {
                let b = a.clone();
                dialogs::prompt(&a, "New label", "", move |name| {
                    let (pid, count) = {
                        let s = b.st.borrow();
                        (s.pid.clone(), s.labels.len())
                    };
                    b.act(b.store.create_label(pid, name, ui::TOKENS[count % ui::TOKENS.len()].into()));
                });
            });
            let bar = bar("tag", "Labels", s.labels.len(), vec![add.upcast()]);
            shell(&page, app, p, "tag", "Labels", Some(bar), labels(app, &s))
        }
        (View::Dependencies, Some(p)) => {
            shell(&page, app, p, "link", "Dependencies", None, crate::dependencies::page(app, &p.id).upcast())
        }
        (View::Activity, Some(p)) => {
            let bar = ui::hbox(10);
            bar.add_css_class("ob-page-head");
            bar.append(&crate::news::person_menu(app, &s));
            shell(&page, app, p, "clock", "Activity", Some(bar), crate::news::page(app, &s, p))
        }
        (View::Archived, Some(p)) => shell(&page, app, p, "archive", "Archived", None, archived(app, p)),
    }
    app.page.append(&page);
}

/// The page header (project, then the tab), an optional toolbar, and the body.
fn shell(
    page: &gtk::Box,
    app: &A,
    project: &Project,
    icon: &'static str,
    title: &str,
    toolbar: Option<gtk::Box>,
    body: gtk::Widget,
) {
    let head = ui::hbox(10);
    head.add_css_class("ob-page-head");
    // The icon opens the icon picker, as on the Mac.
    let tile = gtk::Button::new();
    tile.set_child(Some(&ui::project_tile(project, 24)));
    tile.add_css_class("ob-bare");
    tile.set_tooltip_text(Some("Change Icon…"));
    let (a, p) = (app.clone(), project.clone());
    tile.connect_clicked(move |tile| dialogs::change_icon(&a, tile, gtk::PositionType::Bottom, &p));
    head.append(&tile);
    head.append(&ui::lbl(&project.name, "title"));
    let chevron = ui::icon("chevron");
    chevron.add_css_class("ob-dim");
    head.append(&chevron);
    head.append(&ui::icon(icon));
    head.append(&ui::lbl(title, "dim"));
    head.append(&ui::spacer());
    if let Some(people) = crate::sharing::header(app, &app.st.borrow(), project) {
        head.append(&people);
    }
    head.append(&ui::menu_button(&ui::icon("dots"), "Project", dialogs::project_items(app, project)));
    page.append(&head);
    if let Some(news) = crate::news::banner(app, &app.st.borrow()) {
        page.append(&news);
    }
    if let Some(toolbar) = toolbar {
        page.append(&toolbar);
    }
    body.set_vexpand(true);
    page.append(&body);
}

fn bar(icon: &'static str, title: &str, count: usize, trailing: Vec<gtk::Widget>) -> gtk::Box {
    let bar = ui::hbox(10);
    bar.add_css_class("ob-page-head");
    bar.append(&ui::icon(icon));
    bar.append(&ui::lbl(title, "strong"));
    bar.append(&ui::lbl(&count.to_string(), "count"));
    bar.append(&ui::spacer());
    for widget in trailing {
        bar.append(&widget);
    }
    bar
}

pub(crate) fn scrolled(app: &A, name: &str, child: &impl IsA<gtk::Widget>) -> gtk::Widget {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vadjustment(&app.adjustment(name))
        .child(child)
        .build()
        .upcast()
}

fn progress(done: usize, total: usize) -> gtk::ProgressBar {
    let bar = gtk::ProgressBar::new();
    bar.set_fraction(if total == 0 { 0.0 } else { done as f64 / total as f64 });
    bar.set_valign(gtk::Align::Center);
    bar
}

fn percent(done: usize, total: usize) -> String {
    format!("{}%", done * 100 / total.max(1))
}

/// The lane's work items that pass the filters; a Done lane also leaves out items finished before
/// the Display menu's window.
fn shown<'a>(s: &'a State, lane: &Lane) -> Vec<&'a TaskItem> {
    let cutoff = (lane.status == TaskStatus::Done && s.done_days > 0)
        .then(|| glib::real_time() / 1000 - s.done_days * 24 * 60 * 60 * 1000);
    let passes = |t: &TaskItem| s.passing.as_ref().is_none_or(|ids| ids.contains(&t.id));
    let mut parents: HashMap<&str, &TaskItem> = HashMap::new();
    if !s.subtask_cards {
        parents = s.tasks.iter().filter(|t| s.progress.contains_key(&t.id) && passes(t)).map(|t| (&*t.id, t)).collect();
    }
    let is_on_parent = |t: &TaskItem| {
        t.parent_id.as_ref().and_then(|id| parents.get(id.as_str())).is_some_and(|parent| stands_for(parent, t))
    };
    s.tasks
        .iter()
        .filter(|t| t.lane_id == lane.id && passes(t) && !is_on_parent(t))
        .filter(|t| cutoff.is_none_or(|cutoff| t.completed_at.is_none_or(|at| at >= cutoff)))
        .collect()
}

/// Whether the parent's card is enough while subtasks are hidden. An open subtask of a finished parent, or of
/// one still in the backlog, keeps its card: that lane can be out of sight.
fn stands_for(parent: &TaskItem, subtask: &TaskItem) -> bool {
    matches!(parent.status, TaskStatus::Todo | TaskStatus::Doing) || parent.status == subtask.status
}

fn is_overdue(task: &TaskItem, today: &str) -> bool {
    task.status != TaskStatus::Done && task.due_date.as_deref().is_some_and(|due| due < today)
}

/// Priority, labels, module, and due date as chips. Labels and modules are looked up in the current
/// project, so Home (every project) shows only priority and date.
fn chips(app: &A, s: &State, task: &TaskItem, on_card: bool) -> Vec<(gtk::Box, i32)> {
    let mut chips = Vec::new();
    if let Some((done, total)) = s.progress.get(&task.id).filter(|_| on_card) {
        let is_open = s.unfolded.contains(&task.id);
        let (chip, width) = ui::chip(Some(ui::glyph(Glyph::Icon("list"), 12)), &format!("{done}/{total}"), "");
        chip.append(&ui::glyph(Glyph::Icon(if is_open { "minus" } else { "chevron" }), 10));
        let tip = format!("{done} of {total} subtasks done. Click to {} them", if is_open { "fold" } else { "show" });
        let (a, id) = (app.clone(), task.id.clone());
        let holder = ui::hbox(0);
        holder.append(&ui::button(&chip, "bare tight", &tip, move || a.unfold(&id)));
        chips.push((holder, width + 14));
    } else if let Some((done, total)) = s.progress.get(&task.id) {
        let (chip, width) = ui::chip(Some(ui::glyph(Glyph::Icon("list"), 12)), &format!("{done}/{total}"), "");
        chip.set_tooltip_text(Some(&format!("{done} of {total} subtasks done")));
        chips.push((chip, width));
    }
    if s.show[1] && task.priority != Priority::NoPriority {
        let (chip, width) = ui::chip(Some(ui::glyph(Glyph::Prio(task.priority), 14)), "", "");
        chip.set_tooltip_text(Some(ui::prio_title(task.priority)));
        chips.push((chip, width));
    }
    if task.project_id == s.pid {
        for label in s.labels.iter().filter(|l| s.show[3] && task.label_ids.contains(&l.id)) {
            chips.push(ui::chip(Some(ui::glyph(Glyph::Dot(Rgb::token(&label.color)), 10)), &label.name, ""));
        }
        if let Some(module) = s.modules.iter().find(|m| s.show[4] && Some(&m.id) == task.module_id.as_ref()) {
            chips.push(ui::chip(Some(ui::glyph(Glyph::Icon("cube"), 12)), &module.name, ""));
        }
    }
    if task.project_id == s.pid {
        chips.extend(github_chip(s.issues.get(&task.id), s.pulls.get(&task.id)));
        chips.extend(crate::people::github_chip(s, task));
    }
    if let Some(rule) = &task.repeat_rule {
        let chip = ui::chip(None, "↻", "");
        chip.0.set_tooltip_text(Some(&format!("Repeat · {rule}")));
        chips.push(chip);
    }
    if let Some(due) = task.due_date.as_ref().filter(|_| s.show[2]) {
        let class = if is_overdue(task, &ui::today()) { "overdue" } else { "" };
        chips.push(ui::chip(Some(ui::glyph(Glyph::Icon("calendar"), 12)), &ui::due_text(due), class));
    }
    if s.blocked.contains(&task.id) {
        let (chip, width) = ui::chip(Some(ui::glyph(Glyph::Icon("alert"), 12)), "Blocked", "blocked");
        chip.set_tooltip_text(Some("Waiting for an unfinished work item"));
        chips.push((chip, width));
    }
    if let Some(run) = crate::runs::current(s, task) {
        chips.push(crate::runs::chip(run));
    } else if task.agent_session.holds() {
        let blocked = task.agent_session == AgentSession::Blocked;
        let icon = if blocked { "alert" } else { "spark" };
        let (chip, width) =
            ui::chip(Some(ui::glyph(Glyph::Icon(icon), 12)), &task.agent, if blocked { "blocked" } else { "" });
        chip.set_tooltip_text(Some(&format!("Held by {}{}", task.agent, if blocked { ", blocked" } else { "" })));
        chips.push((chip, width));
    }
    chips
}

/// `#24 · Approved`: the issue's number and the state of the pull request, in one chip.
fn github_chip(issue: Option<&OutsideLink>, pull: Option<&PullRequest>) -> Option<(gtk::Box, i32)> {
    let number = issue.and_then(|link| link.outside_id.rsplit_once('#')).map(|(_, number)| format!("#{number}"));
    let (text, tip, icon, class) = match (number, pull) {
        (None, None) => return None,
        (Some(number), None) => (number.clone(), format!("Issue {number} on GitHub"), "issue", ""),
        (number, Some(pull)) => {
            let (state, icon, class) = ui::pull_state(pull.state);
            let request = format!("Pull request #{}: {state}", pull.number);
            match number {
                Some(number) => (format!("{number} · {state}"), format!("Issue {number}\n{request}"), icon, class),
                None => (format!("#{} · {state}", pull.number), request, icon, class),
            }
        }
    };
    let (chip, width) = ui::chip(Some(ui::tinted(icon, class, 12)), &text, "");
    chip.set_tooltip_text(Some(&tip));
    Some((chip, width))
}

/// The right-click menu of a work item, built when asked for.
fn task_items(app: &A, task: &TaskItem) -> Vec<Item> {
    let s = app.st.borrow();
    let mut items = Vec::new();
    for lane in s.lanes.iter().filter(|l| l.id != task.lane_id) {
        let (a, id, lane_id) = (app.clone(), task.id.clone(), lane.id.clone());
        let end = s.tasks.iter().filter(|t| t.lane_id == lane.id).count() as u32;
        items.push(ui::item(&format!("Move to {}", lane.name), move || {
            a.move_to(&id, &lane_id, end);
        }));
    }
    items.extend(dialogs::people::menu_items(app, &s, task));
    if let Some(project) = s.projects.iter().find(|p| p.id == task.project_id) {
        let id = task_id(&project.key, task);
        let clipboard = app.win.clipboard();
        if crate::dialogs::agents::can_start(app, task) {
            let (a, t) = (app.clone(), task.clone());
            items.push(ui::item("Start with Agent…", move || crate::dialogs::agents::start_with_agent(&a, &t)));
        }
        if crate::queue::can_add(app, &s, task) {
            let (a, id) = (app.clone(), task.id.clone());
            items.push(ui::item("Add to Queue…", move || crate::queue::add(&a, vec![id.clone()])));
        }
        items.push(ui::item("Copy task ID", move || clipboard.set_text(&id)));
    }
    if let Some(run) = crate::runs::current(&s, task).filter(|run| run.state == AgentRunState::Review) {
        let (a, id) = (app.clone(), run.id.clone());
        items.push(ui::item("Review Agent’s Work…", move || dialogs::review::show(&a, &id)));
    }
    let pinned = s.pins.iter().any(|p| p.kind == PinKind::Task && p.item_id == task.id);
    let (a, id) = (app.clone(), task.id.clone());
    items.push(ui::item(if pinned { "Unpin" } else { "Pin to sidebar" }, move || {
        a.toggle_pin(PinKind::Task, &id, pinned)
    }));
    if task.agent_session.holds() {
        let (a, id, agent) = (app.clone(), task.id.clone(), task.agent.clone());
        items.push(ui::item(&format!("Release from {}", task.agent), move || {
            // Only the claim shown here: if another agent took it over since, nothing changes.
            a.act(a.store.release_task(id.clone(), Some(agent.clone()), None));
        }));
    }
    let (a, id) = (app.clone(), task.id.clone());
    items.push(ui::item("Archive", move || {
        let task = id.clone();
        a.closing(&id, true, move |a| a.act(a.store.archive_task(task.clone())).is_some());
    }));
    let (a, id, title) = (app.clone(), task.id.clone(), task.title.clone());
    items.push(ui::item("Delete…", move || {
        let (b, id) = (a.clone(), id.clone());
        dialogs::confirm(
            &a,
            &format!("Delete “{title}”?"),
            "This can't be undone. Archive keeps it instead.",
            "Delete",
            move || {
                b.act(b.store.delete_task(id.clone()));
            },
        );
    }));
    items
}

pub(crate) fn task_id(key: &str, task: &TaskItem) -> String {
    format!("{key}-{}", task.number)
}

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "OpenBoardCardDrag")]
struct CardDrag {
    id: String,
    source: Option<SwimlaneMove>,
}

fn card(app: &A, s: &State, key: &str, task: &TaskItem, row: Option<&SwimlaneMove>) -> gtk::Box {
    let card = ui::tab_stop(gtk::Orientation::Vertical, 7);
    card.add_css_class("ob-card");
    if s.selected.as_ref() == Some(&task.id) {
        card.add_css_class("ob-sel");
    }
    if task.status == TaskStatus::Done {
        card.add_css_class("ob-done");
    }
    let top = ui::hbox(8);
    top.append(&ui::glyph(Glyph::Kind(task.kind), 16));
    if s.show[0] {
        top.append(&ui::lbl(&task_id(key, task), "dim small"));
    }
    if let Some(dot) = crate::news::dot(app, s, &task.id) {
        top.append(&dot);
    }
    if let Some(person) = crate::people::assignee(s, task) {
        top.append(&ui::spacer());
        top.append(&crate::people::avatar(person, 20));
    }
    card.append(&top);
    if let Some(parent) = task.parent_id.as_ref().and_then(|id| s.tasks.iter().find(|t| &t.id == id)) {
        let name = ui::lbl(&parent.title, "dim small");
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_tooltip_text(Some(&format!("Part of {} {}", task_id(key, parent), parent.title)));
        card.append(&name);
    }
    card.append(&ui::wrapped(&task.title, "card-title", 30));
    let chips = chips(app, s, task, true);
    if !chips.is_empty() {
        card.append(&ui::flow(chips, 264));
    }
    if s.unfolded.contains(&task.id) {
        let list = ui::vbox(2);
        for part in s.tasks.iter().filter(|t| t.parent_id.as_ref() == Some(&task.id)) {
            let row = ui::hbox(6);
            row.append(&ui::glyph(Glyph::Status(part.status), 12));
            let title = ui::lbl(&part.title, if part.status == TaskStatus::Done { "dim small" } else { "small" });
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.append(&title);
            let (a, t) = (app.clone(), part.clone());
            let button = ui::button(&row, "bare tight", &format!("{} {}", task_id(key, part), part.title), move || {
                a.open_task(&t)
            });
            button.set_halign(gtk::Align::Start);
            list.append(&button);
        }
        card.append(&list);
    }
    if let Some(said) = crate::runs::current(s, task).map(crate::runs::gist).filter(|said| !said.is_empty()) {
        let said = ui::wrapped(&said, "dim small", 34);
        said.set_lines(2);
        said.set_ellipsize(gtk::pango::EllipsizeMode::End);
        card.append(&said);
    }

    let (a, id) = (app.clone(), task.id.clone());
    ui::on_click(&card, move || a.select(Some(id.clone())));
    let (a, t, target) = (app.clone(), task.clone(), card.downgrade());
    ui::on_right_click(&card, move |x, y| {
        if let Some(target) = target.upgrade() {
            ui::context_menu(&target, x, y, task_items(&a, &t));
        }
    });

    let drag = gtk::DragSource::new();
    drag.set_actions(gdk::DragAction::MOVE);
    let payload = CardDrag { id: task.id.clone(), source: row.cloned() };
    drag.set_content(Some(&gdk::ContentProvider::for_value(&payload.to_value())));
    drag.connect_drag_begin(move |drag, _| {
        drag.set_icon(Some(&gtk::WidgetPaintable::new(drag.widget().as_ref())), 20, 20);
    });
    card.add_controller(drag);
    card
}

fn lane_items(app: &A, s: &State, lane: &Lane) -> Vec<Item> {
    let mut items = Vec::new();
    let (a, id, name) = (app.clone(), lane.id.clone(), lane.name.clone());
    items.push(ui::item("Rename…", move || {
        let (b, id) = (a.clone(), id.clone());
        dialogs::prompt(&a, "Rename lane", &name, move |name| {
            b.act(b.store.rename_lane(id.clone(), name));
        });
    }));
    // The backlog keeps its type and its place as the first column.
    if lane.status != TaskStatus::Backlog {
        for (status, title) in
            [(TaskStatus::Todo, "To Do"), (TaskStatus::Doing, "In Progress"), (TaskStatus::Done, "Done")]
        {
            if status != lane.status {
                let (a, id) = (app.clone(), lane.id.clone());
                items.push(ui::item(&format!("Type: {title}"), move || {
                    a.act(a.store.set_lane_status(id.clone(), status));
                }));
            }
        }
        let at = s.lanes.iter().position(|l| l.id == lane.id).unwrap_or(0);
        for (title, to) in [("Move left", at.wrapping_sub(1)), ("Move right", at + 1)] {
            if (1..s.lanes.len()).contains(&to) {
                let (a, id) = (app.clone(), lane.id.clone());
                items.push(ui::item(title, move || {
                    a.act(a.store.move_lane(id.clone(), to as u32));
                }));
            }
        }
    }
    let a = app.clone();
    items.push(ui::item("New lane…", move || {
        let b = a.clone();
        dialogs::prompt(&a, "New lane", "", move |name| {
            let pid = b.st.borrow().pid.clone();
            b.act(b.store.create_lane(pid, name, TaskStatus::Todo));
        });
    }));
    if lane.status != TaskStatus::Backlog {
        let (a, id, name) = (app.clone(), lane.id.clone(), lane.name.clone());
        let backlog = s.lanes.iter().find(|l| l.status == TaskStatus::Backlog).map(|l| l.id.clone());
        items.push(ui::item("Delete…", move || {
            let (b, id, backlog) = (a.clone(), id.clone(), backlog.clone());
            dialogs::confirm(
                &a,
                &format!("Delete the lane “{name}”?"),
                "Its work items move to the backlog.",
                "Delete",
                move || {
                    if let Some(backlog) = &backlog {
                        b.act(b.store.delete_lane(id.clone(), backlog.clone()));
                    }
                },
            );
        }));
    }
    items
}

fn column(app: &A, s: &State, key: &str, lane: &Lane) -> gtk::Box {
    let column = ui::vbox(8);
    column.add_css_class("ob-lane");
    column.set_size_request(304, -1);
    let visible = shown(s, lane);

    let cards = lane_cards(app, s, key, lane, &visible, &column, None);

    // "New task" turns into a field in place; Return adds the item, leaving the field puts the row back.
    let at_top = Rc::new(Cell::new(false));
    let stack = gtk::Stack::new();
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Task title"));
    let add_row = ui::hbox(8);
    add_row.append(&ui::icon("plus"));
    add_row.append(&ui::lbl("New task", ""));
    let start = {
        let (stack, entry, at_top) = (stack.clone(), entry.clone(), at_top.clone());
        Rc::new(move |top: bool| {
            at_top.set(top);
            stack.set_visible_child_name("entry");
            entry.grab_focus();
        })
    };
    let begin = start.clone();
    let add = ui::button(&add_row, "bare dim", "", move || begin(false));
    add.set_halign(gtk::Align::Start);
    stack.add_named(&add, Some("add"));
    stack.add_named(&entry, Some("entry"));
    let (a, lane_id, top) = (app.clone(), lane.id.clone(), at_top.clone());
    entry.connect_activate(move |entry| {
        let title = entry.text().to_string();
        if !title.trim().is_empty()
            && let Some(created) = a.act(a.store.create_task(lane_id.clone(), title, top.get()))
        {
            a.apply_filter_to_new_task(created);
        }
    });
    let focus = gtk::EventControllerFocus::new();
    let back = stack.clone();
    focus.connect_leave(move |_| back.set_visible_child_name("add"));
    entry.add_controller(focus);
    cards.append(&stack);

    let head = lane_header(app, s, lane, visible.len(), move || start(true));
    column.append(&head);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vadjustment(&app.adjustment(&format!("lane:{}", lane.id)))
        .vexpand(true)
        .child(&cards)
        .build();
    column.append(&scroller);

    column
}

fn lane_header(app: &A, s: &State, lane: &Lane, count: usize, add: impl Fn() + 'static) -> gtk::Box {
    let head = ui::hbox(8);
    head.set_margin_start(6);
    head.append(&ui::glyph(Glyph::Status(lane.status), 16));
    head.append(&ui::lbl(&lane.name, "strong"));
    head.append(&ui::lbl(&count.to_string(), "count"));
    head.append(&ui::spacer());
    head.append(&ui::button(&ui::icon("plus"), "bare", "New task", add));
    head.append(&ui::menu_button(&ui::icon("dots"), "Lane", lane_items(app, s, lane)));
    head
}

fn lane_cards(
    app: &A,
    s: &State,
    key: &str,
    lane: &Lane,
    visible: &[&TaskItem],
    column: &gtk::Box,
    row: Option<SwimlaneMove>,
) -> gtk::Box {
    let cards = ui::vbox(8);
    let widgets: Vec<_> = visible.iter().map(|task| (task.id.clone(), card(app, s, key, task, row.as_ref()))).collect();
    for (_, widget) in &widgets {
        cards.append(widget);
    }

    // A card dropped on the lane lands before the first card whose middle is below the pointer.
    let drop = gtk::DropTarget::new(CardDrag::static_type(), gdk::DragAction::MOVE);
    let (a, lane_id) = (app.clone(), lane.id.clone());
    drop.connect_drop(move |drop, value, _, y| {
        let Some(target) = drop.widget() else { return false };
        let Ok(CardDrag { id, source }) = value.get::<CardDrag>() else { return false };
        let others: Vec<&(String, gtk::Box)> = widgets.iter().filter(|(other, _)| *other != id).collect();
        let above = others
            .iter()
            .take_while(|(_, widget)| {
                widget.compute_bounds(&target).is_some_and(|b| ((b.y() + b.height() / 2.0) as f64) < y)
            })
            .count();
        // With a filter on, the cards shown are only some of the lane: count in the whole lane.
        let index = {
            let s = a.st.borrow();
            let whole: Vec<&String> =
                s.tasks.iter().filter(|t| t.lane_id == lane_id && t.id != id).map(|t| &t.id).collect();
            match others.get(above) {
                Some((next, _)) => whole.iter().position(|other| *other == next).unwrap_or(whole.len()),
                None => whole.len(),
            }
        };
        let change = row_change(source, row.clone());
        let (task, lane) = (id.clone(), lane_id.clone());
        a.moving(&id, &lane_id, move |a| {
            let moved = a.store.move_task_to_swimlane(task.clone(), lane.clone(), index as u32, change.clone());
            a.act_move(moved).is_some()
        })
    });
    drop.connect_enter(|drop, _, _| {
        if let Some(cell) = drop.widget() {
            cell.add_css_class("ob-drop");
        }
        gdk::DragAction::MOVE
    });
    drop.connect_leave(|drop| {
        if let Some(cell) = drop.widget() {
            cell.remove_css_class("ob-drop");
        }
    });
    column.add_controller(drop);
    cards
}

fn check(list: &gtk::Box, text: &str, on: bool) -> gtk::CheckButton {
    let check = gtk::CheckButton::with_label(text);
    check.set_active(on);
    list.append(&check);
    check
}

fn picker(list: &gtk::Box, options: &[&str], selected: usize) -> gtk::DropDown {
    let menu = gtk::DropDown::from_strings(options);
    menu.set_selected(selected as u32);
    list.append(&menu);
    menu
}

/// A toolbar button that opens `list`; `apply` runs when it closes, so several ticks are one redraw.
fn menu_of(
    icon: &'static str,
    tip: &str,
    on: bool,
    child: &impl IsA<gtk::Widget>,
    apply: impl Fn() + 'static,
) -> gtk::MenuButton {
    let pop = gtk::Popover::new();
    pop.set_child(Some(child));
    pop.connect_closed(move |_| apply());
    let button = gtk::MenuButton::new();
    button.set_child(Some(&ui::icon(icon)));
    button.add_css_class("ob-bare");
    if on {
        button.add_css_class("ob-on");
    }
    button.set_tooltip_text(Some(tip));
    button.set_valign(gtk::Align::Center);
    button.set_popover(Some(&pop));
    button
}

const STATES: [(TaskStatus, &str); 4] = [
    (TaskStatus::Backlog, "Backlog"),
    (TaskStatus::Todo, "To Do"),
    (TaskStatus::Doing, "In Progress"),
    (TaskStatus::Done, "Done"),
];
const DUE: [(DueWindow, &str); 4] = [
    (DueWindow::Late, "Late"),
    (DueWindow::Today, "Today"),
    (DueWindow::Week, "In the next 7 days"),
    (DueWindow::NoDate, "No due date"),
];

/// Filters: words, blocked, due date, assignee, type, priority, state, labels, module; and Save View.
fn filter_menu(app: &A, s: &State) -> gtk::MenuButton {
    let list = ui::vbox(2);
    let words = gtk::Entry::new();
    words.set_placeholder_text(Some("Words in the title or notes"));
    words.set_text(&s.filter.words);
    words.set_margin_bottom(6);
    list.append(&words);
    let blocked = check(&list, "Blocked only", s.filter.blocked);
    list.append(&ui::lbl("Due", "section"));
    let due: Vec<_> = DUE.iter().map(|(d, name)| (*d, check(&list, name, s.filter.due.contains(d)))).collect();
    let mut people = Vec::new();
    if crate::people::in_use(s) {
        list.append(&ui::lbl("Assignee", "section"));
        for member in crate::people::active(&s.people, &s.pid) {
            let name = if member.is_me { format!("{} (you)", member.name) } else { member.name.clone() };
            people.push((member.id.clone(), check(&list, &name, s.filter.people.contains(&member.id))));
        }
        people.push((String::new(), check(&list, "Unassigned", s.filter.people.iter().any(String::is_empty))));
    }
    list.append(&ui::lbl("Type", "section"));
    let kinds: Vec<_> =
        ui::KINDS.iter().map(|k| (*k, check(&list, ui::kind_title(*k), s.filter.kinds.contains(k)))).collect();
    list.append(&ui::lbl("Priority", "section"));
    let priorities: Vec<_> =
        ui::PRIOS.iter().map(|p| (*p, check(&list, ui::prio_title(*p), s.filter.priorities.contains(p)))).collect();
    list.append(&ui::lbl("State", "section"));
    let states: Vec<_> =
        STATES.iter().map(|(one, name)| (*one, check(&list, name, s.filter.statuses.contains(one)))).collect();
    if !s.labels.is_empty() {
        list.append(&ui::lbl("Labels", "section"));
    }
    let labels: Vec<_> =
        s.labels.iter().map(|l| (l.id.clone(), check(&list, &l.name, s.filter.label_ids.contains(&l.id)))).collect();
    if !s.modules.is_empty() {
        list.append(&ui::lbl("Module", "section"));
    }
    let modules: Vec<_> =
        s.modules.iter().map(|m| (m.id.clone(), check(&list, &m.name, s.filter.module_ids.contains(&m.id)))).collect();

    // Clear unticks everything; closing the menu then applies an empty filter like any other.
    let boxes: Vec<gtk::CheckButton> = kinds
        .iter()
        .map(|(_, c)| c.clone())
        .chain(priorities.iter().map(|(_, c)| c.clone()))
        .chain(labels.iter().map(|(_, c)| c.clone()))
        .chain(people.iter().map(|(_, c)| c.clone()))
        .chain(due.iter().map(|(_, c)| c.clone()))
        .chain(states.iter().map(|(_, c)| c.clone()))
        .chain(modules.iter().map(|(_, c)| c.clone()))
        .chain([blocked.clone()])
        .collect();
    let field = words.clone();
    let clear = ui::text_button("Clear filters", "pill", move || {
        boxes.iter().for_each(|c| c.set_active(false));
        field.set_text("");
    });
    let bottom = ui::hbox(8);
    bottom.set_margin_top(8);
    bottom.append(&clear);

    // A project can have many labels; keep the menu scrollable so it still fits on screen.
    let max_height = (app.win.height() * 7 / 10).clamp(360, 640);

    let a = app.clone();
    let apply = Rc::new(move || {
        let filter = Filter {
            kinds: kinds.iter().filter(|(_, c)| c.is_active()).map(|(k, _)| *k).collect(),
            priorities: priorities.iter().filter(|(_, c)| c.is_active()).map(|(p, _)| *p).collect(),
            label_ids: labels.iter().filter(|(_, c)| c.is_active()).map(|(id, _)| id.clone()).collect(),
            module_ids: modules.iter().filter(|(_, c)| c.is_active()).map(|(id, _)| id.clone()).collect(),
            statuses: states.iter().filter(|(_, c)| c.is_active()).map(|(one, _)| *one).collect(),
            due: due.iter().filter(|(_, c)| c.is_active()).map(|(one, _)| *one).collect(),
            words: words.text().trim().to_string(),
            people: people.iter().filter(|(_, c)| c.is_active()).map(|(id, _)| id.clone()).collect(),
            blocked: blocked.is_active(),
        };
        if a.st.borrow().filter != filter {
            a.st.borrow_mut().filter = filter;
            a.refresh();
        }
    });
    // Long with every label and module in it: the ticks scroll, and what to do with them stays put.
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(max_height)
        .child(&list)
        .build();
    let whole = ui::vbox(0);
    whole.append(&scroller);
    whole.append(&bottom);
    let (a, now, inside) = (app.clone(), apply.clone(), whole.downgrade());
    bottom.append(&ui::text_button("Save view…", "pill", move || {
        now();
        let menu = inside.upgrade().and_then(|inside| inside.ancestor(gtk::Popover::static_type()));
        if let Some(menu) = menu.and_downcast::<gtk::Popover>() {
            menu.popdown();
        }
        crate::views::save(&a);
    }));
    menu_of("filter", "Filters", s.filter.is_active(), &whole, move || apply())
}

/// Display: what cards show, the backlog column, density, and how far back Done lanes go.
fn display_menu(app: &A, s: &State) -> gtk::MenuButton {
    let list = ui::vbox(2);
    list.append(&ui::lbl("Show on cards", "section"));
    let show: Vec<gtk::CheckButton> = ["ID", "Priority", "Due date", "Labels", "Module", "Assignee"]
        .iter()
        .zip(s.show)
        .map(|(title, on)| check(&list, title, on))
        .collect();
    show[5].set_visible(crate::people::in_use(s));
    let backlog = check(&list, "Backlog column", s.backlog_column);
    backlog.set_margin_top(8);
    let subtasks = check(&list, "Subtasks as cards", s.subtask_cards);
    list.append(&ui::lbl("Swimlanes", "section"));
    let groups = picker(&list, &["None", "Module", "Priority", "Label"], s.swimlanes);
    list.append(&ui::lbl("Cards", "section"));
    let cards = picker(&list, &["Liquid Glass", "Solid"], s.solid as usize);
    list.append(&ui::lbl("Density", "section"));
    let density = picker(&list, &["Comfortable", "Compact"], s.dense as usize);
    list.append(&ui::lbl("Done lanes show", "section"));
    const DAYS: [i64; 3] = [7, 30, 0];
    let done = picker(
        &list,
        &["Last 7 days", "Last 30 days", "All work items"],
        DAYS.iter().position(|d| *d == s.done_days).unwrap_or(1),
    );
    let a = app.clone();
    menu_of("sliders", "Display options", false, &list, move || {
        let mut flags = [true; 6];
        show.iter().zip(flags.iter_mut()).for_each(|(c, on)| *on = c.is_active());
        let new = (
            flags,
            backlog.is_active(),
            subtasks.is_active(),
            groups.selected() as usize,
            density.selected() == 1,
            cards.selected() == 1,
            DAYS[(done.selected() as usize).min(2)],
        );
        let old = {
            let s = a.st.borrow();
            (s.show, s.backlog_column, s.subtask_cards, s.swimlanes, s.dense, s.solid, s.done_days)
        };
        if new != old {
            {
                let mut s = a.st.borrow_mut();
                (s.show, s.backlog_column, s.subtask_cards, s.swimlanes, s.dense, s.solid, s.done_days) = new;
            }
            a.save_settings();
            a.refresh();
        }
    })
}

fn items_bar(app: &A, s: &State) -> gtk::Box {
    let mut trailing: Vec<gtk::Widget> = Vec::new();
    // One module's items, opened from the sidebar or the Modules page, or a saved view: its name, and a
    // way back.
    if let Some(view) = crate::views::open(s) {
        let a = app.clone();
        let row = ui::hbox(6);
        if view.is_partial {
            row.append(&ui::tinted("alert", "warn", 16));
        }
        row.append(&ui::lbl(&view.name, ""));
        row.append(&ui::glyph(Glyph::Icon("close"), 12));
        let tip = if view.is_partial { crate::views::PARTIAL } else { "Show every work item" };
        trailing.push(ui::button(&row, "pill on", tip, move || a.go(View::Items)).upcast());
    } else if let Some(module) = s.modules.iter().find(|m| s.filter.module_ids.as_slice() == [m.id.clone()]) {
        let a = app.clone();
        let row = ui::hbox(6);
        row.append(&ui::lbl(&module.name, ""));
        row.append(&ui::glyph(Glyph::Icon("close"), 12));
        trailing.push(ui::button(&row, "pill on", "Show every work item", move || a.go(View::Items)).upcast());
    }
    if !s.github_problem.is_empty() {
        let a = app.clone();
        let row = ui::hbox(6);
        row.append(&ui::tinted("alert", "warn", 16));
        if !s.compact {
            row.append(&ui::lbl("GitHub isn’t syncing", ""));
        }
        let tip = format!("GitHub isn’t syncing. {}", dialogs::github::plain(&s.github_problem).0);
        let open = move || {
            if let Some(project) = a.project() {
                dialogs::github::repository(&a, None, &project);
            }
        };
        trailing.push(ui::button(&row, "pill", &tip, open).upcast());
    }
    for (list, icon, title) in [(false, "kanban", "Kanban"), (true, "list", "List")] {
        let a = app.clone();
        let row = ui::hbox(6);
        row.append(&ui::icon(icon));
        if !s.compact {
            row.append(&ui::lbl(title, ""));
        }
        let class = if s.list == list { "pill on" } else { "pill" };
        trailing.push(ui::button(&row, class, title, move || a.set_list(list)).upcast());
    }
    trailing.push(filter_menu(app, s).upcast());
    trailing.push(display_menu(app, s).upcast());
    let a = app.clone();
    trailing.push(ui::text_button("Add work item", "pill primary", move || dialogs::new_task(&a, None)).upcast());
    let hidden = |l: &&Lane| !s.list && !s.backlog_column && l.status == TaskStatus::Backlog;
    let count = s.lanes.iter().filter(|l| !hidden(l)).map(|lane| shown(s, lane).len()).sum();
    bar("layers", "Work items", count, trailing)
}

// A multi-label card can occur in several rows. Replace only the label it was dragged from.
fn row_change(source: Option<SwimlaneMove>, mut target: Option<SwimlaneMove>) -> Option<SwimlaneMove> {
    if source == target {
        return None;
    }
    if let (Some(SwimlaneMove::Label { to_label_id, .. }), Some(SwimlaneMove::Label { from_label_id, .. })) =
        (source, &mut target)
    {
        *from_label_id = to_label_id;
    }
    target
}

#[test]
fn dragging_between_labels_replaces_only_the_source_label() {
    let label = |id: &str| Some(SwimlaneMove::Label { from_label_id: None, to_label_id: Some(id.into()) });
    assert_eq!(row_change(label("a"), label("a")), None);
    assert_eq!(
        row_change(label("a"), label("b")),
        Some(SwimlaneMove::Label { from_label_id: Some("a".into()), to_label_id: Some("b".into()) })
    );
}

fn swimlanes(s: &State) -> Vec<(String, SwimlaneMove)> {
    use SwimlaneMove::*;
    match s.swimlanes {
        1 => s
            .modules
            .iter()
            .map(|m| (m.name.clone(), Module { module_id: Some(m.id.clone()) }))
            .chain([("No module".into(), Module { module_id: None })])
            .collect(),
        2 => ui::PRIOS.into_iter().map(|priority| (ui::prio_title(priority).into(), Priority { priority })).collect(),
        3 => s
            .labels
            .iter()
            .map(|l| (l.name.clone(), Label { from_label_id: None, to_label_id: Some(l.id.clone()) }))
            .chain([("No label".into(), Label { from_label_id: None, to_label_id: None })])
            .collect(),
        _ => Vec::new(),
    }
}

fn in_row(task: &TaskItem, row: &SwimlaneMove) -> bool {
    match row {
        SwimlaneMove::Module { module_id } => task.module_id == *module_id,
        SwimlaneMove::Priority { priority } => task.priority == *priority,
        SwimlaneMove::Label { to_label_id: Some(id), .. } => task.label_ids.contains(id),
        SwimlaneMove::Label { to_label_id: None, .. } => task.label_ids.is_empty(),
    }
}

fn grouped_board(app: &A, s: &State, project: &Project) -> gtk::Widget {
    let lanes: Vec<_> = s
        .lanes
        .iter()
        .filter(|l| s.backlog_column || l.status != TaskStatus::Backlog)
        .map(|lane| (lane, shown(s, lane)))
        .collect();
    let content = ui::vbox(12);
    content.set_margin_top(14);
    content.set_margin_start(14);
    content.set_margin_end(14);
    let headers = ui::hbox(14);
    headers.set_homogeneous(true);
    for (lane, tasks) in &lanes {
        let (a, id) = (app.clone(), lane.id.clone());
        let header = lane_header(app, s, lane, tasks.len(), move || dialogs::new_task(&a, Some(id.clone())));
        header.set_width_request(304);
        headers.append(&header);
    }
    content.append(&headers);
    let rows = ui::vbox(12);
    rows.set_margin_bottom(14);
    for (title, row) in swimlanes(s) {
        let cells = ui::hbox(14);
        cells.set_homogeneous(true);
        let mut count = 0;
        for (lane, tasks) in &lanes {
            let visible: Vec<_> = tasks.iter().copied().filter(|task| in_row(task, &row)).collect();
            count += visible.len();
            let cell = ui::vbox(0);
            cell.add_css_class("ob-lane");
            cell.set_size_request(304, 52);
            if visible.is_empty() {
                cell.append(&ui::lbl("Empty", "dim small"));
            }
            cell.append(&lane_cards(app, s, &project.key, lane, &visible, &cell, Some(row.clone())));
            cells.append(&cell);
        }
        cells.set_margin_top(6);
        let key = (project.id.clone(), row);
        let expander = gtk::Expander::new(None);
        let label = ui::hbox(8);
        label.append(&ui::lbl(&title, "strong"));
        label.append(&ui::lbl(&count.to_string(), "count"));
        expander.set_label_widget(Some(&label));
        expander.set_child(Some(&cells));
        expander.set_expanded(!s.collapsed_rows.contains(&key));
        let weak = Rc::downgrade(app);
        expander.connect_expanded_notify(move |expander| {
            if let Some(a) = weak.upgrade() {
                let mut s = a.st.borrow_mut();
                if expander.is_expanded() {
                    s.collapsed_rows.retain(|item| item != &key);
                } else {
                    s.collapsed_rows.push(key.clone());
                }
            }
        });
        rows.append(&expander);
    }
    let vertical = scrolled(app, "swimlanes", &rows);
    vertical.set_vexpand(true);
    content.append(&vertical);
    gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hadjustment(&app.adjustment("board"))
        .child(&content)
        .build()
        .upcast()
}

fn board(app: &A, s: &State, project: &Project) -> gtk::Widget {
    if s.swimlanes != 0 {
        return grouped_board(app, s, project);
    }
    let lanes = ui::hbox(14);
    lanes.set_margin_top(14);
    lanes.set_margin_bottom(14);
    lanes.set_margin_start(14);
    lanes.set_margin_end(14);
    for lane in s.lanes.iter().filter(|l| s.backlog_column || l.status != TaskStatus::Backlog) {
        lanes.append(&column(app, s, &project.key, lane));
    }
    gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hadjustment(&app.adjustment("board"))
        .child(&lanes)
        .build()
        .upcast()
}

/// One work item as a line: type, id, title, then its chips.
pub(crate) fn line(app: &A, s: &State, key: &str, task: &TaskItem, extra: Option<&gtk::Widget>) -> gtk::Box {
    let row = ui::tab_stop(gtk::Orientation::Horizontal, 10);
    row.add_css_class("ob-lrow");
    if s.selected.as_ref() == Some(&task.id) {
        row.add_css_class("ob-sel");
    }
    row.append(&ui::glyph(Glyph::Kind(task.kind), 16));
    let id = ui::lbl(&task_id(key, task), "dim");
    id.set_width_chars(8);
    row.append(&id);
    let title = ui::lbl(&task.title, if task.status == TaskStatus::Done { "dim" } else { "" });
    title.set_hexpand(true);
    row.append(&title);
    if let Some(dot) = crate::news::dot(app, s, &task.id) {
        row.append(&dot);
    }
    for (chip, _) in chips(app, s, task, false) {
        row.append(&chip);
    }
    if let Some(person) = crate::people::assignee(s, task) {
        row.append(&crate::people::avatar(person, 20));
    }
    if let Some(extra) = extra {
        row.append(extra);
    }
    let (a, t) = (app.clone(), task.clone());
    ui::on_click(&row, move || a.open_task(&t));
    row
}

fn list(app: &A, s: &State, project: &Project) -> gtk::Widget {
    let body = ui::vbox(0);
    body.set_margin_start(18);
    body.set_margin_end(18);
    for lane in &s.lanes {
        let tasks = shown(s, lane);
        let head = ui::hbox(8);
        head.add_css_class("ob-sep");
        head.set_margin_top(14);
        head.append(&ui::glyph(Glyph::Status(lane.status), 16));
        head.append(&ui::lbl(&lane.name, "strong"));
        head.append(&ui::lbl(&tasks.len().to_string(), "dim small"));
        head.append(&ui::spacer());
        let (a, lane_id) = (app.clone(), lane.id.clone());
        head.append(&ui::button(&ui::icon("plus"), "bare", "New work item here", move || {
            dialogs::new_task(&a, Some(lane_id.clone()))
        }));
        body.append(&head);
        for task in tasks {
            let row = line(app, s, &project.key, task, None);
            let (a, t, target) = (app.clone(), task.clone(), row.clone());
            ui::on_right_click(&row, move |x, y| ui::context_menu(&target, x, y, task_items(&a, &t)));
            body.append(&row);
        }
    }
    scrolled(app, "list", &body)
}

pub(crate) fn block(icon: &'static str, title: &str) -> gtk::Box {
    let block = ui::vbox(4);
    block.add_css_class("ob-block");
    block.set_hexpand(true);
    block.set_valign(gtk::Align::Start);
    let head = ui::hbox(8);
    head.set_margin_bottom(6);
    head.append(&ui::icon(icon));
    head.append(&ui::lbl(title, "strong"));
    block.append(&head);
    block
}

fn home(app: &A, s: &State) -> gtk::Widget {
    let body = ui::vbox(20);
    body.set_margin_top(36);
    body.set_margin_bottom(36);
    body.set_margin_start(if s.compact { 20 } else { 48 });
    body.set_margin_end(if s.compact { 20 } else { 48 });
    let now = glib::DateTime::now_local().ok();
    let greeting = match now.as_ref().map(|n| n.hour()).unwrap_or(12) {
        5..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    };
    let title = ui::vbox(2);
    title.append(&ui::lbl(greeting, "h1"));
    let date = now.and_then(|n| n.format("%A, %B %-d, %Y").ok()).map(|d| d.to_string()).unwrap_or_default();
    title.append(&ui::lbl(&date, "dim"));
    body.append(&title);

    // Only once something is theirs: a board of one person's looks as it always did.
    let mine = app.store.my_tasks().unwrap_or_default();
    if !mine.is_empty() {
        let block = block("person", "My tasks");
        for task in &mine {
            let Some(project) = s.projects.iter().find(|p| p.id == task.project_id) else { continue };
            let tile = ui::project_tile(project, 18);
            tile.set_tooltip_text(Some(&project.name));
            block.append(&line(app, s, &project.key, task, Some(&tile)));
        }
        body.append(&block);
    }

    let (today, week) = (ui::today(), ui::end_of_this_week());
    let all: Vec<(Project, Vec<TaskItem>)> =
        s.projects.iter().map(|p| (p.clone(), app.store.tasks(p.id.clone()).unwrap_or_default())).collect();
    let (overdue, due_week, doing) =
        (block("alert", "Overdue"), block("calendar", "Due this week"), block("half", "In progress"));
    let mut counts = [0, 0, 0];
    for (project, tasks) in &all {
        for task in tasks {
            let due = task.due_date.as_deref();
            let open = task.status != TaskStatus::Done;
            let lists = [
                (is_overdue(task, &today), &overdue),
                (open && due.is_some_and(|d| d >= today.as_str() && d <= week.as_str()), &due_week),
                (task.status == TaskStatus::Doing, &doing),
            ];
            for (index, (wanted, target)) in lists.into_iter().enumerate() {
                if wanted {
                    let tile: gtk::Widget = ui::project_tile(project, 18).upcast();
                    tile.set_tooltip_text(Some(&project.name));
                    target.append(&line(app, s, &project.key, task, Some(&tile)));
                    counts[index] += 1;
                }
            }
        }
    }
    for (count, target) in counts.into_iter().zip([&overdue, &due_week, &doing]) {
        if count == 0 {
            target.append(&ui::lbl("Nothing here.", "dim"));
        }
    }
    let top = gtk::Box::new(if s.compact { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, 20);
    top.set_homogeneous(!s.compact);
    top.append(&overdue);
    top.append(&due_week);
    body.append(&top);
    body.append(&doing);

    let projects = block("layers", "Projects");
    let mut row = ui::hbox(14);
    for (index, (project, tasks)) in all.iter().enumerate() {
        if index > 0 && index % 3 == 0 {
            projects.append(&row);
            row = ui::hbox(14);
            row.set_margin_top(10);
        }
        let done = tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
        let tile = ui::tab_stop(gtk::Orientation::Vertical, 10);
        tile.add_css_class("ob-inner");
        tile.set_size_request(260, -1);
        let name = ui::hbox(10);
        name.append(&ui::project_tile(project, 26));
        let label = ui::lbl(&project.name, "strong");
        label.set_hexpand(true);
        name.append(&label);
        name.append(&ui::lbl(&project.key, "dim small"));
        tile.append(&name);
        tile.append(&progress(done, tasks.len()));
        let numbers = ui::hbox(0);
        numbers.append(&ui::lbl(&format!("{} open", tasks.len() - done), "dim small"));
        numbers.append(&ui::spacer());
        numbers.append(&ui::lbl(&percent(done, tasks.len()), "dim small"));
        tile.append(&numbers);
        let (a, pid) = (app.clone(), project.id.clone());
        ui::on_click(&tile, move || a.open_project(&pid));
        row.append(&tile);
    }
    projects.append(&row);
    if all.is_empty() {
        let a = app.clone();
        let create = ui::text_button("New project", "pill primary", move || dialogs::edit_project(&a, None));
        let row = ui::hbox(8);
        row.append(&create);
        row.append(&from_github(app));
        projects.append(&row);
    }
    body.append(&projects);
    let page = scrolled(app, "home", &body);
    page.set_vexpand(true);
    page
}

fn from_github(app: &A) -> gtk::Button {
    let a = app.clone();
    ui::text_button("Add from GitHub…", "pill", move || dialogs::github::add_project(&a))
}

fn welcome(app: &A) -> gtk::Box {
    let body = ui::vbox(12);
    body.set_valign(gtk::Align::Center);
    body.set_halign(gtk::Align::Center);
    body.set_vexpand(true);
    body.append(&ui::lbl("No projects yet", "h1"));
    body.append(&ui::lbl("A project holds a board, its modules, and its labels.", "dim"));
    let a = app.clone();
    let create = ui::text_button("New project", "pill primary", move || dialogs::edit_project(&a, None));
    create.set_halign(gtk::Align::Center);
    body.append(&create);
    let add = from_github(app);
    add.set_halign(gtk::Align::Center);
    body.append(&add);
    let a = app.clone();
    let join = ui::text_button("Join a shared project…", "pill", move || dialogs::share::join(&a, ""));
    join.set_halign(gtk::Align::Center);
    body.append(&join);
    body
}

fn padded() -> gtk::Box {
    let body = ui::vbox(14);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body
}

fn overview(s: &State) -> gtk::Widget {
    let body = padded();
    let done = s.tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
    let today = ui::today();
    let summary = block("grid", "Progress");
    let numbers = ui::hbox(10);
    let bar = progress(done, s.tasks.len());
    bar.set_hexpand(true);
    numbers.append(&bar);
    numbers.append(&ui::lbl(&percent(done, s.tasks.len()), "strong"));
    summary.append(&numbers);
    summary.append(&ui::lbl(
        &format!(
            "{} open, {} done, {} overdue",
            s.tasks.len() - done,
            done,
            s.tasks.iter().filter(|t| is_overdue(t, &today)).count()
        ),
        "dim",
    ));
    body.append(&summary);

    let lanes = block("kanban", "Lanes");
    for lane in &s.lanes {
        let count = s.tasks.iter().filter(|t| t.lane_id == lane.id).count();
        let row = ui::hbox(10);
        row.set_margin_top(4);
        row.append(&ui::glyph(Glyph::Status(lane.status), 16));
        let name = ui::lbl(&lane.name, "");
        name.set_width_chars(16);
        row.append(&name);
        let bar = progress(count, s.tasks.len());
        bar.set_hexpand(true);
        row.append(&bar);
        let number = ui::lbl(&count.to_string(), "dim");
        number.set_width_chars(4);
        number.set_xalign(1.0);
        row.append(&number);
        lanes.append(&row);
    }
    body.append(&lanes);
    body.upcast()
}

fn modules(app: &A, s: &State) -> gtk::Widget {
    let body = padded();
    if s.modules.is_empty() {
        body.append(&ui::lbl("A module groups work items into a larger piece of work.", "dim"));
    }
    for module in &s.modules {
        let tasks: Vec<&TaskItem> = s.tasks.iter().filter(|t| t.module_id.as_ref() == Some(&module.id)).collect();
        let done = tasks.iter().filter(|t| t.status == TaskStatus::Done).count();
        let card = ui::vbox(8);
        card.add_css_class("ob-block");
        let head = ui::hbox(10);
        head.append(&ui::icon("cube"));
        head.append(&ui::lbl(&module.name, "strong"));
        head.append(&ui::lbl(&module.description, "dim"));
        head.append(&ui::spacer());
        head.append(&ui::lbl(&format!("{} open", tasks.len() - done), "dim small"));

        let pinned = s.pins.iter().any(|p| p.kind == PinKind::Module && p.item_id == module.id);
        let mut items = Vec::new();
        let (a, id) = (app.clone(), module.id.clone());
        items.push(ui::item("Show work items", move || a.show_items(Filter::module(&id))));
        let (a, id) = (app.clone(), module.id.clone());
        items.push(ui::item(if pinned { "Unpin" } else { "Pin to sidebar" }, move || {
            a.toggle_pin(PinKind::Module, &id, pinned)
        }));
        if s.folder.is_some() {
            let (a, id) = (app.clone(), module.id.clone());
            items.push(ui::item("Add to Queue…", move || crate::queue::add_module(&a, &id)));
        }
        for (title, describe) in [("Rename…", false), ("Description…", true)] {
            let (a, m) = (app.clone(), module.clone());
            items.push(ui::item(title, move || {
                let (b, m) = (a.clone(), m.clone());
                let current = if describe { m.description.clone() } else { m.name.clone() };
                dialogs::prompt(&a, title.trim_end_matches('…'), &current, move |text| {
                    let mut edited = m.clone();
                    if describe {
                        edited.description = text
                    } else {
                        edited.name = text
                    }
                    b.act(b.store.update_module(edited));
                });
            }));
        }
        let (a, id, name) = (app.clone(), module.id.clone(), module.name.clone());
        items.push(ui::item("Delete…", move || {
            let (b, id) = (a.clone(), id.clone());
            dialogs::confirm(
                &a,
                &format!("Delete the module “{name}”?"),
                "Its work items stay.",
                "Delete",
                move || {
                    b.act(b.store.delete_module(id.clone()));
                },
            );
        }));
        head.append(&ui::menu_button(&ui::icon("dots"), "Module", items));
        card.append(&head);
        card.append(&progress(done, tasks.len()));
        body.append(&card);
    }
    scrolled(app, "modules", &body)
}

fn labels(app: &A, s: &State) -> gtk::Widget {
    let body = padded();
    if s.labels.is_empty() {
        body.append(&ui::lbl("Labels mark work items across the board.", "dim"));
    }
    for label in &s.labels {
        let count = s.tasks.iter().filter(|t| t.label_ids.contains(&label.id)).count();
        let row = ui::hbox(10);
        row.add_css_class("ob-block");
        row.append(&ui::glyph(Glyph::Dot(Rgb::token(&label.color)), 14));
        row.append(&ui::lbl(&label.name, "strong"));
        row.append(&ui::spacer());
        row.append(&ui::lbl(&format!("{count} work items"), "dim small"));
        let mut items = Vec::new();
        let (a, l) = (app.clone(), label.clone());
        items.push(ui::item("Rename…", move || {
            let (b, l) = (a.clone(), l.clone());
            dialogs::prompt(&a, "Rename label", &l.name.clone(), move |name| {
                b.act(b.store.update_label(openboard_core::TaskLabel { name, ..l.clone() }));
            });
        }));
        for token in ui::TOKENS.iter().filter(|token| **token != label.color) {
            let (a, l) = (app.clone(), label.clone());
            let mut title = token.to_string();
            title[..1].make_ascii_uppercase();
            items.push(ui::item(&title, move || {
                a.act(a.store.update_label(openboard_core::TaskLabel { color: token.to_string(), ..l.clone() }));
            }));
        }
        let (a, id, name) = (app.clone(), label.id.clone(), label.name.clone());
        items.push(ui::item("Delete…", move || {
            let (b, id) = (a.clone(), id.clone());
            dialogs::confirm(
                &a,
                &format!("Delete the label “{name}”?"),
                "Work items lose it.",
                "Delete",
                move || {
                    b.act(b.store.delete_label(id.clone()));
                },
            );
        }));
        row.append(&ui::menu_button(&ui::icon("dots"), "Label", items));
        body.append(&row);
    }
    scrolled(app, "labels", &body)
}

fn archived(app: &A, project: &Project) -> gtk::Widget {
    let body = padded();
    let tasks = app.store.archived_tasks(project.id.clone()).unwrap_or_default();
    if tasks.is_empty() {
        body.append(&ui::lbl("No archived work items.", "dim"));
    }
    for task in &tasks {
        let row = ui::hbox(10);
        row.add_css_class("ob-lrow");
        row.append(&ui::glyph(Glyph::Kind(task.kind), 16));
        row.append(&ui::lbl(&task_id(&project.key, task), "dim"));
        let title = ui::lbl(&task.title, "");
        title.set_hexpand(true);
        row.append(&title);
        let (a, id) = (app.clone(), task.id.clone());
        row.append(&ui::text_button("Restore", "pill", move || {
            a.act(a.store.restore_task(id.clone()));
        }));
        let (a, id, name) = (app.clone(), task.id.clone(), task.title.clone());
        row.append(&ui::text_button("Delete…", "pill", move || {
            let (b, id) = (a.clone(), id.clone());
            dialogs::confirm(&a, &format!("Delete “{name}”?"), "This can't be undone.", "Delete", move || {
                b.act(b.store.delete_task(id.clone()));
            });
        }));
        body.append(&row);
    }
    scrolled(app, "archived", &body)
}

#[cfg(test)]
mod subtask_cards {
    use super::*;

    #[test]
    fn an_open_subtask_keeps_its_card_when_its_parent_can_be_out_of_sight() {
        let store = openboard_core::ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Website".into()).unwrap();
        let lanes = store.lanes(project.id).unwrap();
        let item = |status| {
            let lane = lanes.iter().find(|lane| lane.status == status).unwrap();
            store.create_task(lane.id.clone(), "Item".into(), false).unwrap()
        };
        let (backlog, todo) = (item(TaskStatus::Backlog), item(TaskStatus::Todo));
        let (doing, done) = (item(TaskStatus::Doing), item(TaskStatus::Done));
        assert!(stands_for(&doing, &todo) && stands_for(&todo, &done) && stands_for(&done, &done));
        assert!(!stands_for(&done, &todo) && !stands_for(&backlog, &doing));
    }
}
