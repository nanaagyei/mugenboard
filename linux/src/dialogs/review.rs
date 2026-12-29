//! Looking at what an agent did once it says it's finished: its summary, the project's checks, and
//! the changed lines of each file. Then Accept, Ask for Changes, or Discard.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::agents::{
    AgentCheck, AgentCheckState, AgentDiffKind, AgentDiffLine, AgentFileChange, AgentReview, AgentReviewFile,
    AgentRunState,
};

use super::agents::{text_box, text_of};
use super::{ask, buttons, modal};
use crate::panel::github::open_folder;
use crate::runs::away;
use crate::{A, ui};

struct Window {
    app: A,
    run: String,
    window: gtk::Window,
    /// Everything but the buttons, filled when Git has answered.
    body: gtk::Box,
    checks: gtk::Box,
    status: gtk::Label,
    buttons: gtk::Box,
    review: RefCell<Option<AgentReview>>,
}

/// The review of the open item's run, when there is one to do.
pub(crate) fn show_selected(app: &A) {
    let run = {
        let s = app.st.borrow();
        let task = s.selected.as_ref().and_then(|id| s.tasks.iter().find(|task| task.id == *id));
        task.and_then(|task| crate::runs::current(&s, task))
            .filter(|run| run.state == AgentRunState::Review)
            .map(|run| run.id.clone())
    };
    if let Some(run) = run {
        show(app, &run);
    }
}

pub(crate) fn show(app: &A, run: &str) {
    let (window, all) = modal(app, "Review", 940);
    window.set_resizable(true);
    window.set_default_height(680);
    let status = ui::wrapped("Looking at what changed…", "dim", 90);
    let view = Rc::new(Window {
        app: app.clone(),
        run: run.to_string(),
        window: window.clone(),
        body: ui::vbox(12),
        checks: ui::vbox(6),
        status,
        buttons: ui::hbox(8),
        review: RefCell::default(),
    });
    view.body.set_vexpand(true);
    all.append(&view.body);
    all.append(&view.status);
    all.append(&view.buttons);
    load(&view, true);
    // The checks may be on their way, started by the app as the agent finished.
    let weak = Rc::downgrade(&view);
    glib::timeout_add_seconds_local(1, move || {
        let Some(view) = weak.upgrade() else { return glib::ControlFlow::Break };
        let is_open = view.review.borrow().as_ref().is_some_and(|review| {
            review.checks.iter().any(|check| matches!(check.state, AgentCheckState::Running | AgentCheckState::Waiting))
        });
        if is_open {
            load(&view, false);
        }
        glib::ControlFlow::Continue
    });
    // The view lives as long as its window.
    let kept = RefCell::new(Some(view));
    window.connect_close_request(move |_| {
        kept.take();
        glib::Propagation::Proceed
    });
    window.present();
}

/// Reads the review again; `all` draws the files too, otherwise only the checks.
fn load(view: &Rc<Window>, all: bool) {
    let keeps_problem = view.status.has_css_class("ob-problem");
    let (id, weak) = (view.run.clone(), Rc::downgrade(view));
    away(
        &view.app,
        move |hub| hub.review(id),
        move |review| {
            let Some(view) = weak.upgrade() else { return };
            match review {
                Ok(review) => {
                    let has_new_checks = view.review.borrow().as_ref().is_none_or(|old| old.checks != review.checks);
                    // The core counts them as seen from now on, so they have to be drawn.
                    let old = view.review.borrow().as_ref().map(|old| old.task_changes.clone());
                    let all = all || old.is_some_and(|old| old != review.task_changes);
                    if all {
                        if !keeps_problem {
                            say(&view, "", false);
                        }
                        fill(&view, &review);
                    }
                    if all || has_new_checks {
                        fill_checks(&view, &review);
                    }
                    view.review.replace(Some(review));
                }
                Err(problem) if all => say(&view, &problem, true),
                Err(_) => {}
            }
        },
    );
}

fn say(view: &Window, text: &str, is_problem: bool) {
    view.status.set_text(text);
    view.status.set_visible(!text.is_empty());
    for (class, on) in [("ob-problem", is_problem), ("ob-dim", !is_problem)] {
        if on { view.status.add_css_class(class) } else { view.status.remove_css_class(class) }
    }
}

fn fill(view: &Rc<Window>, review: &AgentReview) {
    ui::clear(&view.body);
    ui::clear(&view.buttons);
    let number = view.app.task(&review.task_id).or_else(|| view.app.store.task(review.task_id.clone()).ok().flatten());
    if let Some(task) = number {
        let key = view.app.st.borrow().projects.iter().find(|one| one.id == task.project_id).map(|one| one.key.clone());
        let head = ui::hbox(10);
        head.append(&ui::lbl(&crate::pages::task_id(&key.unwrap_or_default(), &task), "dim"));
        head.append(&ui::lbl(&task.title, "strong"));
        view.body.append(&head);
    }
    if !review.summary.is_empty() {
        view.body.append(&crate::markdown::reader(&view.app, &review.summary, 200));
    }
    if !review.task_changes.is_empty() {
        view.body.append(&task_changes(&review.task_changes));
    }
    let place = ui::hbox(6);
    place.append(&ui::icon("branch"));
    place.append(&ui::lbl(&review.branch, "small"));
    let (a, folder) = (view.app.clone(), review.folder.clone());
    let tip = format!("Open its folder, {folder}");
    place.append(&ui::button(&ui::icon("folder"), "bare", &tip, move || open_folder(&a, &folder)));
    view.body.append(&place);
    view.body.append(&view.checks);
    view.body.append(&files(view, review));

    let weak = Rc::downgrade(view);
    view.buttons.append(&ui::text_button("Discard…", "pill", {
        let weak = weak.clone();
        move || {
            if let Some(view) = weak.upgrade() {
                discard(&view);
            }
        }
    }));
    view.buttons.append(&ui::spacer());
    view.buttons.append(&ui::text_button("Ask for Changes…", "pill", {
        let weak = weak.clone();
        move || {
            if let Some(view) = weak.upgrade() {
                ask_for_changes(&view);
            }
        }
    }));
    let accept = ui::button(
        &gtk::Label::new(Some("Accept")),
        "pill primary",
        "Moves the item to Done. The branch stays for you to push.",
        move || {
            if let Some(view) = weak.upgrade() {
                accept(&view);
            }
        },
    );
    view.buttons.append(&accept);
}

/// What others wrote in the task while the agent worked, which it doesn't know.
fn task_changes(lines: &[AgentDiffLine]) -> gtk::Box {
    let card = ui::vbox(6);
    card.add_css_class("ob-inner");
    let head = ui::hbox(6);
    head.append(&ui::tinted("alert", "warn", 14));
    head.append(&ui::lbl("The task changed while the agent worked", "strong"));
    card.append(&head);
    let list = ui::vbox(2);
    for line in lines {
        let (mark, class) = if line.kind == AgentDiffKind::Removed { ("−", "problem") } else { ("+", "good") };
        let row = ui::hbox(8);
        let mark = ui::lbl(mark, &format!("strong {class}"));
        mark.set_valign(gtk::Align::Start);
        row.append(&mark);
        row.append(&ui::wrapped(&line.text, "small", 100));
        list.append(&row);
    }
    let scroll = gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).max_content_height(120);
    card.append(&scroll.hscrollbar_policy(gtk::PolicyType::Never).build());
    let about =
        "It worked from the text before this. Accept the work as it is, or tell the agent with Ask for Changes.";
    card.append(&ui::wrapped(about, "dim small", 110));
    card
}

/// The changes as the start of a comment, for the person to edit.
fn as_comment(lines: &[AgentDiffLine]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut text = String::from("The task changed while you worked:\n");
    for line in lines {
        let word = if line.kind == AgentDiffKind::Removed { "Not any more" } else { "New" };
        text.push_str(&format!("- {word}: {}\n", line.text));
    }
    text
}

fn fill_checks(view: &Rc<Window>, review: &AgentReview) {
    ui::clear(&view.checks);
    if review.checks.is_empty() {
        let text = "This project has no checks. Add some, such as cargo test, in Project Settings.";
        view.checks.append(&ui::wrapped(text, "dim small", 110));
        return;
    }
    if !review.changed_checks.is_empty() {
        let row = ui::hbox(6);
        row.append(&ui::tinted("alert", "warn", 14));
        let names = review.changed_checks.join(", ");
        row.append(&ui::wrapped(&format!("The agent changed files the checks are made of: {names}"), "small", 100));
        view.checks.append(&row);
    }
    let is_running = review.checks.iter().any(|check| check.state == AgentCheckState::Running);
    for check in &review.checks {
        view.checks.append(&check_row(check));
    }
    if !is_running {
        let was_run = review.checks.iter().all(|check| check.state != AgentCheckState::Waiting);
        let weak = Rc::downgrade(view);
        let run = ui::text_button(if was_run { "Run Checks Again" } else { "Run Checks" }, "pill", move || {
            let Some(view) = weak.upgrade() else { return };
            let (id, weak) = (view.run.clone(), Rc::downgrade(&view));
            away(
                &view.app,
                move |hub| hub.run_checks(id, true),
                move |ran| {
                    let Some(view) = weak.upgrade() else { return };
                    match ran {
                        Ok(()) => load(&view, false),
                        Err(problem) => say(&view, &problem, true),
                    }
                    view.app.refresh();
                },
            );
            let weak = Rc::downgrade(&view);
            glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                if let Some(view) = weak.upgrade() {
                    load(&view, false);
                }
            });
        });
        run.set_halign(gtk::Align::Start);
        view.checks.append(&run);
    }
}

fn check_row(check: &AgentCheck) -> gtk::Widget {
    let (icon, class, state) = match check.state {
        AgentCheckState::Waiting => ("clock", "", "Not run"),
        AgentCheckState::Running => ("clock", "", "Running…"),
        AgentCheckState::Passed => ("spark", "good", "Passed"),
        AgentCheckState::Failed => ("alert", "warn", "Failed"),
        AgentCheckState::TimedOut => ("alert", "warn", "Took too long"),
    };
    let row = ui::hbox(8);
    row.append(&ui::tinted(icon, class, 14));
    let name = ui::lbl(&check.command, "small mono");
    name.set_max_width_chars(80);
    name.set_tooltip_text(Some(&check.command));
    row.append(&name);
    let seconds = check.seconds.map(|seconds| format!(" in {seconds} s")).unwrap_or_default();
    row.append(&ui::lbl(&format!("{state}{seconds}"), "dim small"));
    if check.output.is_empty() {
        return row.upcast();
    }
    let output = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).build();
    output.add_css_class("ob-plain");
    output.buffer().set_text(&check.output);
    let scroll = gtk::ScrolledWindow::builder().child(&output).min_content_height(130).has_frame(true).build();
    let expander = gtk::Expander::new(None);
    expander.set_label_widget(Some(&row));
    expander.set_child(Some(&scroll));
    expander.upcast()
}

/// The list of files, and the changed lines of the one that is chosen.
fn files(view: &Rc<Window>, review: &AgentReview) -> gtk::Widget {
    if review.files.is_empty() {
        let none = ui::lbl("No files changed.", "dim");
        none.set_vexpand(true);
        return none.upcast();
    }
    let list = gtk::ListBox::new();
    list.add_css_class("ob-files");
    list.set_selection_mode(gtk::SelectionMode::Browse);
    for file in &review.files {
        list.append(&file_row(file));
    }
    let names = gtk::ScrolledWindow::builder().child(&list).has_frame(true).width_request(280).build();
    names.set_hscrollbar_policy(gtk::PolicyType::Never);
    let text = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).build();
    text.add_css_class("ob-plain");
    text.set_left_margin(8);
    let tags = text.buffer().tag_table();
    for (name, color) in [("added", "rgba(46,160,67,0.22)"), ("removed", "rgba(255,69,58,0.2)")] {
        tags.add(&gtk::TextTag::builder().name(name).paragraph_background(color).build());
    }
    let shown = gtk::ScrolledWindow::builder().child(&text).has_frame(true).hexpand(true).build();
    let both = ui::hbox(10);
    both.append(&names);
    both.append(&shown);
    both.set_vexpand(true);

    let (weak, all) = (Rc::downgrade(view), review.files.clone());
    list.connect_row_selected(move |list, row| {
        let (Some(view), Some(file)) = (weak.upgrade(), row.and_then(|row| all.get(row.index() as usize))) else {
            return;
        };
        let buffer = text.buffer();
        if !file.skipped.is_empty() {
            return buffer.set_text(&format!("{}. Open the folder to look at it.", file.skipped));
        }
        buffer.set_text("");
        let (id, path, list, at) = (view.run.clone(), file.path.clone(), list.clone(), row.map(|row| row.index()));
        away(
            &view.app,
            move |hub| hub.review_file(id, path),
            move |lines| {
                // Another file may have been chosen since.
                if list.selected_row().map(|row| row.index()) != at {
                    return;
                }
                match lines {
                    Ok(lines) => write(&buffer, &lines),
                    Err(problem) => buffer.set_text(&problem),
                }
            },
        );
    });
    list.select_row(list.row_at_index(0).as_ref());
    both.upcast()
}

fn file_row(file: &AgentReviewFile) -> gtk::Box {
    let row = ui::hbox(8);
    let name = ui::lbl(&file.path, "small");
    name.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    name.set_tooltip_text(Some(&file.path));
    name.set_hexpand(true);
    row.append(&name);
    match file.change {
        AgentFileChange::Added => row.append(&ui::lbl("New", "dim small")),
        AgentFileChange::Deleted => row.append(&ui::lbl("Deleted", "dim small")),
        AgentFileChange::Changed => {}
    }
    if file.added > 0 {
        row.append(&ui::lbl(&format!("+{}", file.added), "small good"));
    }
    if file.removed > 0 {
        row.append(&ui::lbl(&format!("−{}", file.removed), "small problem"));
    }
    row
}

fn write(buffer: &gtk::TextBuffer, lines: &[AgentDiffLine]) {
    if lines.is_empty() {
        return buffer.set_text("Only its permissions changed, or it is empty.");
    }
    let mut end = buffer.end_iter();
    for line in lines {
        let (mark, tag) = match line.kind {
            AgentDiffKind::Gap => {
                buffer.insert(&mut end, "   ⋯\n");
                continue;
            }
            AgentDiffKind::Same => (' ', None),
            AgentDiffKind::Added => ('+', Some("added")),
            AgentDiffKind::Removed => ('−', Some("removed")),
        };
        let text = format!("{:>4} {mark} {}\n", line.number, line.text);
        match tag {
            Some(tag) => buffer.insert_with_tags_by_name(&mut end, &text, &[tag]),
            None => buffer.insert(&mut end, &text),
        }
    }
}

/// Runs a decision away from the window, which closes when it worked.
fn decide(
    view: &Rc<Window>,
    doing: &str,
    job: impl FnOnce(&openboard_core::agents::AgentHub, String) -> Result<(), openboard_core::CoreError> + Send + 'static,
) {
    say(view, doing, false);
    view.buttons.set_sensitive(false);
    let (id, view) = (view.run.clone(), view.clone());
    away(
        &view.app.clone(),
        move |hub| job(hub, id),
        move |done| {
            view.buttons.set_sensitive(true);
            view.app.refresh();
            match done {
                Ok(()) => view.window.close(),
                Err(problem) => {
                    say(&view, &problem, true);
                    // The task may have changed since it was drawn.
                    load(&view, false);
                }
            }
        },
    );
}

fn accept(view: &Rc<Window>) {
    let Some((count, message)) = view.review.borrow().as_ref().map(|one| (one.uncommitted, one.message.clone())) else {
        return;
    };
    if count == 0 {
        return decide(view, "Moving it to Done…", |hub, id| hub.accept(id, None).map(|_| ()));
    }
    let (window, body) = modal(&view.app, "Commit first?", 480);
    window.set_transient_for(Some(&view.window));
    let files = if count == 1 { "1 file has".to_string() } else { format!("{count} files have") };
    let about = format!(
        "{files} changes that aren’t committed. Commit them on the branch with this message, or accept and leave them as they are."
    );
    body.append(&ui::wrapped(&about, "", 60));
    let (text, scroll) = text_box(120);
    text.buffer().set_text(&message);
    body.append(&scroll);
    let (v, weak) = (view.clone(), window.downgrade());
    let row = buttons(&window, "Commit and Accept", {
        let (v, weak) = (v.clone(), weak.clone());
        move || {
            let message = text_of(&text);
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            decide(&v, "Committing…", |hub, id| hub.accept(id, Some(message)).map(|_| ()));
        }
    });
    let without = ui::text_button("Accept Without", "pill", move || {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
        decide(&v, "Moving it to Done…", |hub, id| hub.accept(id, None).map(|_| ()));
    });
    row.prepend(&without);
    body.append(&row);
    window.present();
}

fn ask_for_changes(view: &Rc<Window>) {
    let (window, body) = modal(&view.app, "Ask for changes", 480);
    window.set_transient_for(Some(&view.window));
    let about = "The agent goes on with the same session in a new terminal and reads this first. It is kept in the \
                 item’s notes too. A terminal it still has open closes.";
    body.append(&ui::wrapped(about, "dim", 60));
    let (text, scroll) = text_box(140);
    let changes = view.review.borrow().as_ref().map(|review| as_comment(&review.task_changes));
    text.buffer().set_text(&changes.unwrap_or_default());
    body.append(&scroll);
    let (v, weak, words) = (view.clone(), window.downgrade(), text.clone());
    body.append(&buttons(&window, "Send", move || {
        let comment = text_of(&words);
        if comment.trim().is_empty() {
            words.grab_focus();
            return;
        }
        if let Some(window) = weak.upgrade() {
            window.close();
        }
        decide(&v, "Opening the agent…", |hub, id| hub.ask_for_changes(id, comment));
    }));
    window.present();
    text.grab_focus();
}

fn discard(view: &Rc<Window>) {
    let Some((count, branch)) = view.review.borrow().as_ref().map(|one| (one.uncommitted, one.branch.clone())) else {
        return;
    };
    let lost = match count {
        0 => "Everything in it is committed.".to_string(),
        1 => "Changes in 1 file aren’t committed and are lost for good.".to_string(),
        count => format!("Changes in {count} files aren’t committed and are lost for good."),
    };
    let detail = format!("The branch’s folder is removed. {lost} The branch {branch} stays, with its commits.");
    let v = view.clone();
    ask(&view.window, "Discard this work?", &detail, "Discard", move || {
        decide(&v, "Removing the folder…", |hub, id| hub.discard(id));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changed_starts_the_comment() {
        let line = |kind, text: &str| AgentDiffLine { kind, number: 0, text: text.into() };
        assert_eq!(as_comment(&[]), "");
        assert_eq!(
            as_comment(&[line(AgentDiffKind::Removed, "Red tiles"), line(AgentDiffKind::Added, "Blue tiles")]),
            "The task changed while you worked:\n- Not any more: Red tiles\n- New: Blue tiles\n"
        );
    }
}
