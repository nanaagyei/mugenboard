//! Sharing a project: choosing its repository or relay, inviting, letting in, joining, and leaving. The core's
//! `SharingHub` does the work; what needs Git or the network runs on another thread, and the window it was asked
//! from shows the progress and what went wrong. Opening a link never joins by itself.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::share::app::{
    SharedProject, SharingClash, SharingHub, SharingLink, SharingRequest, read_sharing_link, sharing_warning,
};
use openboard_core::share::guide::sharing_guide;
use openboard_core::{CoreError, Member, Profile, Project};

use super::github::{actions, clear_on_close, is_open, open_page, waiting};
use super::{ask, buttons, field, modal};
use crate::{A, sharing, ui};

/// Text in these windows wraps at this many characters.
const WIDE: i32 = 56;
/// Where a new private repository is made. The project's name isn't told to GitHub.
const NEW_REPOSITORY: &str = "https://github.com/new?visibility=private";
/// How often an open window looks for an answer, faster than the project syncs by itself.
const LOOK: u32 = 10;

/// Runs `job` on another thread, and hands the answer to `done` on the window's.
pub(super) fn work<T: Send + 'static>(
    app: &A,
    job: impl FnOnce(&SharingHub) -> Result<T, CoreError> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let (hub, app): (Arc<SharingHub>, A) = (app.sharing.clone(), app.clone());
    glib::spawn_future_local(async move {
        let answer = gio::spawn_blocking(move || job(&hub)).await;
        app.refresh();
        done(match answer {
            Ok(answer) => answer.map_err(|error| error.to_string()),
            Err(_) => Err("Something went wrong. Try again.".into()),
        });
    });
}

/// Has to be read before anything is shared.
fn warning() -> gtk::Box {
    let row = ui::hbox(8);
    let icon = ui::tinted("alert", "warn", 16);
    icon.set_valign(gtk::Align::Start);
    row.append(&icon);
    row.append(&ui::wrapped(&sharing_warning(), "small", WIDE));
    row
}

/// A text to pass on, with a button that copies it.
fn to_copy(window: &gtk::Window, text: &str, action: &'static str) -> gtk::Box {
    let row = ui::hbox(8);
    let shown = gtk::Entry::new();
    shown.set_text(text);
    shown.set_editable(false);
    shown.set_hexpand(true);
    row.append(&shown);
    let (clipboard, text) = (window.clipboard(), text.to_string());
    let copy = gtk::Button::with_label(action);
    copy.add_css_class("ob-pill");
    copy.add_css_class("ob-primary");
    copy.connect_clicked(move |button| {
        clipboard.set_text(&text);
        button.set_label("Copied");
    });
    row.append(&copy);
    row
}

fn code(text: &str) -> gtk::Label {
    let shown = ui::lbl(text, "code");
    shown.set_ellipsize(gtk::pango::EllipsizeMode::None);
    shown.set_selectable(true);
    shown.set_focusable(false);
    shown.set_halign(gtk::Align::Center);
    shown
}

fn close(window: &gtk::Window) -> gtk::Button {
    let weak = window.downgrade();
    ui::text_button("Cancel", "pill", move || {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    })
}

/// The name others see, asked for only while there is none. `true` once it's saved.
fn save_name(app: &A, name: &str) -> Result<(), String> {
    let saved = app.store.profile().unwrap_or_default();
    if saved.name == name.trim() {
        return if saved.name.is_empty() { Err("Enter your name first.".into()) } else { Ok(()) };
    }
    let wanted = Profile { name: name.trim().into(), ..saved };
    app.store.set_profile(wanted).map(|_| app.refresh()).map_err(|error| error.to_string())
}

// ---- sharing ----

/// Where a project is to be stored, as typed.
#[derive(Clone, Default)]
struct Place {
    address: String,
    /// The relay's, for new projects. A repository has none.
    password: Option<String>,
}

/// Share Project: your name and where it's stored, the check, what everyone will see, and the first
/// invitation.
struct Share {
    app: A,
    project: Project,
    window: gtk::Window,
    slot: gtk::Box,
}

pub fn share(app: &A, parent: Option<&gtk::Window>, project: &Project) {
    if sharing::of(&app.st.borrow(), &project.id).is_some() {
        return super::people::manage(app, parent, project);
    }
    let (window, body) = modal(app, &format!("Share {}", project.name), 500);
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    let this = Rc::new(Share { app: app.clone(), project: project.clone(), window: window.clone(), slot });
    this.choose(Place::default(), None);
    window.present();
}

impl Share {
    fn step(&self, number: u32, title: &str) {
        ui::clear(&self.slot);
        self.slot.append(&ui::lbl(&format!("Step {number} of 4"), "dim small"));
        self.slot.append(&ui::lbl(title, "strong"));
    }

    /// Git repository or relay, on top of the first step. Changing it keeps nothing typed: neither
    /// address is of use to the other.
    fn ways(self: &Rc<Self>, is_relay: bool) -> gtk::Box {
        let tabs = ui::hbox(0);
        tabs.add_css_class("ob-tabs");
        tabs.set_homogeneous(true);
        for (title, relay) in [("Git Repository", false), ("Relay", true)] {
            let this = self.clone();
            let password = relay.then(String::new);
            let tab = gtk::Button::with_label(title);
            tab.set_hexpand(true);
            if relay == is_relay {
                tab.add_css_class("ob-on");
            }
            tab.connect_clicked(move |_| {
                if relay != is_relay {
                    this.choose(Place { address: String::new(), password: password.clone() }, None);
                }
            });
            tabs.append(&tab);
        }
        tabs
    }

    fn choose(self: &Rc<Self>, place: Place, problem: Option<&str>) {
        let is_relay = place.password.is_some();
        self.step(1, "Choose where it’s stored");
        self.slot.append(&self.ways(is_relay));
        let text = if is_relay {
            "The project travels through a relay, a small server that you or someone you know runs. It passes \
             everything on and can read none of it."
        } else {
            "The project travels through a Git repository that you and the people you invite can write to. Make a \
             new, empty, private one for it. What’s stored there is encrypted."
        };
        self.slot.append(&ui::wrapped(text, "", WIDE));
        let name = gtk::Entry::new();
        name.set_placeholder_text(Some("What others see"));
        let has_name = !self.app.st.borrow().profile.name.is_empty();
        if has_name {
            name.set_text(&self.app.st.borrow().profile.name);
        } else {
            self.slot.append(&field("Your name", &name));
        }
        let entry = gtk::Entry::new();
        entry.set_text(&place.address);
        let password = gtk::PasswordEntry::builder()
            .placeholder_text("Whoever runs the relay has it")
            .show_peek_icon(true)
            .build();
        if let Some(typed) = &place.password {
            entry.set_placeholder_text(Some("https://relay.example.org"));
            password.set_text(typed);
            self.slot.append(&field("Relay", &entry));
            self.slot.append(&field("Password", &password));
            self.slot.append(&ui::wrapped("People you invite don’t need the password.", "dim small", WIDE));
        } else {
            entry.set_placeholder_text(Some("https://… or git@example.org:team/board.git"));
            self.slot.append(&field("Repository", &entry));
        }
        if let Some(problem) = problem {
            self.slot.append(&ui::wrapped(problem, "problem", WIDE));
        }
        let (this, field, secret) = (self.clone(), entry.clone(), password.clone());
        let go = Rc::new(move || {
            let address = field.text().trim().to_string();
            let place = Place { address, password: is_relay.then(|| secret.text().trim().to_string()) };
            if place.address.is_empty() {
                field.grab_focus();
            } else if place.password.as_ref().is_some_and(String::is_empty) {
                secret.grab_focus();
            } else if let Err(error) = save_name(&this.app, &name.text()) {
                this.choose(place, Some(&error));
            } else {
                this.check(place);
            }
        });
        let (on_enter, also) = (go.clone(), go.clone());
        entry.connect_activate(move |_| on_enter());
        password.connect_activate(move |_| also());
        let mut row = vec![close(&self.window), ui::text_button("Continue", "pill primary", move || go())];
        if !is_relay {
            let weak = self.window.downgrade();
            let new = ui::text_button("New Repository on GitHub…", "pill", move || {
                if let Some(window) = weak.upgrade() {
                    open_page(&window, NEW_REPOSITORY);
                }
            });
            row.insert(0, new);
        }
        self.slot.append(&actions(row));
        self.slot.append(&guide(&self.app));
        entry.grab_focus();
    }

    fn check(self: &Rc<Self>, place: Place) {
        self.step(2, "Checking that it works");
        self.slot.append(&waiting(match place.password {
            Some(_) => "Asking the relay…",
            None => "Asking the repository, with your own Git sign-in…",
        }));
        let (this, asked) = (self.clone(), place.clone());
        work(
            &self.app,
            move |hub| match asked.password {
                Some(password) => hub.check_relay(asked.address, password),
                None => hub.check(asked.address),
            },
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(()) => this.say(place),
                Err(error) => this.choose(place, Some(&error)),
            },
        );
    }

    fn say(self: &Rc<Self>, place: Place) {
        self.step(3, "What will be shared");
        let what = self.app.sharing.what_is_shared(self.project.id.clone()).unwrap_or_default();
        self.slot.append(&ui::wrapped(&what, "", WIDE));
        self.slot.append(&ui::wrapped(&format!("Stored in {}", place.address), "dim small", WIDE));
        self.slot.append(&warning());
        let (back, next, at) = (self.clone(), self.clone(), place.clone());
        self.slot.append(&actions(vec![
            ui::text_button("Back", "pill", move || back.choose(at.clone(), None)),
            close(&self.window),
            ui::text_button("Share Project", "pill primary", move || next.start(place.clone())),
        ]));
    }

    fn start(self: &Rc<Self>, place: Place) {
        self.step(3, "What will be shared");
        self.slot.append(&waiting("Encrypting and sending the project…"));
        let (this, pid, at) = (self.clone(), self.project.id.clone(), place.clone());
        work(
            &self.app,
            move |hub| match at.password {
                Some(password) => hub.share_relay(pid, at.address, password),
                None => hub.share(pid, at.address),
            },
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(()) => this.shared(),
                Err(error) => this.choose(place, Some(&error)),
            },
        );
    }

    fn shared(self: &Rc<Self>) {
        self.step(4, &format!("{} is shared", self.project.name));
        self.slot.append(&ui::wrapped(
            "Now invite someone. Each invitation is for one person, and you let them in yourself.",
            "",
            WIDE,
        ));
        let (later, this) = (self.window.downgrade(), self.clone());
        self.slot.append(&actions(vec![
            ui::text_button("Later", "pill", move || {
                if let Some(window) = later.upgrade() {
                    window.close();
                }
            }),
            ui::text_button("Invite Someone…", "pill primary", move || {
                let (app, project) = (this.app.clone(), this.project.clone());
                this.window.close();
                super::people::manage(&app, None, &project);
                invite(&app, None, &project, false);
            }),
        ]));
    }
}

/// A relay needs nobody to be given access; a repository does.
pub(super) fn on_relay(app: &A, project: &str) -> bool {
    app.sharing.place(project.into()).ok().flatten().is_some_and(|place| place.is_relay)
}

// ---- inviting ----

/// Makes a link and shows it, once: it isn't kept anywhere.
pub(super) fn invite(app: &A, parent: Option<&gtk::Window>, project: &Project, for_me: bool) {
    let title = if for_me { "Add another computer".into() } else { format!("Invite someone to {}", project.name) };
    let (window, body) = modal(app, &title, 500);
    if let Some(parent) = parent.cloned().or_else(front) {
        window.set_transient_for(Some(&parent));
    }
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    slot.append(&waiting("Making a link…"));
    let (a, shown, pid) = (app.clone(), window.clone(), project.id.clone());
    let access =
        if on_relay(app, &project.id) { "" } else { " They also need access to the repository: add them there." };
    work(
        app,
        move |hub| hub.invite(pid, for_me),
        move |answer| {
            if !is_open(&shown) {
                return;
            }
            ui::clear(&slot);
            match answer {
                Ok(link) => {
                    let text = if for_me {
                        "Open this link in Mugen on your other computer. It works once, within 7 days.".into()
                    } else {
                        format!("Send this link to one person. It works once, within 7 days.{access}")
                    };
                    slot.append(&ui::wrapped(&text, "", WIDE));
                    slot.append(&to_copy(&shown, &link, "Copy Link"));
                    let next = if for_me {
                        "When you open it there, you get a code. Compare it with the one here, then let that computer \
                         in under People. The link isn’t shown again."
                    } else {
                        "When they open it, they get a code. Ask them for it by phone or in person, then let them in \
                         under People. The link isn’t shown again."
                    };
                    slot.append(&ui::wrapped(next, "dim small", WIDE));
                    slot.append(&guide(&a));
                }
                Err(error) => slot.append(&ui::wrapped(&error, "problem", WIDE)),
            }
            let weak = shown.downgrade();
            slot.append(&actions(vec![ui::text_button("Done", "pill", move || {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            })]));
        },
    );
    window.present();
}

fn guide(app: &A) -> gtk::Button {
    let a = app.clone();
    let button = ui::text_button("Step-by-Step Guide", "pill", move || steps(&a, false));
    button.set_halign(gtk::Align::Start);
    button
}

/// How a team comes to work on one board, with the two ways to start.
pub fn show_guide(app: &A) {
    steps(app, true)
}

/// The guide over the window in front. Opened from a step of sharing, it only explains that step.
fn steps(app: &A, starts: bool) {
    let over = front();
    let (window, body) = modal(app, "Share a board with your team", 520);
    if let Some(over) = over.filter(|_| !starts) {
        window.set_transient_for(Some(&over));
    }
    let told = sharing_guide();
    let list = ui::vbox(8);
    list.set_margin_end(12);
    list.append(&ui::wrapped(&told.about, "", WIDE));
    for part in told.parts {
        let title = ui::lbl(&part.title, "strong");
        title.set_margin_top(8);
        list.append(&title);
        for (number, step) in (part.first..).zip(part.steps) {
            let row = ui::hbox(8);
            let count = ui::lbl(&format!("{number}."), "dim");
            count.set_width_chars(3);
            count.set_xalign(1.0);
            count.set_valign(gtk::Align::Start);
            row.append(&count);
            let words = ui::wrapped(&step, "", WIDE);
            words.set_hexpand(true);
            row.append(&words);
            list.append(&row);
        }
    }
    let title = ui::lbl("Good to know", "strong");
    title.set_margin_top(8);
    list.append(&title);
    for note in told.notes {
        list.append(&ui::wrapped(&note, "dim small", WIDE));
    }
    body.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(480)
            .build(),
    );
    let closing = |run: Box<dyn Fn()>| {
        let weak = window.downgrade();
        move || {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            run();
        }
    };
    let mut foot = vec![ui::text_button("Close", "pill", closing(Box::new(|| {})))];
    if starts {
        let a = app.clone();
        let join_one = closing(Box::new(move || join(&a, "")));
        foot.push(ui::text_button("Join a Shared Project…", "pill", join_one));
        if let Some(project) = app.project().filter(|project| sharing::of(&app.st.borrow(), &project.id).is_none()) {
            let a = app.clone();
            let share_it = closing(Box::new(move || share(&a, None, &project)));
            foot.push(ui::text_button("Share This Project…", "pill primary", share_it));
        }
    }
    body.append(&actions(foot));
    window.present();
}

/// The window in front, so a new one opens over it.
fn front() -> Option<gtk::Window> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|one| one.downcast::<gtk::Window>().ok())
        .find(|w| w.is_active())
}

/// Someone who asks to join: who they are here, after the codes were compared.
pub(super) fn let_in(
    app: &A,
    parent: &gtk::Window,
    project: &Project,
    request: &SharingRequest,
    others: Vec<Member>,
    done: impl Fn(Result<(), String>) + 'static,
) {
    let who = if request.name.is_empty() { "Someone" } else { &request.name };
    let (window, body) = modal(app, &format!("Let {who} in?"), 460);
    window.set_transient_for(Some(parent));
    body.append(&ui::wrapped(&format!("Only if {who} reads you this same code from their screen:"), "", WIDE));
    body.append(&code(&request.code));
    let mut names = vec![format!("{who}, someone new")];
    names.extend(others.iter().map(|member| format!("{}, already on the board", member.name)));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let choice = gtk::DropDown::from_strings(&names);
    if let Some(at) = others.iter().position(|member| member.name.eq_ignore_ascii_case(&request.name)) {
        choice.set_selected(at as u32 + 1);
    }
    if request.person.is_none() && !others.is_empty() {
        body.append(&field("This is", &choice));
    }
    let what = if request.person.is_some() {
        "This is another computer of someone who is in already."
    } else {
        "They get the whole project, and everything that changes in it from now on."
    };
    body.append(&ui::wrapped(what, "dim small", WIDE));
    let (a, pid, request, weak, done) =
        (app.clone(), project.id.clone(), request.clone(), window.downgrade(), Rc::new(done));
    body.append(&buttons(&window, "Let In", move || {
        let at = (choice.selected() as usize).checked_sub(1).filter(|_| request.person.is_none());
        let member = at.and_then(|at| others.get(at)).map(|member| member.id.clone());
        let (pid, code, done) = (pid.clone(), request.code.clone(), done.clone());
        if let Some(window) = weak.upgrade() {
            window.close();
        }
        work(&a, move |hub| hub.let_in(pid, code, member), move |answer| done(answer));
    }));
    window.present();
}

// ---- joining ----

/// Join a Shared Project: from a link that was opened, or by pasting it.
pub fn join(app: &A, link: &str) {
    let (window, body) = modal(app, "Join a shared project", 500);
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    let this = Rc::new(Join { app: app.clone(), window: window.clone(), slot });
    if link.is_empty() {
        this.paste("", None)
    } else {
        this.read(link)
    }
    window.present();
}

struct Join {
    app: A,
    window: gtk::Window,
    slot: gtk::Box,
}

impl Join {
    fn paste(self: &Rc<Self>, link: &str, problem: Option<&str>) {
        ui::clear(&self.slot);
        self.slot.append(&ui::wrapped("Paste the invitation someone sent you.", "", WIDE));
        let entry = gtk::Entry::new();
        entry.set_text(link);
        entry.set_placeholder_text(Some("mugen://join#…"));
        self.slot.append(&entry);
        if let Some(problem) = problem {
            self.slot.append(&ui::wrapped(problem, "problem", WIDE));
        }
        self.slot.append(&guide(&self.app));
        let (this, text) = (self.clone(), entry.clone());
        let go = Rc::new(move || this.read(&text.text()));
        let on_enter = go.clone();
        entry.connect_activate(move |_| on_enter());
        self.slot
            .append(&actions(vec![close(&self.window), ui::text_button("Continue", "pill primary", move || go())]));
        entry.grab_focus();
    }

    fn read(self: &Rc<Self>, link: &str) {
        match read_sharing_link(link) {
            Ok(about) => self.confirm(link.trim(), &about, None),
            Err(error) => self.paste(link, Some(&error.to_string())),
        }
    }

    fn confirm(self: &Rc<Self>, link: &str, about: &SharingLink, problem: Option<&str>) {
        ui::clear(&self.slot);
        let (project, from) = names(&about.project, &about.from);
        self.slot.append(&ui::wrapped(&project, "title", 32));
        self.slot.append(&ui::wrapped(&format!("{from} invites you to this project."), "", WIDE));
        self.slot.append(&ui::wrapped(&format!("Stored in {}", about.address), "dim small", WIDE));
        let name = gtk::Entry::new();
        name.set_text(&self.app.st.borrow().profile.name);
        name.set_placeholder_text(Some("What the others see"));
        self.slot.append(&field("Your name", &name));
        self.slot.append(&ui::wrapped(
            "Everyone in the project sees what you do in it and gets the files you attach. They see none of your other \
             projects.",
            "dim small",
            WIDE,
        ));
        self.slot.append(&warning());
        if let Some(problem) = problem {
            self.slot.append(&ui::wrapped(problem, "problem", WIDE));
        }
        let (this, link, about, text) = (self.clone(), link.to_string(), about.clone(), name.clone());
        let go = Rc::new(move || match save_name(&this.app, &text.text()) {
            Ok(()) => this.ask(link.clone(), about.clone()),
            Err(error) => this.confirm(&link, &about, Some(&error)),
        });
        let on_enter = go.clone();
        name.connect_activate(move |_| on_enter());
        self.slot
            .append(&actions(vec![close(&self.window), ui::text_button("Ask to Join", "pill primary", move || go())]));
        name.grab_focus();
    }

    fn ask(self: &Rc<Self>, link: String, about: SharingLink) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Asking to join…"));
        let (this, sent) = (self.clone(), link.clone());
        work(
            &self.app,
            move |hub| hub.join(sent),
            move |answer| match answer {
                Ok(code) => {
                    let asked = this.app.sharing.projects().unwrap_or_default();
                    let asked = asked.into_iter().find(|one| one.code == code);
                    if is_open(&this.window) {
                        this.window.close();
                        if let Some(asked) = asked {
                            joining(&this.app, &asked);
                        }
                    }
                }
                Err(error) if is_open(&this.window) => this.confirm(&link, &about, Some(&error)),
                Err(_) => {}
            },
        );
    }
}

fn names(project: &str, from: &str) -> (String, String) {
    let or = |text: &str, other: &str| if text.is_empty() { other.to_string() } else { text.to_string() };
    (or(project, "A shared project"), or(from, "Someone"))
}

/// A project this computer asked to join, until it's here.
pub fn joining(app: &A, shared: &SharedProject) {
    let (project, from) = names(&shared.name, &shared.from);
    let (window, body) = modal(app, &format!("Joining {project}"), 460);
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    let fill = {
        let (a, slot, window) = (app.clone(), slot, window.clone());
        let mut shown: Option<(String, String)> = None;
        move |shared: &SharedProject| {
            let now = (shared.code.clone(), shared.line.clone());
            if shown.as_ref() == Some(&now) {
                return;
            }
            shown = Some(now);
            ui::clear(&slot);
            if shared.code.is_empty() {
                slot.append(&ui::wrapped(&shared.line, "", WIDE));
            } else {
                slot.append(&ui::wrapped(&format!("Tell {from} this code, by phone or in person:"), "", WIDE));
                slot.append(&code(&shared.code));
                slot.append(&ui::wrapped(
                    &format!("The project appears here once {from} lets you in. You can close this window."),
                    "dim",
                    WIDE,
                ));
                slot.append(&ui::wrapped(&shared.line, "dim small", WIDE));
            }
            let (b, number, over) = (a.clone(), shared.number.clone(), window.downgrade());
            let cancel = ui::text_button("Cancel Request…", "pill", move || {
                let Some(window) = over.upgrade() else { return };
                let (c, number, over) = (b.clone(), number.clone(), over.clone());
                ask(
                    &window,
                    "Cancel your request?",
                    "To join later you need a new link.",
                    "Cancel Request",
                    move || {
                        let (number, d, over) = (number.clone(), c.clone(), over.clone());
                        work(
                            &c,
                            move |hub| hub.forget_request(number),
                            move |answer| match (answer, over.upgrade()) {
                                (Ok(()), Some(window)) => window.close(),
                                (Err(error), _) => d.error(&error),
                                _ => {}
                            },
                        );
                    },
                );
            });
            let weak = window.downgrade();
            slot.append(&actions(vec![
                cancel,
                ui::text_button("Close", "pill primary", move || {
                    if let Some(window) = weak.upgrade() {
                        window.close();
                    }
                }),
            ]));
        }
    };
    let mut fill = fill;
    fill(shared);
    window.present();
    let (a, number, shown) = (app.clone(), shared.number.clone(), window.downgrade());
    let asking = Rc::new(Cell::new(false));
    glib::timeout_add_seconds_local(LOOK, move || {
        let Some(window) = shown.upgrade().filter(is_open) else { return glib::ControlFlow::Break };
        let now = a.sharing.projects().unwrap_or_default().into_iter().find(|one| one.number == number);
        match now {
            Some(SharedProject { project_id: Some(project), .. }) => {
                window.close();
                a.open_project(&project);
                return glib::ControlFlow::Break;
            }
            Some(shared) => fill(&shared),
            None => {
                window.close();
                return glib::ControlFlow::Break;
            }
        }
        if !asking.replace(true) {
            let (number, asking) = (number.clone(), asking.clone());
            // What is in the way is in the project's line.
            work(&a, move |hub| hub.sync(number), move |_| asking.set(false));
        }
        glib::ControlFlow::Continue
    });
}

// ---- leaving ----

/// Leave, after asking what becomes of the project on this computer.
pub fn leave(app: &A, parent: Option<&gtk::Window>, project: &Project) {
    let people = app.sharing.people(project.id.clone()).ok().flatten();
    let is_out = sharing::of(&app.st.borrow(), &project.id).is_some_and(|shared| shared.is_out);
    let Some(people) = people else { return };
    let owners = people.people.iter().filter(|one| one.is_owner && !one.is_me).count();
    let i_own = people.people.iter().any(|one| one.is_me && one.is_owner);
    if i_own && owners == 0 && people.people.len() > 1 {
        return app.error("You are the only owner. Make someone else an owner under People first, so they can go on.");
    }
    let (title, detail, keep) = if is_out {
        (
            format!("Stop sharing {}?", project.name),
            "You’re no longer in this project, so nothing new arrives. Keep what’s here as a project of your own, or \
             remove it from this computer.",
            "Keep a Copy",
        )
    } else if people.people.len() > 1 {
        (
            format!("Leave {}?", project.name),
            "The others hear that you left, and nothing new arrives here. Keep a private copy, or remove the project \
             from this computer. Coming back takes a new invitation.",
            "Leave and Keep a Copy",
        )
    } else if on_relay(app, &project.id) {
        (
            format!("Stop sharing {}?", project.name),
            "Nobody else is in it. The project stays on this computer as your own, and is removed from the relay.",
            "Stop Sharing",
        )
    } else {
        (
            format!("Stop sharing {}?", project.name),
            "Nobody else is in it. The project stays on this computer as your own, and what’s in the repository stays \
             there until you delete it.",
            "Stop Sharing",
        )
    };
    let mut choices = vec!["Cancel", keep];
    if is_out || people.people.len() > 1 {
        choices.push(if is_out { "Remove from This Computer" } else { "Leave and Remove" });
    }
    choose(app, parent, &title, detail, &choices, is_out, project);
}

fn choose(
    app: &A,
    parent: Option<&gtk::Window>,
    title: &str,
    detail: &str,
    choices: &[&str],
    only_here: bool,
    project: &Project,
) {
    let over = parent.cloned().unwrap_or_else(|| app.win.clone().upcast());
    let dialog = gtk::AlertDialog::builder()
        .message(title)
        .detail(detail)
        .buttons(choices.to_vec())
        .cancel_button(0)
        .default_button(0)
        .modal(true)
        .build();
    let (a, project, parent) = (app.clone(), project.clone(), parent.cloned());
    dialog.choose(Some(&over), gio::Cancellable::NONE, move |choice| {
        let delete = match choice {
            Ok(1) => false,
            Ok(2) => true,
            _ => return,
        };
        let (b, pid) = (a.clone(), project.id.clone());
        work(
            &a,
            move |hub| if only_here { hub.stop_here(pid, delete) } else { hub.leave(pid, delete) },
            move |answer| match answer {
                Ok(()) => {
                    if let Some(parent) = parent {
                        parent.close();
                    }
                }
                Err(error) if only_here => b.error(&error),
                Err(error) => {
                    let detail = format!(
                        "{error}\n\nYou can stop sharing on this computer only. The others still see you as part of \
                         the project."
                    );
                    let choices = ["Cancel", "Stop Here and Keep a Copy", "Stop Here and Remove"];
                    choose(&b, parent.as_ref(), "The others couldn’t be told", &detail, &choices, true, &project);
                }
            },
        );
    });
}

// ---- both ----

/// View Both: what this person and someone else made of one field, side by side.
pub fn both(app: &A, task_id: &str, clash: &SharingClash) {
    let (window, body) = modal(app, &format!("{} changed the {} too", clash.who, clash.field), 640);
    body.append(&ui::wrapped(
        "You both changed it before seeing the other’s. The newest one is on the board. Both stay in History.",
        "dim",
        72,
    ));
    let sides = ui::hbox(12);
    sides.set_homogeneous(true);
    let yours = ("Yours".to_string(), &clash.mine, clash.mine_counts);
    let theirs = (format!("From {}", clash.who), &clash.theirs, !clash.mine_counts);
    for (title, value, counts) in [yours, theirs] {
        let side = ui::vbox(8);
        let head = ui::hbox(8);
        let name = ui::lbl(&title, "strong");
        name.set_hexpand(true);
        head.append(&name);
        if counts {
            head.append(&ui::lbl("On the board", "dim small"));
        }
        side.append(&head);
        let text = ui::wrapped(if value.is_empty() { "Nothing" } else { value }, "", 34);
        text.set_selectable(true);
        text.set_focusable(false);
        text.set_valign(gtk::Align::Start);
        side.append(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(320)
                .vexpand(true)
                .child(&text)
                .build(),
        );
        let (a, id, field, weak) = (app.clone(), task_id.to_string(), clash.field.clone(), window.downgrade());
        let (action, class) = if counts { ("Keep This", "pill primary") } else { ("Use This Instead", "pill") };
        let use_it = ui::text_button(action, class, move || {
            if a.act(a.sharing.settle_clash(id.clone(), field.clone(), !counts)).is_some()
                && let Some(window) = weak.upgrade()
            {
                window.close();
            }
        });
        use_it.set_halign(gtk::Align::Start);
        side.append(&use_it);
        sides.append(&side);
    }
    body.append(&sides);
    window.present();
}
