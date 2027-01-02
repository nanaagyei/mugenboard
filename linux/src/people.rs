//! People on the page: their round picture, and who a work item is assigned to. A project with one
//! person shows none of this until something is assigned.

use gtk::prelude::*;
use gtk::{glib, pango};
use gtk4 as gtk;
use openboard_core::github::people::Holder;
use openboard_core::{Member, MemberState, TaskItem, initials};

use crate::ui::{self, Rgb};
use crate::{A, State};

pub fn active<'a>(people: &'a [Member], project: &str) -> impl Iterator<Item = &'a Member> {
    people.iter().filter(move |m| m.project_id == project && m.state == MemberState::Active)
}

/// Whether the project has anyone to tell apart: someone else in it, or something assigned, here or on
/// GitHub.
pub fn in_use(s: &State) -> bool {
    active(&s.people, &s.pid).count() > 1
        || s.tasks.iter().any(|task| task.assignee_id.is_some() || s.holders.contains_key(&task.id))
}

/// `@kofi, @efua`, by their names on GitHub.
pub fn on_github(holders: &[Holder]) -> String {
    holders.iter().map(|holder| format!("@{}", holder.login)).collect::<Vec<_>>().join(", ")
}

/// Who else has the item's issue on GitHub, in one chip. Someone who is shown as its assignee already
/// isn't said twice.
pub fn github_chip(s: &State, task: &TaskItem) -> Option<(gtk::Box, i32)> {
    let is_mine = s.people.iter().any(|m| m.is_me && Some(&m.id) == task.assignee_id.as_ref());
    let holders = s.holders.get(&task.id).filter(|_| s.show[5])?;
    let shown: Vec<&Holder> = holders.iter().filter(|holder| !(is_mine && holder.is_me)).collect();
    let first = shown.first()?;
    let more = if shown.len() > 1 { format!(" +{}", shown.len() - 1) } else { String::new() };
    let chip = ui::chip(Some(ui::glyph(ui::Glyph::Icon("person"), 12)), &format!("@{}{more}", first.login), "");
    chip.0.set_tooltip_text(Some(&format!("On GitHub: {}", on_github(holders))));
    Some(chip)
}

pub fn show_assignee(people: &[Member], task: &TaskItem) -> bool {
    task.assignee_id.is_some() || active(people, &task.project_id).count() > 1
}

/// Who the item is assigned to, unless the board hides that.
pub fn assignee<'a>(s: &'a State, task: &TaskItem) -> Option<&'a Member> {
    s.people.iter().find(|m| s.show[5] && Some(&m.id) == task.assignee_id.as_ref())
}

/// Someone's emoji, or their initials, on their color.
pub fn avatar(member: &Member, size: i32) -> gtk::Widget {
    let picture = picture(&member.name, &member.color, &member.icon, size);
    let name = if member.is_me { format!("{} (you)", member.name) } else { member.name.clone() };
    picture.set_tooltip_text(Some(&name));
    picture.update_property(&[gtk::accessible::Property::Label(&name)]);
    picture
}

pub fn picture(name: &str, color: &str, icon: &str, size: i32) -> gtk::Widget {
    let color = Rgb::token(color);
    // Dark enough for white letters; behind an emoji only a tint.
    let (fill, strength) = if icon.is_empty() { (color.mix(Rgb::gray(0.0), 0.35), 1.0) } else { (color, 0.3) };
    let circle = gtk::DrawingArea::new();
    circle.set_content_width(size);
    circle.set_content_height(size);
    circle.set_draw_func(move |_, cr, w, h| {
        let c = fill.rgba();
        cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, strength);
        let r = w.min(h) as f64 / 2.0;
        ui::circle(cr, w as f64 / 2.0, h as f64 / 2.0, r);
        let _ = cr.fill();
    });
    let letters = if icon.is_empty() { initials(name) } else { icon.to_string() };
    let (scale, color) = match (icon.is_empty(), letters.chars().count()) {
        (false, _) => (0.44, ""),
        (true, 1) => (0.40, " color=\"white\" weight=\"600\""),
        (true, _) => (0.32, " color=\"white\" weight=\"600\""),
    };
    let points = (size as f64 * scale * pango::SCALE as f64) as i32;
    let text = gtk::Label::new(None);
    text.set_markup(&format!("<span size=\"{points}\"{color}>{}</span>", glib::markup_escape_text(&letters)));
    text.set_halign(gtk::Align::Center);
    text.set_valign(gtk::Align::Center);
    let both = gtk::Overlay::new();
    both.set_child(Some(&circle));
    both.add_overlay(&text);
    both.set_size_request(size, size);
    both.set_halign(gtk::Align::Center);
    both.set_valign(gtk::Align::Center);
    both.upcast()
}

/// Picture and name side by side.
pub fn named(member: &Member, size: i32) -> gtk::Box {
    let row = ui::hbox(8);
    row.append(&avatar(member, size));
    let name = ui::lbl(&member.name, "");
    name.set_hexpand(true);
    row.append(&name);
    if member.is_me {
        row.append(&ui::lbl("You", "dim small"));
    }
    row
}

/// The task panel's Assignee value: who it is now, opening the same list as Ctrl Shift A.
pub fn picker(app: &A, people: &[Member], task: &TaskItem) -> gtk::Button {
    let holder = people.iter().find(|m| Some(&m.id) == task.assignee_id.as_ref());
    let row = match holder {
        Some(member) => named(member, 20),
        None => {
            let row = ui::hbox(8);
            row.append(&ui::lbl("Unassigned", "dim"));
            row
        }
    };
    let (a, id) = (app.clone(), task.id.clone());
    let button = ui::button(&row, "pill", "Assign… (Ctrl Shift A)", move || crate::dialogs::people::assign(&a, &id));
    button.set_size_request(150, -1);
    button
}
