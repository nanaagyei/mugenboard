//! The task panel's GitHub part: the item's issue, its pull request, and its branch.

use std::path::Path;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::github::people::{Holder, choices};
use openboard_core::github::pulls::PullRequest;
use openboard_core::github::sync::{has_own_words, is_disconnected, is_held};
use openboard_core::worktree::{self, Work};
use openboard_core::{CoreError, OutsideLink, TaskItem, TaskStatus};

use super::{prop, web_url};
use crate::dialogs::agents::{can_start, start_with_agent};
use crate::dialogs::github::{open_page, plain, start_work, work};
use crate::people::on_github;
use crate::{A, dialogs, ui};

/// Everything these rows show; they are drawn again when it changes.
#[derive(PartialEq)]
pub(super) struct Shown {
    /// The project's repository, which an issue can be made in.
    repository: Option<String>,
    issue: Option<OutsideLink>,
    pull: Option<PullRequest>,
    work: Option<Work>,
    /// The project has a local folder to branch from.
    folder: bool,
    /// An agent can start on it.
    agent: bool,
    /// An issue is on its way.
    creating: bool,
    /// Who has the issue on GitHub.
    holders: Vec<Holder>,
    /// Title or notes differ from the issue's and stay here.
    own_words: bool,
}

impl Shown {
    /// `held`: an agent has the item now. The panel tells it apart from the item, whose own field it
    /// leaves empty.
    pub(super) fn read(app: &A, task: &TaskItem, held: bool) -> Shown {
        let s = app.st.borrow();
        Shown {
            repository: s.github.clone(),
            issue: s.issues.get(&task.id).cloned(),
            pull: s.pulls.get(&task.id).cloned(),
            work: worktree::work(&app.store, &task.id).ok().flatten(),
            folder: s.folder.is_some(),
            agent: !held && can_start(app, task),
            creating: app.creating.borrow().contains(&task.id),
            holders: s.holders.get(&task.id).cloned().unwrap_or_default(),
            // The panel's own copy of the item has no title and notes.
            own_words: (s.tasks.iter().find(|one| one.id == task.id).zip(s.issues.get(&task.id)))
                .is_some_and(|(task, issue)| has_own_words(issue, task))
                && choices(&app.store, &task.project_id).is_ok_and(|choices| !choices.sends_all),
        }
    }
}

/// Projects that use neither GitHub nor Git don't see any of this.
pub(super) fn fill(app: &A, slot: &gtk::Box, task: &TaskItem, shown: &Shown) {
    ui::clear(slot);
    if let Some(issue) = &shown.issue {
        slot.append(&prop("issue", "Issue", &issue_value(app, issue)));
        if !shown.holders.is_empty() {
            let who = ui::lbl(&on_github(&shown.holders), "");
            who.set_ellipsize(gtk::pango::EllipsizeMode::End);
            who.set_max_width_chars(26);
            who.set_tooltip_text(Some(&on_github(&shown.holders)));
            slot.append(&prop("person", "On GitHub", &who));
        }
        if is_held(issue) && task.assignee_id.is_some() {
            slot.append(&held(app, task, &shown.holders));
        }
        if shown.own_words {
            slot.append(&own_words(app, task));
        }
    } else if shown.repository.is_some() {
        slot.append(&prop("issue", "Issue", &create_value(app, task, shown)));
    }
    if let Some(pull) = &shown.pull {
        slot.append(&prop("pull", "Pull request", &pull_value(app, pull)));
    }
    if let Some(work) = shown.work.as_ref().filter(|work| !work.branch.is_empty()) {
        slot.append(&prop("branch", "Branch", &branch_value(app, task, work)));
    } else if task.status != TaskStatus::Done && (shown.folder || shown.repository.is_some()) {
        let (a, id) = (app.clone(), task.id.clone());
        let start = ui::text_button("Start Work…", "pill", move || {
            if let (Some(project), Some(task)) = (a.project(), a.task(&id)) {
                start_work(&a, &project, &task);
            }
        });
        start.set_sensitive(shown.folder);
        slot.append(&prop("branch", "Branch", &start));
        if !shown.folder {
            let why = "Start Work needs a local folder. Choose one in Project Settings.";
            let why = ui::wrapped(why, "dim small", 48);
            why.set_margin_top(4);
            slot.append(&why);
        }
    }
    if shown.agent {
        let (a, id) = (app.clone(), task.id.clone());
        let tip = "Shows what an agent would read, then starts it in your terminal";
        let start = ui::button(&gtk::Label::new(Some("Start with Agent…")), "pill", tip, move || {
            if let Some(task) = a.task(&id) {
                start_with_agent(&a, &task);
            }
        });
        slot.append(&prop("spark", "Agent", &start));
    }
    slot.set_visible(slot.first_child().is_some());
}

/// A button that opens a web page, with the address as its tip.
fn page(app: &A, text: &str, url: &str) -> gtk::Button {
    let (a, address) = (app.clone(), url.to_string());
    let button = ui::button(&ui::lbl(text, ""), "pill", url, move || open_page(&a.win, &address));
    button.set_sensitive(web_url(url));
    button
}

fn copy(app: &A, tip: &str, text: &str) -> gtk::Button {
    let (clipboard, text) = (app.win.clipboard(), text.to_string());
    ui::button(&ui::icon("copy"), "bare", tip, move || clipboard.set_text(&text))
}

fn issue_value(app: &A, issue: &OutsideLink) -> gtk::Box {
    let row = ui::hbox(4);
    if is_disconnected(issue) {
        let gone = ui::lbl("Out of reach", "dim small");
        gone.set_tooltip_text(Some("The issue was deleted or moved, or Mugen may no longer use its repository."));
        row.append(&gone);
    }
    let number = issue.outside_id.rsplit_once('#').map_or(issue.outside_id.clone(), |(_, number)| format!("#{number}"));
    row.append(&page(app, &number, &issue.url));
    row.append(&copy(app, "Copy the issue’s link", &issue.url));
    row
}

/// The person took the item here, and isn't on its issue.
fn held(app: &A, task: &TaskItem, holders: &[Holder]) -> gtk::Box {
    let row = ui::hbox(8);
    row.set_margin_top(4);
    let text = if holders.is_empty() {
        "You’re not on the issue on GitHub. That needs write access to the repository.".to_string()
    } else {
        format!("You’re not on the issue on GitHub, because {} took it first.", on_github(holders))
    };
    let text = ui::wrapped(&text, "dim small", 34);
    text.set_hexpand(true);
    row.append(&text);
    if !holders.is_empty() {
        let (a, id) = (app.clone(), task.id.clone());
        row.append(&ui::text_button("Join", "pill", move || crate::dialogs::people::take(&a, &id, true)));
    }
    row
}

/// Title and notes are the person's own here: send them, or go back to the issue's.
fn own_words(app: &A, task: &TaskItem) -> gtk::Box {
    let part = ui::vbox(6);
    part.set_margin_top(4);
    part.append(&ui::wrapped("Your title or notes differ from the issue’s. They stay here.", "dim small", 48));
    let row = ui::hbox(8);
    let (a, id) = (app.clone(), task.id.clone());
    row.append(&ui::text_button("Send to GitHub…", "pill", move || {
        let (b, id) = (a.clone(), id.clone());
        let detail = "Everyone who can see the issue will see them.";
        dialogs::confirm(&a, "Replace the issue’s title and description?", detail, "Send", move || {
            words(&b, &id, true);
        });
    }));
    let (a, id) = (app.clone(), task.id.clone());
    row.append(&ui::text_button("Use GitHub’s", "pill", move || words(&a, &id, false)));
    part.append(&row);
    part
}

fn words(app: &A, id: &str, send: bool) {
    let Some(project) = app.project() else { return };
    let (a, id) = (app.clone(), id.to_string());
    work(
        app,
        move |github, store| {
            let task = store.task(id.clone())?.ok_or(CoreError::NotFound { id })?;
            if send {
                github.send_words(store, &project, &task)
            } else {
                github.use_github_words(store, &project, &task)
            }
        },
        move |answer| {
            a.refresh();
            if let Err(error) = answer {
                a.error(&plain(&error).0);
            }
        },
    );
}

fn create_value(app: &A, task: &TaskItem, shown: &Shown) -> gtk::Button {
    let (a, id) = (app.clone(), task.id.clone());
    let repository = shown.repository.clone().unwrap_or_default();
    let title = if shown.creating { "Creating…" } else { "Create GitHub Issue…" };
    let button = ui::text_button(title, "pill", move || {
        let (b, id) = (a.clone(), id.clone());
        let detail =
            format!("Its title, notes, and labels go to {repository}, and both sides stay the same from then on.");
        dialogs::confirm(&a, "Create an issue on GitHub?", &detail, "Create", move || create(&b, &id));
    });
    button.set_sensitive(!shown.creating);
    button
}

fn create(app: &A, id: &str) {
    let Some(project) = app.project() else { return };
    app.creating.borrow_mut().insert(id.to_string());
    app.refresh();
    let (a, id, made) = (app.clone(), id.to_string(), id.to_string());
    work(
        app,
        move |github, store| {
            let task = store.task(id.clone())?.ok_or(CoreError::NotFound { id })?;
            github.create_issue(store, &project, &task)
        },
        move |answer| {
            a.creating.borrow_mut().remove(&made);
            a.refresh();
            if let Err(error) = answer {
                a.error(&plain(&error).0);
            }
        },
    );
}

fn pull_value(app: &A, pull: &PullRequest) -> gtk::Box {
    let (state, icon, class) = ui::pull_state(pull.state);
    let row = ui::hbox(6);
    row.append(&ui::tinted(icon, class, 14));
    row.append(&ui::lbl(state, "small"));
    row.append(&page(app, &format!("#{}", pull.number), &pull.url));
    row
}

fn branch_value(app: &A, task: &TaskItem, work: &Work) -> gtk::Box {
    let row = ui::hbox(4);
    let name = ui::lbl(&work.branch, "small strong");
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    name.set_max_width_chars(24);
    name.set_tooltip_text(Some(&work.branch));
    row.append(&name);
    row.append(&copy(app, "Copy the branch’s name", &work.branch));
    if Path::new(&work.folder).is_dir() {
        let (a, folder) = (app.clone(), work.folder.clone());
        let tip = format!("Open its folder, {}", work.folder);
        row.append(&ui::button(&ui::icon("folder"), "bare", &tip, move || open_folder(&a, &folder)));
    } else if task.status != TaskStatus::Done {
        let (a, id) = (app.clone(), task.id.clone());
        let tip = "Its folder is gone. Make it again from the branch.";
        row.append(&ui::button(&gtk::Label::new(Some("Start Work…")), "pill", tip, move || {
            if let (Some(project), Some(task)) = (a.project(), a.task(&id)) {
                start_work(&a, &project, &task);
            }
        }));
    }
    row
}

pub(crate) fn open_folder(app: &A, folder: &str) {
    let (a, folder) = (app.clone(), folder.to_string());
    glib::spawn_future_local(async move {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&folder)));
        if launcher.launch_future(Some(&a.win)).await.is_err() {
            a.error(&format!("Couldn’t open the folder. It is at {folder}"));
        }
    });
}
