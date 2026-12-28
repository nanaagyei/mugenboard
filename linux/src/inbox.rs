//! The Inbox: what others did that is for the person here, in every project, and the notifications
//! about it. What is in it and what was read comes from the core.

use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::comments::{Inbox, InboxEntry, InboxReason};

use crate::ui::{self, Glyph};
use crate::{A, App, State, View, pages, people};

/// More than this many at once are told as a number.
const MAX_TOLD: usize = 3;

/// Reads the Inbox. What is about the item that is open in front of the person counts as read, and
/// the rest that is new goes into notifications while they are elsewhere.
pub fn load(app: &App, s: &State) -> Inbox {
    let is_active = app.win.is_active();
    let new = app.store.inbox_to_tell().unwrap_or_default();
    // The first time after the start, the window that opens shows it.
    if s.notify && !is_active && s.version != 0 {
        tell(app, &new);
    }
    let read = || app.store.inbox().unwrap_or_default();
    let inbox = read();
    let is_open = |entry: &InboxEntry| entry.unread && Some(&entry.task_id) == s.selected.as_ref();
    match inbox.entries.iter().find(|entry| is_active && is_open(entry)) {
        Some(entry) if app.store.see_task(entry.task_id.clone()).is_ok() => read(),
        _ => inbox,
    }
}

/// Only shared projects have others who write.
pub fn is_used(s: &State) -> bool {
    !s.shared.is_empty() || !s.inbox.entries.is_empty()
}

fn tell(app: &App, new: &[InboxEntry]) {
    let Some(application) = app.win.application() else { return };
    let send = |id: &str, title: &str, body: &str, task: &str| {
        let note = gio::Notification::new(title);
        // Some desktops read markup here, and this is what someone else wrote.
        note.set_body(Some(&body.replace('<', "‹")));
        note.set_default_action_and_target_value("app.open-task", Some(&task.to_variant()));
        application.send_notification(Some(id), &note);
    };
    if new.len() > MAX_TOLD {
        let mut who: Vec<&str> = new.iter().map(|entry| entry.who.as_str()).collect();
        who.sort_unstable();
        who.dedup();
        return send("inbox", &format!("{} new in your Inbox", new.len()), &format!("From {}", who.join(", ")), "");
    }
    for entry in new {
        let about = format!("{} {}", entry.name, entry.title);
        let body = if entry.text.is_empty() { about } else { format!("{about}\n{}", entry.short) };
        send(&format!("inbox-{}", entry.id), &format!("{} {}", entry.who, entry.what), &body, &entry.task_id);
    }
}

/// Opens an item beside the Inbox, or only the Inbox when it's empty or gone.
pub fn open(app: &A, task_id: &str) {
    let task = app.store.task(task_id.into()).ok().flatten();
    {
        let mut s = app.st.borrow_mut();
        s.view = View::Inbox;
        if let Some(task) = task.filter(|task| s.projects.iter().any(|project| project.id == task.project_id)) {
            if s.pid != task.project_id {
                (s.pid, s.filter, s.activity_of) = (task.project_id, Default::default(), None);
            }
            s.selected = Some(task.id);
            s.tab = crate::Tab::Details;
        }
    }
    app.save_settings();
    app.refresh();
    let newest = app.store.inbox().unwrap_or_default().entries.into_iter().find(|entry| entry.task_id == task_id);
    if newest.is_some_and(|entry| entry.reason != InboxReason::Assigned) {
        crate::comments::reveal(app);
    }
}

pub fn page(app: &A, s: &State) -> gtk::Widget {
    let body = ui::vbox(20);
    body.set_margin_top(36);
    body.set_margin_bottom(36);
    let side = if s.compact || s.selected.is_some() { 20 } else { 48 };
    body.set_margin_start(side);
    body.set_margin_end(side);
    let head = ui::hbox(10);
    let title = ui::vbox(2);
    title.set_hexpand(true);
    title.append(&ui::lbl("Inbox", "h1"));
    title.append(&ui::wrapped("Mentions, answers, and items assigned to you. Nobody sees what you read.", "dim", 60));
    head.append(&title);
    if s.inbox.unread > 0 {
        let (a, through) = (app.clone(), s.inbox.through);
        let all = ui::text_button("Mark All as Read", "pill", move || {
            a.act(a.store.see_inbox(through));
        });
        all.set_valign(gtk::Align::Center);
        head.append(&all);
    }
    body.append(&head);
    if s.inbox.entries.is_empty() {
        let text = "Nothing here yet. When someone writes @ and your name, comments on an item of yours, or assigns \
                    one to you, it shows here.";
        body.append(&ui::wrapped(text, "dim", 60));
    }
    let list = ui::vbox(0);
    for entry in &s.inbox.entries {
        list.append(&row(app, s, entry));
    }
    body.append(&list);
    let page = pages::scrolled(app, "inbox", &body);
    page.set_vexpand(true);
    page
}

fn row(app: &A, s: &State, entry: &InboxEntry) -> gtk::Box {
    let row = ui::tab_stop(gtk::Orientation::Horizontal, 10);
    row.add_css_class("ob-lrow");
    if s.selected.as_ref() == Some(&entry.task_id) {
        row.add_css_class("ob-sel");
    }
    // Always as wide, so the names stand below each other.
    let mark = ui::hbox(0);
    mark.set_size_request(10, -1);
    if entry.unread {
        let dot = ui::glyph(Glyph::Dot(app.accent()), 10);
        dot.set_tooltip_text(Some("Unread"));
        dot.update_property(&[gtk::accessible::Property::Label("Unread")]);
        mark.append(&dot);
    }
    row.append(&mark);
    let picture = match s.people.iter().find(|member| member.id == entry.member_id) {
        Some(member) => people::avatar(member, 26),
        None => ui::icon("person").upcast(),
    };
    row.append(&picture);
    let text = ui::vbox(2);
    text.set_hexpand(true);
    let said = ui::lbl(&format!("{} {}", entry.who, entry.what), if entry.unread { "strong" } else { "" });
    text.append(&said);
    if entry.reason != InboxReason::Assigned {
        text.append(&ui::wrapped(&entry.short, "", 40));
    }
    let project = s.projects.iter().find(|project| project.id == entry.project_id);
    let place = project.map_or(String::new(), |project| format!(" · {}", project.name));
    let about = ui::lbl(&format!("{} {}{place}", entry.name, entry.title), "dim small");
    about.set_tooltip_text(Some(&about.text()));
    text.append(&about);
    row.append(&text);
    let when = ui::lbl(&ui::stamp(entry.at), "dim small");
    when.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&when);
    let (a, id, task) = (app.clone(), entry.id, entry.task_id.clone());
    ui::on_click(&row, move || {
        if a.act(a.store.see_inbox_entry(id)).is_some() {
            open(&a, &task);
        }
    });
    row
}
