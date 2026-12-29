//! The AI tools on this computer: which are installed, which one projects use, and commands of the
//! person's own. Looking starts each program to ask its version, so it runs on another thread with a
//! store of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::agents::{AgentHub, AgentProfile, AgentStart, AgentTool, AgentToolState, BRIEF, SESSION};
use openboard_core::{CoreError, Project, ProjectStore, TaskItem, TaskStatus};

use super::{ask, buttons, field, modal};
use crate::{A, ui};

/// Text in these windows wraps at this many characters.
const WIDE: i32 = 48;

fn hub(app: &A) -> std::sync::Arc<AgentHub> {
    AgentHub::new(app.store.clone())
}

/// What a tool's row says under its name, and whether that is a problem.
fn status(tool: &AgentTool) -> (String, bool) {
    match tool.state {
        AgentToolState::Installed if tool.version.is_empty() => ("Installed".into(), false),
        AgentToolState::Installed => (format!("Installed, version {}", tool.version), false),
        AgentToolState::Missing => ("Not found on this computer".into(), false),
        AgentToolState::NotWorking => (tool.problem.clone(), true),
    }
}

/// Settings › Agents.
pub(super) fn agents(app: &A, parent: &gtk::Window) {
    let (window, body) = modal(app, "Agents", 460);
    window.set_transient_for(Some(parent));
    let (rows, choice) = (ui::vbox(12), ui::hbox(0));
    let (a, parent) = (app.clone(), window.downgrade());
    body.append(&ui::text_button("Add Provider…", "pill", move || {
        if let Some(w) = parent.upgrade() {
            super::providers::open(&a, &w)
        }
    }));
    body.append(&rows);
    body.append(&field("Default", &choice));
    body.append(&ui::wrapped(
        "Projects use the default unless their settings name another. These settings stay on this computer.",
        "dim small",
        WIDE,
    ));
    let terminal = gtk::Entry::new();
    terminal.set_placeholder_text(Some("The one your desktop uses"));
    terminal.set_text(&hub(app).terminal().unwrap_or_default());
    terminal
        .set_tooltip_text(Some("The command that opens your terminal, up to where the program to run goes: kitty -1"));
    let a = app.clone();
    terminal.connect_changed(move |entry| {
        let _ = hub(&a).set_terminal(entry.text().to_string());
    });
    body.append(&field("Terminal", &terminal));
    let offer = gtk::CheckButton::with_label("Offer to start an agent when I move an item to In Progress");
    offer.set_active(hub(app).offers_start().unwrap_or_default());
    let a = app.clone();
    offer.connect_toggled(move |offer| {
        a.act(hub(&a).set_offers_start(offer.is_active()));
    });
    body.append(&offer);
    let actions = ui::hbox(8);
    let (a, weak, list, pick) = (app.clone(), window.downgrade(), rows.clone(), choice.clone());
    let look: Rc<dyn Fn(bool)> = Rc::new(move |again| {
        if let Some(window) = weak.upgrade() {
            fill(&a, &window, &list, &pick, again);
        }
    });
    let (a, weak, saved) = (app.clone(), window.downgrade(), look.clone());
    actions.append(&ui::text_button("Add Command…", "pill", move || {
        if let Some(window) = weak.upgrade() {
            add(&a, &window, saved.clone());
        }
    }));
    actions.append(&ui::spacer());
    let again = look.clone();
    actions.append(&ui::text_button("Look Again", "pill", move || again(true)));
    body.append(&actions);
    look(false);
    window.present();
}

fn fill(app: &A, window: &gtk::Window, rows: &gtk::Box, choice: &gtk::Box, again: bool) {
    ui::clear(rows);
    let looking = ui::hbox(8);
    let spinner = gtk::Spinner::new();
    spinner.start();
    looking.append(&spinner);
    looking.append(&ui::lbl("Looking for agents…", "dim"));
    rows.append(&looking);
    ui::clear(choice);
    choice.append(&default_choice(app));
    let path = app.store_path.clone();
    let (app, weak, rows, choice) = (app.clone(), window.downgrade(), rows.clone(), choice.clone());
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(move || AgentHub::new(ProjectStore::open(path)?).find(again)).await;
        let Some(window) = weak.upgrade() else { return };
        ui::clear(&rows);
        let tools: Result<Vec<AgentTool>, String> = match found {
            Ok(found) => found.map_err(|error: CoreError| error.to_string()),
            Err(_) => Err("Something went wrong. Try again.".into()),
        };
        match tools {
            Err(error) => rows.append(&ui::wrapped(&error, "problem small", WIDE)),
            Ok(tools) => {
                for tool in tools {
                    rows.append(&row(&app, &window, &rows, &choice, &tool));
                }
            }
        }
    });
}

fn row(app: &A, window: &gtk::Window, rows: &gtk::Box, choice: &gtk::Box, tool: &AgentTool) -> gtk::Box {
    let row = ui::hbox(8);
    let details = ui::vbox(3);
    details.set_hexpand(true);
    details.append(&ui::lbl(&tool.name, "strong"));
    let (text, is_problem) = status(tool);
    details.append(&ui::wrapped(&text, if is_problem { "problem small" } else { "dim small" }, WIDE - 10));
    if tool.state != AgentToolState::Missing {
        let path = ui::wrapped(&tool.program, "dim small", WIDE - 10);
        path.set_selectable(true);
        path.set_focusable(false);
        details.append(&path);
    }
    row.append(&details);
    if tool.is_custom {
        let (a, weak, rows, choice, tool) =
            (app.clone(), window.downgrade(), rows.clone(), choice.clone(), tool.clone());
        let remove = ui::text_button("Remove…", "pill", move || {
            let Some(window) = weak.upgrade() else { return };
            let (a, weak, rows, choice, id) = (a.clone(), weak.clone(), rows.clone(), choice.clone(), tool.id.clone());
            ask(
                &window,
                &format!("Remove {}?", tool.name),
                "Projects that use it go back to the default. The program itself stays.",
                "Remove",
                move || {
                    if a.act(hub(&a).remove_profile(id.clone())).is_some()
                        && let Some(window) = weak.upgrade()
                    {
                        fill(&a, &window, &rows, &choice, false);
                    }
                },
            );
        });
        remove.set_valign(gtk::Align::Center);
        row.append(&remove);
    }
    row
}

/// A drop-down of every agent under `none`. `pick` gets the chosen one's id.
fn chooser(
    app: &A,
    none: &str,
    current: Option<String>,
    pick: impl Fn(&A, Option<String>) -> Result<(), CoreError> + 'static,
) -> gtk::DropDown {
    let profiles = hub(app).profiles().unwrap_or_default();
    let mut names = vec![none];
    names.extend(profiles.iter().map(|profile| profile.name.as_str()));
    let drop = gtk::DropDown::from_strings(&names);
    let at = current.and_then(|id| profiles.iter().position(|profile| profile.id == id));
    drop.set_selected(at.map_or(0, |at| at as u32 + 1));
    let ids: Vec<String> = profiles.into_iter().map(|profile| profile.id).collect();
    let a = app.clone();
    drop.connect_selected_notify(move |drop| {
        let id = (drop.selected() as usize).checked_sub(1).and_then(|at| ids.get(at).cloned());
        a.act(pick(&a, id));
    });
    drop
}

fn default_choice(app: &A) -> gtk::DropDown {
    let current = hub(app).default_agent().ok().flatten();
    let drop = chooser(app, "None", current, |app, id| hub(app).set_default_agent(id));
    drop.set_hexpand(true);
    drop
}

/// The agent a project uses, for its settings. Saves at once.
pub(super) fn project_choice(app: &A, project: &Project) -> gtk::DropDown {
    let hub = hub(app);
    let default = hub.default_agent().ok().flatten();
    let name = default.and_then(|id| {
        let profiles = hub.profiles().ok()?;
        profiles.into_iter().find(|profile| profile.id == id).map(|profile| profile.name)
    });
    let none = format!("Default ({})", name.as_deref().unwrap_or("none"));
    let current = hub.project_agent(project.id.clone()).ok().flatten();
    let id = project.id.clone();
    chooser(app, &none, current, move |app, agent| self::hub(app).set_project_agent(id.clone(), agent))
}

/// The person's own lines for every brief of a project, in a window of their own.
pub(super) fn project_lines(app: &A, parent: &gtk::Window, project: &Project) {
    let about = "Every agent started in this project reads these at the end of its brief. They stay on this computer.";
    let lines = hub(app).project_brief(project.id.clone()).unwrap_or_default();
    lines_window(app, parent, project, ("Lines for the brief", about), &lines, AgentHub::set_project_brief);
}

/// The commands that check an agent's work.
pub(super) fn project_checks(app: &A, parent: &gtk::Window, project: &Project) {
    let about = "Commands that check an agent’s work, one per line, such as cargo test. They run in the branch’s \
                 folder when an agent says it’s finished, for up to 10 minutes each. They stay on this computer.";
    let lines = hub(app).project_checks(project.id.clone()).unwrap_or_default();
    lines_window(app, parent, project, ("Checks", about), &lines, AgentHub::set_project_checks);
}

fn lines_window(
    app: &A,
    parent: &gtk::Window,
    project: &Project,
    (title, about): (&str, &str),
    lines: &str,
    save: fn(&AgentHub, String, String) -> Result<(), CoreError>,
) {
    let (window, body) = modal(app, title, 460);
    window.set_transient_for(Some(parent));
    body.append(&ui::wrapped(about, "dim", WIDE));
    let (view, scroll) = text_box(140);
    view.buffer().set_text(lines);
    body.append(&scroll);
    let (a, weak, id) = (app.clone(), window.downgrade(), project.id.clone());
    body.append(&buttons(&window, "Save", move || {
        if a.act(save(&hub(&a), id.clone(), text_of(&view))).is_some()
            && let Some(window) = weak.upgrade()
        {
            window.close();
        }
    }));
    window.present();
}

pub(crate) fn text_box(height: i32) -> (gtk::TextView, gtk::ScrolledWindow) {
    let view = gtk::TextView::new();
    view.set_accepts_tab(false);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    for (set, space) in [
        (gtk::TextView::set_left_margin as fn(&gtk::TextView, i32), 8),
        (gtk::TextView::set_right_margin, 8),
        (gtk::TextView::set_top_margin, 6),
        (gtk::TextView::set_bottom_margin, 6),
    ] {
        set(&view, space);
    }
    let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(height).has_frame(true).build();
    (view, scroll)
}

pub(super) fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
}

/// Whether an agent can start on the item: open, held by none, in a project with a local folder.
pub(crate) fn can_start(app: &A, task: &TaskItem) -> bool {
    task.status != TaskStatus::Done
        && task.archived_at.is_none()
        && !task.agent_session.holds()
        && app.store.project_repository(task.project_id.clone()).is_ok_and(|folder| folder.is_some())
}

/// After the person moved an item to In Progress: opens the window when they turned that on. It only
/// asks; nothing starts by itself.
pub(crate) fn offer(app: &A, task: &TaskItem) {
    if hub(app).offers_start().unwrap_or_default() && can_start(app, task) {
        start_with_agent(app, task);
    }
}

/// Shows the brief, the agent, and the branch, and starts the agent in a terminal.
pub(crate) fn start_with_agent(app: &A, task: &TaskItem) {
    let hub = hub(app);
    let profiles = hub.profiles().unwrap_or_default();
    let project = match app.store.projects(true).map(|all| all.into_iter().find(|one| one.id == task.project_id)) {
        Ok(Some(project)) => project,
        _ => return,
    };
    let name = match openboard_core::worktree::branch_for(&app.store, &project, task) {
        Ok(name) => name,
        Err(error) => return app.error(&error.to_string()),
    };
    let suggested = hub.suggested_agent(project.id.clone()).ok().flatten();
    let (window, body) = modal(app, &format!("Start with agent on {}-{}", project.key, task.number), 560);
    let names: Vec<&str> = profiles.iter().map(|profile| profile.name.as_str()).collect();
    let agent = gtk::DropDown::from_strings(&names);
    let at = suggested.and_then(|id| profiles.iter().position(|profile| profile.id == id)).unwrap_or(0);
    agent.set_selected(at as u32);
    body.append(&field("Agent", &agent));
    let branch = gtk::Entry::new();
    branch.set_text(&name);
    body.append(&field("Branch", &branch));
    let offline = gtk::CheckButton::with_label("Start from what is already here, without fetching");
    offline.set_tooltip_text(Some("For when you’re offline. The branch may miss the newest commits."));
    body.append(&offline);
    body.append(&ui::lbl("What the agent will read", "strong"));
    let (view, scroll) = text_box(260);
    view.set_editable(false);
    view.set_cursor_visible(false);
    body.append(&scroll);
    body.append(&ui::wrapped(
        "Read it before you start: other people may have written parts of the task. Your terminal opens in the \
         branch’s folder, and the agent asks before it acts the way it always does.",
        "dim small",
        WIDE + 16,
    ));
    let status = ui::wrapped("", "problem small", WIDE + 16);
    status.set_visible(false);
    body.append(&status);
    let say = move |text: &str, is_problem: bool| {
        status.set_text(text);
        status.set_visible(!text.is_empty());
        for (class, on) in [("ob-problem", is_problem), ("ob-dim", !is_problem)] {
            if on { status.add_css_class(class) } else { status.remove_css_class(class) }
        }
    };
    let say = Rc::new(say);

    let row = Rc::new(RefCell::new(None::<gtk::Box>));
    let working = Rc::new(Cell::new(false));
    let ids: Rc<Vec<String>> = Rc::new(profiles.into_iter().map(|profile| profile.id).collect());
    // The brief as shown, which is what gets sent. None while it can't be written.
    let brief = Rc::new(RefCell::new(None::<AgentStart>));
    let write: Rc<dyn Fn()> = {
        let (hub, id, ids, say, brief) = (hub.clone(), task.id.clone(), ids.clone(), say.clone(), brief.clone());
        let (agent, branch, row) = (agent.clone(), branch.clone(), row.clone());
        Rc::new(move || {
            let Some(agent) = ids.get(agent.selected() as usize).cloned() else { return };
            let branch = branch.text().trim().to_string();
            let written = hub.brief(id.clone(), agent.clone(), branch.clone());
            view.buffer().set_text(written.as_deref().unwrap_or_default());
            say(&written.as_ref().err().map(ToString::to_string).unwrap_or_default(), true);
            if let Some(row) = row.borrow().as_ref().and_then(gtk::Box::last_child) {
                row.set_sensitive(written.is_ok());
            }
            let task_id = id.clone();
            brief.replace(written.ok().map(|brief| AgentStart { task_id, agent, branch, offline: false, brief }));
        })
    };
    // Typing a branch's name writes the brief once the typing pauses; until then nothing can start.
    let waiting = Rc::new(RefCell::new(None::<glib::SourceId>));
    {
        let (write, waiting, brief) = (write.clone(), waiting.clone(), brief.clone());
        branch.connect_changed(move |_| {
            brief.take();
            if let Some(old) = waiting.take() {
                old.remove();
            }
            let (write, done) = (write.clone(), waiting.clone());
            let next = glib::timeout_add_local_once(Duration::from_millis(300), move || {
                done.take();
                write();
            });
            waiting.replace(Some(next));
        });
    }
    let on_agent = write.clone();
    agent.connect_selected_notify(move |_| on_agent());

    let (a, weak, controls) =
        (app.clone(), window.downgrade(), [agent.clone().upcast::<gtk::Widget>(), branch.upcast()]);
    let shown = row.clone();
    let buttons = buttons(&window, "Start", move || {
        let Some(mut start) = brief.borrow().clone().filter(|_| !working.get()) else { return };
        start.offline = offline.is_active();
        working.set(true);
        let busy = {
            let (controls, row, offline) = (controls.clone(), shown.clone(), offline.clone());
            move |busy: bool| {
                controls.iter().for_each(|control| control.set_sensitive(!busy));
                offline.set_sensitive(!busy);
                if let Some(row) = row.borrow().as_ref() {
                    row.set_sensitive(!busy);
                }
            }
        };
        busy(true);
        say(if start.offline { "Making the branch…" } else { "Getting the newest commits…" }, false);
        let path = a.store_path.clone();
        let (a, weak, say, working) = (a.clone(), weak.clone(), say.clone(), working.clone());
        glib::spawn_future_local(async move {
            let started = gio::spawn_blocking(move || AgentHub::new(ProjectStore::open(path)?).start(start)).await;
            a.refresh();
            working.set(false);
            let Some(window) = weak.upgrade() else { return };
            busy(false);
            match started {
                Ok(Ok(())) => window.close(),
                Ok(Err(error)) => say(&error.to_string(), true),
                Err(_) => say("Something went wrong. Try again.", true),
            }
        });
    });
    body.append(&buttons);
    row.replace(Some(buttons));
    write();
    window.connect_close_request(move |_| {
        row.take();
        if let Some(old) = waiting.take() {
            old.remove();
        }
        glib::Propagation::Proceed
    });
    window.present();
}

/// One argument per line, so nothing has to be quoted.
fn words(view: &gtk::TextView) -> Vec<String> {
    text_of(view).lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect()
}

fn add(app: &A, parent: &gtk::Window, done: Rc<dyn Fn(bool)>) {
    let (window, body) = modal(app, "Add Command", 460);
    window.set_transient_for(Some(parent));
    let (name, program) = (gtk::Entry::new(), gtk::Entry::new());
    name.set_placeholder_text(Some("My Agent"));
    program.set_placeholder_text(Some("my-agent, or /full/path/to/it"));
    body.append(&field("Name", &name));
    body.append(&field("Program", &program));
    let lines = |title: &str, text: &str, tip: &str| {
        let view = gtk::TextView::new();
        view.set_accepts_tab(false);
        view.set_monospace(true);
        view.buffer().set_text(text);
        view.set_tooltip_text(Some(tip));
        let scroll = gtk::ScrolledWindow::builder().child(&view).min_content_height(56).has_frame(true).build();
        body.append(&field(title, &scroll));
        view
    };
    let open = lines("Start", BRIEF, "Arguments that open it in a terminal with a brief");
    let headless = lines("No window", "", "Arguments that let it work on a brief without a window. Empty if it can’t.");
    let resume = lines("Resume", "", "Arguments that go on with an earlier session. Empty if it can’t.");
    let version = lines("Version", "", "Arguments that print its version. Empty to never ask.");
    body.append(&ui::wrapped(
        &format!("One argument per line. {BRIEF} is where the brief goes, and {SESSION} the session to resume."),
        "dim small",
        WIDE,
    ));
    let problem = ui::wrapped("", "problem small", WIDE);
    problem.set_visible(false);
    body.append(&problem);
    let (a, weak) = (app.clone(), window.downgrade());
    body.append(&buttons(&window, "Add", move || {
        let profile = AgentProfile {
            id: String::new(),
            name: name.text().to_string(),
            program: program.text().to_string(),
            version: words(&version),
            open: words(&open),
            headless: words(&headless),
            resume: words(&resume),
        };
        match hub(&a).save_profile(profile) {
            Ok(_) => {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                done(false);
            }
            Err(error) => {
                problem.set_text(&error.to_string());
                problem.set_visible(true);
            }
        }
    }));
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_what_was_found() {
        let mut tool = AgentTool {
            id: "claude".into(),
            name: "Claude Code".into(),
            state: AgentToolState::Installed,
            version: "2.1.358".into(),
            program: "/usr/bin/claude".into(),
            problem: String::new(),
            is_custom: false,
        };
        assert_eq!(status(&tool), ("Installed, version 2.1.358".into(), false));
        tool.version.clear();
        assert_eq!(status(&tool).0, "Installed");
        tool.state = AgentToolState::Missing;
        assert_eq!(status(&tool).0, "Not found on this computer");
        (tool.state, tool.problem) = (AgentToolState::NotWorking, "It ended with exit code 1.".into());
        assert_eq!(status(&tool), ("It ended with exit code 1.".into(), true));
    }
}
