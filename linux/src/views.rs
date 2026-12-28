//! Saved views: a filter with a name, in the sidebar. One of a project opens its board or list with the
//! filter on; one of all projects has a page of its own, since no board holds them together.

use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::Project;
use openboard_core::views::{SavedView, TaskFilter};

use crate::ui::{self, Item};
use crate::{A, State, View, dialogs, pages};

/// Why a view may show less than it did.
pub const PARTIAL: &str = "A label, module, or person of this view is gone. Set its filter again, or delete it.";

/// The view that is open: its filter is on, or its page shows.
pub fn open(s: &State) -> Option<&SavedView> {
    match s.view {
        View::Saved => s.views.iter().find(|view| Some(&view.id) == s.saved.as_ref()),
        View::Items if s.filter.is_active() => {
            s.views.iter().find(|view| view.project_id.is_some() && view.filter.is_same(&s.filter))
        }
        _ => None,
    }
}

pub fn show(app: &A, view: &SavedView) {
    {
        let mut s = app.st.borrow_mut();
        match &view.project_id {
            Some(project) => {
                s.pid = project.clone();
                (s.view, s.filter, s.list) = (View::Items, view.filter.clone(), view.is_list);
            }
            None => {
                (s.view, s.filter, s.saved) = (View::Saved, TaskFilter::default(), Some(view.id.clone()));
                s.selected = None;
            }
        }
    }
    app.refresh();
}

/// The filter as a view of all projects can keep it: the person here is "me" in every project.
fn for_all_projects(app: &A, filter: &TaskFilter) -> Option<TaskFilter> {
    let mut filter = filter.clone();
    let s = app.st.borrow();
    for person in &mut filter.people {
        if s.people.iter().any(|member| member.is_me && &member.id == person) {
            *person = "me".into();
        }
    }
    let is_anywhere = filter.label_ids.is_empty()
        && filter.module_ids.is_empty()
        && filter.people.iter().all(|person| person.is_empty() || person == "me");
    is_anywhere.then_some(filter)
}

/// Asks for a name, and for which projects, and saves the filter that is on.
pub fn save(app: &A) {
    let (filter, pid, is_list) = {
        let s = app.st.borrow();
        if s.view != View::Items || !s.filter.is_active() {
            drop(s);
            return app.error("Set a filter on a board first, then save it as a view.");
        }
        (s.filter.clone(), s.pid.clone(), s.list)
    };
    let everywhere = for_all_projects(app, &filter);
    let options: &[&str] = if everywhere.is_some() { &["This project", "All projects"] } else { &["This project"] };
    let a = app.clone();
    dialogs::name_view(app, options, move |name, choice| {
        let (project_id, filter) = match (&everywhere, choice) {
            (Some(everywhere), 1) => (None, everywhere.clone()),
            _ => (Some(pid.clone()), filter.clone()),
        };
        let view = SavedView { id: String::new(), project_id, name, filter, is_list, is_partial: false };
        let saved = a.store.save_view(view);
        if let Ok(view) = &saved {
            show(&a, view);
        }
        saved.map(|_| ()).map_err(|error| error.to_string())
    });
}

fn items(app: &A, view: &SavedView) -> Vec<Item> {
    let mut items = Vec::new();
    let (a, one) = (app.clone(), view.clone());
    items.push(ui::item("Rename…", move || {
        let (b, view) = (a.clone(), one.clone());
        dialogs::prompt(&a, "Rename view", &one.name, move |name| {
            b.act(b.store.save_view(SavedView { name, ..view.clone() }));
        });
    }));
    let current = {
        let s = app.st.borrow();
        let is_other = s.view == View::Items && s.filter.is_active() && !view.filter.is_same(&s.filter);
        (is_other && view.project_id.as_ref() == Some(&s.pid)).then(|| (s.filter.clone(), s.list))
    };
    if let Some((filter, is_list)) = current {
        let (a, one) = (app.clone(), view.clone());
        items.push(ui::item("Use the filter that is on", move || {
            a.act(a.store.save_view(SavedView { filter: filter.clone(), is_list, ..one.clone() }));
        }));
    }
    let places: Vec<String> = {
        let s = app.st.borrow();
        s.views.iter().filter(|other| other.project_id == view.project_id).map(|other| other.id.clone()).collect()
    };
    let at = places.iter().position(|id| *id == view.id).unwrap_or(0);
    for (title, to) in [("Move up", at.wrapping_sub(1)), ("Move down", at + 1)] {
        if to < places.len() {
            let (a, id) = (app.clone(), view.id.clone());
            items.push(ui::item(title, move || {
                a.act(a.store.move_view(id.clone(), to as u32));
            }));
        }
    }
    let (a, one) = (app.clone(), view.clone());
    items.push(ui::item("Delete view…", move || {
        let (b, id) = (a.clone(), one.id.clone());
        let detail = "The work items it shows stay as they are.";
        dialogs::confirm(&a, &format!("Delete the view “{}”?", one.name), detail, "Delete", move || {
            if b.st.borrow().saved.as_ref() == Some(&id) {
                let mut s = b.st.borrow_mut();
                (s.saved, s.view) = (None, View::Home);
            }
            b.act(b.store.delete_view(id.clone()));
        });
    }));
    items
}

/// The views in the sidebar, those of all projects last.
pub fn sidebar(app: &A, s: &State, list: &gtk::Box) {
    if !s.views.is_empty() {
        list.append(&ui::lbl("Views", "section"));
    }
    let open = open(s).map(|view| view.id.as_str());
    for view in &s.views {
        let trailing = if view.project_id.is_none() { "All projects" } else { "" };
        let icon = if view.is_partial { "alert" } else { "filter" };
        let (a, one) = (app.clone(), view.clone());
        let is_open = open == Some(view.id.as_str());
        let row = crate::sidebar::row(&ui::icon(icon), &view.name, trailing, is_open, move || show(&a, &one));
        if view.is_partial {
            row.set_tooltip_text(Some(PARTIAL));
        }
        let (a, one, target) = (app.clone(), view.clone(), row.clone());
        ui::on_right_click(&row, move |x, y| ui::context_menu(&target, x, y, items(&a, &one)));
        list.append(&row);
    }
}

/// What a view of all projects shows now, project by project.
pub fn page(app: &A, s: &State) -> gtk::Widget {
    let body = ui::vbox(20);
    body.set_margin_top(36);
    body.set_margin_bottom(36);
    body.set_margin_start(if s.compact { 20 } else { 48 });
    body.set_margin_end(if s.compact { 20 } else { 48 });
    let Some(view) = open(s) else {
        body.append(&ui::lbl("This view was deleted.", "dim"));
        return body.upcast();
    };
    let found = app.store.view_tasks(view.id.clone()).unwrap_or_default();
    let title = ui::vbox(2);
    title.append(&ui::lbl(&view.name, "h1"));
    let count = if found.len() == 1 { "1 work item".into() } else { format!("{} work items", found.len()) };
    title.append(&ui::lbl(&format!("{count} in all projects"), "dim"));
    body.append(&title);
    if view.is_partial {
        body.append(&ui::wrapped(PARTIAL, "dim", 60));
    }
    for tasks in found.chunk_by(|one, next| one.project_id == next.project_id) {
        let Some(project) = s.projects.iter().find(|project| project.id == tasks[0].project_id) else { continue };
        body.append(&of_project(app, s, project, tasks));
    }
    if found.is_empty() {
        body.append(&ui::lbl("Nothing matches right now.", "dim"));
    }
    let page = pages::scrolled(app, "saved-view", &body);
    page.set_vexpand(true);
    page
}

fn of_project(app: &A, s: &State, project: &Project, tasks: &[openboard_core::TaskItem]) -> gtk::Box {
    let block = pages::block("layers", &project.name);
    for task in tasks {
        let status = ui::glyph(ui::Glyph::Status(task.status), 16);
        block.append(&pages::line(app, s, &project.key, task, Some(status.upcast_ref())));
    }
    block
}
