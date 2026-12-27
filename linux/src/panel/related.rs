//! The items a work item is linked to, in the panel: what it waits for, what waits for it, and the rest.

use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::{LinkKind, ProjectStore, TaskItem, TaskStatus};

use crate::ui::{self, Glyph};
use crate::{A, dialogs};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Relation {
    BlockedBy,
    Blocks,
    Relates,
    Evidence,
}

impl Relation {
    fn title(self) -> &'static str {
        match self {
            Relation::BlockedBy => "Blocked by",
            Relation::Blocks => "Blocks",
            Relation::Relates => "Related",
            Relation::Evidence => "Evidence",
        }
    }
}

#[derive(Clone, PartialEq)]
enum Target {
    /// The item, its ID, and whether it is put away.
    Item(Box<TaskItem>, String, bool),
    Reference(String),
}

#[derive(Clone, PartialEq)]
pub struct Related {
    relation: Relation,
    target: Target,
}

/// Every link of an item, what it waits for first.
pub fn read(store: &ProjectStore, id: &str) -> Vec<Related> {
    let links = store.item_links(Some(id.into())).unwrap_or_default();
    if links.is_empty() {
        return Vec::new();
    }
    let projects = store.projects(true).unwrap_or_default();
    let mut all: Vec<Related> = links
        .into_iter()
        .filter_map(|link| {
            let is_outgoing = link.source_item == id;
            let relation = match link.kind {
                LinkKind::Blocks if is_outgoing => Relation::Blocks,
                LinkKind::Blocks => Relation::BlockedBy,
                LinkKind::Relates => Relation::Relates,
                LinkKind::Evidence => {
                    return Some(Related { relation: Relation::Evidence, target: Target::Reference(link.target_ref?) });
                }
            };
            let other = if is_outgoing { link.target_item? } else { link.source_item };
            let item = store.task(other).ok()??;
            let project = projects.iter().find(|project| project.id == item.project_id)?;
            let number = format!("{}-{}", project.key, item.number);
            let is_away = project.archived || item.archived_at.is_some();
            Some(Related { relation, target: Target::Item(Box::new(item), number, is_away) })
        })
        .collect();
    all.sort_by_key(|one| one.relation);
    all
}

pub fn fill(app: &A, slot: &gtk::Box, related: &[Related]) {
    ui::clear(slot);
    slot.set_visible(!related.is_empty());
    let head = ui::hbox(6);
    head.append(&ui::icon("link"));
    head.append(&ui::lbl("Links", "strong small"));
    head.append(&ui::spacer());
    let a = app.clone();
    head.append(&ui::text_button("Add", "pill", move || dialogs::links::show(&a)));
    slot.append(&head);
    let mut last = None;
    for one in related {
        // The relation stands in front of its first item only.
        let is_first = last.replace(one.relation) != Some(one.relation);
        let line = ui::hbox(4);
        let relation = ui::lbl(if is_first { one.relation.title() } else { "" }, "dim small");
        relation.set_width_chars(10);
        relation.set_xalign(0.0);
        line.append(&relation);
        match &one.target {
            Target::Reference(reference) => {
                let text = ui::wrapped(reference, "small", 30);
                text.set_selectable(true);
                line.append(&text);
            }
            Target::Item(item, number, is_away) => {
                let row = ui::hbox(6);
                row.append(&ui::glyph(Glyph::Status(item.status), 14));
                row.append(&ui::lbl(number, "dim small"));
                let title = ui::lbl(&item.title, if item.status == TaskStatus::Done { "dim" } else { "" });
                title.set_hexpand(true);
                title.set_xalign(0.0);
                title.set_ellipsize(gtk::pango::EllipsizeMode::End);
                row.append(&title);
                let (a, item) = (app.clone(), item.clone());
                let tip = if *is_away { "Archived" } else { "Open work item" };
                let open = ui::button(&row, "bare", tip, move || a.open_task(&item));
                open.set_sensitive(!is_away);
                open.set_hexpand(true);
                line.append(&open);
            }
        }
        slot.append(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_waits_for_comes_first() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Example".into()).unwrap();
        let lane = store.lanes(project.id).unwrap()[0].id.clone();
        let task = |title: &str| store.create_task(lane.clone(), title.into(), false).unwrap().id;
        let (a, b, c) = (task("A"), task("B"), task("C"));
        store.create_item_link(a.clone(), LinkKind::Evidence, None, Some("/tmp/x".into())).unwrap();
        store.create_item_link(a.clone(), LinkKind::Blocks, Some(b), None).unwrap();
        store.create_item_link(c, LinkKind::Blocks, Some(a.clone()), None).unwrap();
        let titles: Vec<_> = read(&store, &a).iter().map(|one| one.relation.title()).collect();
        assert_eq!(titles, ["Blocked by", "Blocks", "Evidence"]);
    }
}
