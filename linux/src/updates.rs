//! A newer Mugen, said quietly: a question once, whether it may look, then a line in the sidebar when
//! one is out, and both in Settings beside the command. The core asks GitHub, and only after a yes.

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::command_setup::{CommandSetup, CommandState, command_setup, install_command};
use openboard_core::updates::{NewVersion, UpdatePermission, UpdateState};
use openboard_core::{CoreError, ProjectStore};

use crate::dialogs::{self, github::open_page};
use crate::ui;
use crate::{A, State};

const QUESTION: &str = "Once a day, Mugen can ask GitHub if there’s a new version. It says nothing about you.";

/// Runs `job` on another thread; `done` gets its answer here.
fn work<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    glib::spawn_future_local(async move {
        done(match gio::spawn_blocking(job).await {
            Ok(answer) => answer.map_err(|error| error.to_string()),
            Err(_) => Err("Something went wrong. Try again.".into()),
        });
    });
}

fn check(app: &A, done: impl FnOnce(Result<UpdateState, String>) + 'static) {
    let (path, app) = (app.store_path.clone(), app.clone());
    // A store of its own: the network can take a while.
    work(
        move || ProjectStore::open(path)?.check_for_update(),
        move |answer| {
            app.refresh();
            done(answer);
        },
    );
}

/// Asked now and then: looks once a day when it may. Being offline is nobody's business.
pub fn look(app: &A) {
    if app.store.update_check_is_due().unwrap_or(false) {
        check(app, |_| {});
    }
}

fn allow(app: &A, allowed: bool) {
    app.act(app.store.allow_update_checks(allowed));
    if allowed {
        look(app);
    }
}

/// Above the projects in the sidebar: the question, or the new version. Nothing otherwise.
pub fn line(app: &A, s: &State) -> Option<gtk::Box> {
    let state = s.update.as_ref().filter(|state| !state.current.is_empty())?;
    let card = ui::vbox(8);
    card.add_css_class("ob-update");
    let row = ui::hbox(6);
    if state.permission == UpdatePermission::NotAsked {
        card.append(&ui::lbl("Tell you about updates?", "strong"));
        card.append(&ui::wrapped(QUESTION, "small", 26));
        let a = app.clone();
        row.append(&ui::text_button("Yes", "pill primary", move || allow(&a, true)));
        let a = app.clone();
        row.append(&ui::text_button("No", "pill", move || allow(&a, false)));
    } else {
        let new = state.new_version.clone().filter(|new| !new.is_hidden)?;
        let top = ui::hbox(6);
        let title = ui::wrapped(&format!("Mugen {} is available", new.version), "strong", 20);
        title.set_hexpand(true);
        top.append(&title);
        let (a, version) = (app.clone(), new.version.clone());
        top.append(&ui::button(&ui::icon("close"), "bare", "Hide until the next version", move || {
            a.act(a.store.hide_update(version.clone()));
        }));
        card.append(&top);
        let a = app.clone();
        row.append(&ui::text_button("What’s new…", "pill", move || whats_new(&a, &a.win, &new)));
    }
    card.append(&row);
    Some(card)
}

/// What a version brings, and the way to its download.
fn whats_new(app: &A, parent: &impl IsA<gtk::Window>, new: &NewVersion) {
    let (window, body) = dialogs::modal(app, &format!("Mugen {}", new.version), 520);
    window.set_transient_for(Some(parent));
    let notes = if new.notes.is_empty() { "This version has no notes." } else { &new.notes };
    let reader = crate::markdown::reader(app, notes, 380);
    reader.set_propagate_natural_height(true);
    body.append(&reader);
    body.append(&ui::wrapped(
        "Download it, close Mugen, and install it the way you installed this one.",
        "dim small",
        60,
    ));
    let (page, over) = (new.page.clone(), window.downgrade());
    body.append(&dialogs::buttons(&window, "Download", move || {
        if let Some(window) = over.upgrade() {
            open_page(&window, &page);
        }
    }));
    window.present();
}

/// Settings: the switch, what is known, and Check now.
pub fn settings(app: &A, window: &gtk::Window) -> gtk::Box {
    let all = ui::vbox(4);
    let Ok(state) = app.store.update_state() else { return all };
    if state.current.is_empty() {
        all.append(&ui::wrapped(
            "This Mugen was built from source, so it can’t tell which version is newer.",
            "dim",
            40,
        ));
        return all;
    }
    let daily = gtk::CheckButton::with_label("Look for a new version once a day");
    daily.set_active(state.permission == UpdatePermission::Yes);
    daily.set_tooltip_text(Some(QUESTION));
    let a = app.clone();
    daily.connect_toggled(move |daily| allow(&a, daily.is_active()));
    all.append(&daily);
    let row = ui::hbox(8);
    let said = ui::wrapped(&told(&state), "dim small", 30);
    said.set_hexpand(true);
    row.append(&said);
    let place = ui::hbox(0);
    row.append(&place);
    all.append(&row);
    show_button(app, window, &place, &said, state.new_version);
    all
}

fn told(state: &UpdateState) -> String {
    match &state.new_version {
        Some(new) => format!("This is {}. Mugen {} is available.", state.current, new.version),
        None if state.checked_at > 0 => format!("This is {}, the latest when last checked.", state.current),
        None => format!("This is Mugen {}.", state.current),
    }
}

fn show_button(app: &A, window: &gtk::Window, place: &gtk::Box, said: &gtk::Label, new: Option<NewVersion>) {
    ui::clear(place);
    let (a, over) = (app.clone(), window.downgrade());
    let Some(new) = new else {
        let (at, text) = (place.downgrade(), said.clone());
        place.append(&ui::text_button("Check now", "pill", move || {
            let (a, over, at, text) = (a.clone(), over.clone(), at.clone(), text.clone());
            if let Some(place) = at.upgrade() {
                place.set_sensitive(false);
            }
            check(&a.clone(), move |answer| {
                let (Some(window), Some(place)) = (over.upgrade(), at.upgrade()) else { return };
                place.set_sensitive(true);
                match answer {
                    Ok(state) => {
                        text.set_text(&told(&state));
                        show_button(&a, &window, &place, &text, state.new_version);
                    }
                    Err(problem) => text.set_text(&problem),
                }
            });
        }));
        return;
    };
    place.append(&ui::text_button("What’s new…", "pill", move || {
        if let Some(window) = over.upgrade() {
            whats_new(&a, &window, &new);
        }
    }));
}

/// Settings: whether typing `mugen` works, and the button that makes it so.
pub fn command() -> gtk::Box {
    let all = ui::vbox(6);
    all.append(&ui::lbl("Looking…", "dim small"));
    let shown = all.downgrade();
    work(
        || Ok(command_setup()),
        move |answer| {
            if let (Some(all), Ok(setup)) = (shown.upgrade(), answer) {
                show_command(&all, &setup);
            }
        },
    );
    all
}

fn show_command(all: &gtk::Box, setup: &CommandSetup) {
    ui::clear(all);
    let row = ui::hbox(8);
    let mark = match setup.state {
        CommandState::Ready => Some(("check", "good")),
        CommandState::Missing => None,
        _ => Some(("alert", "warn")),
    };
    if let Some((icon, color)) = mark {
        let mark = ui::tinted(icon, color, 16);
        mark.set_valign(gtk::Align::Start);
        row.append(&mark);
    }
    let said = ui::wrapped(&setup.line, "dim small", 34);
    said.set_hexpand(true);
    said.set_selectable(true);
    row.append(&said);
    if setup.state == CommandState::Missing {
        let shown = all.downgrade();
        row.append(&ui::text_button("Install", "pill", move || {
            let shown = shown.clone();
            work(install_command, move |answer| {
                let Some(all) = shown.upgrade() else { return };
                match answer {
                    Ok(setup) => show_command(&all, &setup),
                    Err(problem) => {
                        ui::clear(&all);
                        all.append(&ui::wrapped(&problem, "problem small", 40));
                    }
                }
            });
        }));
    }
    all.append(&row);
    if !setup.fix.is_empty() {
        let row = ui::hbox(8);
        let line = ui::wrapped(&setup.fix, "small", 34);
        line.set_selectable(true);
        line.set_hexpand(true);
        row.append(&line);
        let (fix, clipboard) = (setup.fix.clone(), all.clipboard());
        row.append(&ui::text_button("Copy", "pill", move || clipboard.set_text(&fix)));
        all.append(&row);
    }
}
