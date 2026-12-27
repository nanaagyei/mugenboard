//! "Ben changed this too": what two people changed on one item at the same time, until someone here
//! has looked at both.

use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::share::app::SharingClash;

use crate::{A, dialogs, ui};

pub fn read(app: &A, id: &str) -> Vec<SharingClash> {
    app.sharing.clashes(id.into()).unwrap_or_default()
}

pub fn fill(app: &A, slot: &gtk::Box, task_id: &str, clashes: &[SharingClash]) {
    ui::clear(slot);
    slot.set_visible(!clashes.is_empty());
    for clash in clashes {
        let row = ui::hbox(8);
        row.add_css_class("ob-both");
        row.append(&ui::icon("person"));
        let text = ui::wrapped(&format!("{} changed the {} too", clash.who, clash.field), "small", 28);
        text.set_hexpand(true);
        row.append(&text);
        let (a, id, clash) = (app.clone(), task_id.to_string(), clash.clone());
        row.append(&ui::text_button("View Both", "pill", move || dialogs::share::both(&a, &id, &clash)));
        slot.append(&row);
    }
}
