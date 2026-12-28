//! What others changed in a shared project: the line above its page, the mark on cards, and the
//! Activity page. The words come from the core, which also remembers what was looked at.

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::news::{News, NewsEntry};
use openboard_core::{Member, MemberState, Project};

use crate::ui::{self, Glyph};
use crate::{A, App, State, View, people};

/// How many changes the Activity page reads at a time.
pub const PART: u32 = 200;
/// The summary's list ends with how many more there are.
const MAX_NEW: usize = 12;

/// Reads the news of the open project. What is open in the panel is being looked at.
pub fn load(app: &App, pid: &str, selected: Option<&String>) -> News {
    let read = || app.store.news(pid.to_string()).unwrap_or_default();
    let news = read();
    match selected.filter(|id| news.entries.iter().any(|entry| entry.task_id == **id)) {
        Some(id) if app.store.see_task(id.clone()).is_ok() => read(),
        _ => news,
    }
}

/// Activity is for projects with others in them.
pub fn has_activity(s: &State) -> bool {
    crate::sharing::of(s, &s.pid).is_some() || !s.news.entries.is_empty()
}

fn see_all(app: &A) {
    let (pid, through) = {
        let s = app.st.borrow();
        (s.pid.clone(), s.news.through)
    };
    app.act(app.store.see_news(pid, through));
}

/// The dot of an item that changed since the person last looked, with what changed as its tip.
pub fn dot(app: &A, s: &State, task_id: &str) -> Option<gtk::Widget> {
    let mine: Vec<&NewsEntry> = s.news.entries.iter().filter(|entry| entry.task_id == task_id).collect();
    if mine.is_empty() {
        return None;
    }
    let dot = ui::glyph(Glyph::Dot(app.accent()), 10);
    let told: Vec<String> = mine.iter().map(|entry| format!("{} {}", entry.who, entry.what)).collect();
    let told = told.join("\n");
    dot.set_tooltip_text(Some(&told));
    dot.update_property(&[gtk::accessible::Property::Label(&told)]);
    Some(dot.upcast())
}

/// The line above the page: what happened, the way to the list, and a cross once it's read.
pub fn banner(app: &A, s: &State) -> Option<gtk::Box> {
    if s.news.summary.is_empty() || s.view == View::Activity {
        return None;
    }
    let row = ui::hbox(10);
    row.add_css_class("ob-news");
    row.append(&ui::glyph(Glyph::Dot(app.accent()), 10));
    let said = ui::lbl(&s.news.summary, "");
    said.set_tooltip_text(Some(&s.news.summary));
    said.set_hexpand(true);
    row.append(&said);
    let a = app.clone();
    row.append(&ui::text_button("See What Changed", "pill", move || a.go(View::Activity)));
    let a = app.clone();
    row.append(&ui::button(&ui::icon("close"), "bare", "Mark as read", move || see_all(&a)));
    Some(row)
}

/// "Today", "Yesterday", or the date.
fn day_title(at: &glib::DateTime, now: &glib::DateTime) -> String {
    let same = |a: &glib::DateTime, b: &glib::DateTime| a.ymd() == b.ymd();
    if same(at, now) {
        "Today".into()
    } else if now.add_days(-1).is_ok_and(|yesterday| same(at, &yesterday)) {
        "Yesterday".into()
    } else {
        at.format("%A, %B %-d, %Y").map(|day| day.to_string()).unwrap_or_default()
    }
}

fn time(at: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(at / 1000).ok()
}

/// One entry: who, the item, what they did, and when.
fn entry_row(app: &A, s: &State, entry: &NewsEntry, when: &str) -> gtk::Box {
    let row = if entry.is_here { ui::tab_stop(gtk::Orientation::Horizontal, 10) } else { ui::hbox(10) };
    row.add_css_class("ob-lrow");
    match s.people.iter().find(|member| member.id == entry.member_id) {
        Some(member) => row.append(&people::avatar(member, 24)),
        None => row.append(&ui::icon("person")),
    }
    let text = ui::vbox(1);
    text.set_hexpand(true);
    let top = ui::hbox(8);
    if !entry.name.is_empty() {
        let name = ui::lbl(&entry.name, "dim small");
        name.set_ellipsize(gtk::pango::EllipsizeMode::None);
        top.append(&name);
    }
    top.append(&ui::lbl(if entry.title.is_empty() { "A deleted item" } else { &entry.title }, "strong"));
    text.append(&top);
    let who = if entry.who.is_empty() { "Someone" } else { &entry.who };
    let said = ui::lbl(&format!("{who} {}", entry.what), "dim");
    said.set_tooltip_text(Some(&said.text()));
    text.append(&said);
    row.append(&text);
    let when = ui::lbl(when, "dim small");
    when.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&when);
    if entry.is_here {
        let (a, id) = (app.clone(), entry.task_id.clone());
        ui::on_click(&row, move || a.select(Some(id.clone())));
    }
    row
}

/// Whose activity is shown, for the page's toolbar.
pub fn person_menu(app: &A, s: &State) -> gtk::Widget {
    let here = |member: &&Member| member.project_id == s.pid;
    let chosen = s.people.iter().find(|member| Some(&member.id) == s.activity_of.as_ref());
    let label = ui::hbox(6);
    label.append(&ui::icon("person"));
    label.append(&ui::lbl(chosen.map_or("Everyone", |member| &member.name), ""));
    let choose = |title: &str, id: Option<String>| {
        let a = app.clone();
        ui::item(title, move || {
            {
                let mut s = a.st.borrow_mut();
                (s.activity_of, s.activity_rows) = (id.clone(), PART);
            }
            a.refresh();
        })
    };
    let mut items = vec![choose("Everyone", None)];
    for member in s.people.iter().filter(here) {
        let gone = if member.state == MemberState::Removed { " (left)" } else { "" };
        items.push(choose(&format!("{}{gone}", member.name), Some(member.id.clone())));
    }
    ui::menu_button(&label, "Whose changes to show", items).upcast()
}

/// The Activity page: what is new first, then everything by day.
pub fn page(app: &A, s: &State, project: &Project) -> gtk::Widget {
    let body = ui::vbox(0);
    body.add_css_class("ob-activity");
    let now = glib::DateTime::now_local().ok();
    if !s.news.entries.is_empty() && s.activity_of.is_none() {
        let card = ui::vbox(4);
        card.add_css_class("ob-inner");
        card.set_margin_top(14);
        let head = ui::hbox(8);
        head.append(&ui::glyph(Glyph::Dot(app.accent()), 10));
        let title = ui::lbl("Since you last looked", "strong");
        title.set_hexpand(true);
        head.append(&title);
        let a = app.clone();
        head.append(&ui::text_button("Mark as Read", "pill", move || see_all(&a)));
        card.append(&head);
        card.append(&ui::wrapped(&s.news.summary, "", 60));
        for entry in s.news.entries.iter().take(MAX_NEW) {
            card.append(&entry_row(app, s, entry, &ui::stamp(entry.at)));
        }
        if s.news.entries.len() > MAX_NEW {
            card.append(&ui::lbl(&format!("and {} more below", s.news.entries.len() - MAX_NEW), "dim small"));
        }
        body.append(&card);
    }
    let rows = s.activity_rows.max(PART);
    let activity = match app.store.activity(project.id.clone(), s.activity_of.clone(), None, rows) {
        Ok(activity) => activity,
        Err(error) => {
            body.append(&ui::wrapped(&error.to_string(), "dim", 60));
            return crate::pages::scrolled(app, "activity", &body);
        }
    };
    if activity.entries.is_empty() {
        let none = ui::lbl("Nothing here yet", "dim");
        none.set_margin_top(24);
        body.append(&none);
    }
    let mut day = String::new();
    for entry in &activity.entries {
        let (Some(at), Some(now)) = (time(entry.at), now.as_ref()) else { continue };
        let title = day_title(&at, now);
        if title != day {
            let head = ui::lbl(&title, "strong");
            head.add_css_class("ob-sep");
            head.set_margin_top(18);
            body.append(&head);
            day = title;
        }
        let when = at.format("%H:%M").map(|when| when.to_string()).unwrap_or_default();
        body.append(&entry_row(app, s, entry, &when));
    }
    if activity.before.is_some() {
        let a = app.clone();
        let more = ui::text_button("Show Earlier", "pill", move || {
            a.st.borrow_mut().activity_rows = rows + PART;
            a.refresh();
        });
        more.set_halign(gtk::Align::Center);
        more.set_margin_top(14);
        body.append(&more);
    }
    crate::pages::scrolled(app, "activity", &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_names_close_to_now() {
        let at = |text: &str| glib::DateTime::from_iso8601(text, Some(&glib::TimeZone::utc())).unwrap();
        let now = at("2027-03-01T00:10:00Z");
        assert_eq!(day_title(&at("2027-03-01T00:00:00Z"), &now), "Today");
        assert_eq!(day_title(&at("2027-02-28T00:00:00Z"), &now), "Yesterday");
        assert_eq!(day_title(&at("2027-02-27T23:59:00Z"), &now), "Saturday, February 27, 2027");
    }
}
