//! Direct children and parent choices use the whole project, independent of board filters.
use crate::{
    A, sharing,
    ui::{self, Glyph},
};
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::{
    Lane, TaskItem, TaskStatus,
    checklist::{ChecklistStep, open_steps},
};
use std::collections::{HashMap, HashSet};

pub fn progress(tasks: &[TaskItem]) -> HashMap<String, (usize, usize)> {
    let mut counts = HashMap::new();
    for item in tasks {
        if let Some(parent) = &item.parent_id {
            let (done, total) = counts.entry(parent.clone()).or_insert((0, 0));
            *done += usize::from(item.status == TaskStatus::Done);
            *total += 1;
        }
    }
    counts
}

fn choices<'a>(task: &TaskItem, tasks: &'a [TaskItem]) -> Vec<&'a TaskItem> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for item in tasks {
        if let Some(parent) = &item.parent_id {
            children.entry(parent).or_default().push(&item.id);
        }
    }
    let mut excluded = HashSet::new();
    let mut pending = vec![task.id.as_str()];
    while let Some(id) = pending.pop() {
        if excluded.insert(id)
            && let Some(more) = children.remove(id)
        {
            pending.extend(more);
        }
    }
    tasks.iter().filter(|item| item.project_id == task.project_id && !excluded.contains(item.id.as_str())).collect()
}

#[derive(PartialEq)]
struct Family {
    parents: Vec<(String, String)>,
    children: Vec<(String, String, TaskStatus, String)>,
    steps: Vec<ChecklistStep>,
    shared: bool,
}

impl Family {
    fn read(app: &A, task: &TaskItem, key: &str) -> Self {
        let s = app.st.borrow();
        let name = |item: &TaskItem| format!("{key}-{} · {}", item.number, item.title);
        let mut parents: Vec<_> =
            choices(task, &s.tasks).into_iter().map(|item| (item.id.clone(), name(item))).collect();
        if let Some(id) = &task.parent_id
            && !parents.iter().any(|p| &p.0 == id)
            && let Some(item) = app.store.task(id.clone()).ok().flatten()
            && item.project_id == task.project_id
            && item.archived_at.is_some()
        {
            parents.push((id.clone(), format!("{} (archived)", name(&item))));
        }
        let children = s
            .tasks
            .iter()
            .filter(|item| item.parent_id.as_ref() == Some(&task.id))
            .map(|item| {
                let lane = s.lanes.iter().find(|l| l.id == item.lane_id).map(|l| l.name.clone()).unwrap_or_default();
                (item.id.clone(), name(item), item.status, lane)
            })
            .collect();
        Self {
            parents,
            children,
            steps: open_steps(task.notes.clone()),
            shared: sharing::of(&s, &task.project_id).is_some(),
        }
    }
}

// Keep the entry in place when another item changes or a new child appears.
pub struct Section {
    rows: gtk::Box,
    shown: Option<Family>,
}

impl Section {
    pub fn append(app: &A, body: &gtk::Box, task: &TaskItem, key: &str, lanes: &[Lane]) -> Self {
        let mut section = Self { rows: ui::vbox(4), shown: None };
        section.refresh(app, task, key);
        body.append(&section.rows);
        if let Some(lane) = lanes.iter().find(|l| l.status == TaskStatus::Todo).or_else(|| lanes.first()) {
            let entry = gtk::Entry::builder().placeholder_text("Add a subtask…").build();
            let (a, id, lane) = (app.clone(), task.id.clone(), lane.id.clone());
            entry.connect_activate(move |entry| {
                let title = entry.text();
                if !title.trim().is_empty()
                    && a.act(a.store.create_task_with_parent(
                        lane.clone(),
                        title.trim().into(),
                        false,
                        Some(id.clone()),
                    ))
                    .is_some()
                {
                    entry.set_text("");
                }
            });
            body.append(&entry);
        }
        section
    }

    pub fn refresh(&mut self, app: &A, task: &TaskItem, key: &str) {
        let family = Family::read(app, task, key);
        if self.shown.as_ref() == Some(&family) {
            return;
        }
        ui::clear(&self.rows);
        let mut names = vec!["None"];
        names.extend(family.parents.iter().map(|p| p.1.as_str()));
        let selected = family.parents.iter().position(|p| Some(&p.0) == task.parent_id.as_ref()).map_or(0, |i| i + 1);
        let ids: Vec<_> = family.parents.iter().map(|p| p.0.clone()).collect();
        let (a, id) = (app.clone(), task.id.clone());
        let menu = super::dropdown(&names, selected, move |index| {
            let parent = index.checked_sub(1).and_then(|i| ids.get(i)).cloned();
            a.edit_task(&id, |t| t.parent_id = parent);
        });
        menu.set_expression(Some(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            gtk::Expression::NONE,
            "string",
        )));
        menu.set_enable_search(true);
        // Keep long titles from widening the panel.
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_bind(|_, object| {
            let list_item = object.downcast_ref::<gtk::ListItem>().unwrap();
            let item = list_item.item().and_downcast::<gtk::StringObject>().unwrap();
            let label = ui::lbl(&item.string(), "");
            label.set_max_width_chars(22);
            label.set_tooltip_text(Some(&item.string()));
            list_item.set_child(Some(&label));
        });
        menu.set_factory(Some(&factory));
        self.rows.append(&super::prop("link", "Parent", &menu));
        if family.shared {
            self.rows.append(&ui::wrapped("Parent links stay on this computer.", "small dim", 38));
        }
        let header = ui::hbox(6);
        header.append(&ui::lbl("Subtasks", "strong small"));
        header.append(&ui::spacer());
        if let Some((done, total)) = app.st.borrow().progress.get(&task.id) {
            header.append(&ui::lbl(&format!("{done} of {total} done"), "small dim"));
        }
        self.rows.append(&header);
        for (id, name, status, lane) in &family.children {
            let row = ui::hbox(6);
            row.append(&ui::glyph(Glyph::Status(*status), 14));
            let label = ui::lbl(name, "");
            label.set_hexpand(true);
            row.append(&label);
            row.append(&ui::lbl(lane, "small dim"));
            let (a, id) = (app.clone(), id.clone());
            self.rows.append(&ui::button(&row, "bare", name, move || {
                if let Some(child) = a.task(&id) {
                    a.open_task(&child)
                }
            }));
        }
        // Leaving the notes for this button saves them, which draws it again with what they say now.
        if !family.steps.is_empty() {
            let items = family.steps.iter().map(|step| {
                let (a, id, step) = (app.clone(), task.id.clone(), step.clone());
                let mut text: String = step.text.chars().take(48).collect();
                if text.len() < step.text.len() {
                    text.push('…');
                }
                ui::item(&text, move || {
                    a.act(a.store.subtask_from_step(id.clone(), step.clone()));
                })
            });
            let label = ui::hbox(6);
            label.append(&ui::glyph(Glyph::Icon("list"), 14));
            label.append(&ui::lbl("From the checklist", "small"));
            let button = ui::menu_button(&label, "Make a subtask of a checklist line in the notes", items.collect());
            button.set_halign(gtk::Align::Start);
            self.rows.append(&button);
        }
        self.shown = Some(family);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_progress_and_parent_choices() {
        let store = openboard_core::ProjectStore::open(":memory:".into()).unwrap();
        let make = |name: &str| {
            let project = store.create_project(name.into()).unwrap();
            let lanes = store.lanes(project.id).unwrap();
            let lane = |status| lanes.iter().find(|l| l.status == status).unwrap().id.clone();
            (lane(TaskStatus::Todo), lane(TaskStatus::Done))
        };
        let (todo, done) = make("Website");
        let add = |lane: &String, parent: Option<&TaskItem>| {
            store.create_task_with_parent(lane.clone(), "Item".into(), false, parent.map(|p| p.id.clone())).unwrap()
        };
        let root = add(&todo, None);
        let child = add(&todo, Some(&root));
        let nested = add(&done, Some(&child));
        let finished = add(&done, Some(&root));
        let other = add(&make("Other").0, None);
        let peer = add(&todo, None);
        let tasks = [root.clone(), child.clone(), nested, finished, other, peer.clone()];
        assert_eq!(choices(&root, &tasks), vec![&peer]);
        let counts = progress(&tasks);
        assert_eq!(counts[&root.id], (1, 2));
        assert_eq!(counts[&child.id], (1, 1));
        assert!(!counts.contains_key(&peer.id));
    }
}
