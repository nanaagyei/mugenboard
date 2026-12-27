//! What the page and the sidebar show of a shared project: up to three faces and one line on how it's
//! doing. A project that isn't shared shows none of it.

use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::Project;
use openboard_core::share::app::{SharedProject, SharingState};

use crate::ui::{self, Rgb};
use crate::{A, State, dialogs, people};

/// How many faces there is room for.
const FACES: usize = 3;

pub fn of<'a>(s: &'a State, project: &str) -> Option<&'a SharedProject> {
    s.shared.iter().find(|shared| shared.project_id.as_deref() == Some(project))
}

/// A few words for a state, where there is no room for its line. Empty when all is well.
pub fn words(shared: &SharedProject) -> String {
    match shared.state {
        _ if shared.asking == 1 => "1 asks to join".into(),
        _ if shared.asking > 1 => format!("{} ask to join", shared.asking),
        SharingState::UpToDate | SharingState::Joining => String::new(),
        SharingState::Waiting if shared.waiting == 0 => String::new(),
        SharingState::Waiting if shared.waiting == 1 => "1 change waiting".into(),
        SharingState::Waiting => format!("{} changes waiting", shared.waiting),
        SharingState::Offline => "Offline".into(),
        SharingState::Attention => "Needs attention".into(),
    }
}

/// The others first: people know they are in themselves.
fn faces(s: &State, shared: &SharedProject, size: i32) -> gtk::Box {
    let row = ui::hbox(2);
    let mut here: Vec<_> = s.people.iter().filter(|member| shared.people.contains(&member.id)).collect();
    here.sort_by_key(|member| member.is_me);
    for member in here.iter().take(FACES) {
        row.append(&people::avatar(member, size));
    }
    if here.len() > FACES {
        row.append(&ui::lbl(&format!("+{}", here.len() - FACES), "dim small"));
    }
    row
}

/// The faces in the page header, and a few words when there is something to say. Opens People.
pub fn header(app: &A, s: &State, project: &Project) -> Option<gtk::Button> {
    let shared = of(s, &project.id)?;
    let row = ui::hbox(8);
    let said = words(shared);
    if !said.is_empty() {
        if shared.state == SharingState::Attention {
            row.append(&ui::tinted("alert", "warn", 16));
        }
        if !s.compact || shared.state == SharingState::Attention || shared.asking > 0 {
            row.append(&ui::lbl(&said, if shared.asking > 0 { "small strong" } else { "small dim" }));
        }
    }
    row.append(&faces(s, shared, 22));
    let (a, p) = (app.clone(), project.clone());
    let tip = format!("Shared. {}", shared.line);
    Some(ui::button(&row, "bare", &tip, move || dialogs::people::manage(&a, None, &p)))
}

/// The People row of the sidebar's tabs, for shared projects only.
pub fn sidebar_row(app: &A, s: &State) -> Option<gtk::Box> {
    let shared = of(s, &s.pid)?;
    let row = ui::tab_stop(gtk::Orientation::Horizontal, 10);
    row.add_css_class("ob-row");
    row.append(&ui::icon("person"));
    let label = ui::lbl("People", "");
    label.set_hexpand(true);
    row.append(&label);
    row.append(&faces(s, shared, 18));
    row.set_tooltip_text(Some(&shared.line));
    let a = app.clone();
    ui::on_click(&row, move || dialogs::people::manage_current(&a));
    Some(row)
}

/// A project's tile in the bottom bar with the small mark of a shared one.
pub fn marked(app: &A, tile: gtk::Widget, shared: Option<&SharedProject>) -> gtk::Widget {
    let Some(shared) = shared else { return tile };
    let color = if shared.state == SharingState::Attention { Rgb::token("orange") } else { app.accent() };
    let mark = ui::glyph(ui::Glyph::Dot(color), 8);
    mark.set_halign(gtk::Align::End);
    mark.set_valign(gtk::Align::End);
    let both = gtk::Overlay::new();
    both.set_child(Some(&tile));
    both.add_overlay(&mark);
    both.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_project_only_speaks_up_when_there_is_something_to_say() {
        let shared = |state, waiting, asking| SharedProject {
            number: String::new(),
            project_id: Some("p".into()),
            name: String::new(),
            from: String::new(),
            code: String::new(),
            state,
            line: String::new(),
            waiting,
            people: Vec::new(),
            is_out: false,
            is_owner: true,
            asking,
        };
        assert_eq!(words(&shared(SharingState::UpToDate, 0, 0)), "");
        assert_eq!(words(&shared(SharingState::Waiting, 0, 0)), "");
        assert_eq!(words(&shared(SharingState::Waiting, 1, 0)), "1 change waiting");
        assert_eq!(words(&shared(SharingState::Waiting, 3, 0)), "3 changes waiting");
        assert_eq!(words(&shared(SharingState::Offline, 3, 0)), "Offline");
        assert_eq!(words(&shared(SharingState::UpToDate, 0, 2)), "2 ask to join");
        let s = State { shared: vec![shared(SharingState::UpToDate, 0, 0)], ..State::default() };
        assert!(of(&s, "p").is_some() && of(&s, "").is_none());
    }
}
