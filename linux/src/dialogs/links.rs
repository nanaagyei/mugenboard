//! Manage dependencies separately from the agent's own session state.
use super::modal;
use std::collections::HashMap;
use std::rc::Rc;

use crate::ui::Glyph;
use crate::{A, ui};
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::{LinkKind, ProjectStore, TaskItem};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const NAMES: [&str; 4] = ["Blocks", "Blocked by", "Relates to", "Evidence"];

fn add(store: &ProjectStore, id: &str, choice: u32, input: &str) -> Result<()> {
    let text = input.trim();
    if choice == 3 {
        store.create_item_link(id.into(), LinkKind::Evidence, None, Some(text.into()))?;
        return Ok(());
    }
    let other = match by_id(store, text)? {
        Some(task) => task.id,
        None => matches(store, id, text)?.into_iter().next().ok_or("No work item has these words.")?.id,
    };
    link(store, id, choice, other)
}

/// The item with an ID such as WEB-12.
fn by_id(store: &ProjectStore, text: &str) -> Result<Option<TaskItem>> {
    let Some((key, number)) = text.rsplit_once('-') else { return Ok(None) };
    let Ok(number) = number.parse::<i64>() else { return Ok(None) };
    let project = store.projects(false)?.into_iter().find(|p| p.key.eq_ignore_ascii_case(key));
    let Some(project) = project else { return Ok(None) };
    Ok(store.tasks(project.id)?.into_iter().find(|t| t.number == number))
}

/// Other items with these words, best first.
fn matches(store: &ProjectStore, id: &str, text: &str) -> Result<Vec<TaskItem>> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut found = store.search_tasks(text.trim().into(), 7)?;
    found.retain(|task| task.id != id);
    found.truncate(6);
    Ok(found)
}

fn link(store: &ProjectStore, id: &str, choice: u32, other: String) -> Result<()> {
    let (from, kind, to) = match choice {
        0 => (id.into(), LinkKind::Blocks, other),
        1 => (other, LinkKind::Blocks, id.into()),
        2 => (id.into(), LinkKind::Relates, other),
        _ => return Err("Select a relation.".into()),
    };
    store.create_item_link(from, kind, Some(to), None)?;
    Ok(())
}

pub(crate) fn show(app: &A) {
    let selected = app.st.borrow().selected.clone();
    let Some(id) = selected else {
        app.error("Select a work item first.");
        return;
    };
    if let Err(err) = dialog(app, &id) {
        app.error(&err.to_string());
    }
}

/// Opens the window anew, with the links as they are now.
fn again(app: &A, window: &glib::WeakRef<gtk::Window>) {
    if let Some(window) = window.upgrade() {
        window.close();
    }
    app.refresh();
    show(app);
}

fn dialog(app: &A, id: &str) -> Result<()> {
    let task = app.store.task(id.into())?.ok_or("Work item not found.")?;
    let projects = app.store.projects(true)?;
    let project = projects.iter().find(|p| p.id == task.project_id).ok_or("Project not found.")?;
    let links = app.store.item_links(Some(id.into()))?;
    let (window, body) = modal(app, "Work item links", 560);
    body.append(&ui::wrapped(&format!("{}-{}  {}", project.key, task.number, task.title), "strong", 58));
    let choices = gtk::DropDown::from_strings(&NAMES);
    let input = gtk::Entry::new();
    input.set_hexpand(true);
    input.set_placeholder_text(Some("Search by ID or words"));
    let entry = input.clone();
    choices.connect_selected_notify(move |c| {
        let evidence = c.selected() == 3;
        entry.set_placeholder_text(Some(if evidence { "URL or file path" } else { "Search by ID or words" }));
    });
    let error = ui::wrapped("", "dim", 58);
    error.set_visible(false);
    let row = ui::hbox(6);
    row.append(&choices);
    row.append(&input);
    let button = gtk::Button::with_label("Add link");
    button.add_css_class("ob-pill");
    button.add_css_class("ob-primary");
    row.append(&button);
    body.append(&row);
    let found = ui::vbox(2);
    body.append(&found);
    body.append(&error);
    let (a, weak, key, msg, kinds) = (app.clone(), window.downgrade(), id.to_owned(), error.clone(), choices.clone());
    let keys: HashMap<String, String> = projects.iter().map(|p| (p.id.clone(), p.key.clone())).collect();
    let look = Rc::new(move |text: &str| {
        ui::clear(&found);
        if kinds.selected() == 3 {
            return;
        }
        for task in matches(&a.store, &key, text).unwrap_or_default() {
            let line = ui::hbox(8);
            line.append(&ui::glyph(Glyph::Status(task.status), 14));
            let project = keys.get(&task.project_id).map(String::as_str).unwrap_or_default();
            line.append(&ui::lbl(&crate::pages::task_id(project, &task), "dim small"));
            let title = ui::lbl(&task.title, "");
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.append(&title);
            let (a, weak, key, msg, kinds) = (a.clone(), weak.clone(), key.clone(), msg.clone(), kinds.clone());
            found.append(&ui::button(&line, "bare", "Link this item", move || {
                match link(&a.store, &key, kinds.selected(), task.id.clone()) {
                    Ok(()) => again(&a, &weak),
                    Err(error) => {
                        msg.set_text(&error.to_string());
                        msg.set_visible(true);
                    }
                }
            }));
        }
    });
    let search = look.clone();
    input.connect_changed(move |input| search(&input.text()));
    let typed = input.clone();
    choices.connect_selected_notify(move |_| look(&typed.text()));
    let (a, weak, key, msg) = (app.clone(), window.downgrade(), id.to_owned(), error.clone());
    input.set_activates_default(true);
    window.set_default_widget(Some(&button));
    button.connect_clicked(move |_| match add(&a.store, &key, choices.selected(), &input.text()) {
        Ok(()) => {
            again(&a, &weak);
        }
        Err(e) => {
            msg.set_text(&e.to_string());
            msg.set_visible(true);
        }
    });
    let list = ui::vbox(8);
    if links.is_empty() {
        list.append(&ui::lbl("No links yet.", "dim"));
    }
    for link in links {
        let row = ui::hbox(6);
        let outgoing = link.source_item == id;
        let relation = match link.kind {
            LinkKind::Blocks if outgoing => NAMES[0],
            LinkKind::Blocks => NAMES[1],
            LinkKind::Relates => NAMES[2],
            LinkKind::Evidence => NAMES[3],
        };
        let label = ui::lbl(relation, "dim");
        label.set_width_chars(11);
        row.append(&label);
        if let Some(reference) = link.target_ref {
            let text = ui::wrapped(&reference, "", 30);
            text.set_selectable(true);
            text.set_hexpand(true);
            row.append(&text);
            let clipboard = app.win.clipboard();
            row.append(&ui::text_button("Copy", "pill", move || clipboard.set_text(&reference)));
        } else if let Some(other) = link.target_item {
            let target = if outgoing { other } else { link.source_item };
            let item = app.store.task(target.clone())?.ok_or("Linked task no longer exists.")?;
            let p = projects.iter().find(|p| p.id == item.project_id).ok_or("Project not found.")?;
            let archived = p.archived || item.archived_at.is_some();
            let text = ui::wrapped(&format!("{}-{}  {}", p.key, item.number, item.title), "", 33);
            let (a, weak) = (app.clone(), window.downgrade());
            let open = ui::button(&text, "pill", if archived { "Archived" } else { "Open work item" }, move || {
                if let Some(w) = weak.upgrade() {
                    w.close()
                }
                a.open_task(&item);
            });
            open.set_sensitive(!archived);
            open.set_hexpand(true);
            row.append(&open);
        }
        let (a, weak, msg) = (app.clone(), window.downgrade(), error.clone());
        row.append(&ui::text_button("Unlink", "pill", move || match a.store.delete_item_link(link.id.clone()) {
            Ok(()) => {
                again(&a, &weak);
            }
            Err(e) => {
                msg.set_text(&e.to_string());
                msg.set_visible(true);
            }
        }));
        list.append(&row);
    }
    body.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .propagate_natural_height(true)
            .max_content_height(320)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
    );
    window.present();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incoming_and_outgoing_use_the_same_dependency() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let p = store.create_project("Example".into()).unwrap();
        let lane = store.lanes(p.id).unwrap()[0].id.clone();
        let a = store.create_task(lane.clone(), "First".into(), false).unwrap();
        let b = store.create_task(lane, "Second".into(), false).unwrap();
        let key = |n| format!("{}-{n}", p.key.to_lowercase());
        add(&store, &a.id, 1, &key(b.number)).unwrap();
        assert_eq!(store.blocked_task_ids(None).unwrap(), vec![a.id.clone()]);
        assert!(add(&store, &b.id, 0, &key(a.number)).is_err());
        assert!(add(&store, &a.id, 0, &key(b.number)).is_err());
        assert!(add(&store, &a.id, 2, "bad-id").is_err());
        assert!(add(&store, &a.id, 2, "first").is_err(), "not itself");
        add(&store, &a.id, 2, "sec").unwrap();
        add(&store, &a.id, 3, " /tmp/Örnek ").unwrap();
        assert_eq!(store.item_links(Some(a.id)).unwrap().len(), 3);
    }
}
