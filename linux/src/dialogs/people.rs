//! Who a work item is assigned to, the people of a project, and this computer's person.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::{Member, MemberState, Profile, Project, TaskItem};

use super::{ask, field, modal, prompt_over};
use crate::people::{active, avatar, named, picture};
use crate::ui::{self, Glyph, Item, Rgb};
use crate::{A, State};

const COLORS: [&str; 8] = ["indigo", "blue", "teal", "green", "orange", "pink", "purple", "red"];

/// Assign rows for a work item's right-click menu.
pub fn menu_items(app: &A, s: &State, task: &TaskItem) -> Vec<Item> {
    let me = s.people.iter().find(|m| m.is_me && m.project_id == task.project_id).map(|m| &m.id);
    let mut items = Vec::new();
    if me.is_none() || me != task.assignee_id.as_ref() {
        let (a, id) = (app.clone(), task.id.clone());
        items.push(ui::item("Assign to Me", move || to_me(&a, &id)));
    }
    let (a, id) = (app.clone(), task.id.clone());
    items.push(ui::item("Assign…", move || assign(&a, &id)));
    items
}

pub fn assign_selected_to_me(app: &A) {
    let selected = app.st.borrow().selected.clone();
    if let Some(id) = selected {
        to_me(app, &id);
    }
}

pub fn assign_selected(app: &A) {
    let selected = app.st.borrow().selected.clone();
    if let Some(id) = selected {
        assign(app, &id);
    }
}

fn to_me(app: &A, id: &str) {
    if app.st.borrow().profile.name.is_empty() {
        // The name first, then what they asked for.
        let (a, id) = (app.clone(), id.to_string());
        ask_name(app, move || {
            a.act(a.store.assign_to_me(id.clone()));
        });
        return;
    }
    app.act(app.store.assign_to_me(id.to_string()));
}

/// Asks for this computer's person's name the first time it's needed.
fn ask_name(app: &A, then: impl Fn() + 'static) {
    let a = app.clone();
    prompt_over(
        app,
        &app.win,
        "What’s your name?",
        "It shows on what you do and on work items assigned to you. Change it in Settings.",
        "",
        move |name| {
            if a.act(a.store.set_profile(Profile { name, ..Profile::default() })).is_some() {
                then();
            }
        },
    );
}

/// The list of people an item can go to. Up, Down, and Return choose.
pub fn assign(app: &A, id: &str) {
    let task = match app.store.task(id.to_string()) {
        Ok(Some(task)) => task,
        Ok(None) => return app.refresh(),
        Err(error) => return app.error(&error.to_string()),
    };
    let people = app.store.members(Some(task.project_id.clone())).unwrap_or_default();
    let (window, body) = modal(app, "Assign", 340);
    body.append(&ui::wrapped(&task.title, "strong", 40));
    let list = gtk::ListBox::new();
    list.add_css_class("ob-files");
    list.set_selection_mode(gtk::SelectionMode::Browse);

    let mut choices: Vec<Choice> = Vec::new();
    // They come first, also before they are in this project.
    if let Some(me) = active(&people, &task.project_id).find(|m| m.is_me) {
        choices.push(Choice::Person(me.clone()));
    } else {
        choices.push(Choice::Me);
    }
    choices.extend(active(&people, &task.project_id).filter(|m| !m.is_me).cloned().map(Choice::Person));
    choices.push(Choice::NoOne);
    for (index, choice) in choices.iter().enumerate() {
        let row = match choice {
            Choice::Person(member) => named(member, 24),
            Choice::Me => plain("person", "Me"),
            Choice::NoOne => plain("close", "No one"),
        };
        let now = match choice {
            Choice::Person(member) => Some(&member.id) == task.assignee_id.as_ref(),
            Choice::NoOne => task.assignee_id.is_none(),
            Choice::Me => false,
        };
        if now {
            row.append(&ui::icon("check"));
        }
        list.append(&row);
        if now {
            list.select_row(list.row_at_index(index as i32).as_ref());
        }
    }
    let (a, weak, id) = (app.clone(), window.downgrade(), task.id.clone());
    list.connect_row_activated(move |_, row| {
        let Some(choice) = choices.get(row.index() as usize) else { return };
        if let Some(window) = weak.upgrade() {
            window.close();
        }
        match choice {
            Choice::Me => to_me(&a, &id),
            Choice::Person(member) => {
                a.act(a.store.set_assignee(id.clone(), Some(member.id.clone())));
            }
            Choice::NoOne => {
                a.act(a.store.set_assignee(id.clone(), None));
            }
        }
    });
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(360)
        .child(&list)
        .build();
    body.append(&scroller);
    let project = app.st.borrow().projects.iter().find(|p| p.id == task.project_id).cloned();
    if let Some(project) = project {
        let (a, weak) = (app.clone(), window.downgrade());
        let manage = ui::text_button("People in this project…", "pill", move || {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            manage(&a, None, &project);
        });
        manage.set_halign(gtk::Align::Start);
        body.append(&manage);
    }
    window.present();
    if let Some(row) = list.selected_row().or_else(|| list.row_at_index(0)) {
        row.grab_focus();
    }
}

enum Choice {
    /// This computer's person, who isn't in the project yet or hasn't said their name.
    Me,
    Person(Member),
    NoOne,
}

fn plain(icon: &'static str, text: &str) -> gtk::Box {
    let row = ui::hbox(8);
    let holder = ui::hbox(0);
    holder.set_size_request(24, 24);
    let icon = ui::icon(icon);
    icon.set_halign(gtk::Align::Center);
    icon.set_hexpand(true);
    holder.append(&icon);
    // The icon expands to sit in the middle of this box; the box itself stays as wide as a picture.
    holder.set_hexpand(false);
    row.append(&holder);
    let label = ui::lbl(text, "");
    label.set_hexpand(true);
    row.append(&label);
    row
}

pub fn manage_current(app: &A) {
    if let Some(project) = app.project() {
        manage(app, None, &project);
    }
}

/// The people of a project: add, rename, remove, bring back. Every change saves at once.
pub fn manage(app: &A, parent: Option<&gtk::Window>, project: &Project) {
    let (window, body) = modal(app, &format!("People in {}", project.name), 460);
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }
    let list = ui::vbox(4);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(380)
        .child(&list)
        .build();
    body.append(&scroller);
    let add = ui::hbox(8);
    let name = gtk::Entry::new();
    name.set_placeholder_text(Some("Add someone by name"));
    name.set_hexpand(true);
    add.append(&name);
    body.append(&add);
    let problem = ui::wrapped("", "small problem", 56);
    problem.set_visible(false);
    body.append(&problem);
    body.append(&ui::wrapped(
        "Their names are for this board only; no one is told or invited. When someone is removed, their name stays in \
         History and their open work items become unassigned.",
        "dim small",
        62,
    ));

    let shown =
        Rc::new(People { app: app.clone(), project: project.id.clone(), window: window.downgrade(), list, problem });
    shown.fill();
    let (people, field) = (shown.clone(), name.clone());
    let submit = Rc::new(move || {
        if field.text().trim().is_empty() {
            return;
        }
        if people.done(people.app.store.add_member(people.project.clone(), field.text().to_string())) {
            field.set_text("");
            field.grab_focus();
        }
    });
    let on_enter = submit.clone();
    name.connect_activate(move |_| on_enter());
    add.append(&ui::text_button("Add", "pill primary", move || submit()));
    window.present();
    name.grab_focus();
}

struct People {
    app: A,
    project: String,
    window: glib::WeakRef<gtk::Window>,
    list: gtk::Box,
    problem: gtk::Label,
}

impl People {
    /// Shows what went wrong under the list, or the list anew.
    fn done<T>(self: &Rc<Self>, result: Result<T, openboard_core::CoreError>) -> bool {
        let worked = result.is_ok();
        self.problem.set_visible(!worked);
        match result {
            Ok(_) => {
                self.app.refresh();
                self.fill();
            }
            Err(error) => self.problem.set_text(&error.to_string()),
        }
        worked
    }

    fn fill(self: &Rc<Self>) {
        ui::clear(&self.list);
        let everyone = self.app.store.members(Some(self.project.clone())).unwrap_or_default();
        if everyone.is_empty() {
            self.list.append(&ui::lbl("Only you. Set your name in Settings to show up here.", "dim"));
        }
        let named_me = !self.app.store.profile().unwrap_or_default().name.is_empty();
        for member in everyone {
            let row = ui::hbox(8);
            let removed = member.state == MemberState::Removed;
            let who = named(&member, 28);
            who.set_hexpand(true);
            if removed {
                who.set_opacity(0.5);
                who.append(&ui::lbl("Removed", "small"));
            }
            row.append(&who);
            if removed {
                let (people, id) = (self.clone(), member.id.clone());
                row.append(&ui::text_button("Bring Back", "pill", move || {
                    people.done(people.app.store.return_member(id.clone()));
                }));
            } else if member.is_me && named_me {
                let people = self.clone();
                row.append(&ui::text_button("Change…", "pill", move || {
                    let again = people.clone();
                    if let Some(window) = people.window.upgrade() {
                        edit_me(&people.app, &window, move || again.fill());
                    }
                }));
            } else {
                row.append(&ui::menu_button(&ui::icon("dots"), "Change this person", self.items(&member, named_me)));
            }
            self.list.append(&row);
        }
    }

    fn items(self: &Rc<Self>, member: &Member, named_me: bool) -> Vec<Item> {
        let mut items = Vec::new();
        let (people, m) = (self.clone(), member.clone());
        items.push(ui::item("Rename…", move || {
            let Some(window) = people.window.upgrade() else { return };
            let (again, m) = (people.clone(), m.clone());
            let now = m.name.clone();
            prompt_over(&people.app, &window, "Rename", "", &now, move |name| {
                again.done(again.app.store.update_member(Member { name, ..m.clone() }));
            });
        }));
        if named_me {
            let (people, id) = (self.clone(), member.id.clone());
            items.push(ui::item("This Is Me", move || {
                people.done(people.app.store.set_me(id.clone()));
            }));
        }
        let (people, m) = (self.clone(), member.clone());
        items.push(ui::item("Remove…", move || {
            let Some(window) = people.window.upgrade() else { return };
            let (again, id) = (people.clone(), m.id.clone());
            ask(
                &window,
                &format!("Remove {}?", m.name),
                "Their open work items become unassigned. Their name stays in History.",
                "Remove",
                move || {
                    again.done(again.app.store.remove_member(id.clone()));
                },
            );
        }));
        items
    }
}

/// The You row of Settings: picture and name, or a button to set them.
pub fn me_row(app: &A, window: &gtk::Window) -> gtk::Box {
    let slot = ui::hbox(8);
    fill_me(app, window, &slot);
    slot
}

fn fill_me(app: &A, window: &gtk::Window, slot: &gtk::Box) {
    ui::clear(slot);
    let profile = app.store.profile().unwrap_or_default();
    let set = !profile.name.is_empty();
    if set {
        slot.append(&picture(&profile.name, &profile.color, &profile.icon, 24));
    }
    let name = ui::lbl(if set { &profile.name } else { "Not set" }, if set { "" } else { "dim" });
    name.set_hexpand(true);
    slot.append(&name);
    let (a, weak, target) = (app.clone(), window.downgrade(), slot.clone());
    slot.append(&ui::text_button(if set { "Change…" } else { "Set Your Name…" }, "pill", move || {
        let Some(window) = weak.upgrade() else { return };
        let (b, weak, target) = (a.clone(), weak.clone(), target.clone());
        edit_me(&a, &window, move || {
            if let Some(window) = weak.upgrade() {
                fill_me(&b, &window, &target);
            }
        });
    }));
}

/// This computer's person: name, color, and an emoji in place of their initials.
fn edit_me(app: &A, parent: &gtk::Window, then: impl Fn() + 'static) {
    let saved = app.store.profile().unwrap_or_default();
    let (window, body) = modal(app, "You", 420);
    window.set_transient_for(Some(parent));
    let draft = Rc::new(RefCell::new(saved.clone()));

    let look = ui::hbox(12);
    let face = ui::hbox(0);
    let show: Rc<dyn Fn()> = {
        let (draft, face) = (draft.clone(), face.clone());
        Rc::new(move || {
            ui::clear(&face);
            let d = draft.borrow();
            face.append(&picture(&d.name, if d.color.is_empty() { "blue" } else { &d.color }, &d.icon, 44));
        })
    };
    show();
    look.append(&face);
    let choose = gtk::MenuButton::new();
    choose.set_label("Choose Emoji…");
    choose.add_css_class("ob-pill");
    choose.set_valign(gtk::Align::Center);
    let emoji = gtk::EmojiChooser::new();
    let (d, redraw) = (draft.clone(), show.clone());
    emoji.connect_emoji_picked(move |_, picked| {
        d.borrow_mut().icon = picked.to_string();
        redraw();
    });
    choose.set_popover(Some(&emoji));
    look.append(&choose);
    let (d, redraw) = (draft.clone(), show.clone());
    look.append(&ui::text_button("Use Initials", "pill", move || {
        d.borrow_mut().icon.clear();
        redraw();
    }));
    body.append(&field("Picture", &look));

    let name = gtk::Entry::new();
    name.set_text(&saved.name);
    name.set_placeholder_text(Some("Your name"));
    let (d, redraw) = (draft.clone(), show.clone());
    name.connect_changed(move |name| {
        d.borrow_mut().name = name.text().trim().to_string();
        redraw();
    });
    body.append(&field("Name", &name));

    let colors = ui::hbox(2);
    let dots: Rc<RefCell<Vec<(&str, gtk::Button)>>> = Rc::default();
    for color in COLORS {
        let (d, redraw, all) = (draft.clone(), show.clone(), dots.clone());
        let dot = ui::button(&ui::glyph(Glyph::Dot(Rgb::token(color)), 22), "bare accent", color, move || {
            d.borrow_mut().color = color.into();
            redraw();
            for (name, dot) in all.borrow().iter() {
                if *name == color { dot.add_css_class("ob-on") } else { dot.remove_css_class("ob-on") }
            }
        });
        if saved.color == color {
            dot.add_css_class("ob-on");
        }
        colors.append(&dot);
        dots.borrow_mut().push((color, dot));
    }
    body.append(&field("Color", &colors));
    body.append(&ui::wrapped(
        "Your name shows in History on what you and your agents do, and in every project you’re in. It stays on this \
         computer until you share a project.",
        "dim small",
        56,
    ));
    let problem = ui::wrapped("", "small problem", 52);
    problem.set_visible(false);
    body.append(&problem);

    let (a, weak, then) = (app.clone(), window.downgrade(), Rc::new(then));
    let save = Rc::new(move || {
        let wanted = draft.borrow().clone();
        match a.store.set_profile(wanted) {
            Ok(_) => {
                a.refresh();
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                then();
            }
            Err(error) => {
                problem.set_text(&error.to_string());
                problem.set_visible(true);
            }
        }
    });
    let on_enter = save.clone();
    name.connect_activate(move |_| on_enter());
    body.append(&super::buttons(&window, "Save", move || save()));
    window.present();
    name.grab_focus();
}

/// Project settings' People row: their pictures, and a window for the rest.
pub fn project_row(app: &A, window: &gtk::Window, project: &Project) -> gtk::Box {
    let row = ui::hbox(8);
    let faces = ui::hbox(4);
    faces.set_hexpand(true);
    row.append(&faces);
    let (a, p, weak) = (app.clone(), project.clone(), window.downgrade());
    row.append(&ui::text_button("Manage…", "pill", move || manage(&a, weak.upgrade().as_ref(), &p)));
    let (a, pid) = (app.clone(), project.id.clone());
    let fill = move || {
        ui::clear(&faces);
        let everyone = a.store.members(Some(pid.clone())).unwrap_or_default();
        let here: Vec<&Member> = active(&everyone, &pid).collect();
        for member in here.iter().take(6) {
            faces.append(&avatar(member, 24));
        }
        match here.len() {
            0 => faces.append(&ui::lbl("Only you", "dim")),
            many if many > 6 => faces.append(&ui::lbl(&format!("+{}", many - 6), "dim small")),
            _ => {}
        }
    };
    fill();
    window.connect_is_active_notify(move |_| fill());
    row
}
