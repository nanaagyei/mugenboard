//! The queue of tasks for agents: its part of the Agents page, the line in the sidebar while one of its
//! agents works, and the window where the person reads what they add. The core decides what runs next.

use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::TaskItem;
use openboard_core::agents::{
    AgentHub, AgentQueue, AgentQueueItem, AgentQueueState, AgentRunState, agent_queue_notice,
};

use crate::runs::away;
use crate::ui::{self, Glyph};
use crate::{A, App, State, View, dialogs, pages};

/// Seconds between asking to be the one that works on the queue, while another Mugen is.
pub const ASK_AGAIN: u32 = 5;

pub fn load(app: &App) -> Option<AgentQueue> {
    app.agents.queue().ok()
}

fn is_active(item: &AgentQueueItem) -> bool {
    matches!(item.state, AgentQueueState::Starting | AgentQueueState::Working | AgentQueueState::Checking)
}

fn at_work(queue: &AgentQueue) -> usize {
    queue.items.iter().filter(|item| is_active(item)).count()
}

/// The place of an item, when it's in the queue.
fn place(s: &State, task_id: &str) -> Option<usize> {
    s.queue.as_ref()?.items.iter().position(|item| item.task_id == task_id)
}

/// Whether the item can be added, or added again.
pub fn can_add(app: &A, s: &State, task: &TaskItem) -> bool {
    let item = place(s, &task.id).and_then(|at| s.queue.as_ref()?.items.get(at));
    item.is_none_or(|item| item.state == AgentQueueState::NeedsYou) && dialogs::agents::can_start(app, task)
}

/// "Going, 2 at work", or why it stands still.
fn status(queue: &AgentQueue) -> String {
    let working = match at_work(queue) {
        0 => String::new(),
        count => format!(", {count} at work"),
    };
    if !queue.is_going {
        let why = if queue.paused.is_empty() { String::new() } else { format!(". {}", queue.paused) };
        return format!("Paused{working}{why}");
    }
    let is_waiting = queue.items.iter().any(|item| item.state == AgentQueueState::Waiting);
    if !is_waiting && working.is_empty() {
        return "Nothing left to start".into();
    }
    format!("Going{working}")
}

fn limits(queue: &AgentQueue) -> String {
    let of = queue.limits;
    let tries = match of.tries {
        0 => "no second try when checks fail".into(),
        1 => "one more try when checks fail".into(),
        tries => format!("{tries} more tries when checks fail"),
    };
    format!("Up to {} at once, {} minutes each, {tries}.", of.at_once, of.minutes)
}

fn title(state: AgentQueueState) -> &'static str {
    match state {
        AgentQueueState::Waiting => "Waiting",
        AgentQueueState::Starting => "Starting",
        AgentQueueState::Working => "Working",
        AgentQueueState::Checking => "Checking",
        AgentQueueState::Review => "Ready for review",
        AgentQueueState::NeedsYou => "Needs you",
    }
}

fn look(state: AgentQueueState) -> (&'static str, &'static str) {
    match state {
        AgentQueueState::Waiting | AgentQueueState::Starting => ("clock", ""),
        AgentQueueState::Working | AgentQueueState::Checking => ("spark", ""),
        AgentQueueState::Review => ("spark", "good"),
        AgentQueueState::NeedsYou => ("alert", "warn"),
    }
}

fn stop_all(app: &A) -> gtk::Button {
    let a = app.clone();
    let tip = "Ends every agent of the queue and what it started, and pauses the queue. Each keeps its branch.";
    let button = ui::button(&gtk::Label::new(Some("Stop All")), "pill", tip, || {});
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        let (b, button) = (a.clone(), button.downgrade());
        away(&a, AgentHub::queue_stop_all, move |stopped| {
            if let Some(button) = button.upgrade() {
                button.set_sensitive(true);
            }
            b.refresh();
            if let Err(problem) = stopped {
                b.error(&problem);
            }
        });
    });
    button
}

/// In the sidebar as long as an agent of the queue works, so Stop All is always there. Over the page's
/// corner while the sidebar is hidden.
pub fn line(app: &A, s: &State) -> Option<gtk::Box> {
    let queue = s.queue.as_ref()?;
    let count = at_work(queue);
    if count == 0 {
        return None;
    }
    let card = ui::hbox(6);
    card.add_css_class("ob-update");
    card.append(&ui::icon("spark"));
    let text = if count == 1 { "1 agent at work".into() } else { format!("{count} agents at work") };
    let text = ui::wrapped(&text, "small strong", 16);
    text.set_hexpand(true);
    card.append(&text);
    card.append(&stop_all(app));
    Some(card)
}

pub fn go_or_pause(app: &A) {
    let is_going = app.agents.queue().is_ok_and(|queue| queue.is_going);
    app.act(if is_going { app.agents.queue_pause() } else { app.agents.queue_go() });
}

/// The queue on the Agents page. While it's empty, how to fill it.
pub fn block(app: &A, s: &State) -> gtk::Box {
    let block = pages::block("list", "Queue");
    let Some(queue) = &s.queue else { return block };
    if queue.items.is_empty() {
        let text = "Line up work items, and agents work through them while you do something else. Choose Add to Queue \
                    on a work item or a module.";
        block.append(&ui::wrapped(text, "dim", 80));
        return block;
    }
    let top = ui::hbox(8);
    let text = ui::vbox(2);
    text.set_hexpand(true);
    text.append(&ui::wrapped(&status(queue), "strong", 60));
    text.append(&ui::wrapped(&limits(queue), "dim small", 60));
    top.append(&text);
    let buttons = ui::hbox(6);
    buttons.set_valign(gtk::Align::Center);
    let a = app.clone();
    let (word, class, tip) = if queue.is_going {
        ("Pause", "pill", "Starts nothing new. Agents at work go on.")
    } else {
        ("Go", "pill primary", "Starts agents in this order, each in your terminal")
    };
    buttons.append(&ui::button(&gtk::Label::new(Some(word)), class, tip, move || go_or_pause(&a)));
    if at_work(queue) > 0 {
        buttons.append(&stop_all(app));
    }
    let (a, now) = (app.clone(), queue.limits);
    buttons.append(&ui::button(&ui::icon("sliders"), "bare", "Limits…", move || set_limits(&a, now)));
    top.append(&buttons);
    block.append(&top);
    if !queue.is_going {
        block.append(&ui::wrapped(&agent_queue_notice(), "dim small", 90));
    }
    for (at, item) in queue.items.iter().enumerate() {
        let Some(task) = app.store.task(item.task_id.clone()).ok().flatten() else { continue };
        block.append(&row(app, s, queue, at, item, &task));
    }
    block
}

fn row(app: &A, s: &State, queue: &AgentQueue, at: usize, item: &AgentQueueItem, task: &TaskItem) -> gtk::Box {
    let row = ui::tab_stop(gtk::Orientation::Horizontal, 12);
    row.add_css_class("ob-lrow");
    let number = ui::lbl(&(at + 1).to_string(), "dim small");
    number.set_width_chars(2);
    number.set_valign(gtk::Align::Start);
    row.append(&number);
    let text = ui::vbox(3);
    text.set_hexpand(true);
    let top = ui::hbox(10);
    top.append(&ui::glyph(Glyph::Kind(task.kind), 16));
    if let Some(project) = s.projects.iter().find(|project| project.id == task.project_id) {
        top.append(&ui::lbl(&pages::task_id(&project.key, task), "dim"));
    }
    let name = ui::lbl(&task.title, "strong");
    name.set_hexpand(true);
    top.append(&name);
    text.append(&top);
    let said = if item.why.is_empty() { item.agent.clone() } else { format!("{} · {}", item.agent, item.why) };
    text.append(&ui::wrapped(&said, "dim small", 80));
    if !item.warning.is_empty() {
        text.append(&ui::wrapped(&item.warning, "warn small", 80));
    }
    row.append(&text);
    let (a, t) = (app.clone(), task.clone());
    ui::on_click(&row, move || a.open_task(&t));

    let (icon, class) = look(item.state);
    let state = ui::hbox(6);
    state.append(&ui::tinted(icon, class, 14));
    let word = ui::lbl(title(item.state), "small strong");
    word.set_ellipsize(gtk::pango::EllipsizeMode::None);
    state.append(&word);
    state.set_valign(gtk::Align::Center);
    row.append(&state);

    let review = s.runs.iter().filter(|run| run.task_id == task.id).max_by_key(|run| run.started_at);
    if let Some(run) = review.filter(|run| run.state == AgentRunState::Review && !is_active(item)) {
        let (a, id) = (app.clone(), run.id.clone());
        let button = ui::text_button("Review…", "pill", move || dialogs::review::show(&a, &id));
        button.set_valign(gtk::Align::Center);
        row.append(&button);
    }
    let mut items = Vec::new();
    if item.state == AgentQueueState::NeedsYou {
        let (a, id) = (app.clone(), task.id.clone());
        items.push(ui::item("Add Again…", move || add(&a, vec![id.clone()])));
    }
    let last = queue.items.len() - 1;
    let places =
        [("Move Up", at > 0, at.saturating_sub(1)), ("Move Down", at < last, at + 1), ("Move to Top", at > 1, 0)];
    for (word, _, to) in places.into_iter().filter(|(_, can, _)| *can) {
        let (a, id) = (app.clone(), task.id.clone());
        items.push(ui::item(word, move || {
            a.act(a.agents.queue_move(id.clone(), to as u32));
        }));
    }
    if !is_active(item) {
        let (a, id) = (app.clone(), task.id.clone());
        items.push(ui::item("Remove from Queue", move || {
            a.act(a.agents.queue_remove(id.clone()));
        }));
    }
    if !items.is_empty() {
        let menu = ui::menu_button(&ui::icon("dots"), "Place in the queue", items);
        menu.set_valign(gtk::Align::Center);
        row.append(&menu);
    }
    row
}

/// The selected item, from the keyboard.
pub fn add_selected(app: &A) {
    let task = {
        let s = app.st.borrow();
        s.tasks.iter().find(|task| Some(&task.id) == s.selected.as_ref()).cloned()
    };
    let Some(task) = task else { return };
    if can_add(app, &app.st.borrow(), &task) {
        return add(app, vec![task.id]);
    }
    let is_there = place(&app.st.borrow(), &task.id).is_some();
    app.error(if is_there {
        "This work item is in the queue already."
    } else {
        "An agent can’t start on this work item. It must be open, held by nobody, and in a project with a local folder."
    });
}

/// The open items of a module, in the order of its board.
pub fn add_module(app: &A, module_id: &str) {
    match app.agents.queue_candidates(module_id.into()) {
        Ok(tasks) if tasks.is_empty() => app.error("This module has no work items to start."),
        Ok(tasks) => add(app, tasks),
        Err(error) => app.error(&error.to_string()),
    }
}

/// Shows what the agent will read of each item, and adds them all. They are of one project.
pub fn add(app: &A, task_ids: Vec<String>) {
    let tasks: Vec<TaskItem> = task_ids.into_iter().filter_map(|id| app.store.task(id).ok().flatten()).collect();
    let Some(first) = tasks.first() else { return };
    let projects = app.store.projects(true).unwrap_or_default();
    let Some(project) = projects.into_iter().find(|project| project.id == first.project_id) else { return };
    let title = match tasks.len() {
        1 => format!("Add {} to the queue", pages::task_id(&project.key, first)),
        count => format!("Add {count} work items to the queue"),
    };
    let (window, body) = dialogs::modal(app, &title, 560);
    let profiles = app.agents.profiles().unwrap_or_default();
    let names: Vec<&str> = profiles.iter().map(|profile| profile.name.as_str()).collect();
    let agent = gtk::DropDown::from_strings(&names);
    let suggested = app.agents.suggested_agent(project.id.clone()).ok().flatten();
    let at = suggested.and_then(|id| profiles.iter().position(|profile| profile.id == id)).unwrap_or(0);
    agent.set_selected(at as u32);
    body.append(&dialogs::field("Agent", &agent));
    let lines: Vec<String> =
        tasks.iter().map(|task| format!("{}: {}", pages::task_id(&project.key, task), task.title)).collect();
    let which = gtk::DropDown::from_strings(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    if tasks.len() > 1 {
        body.append(&dialogs::field("Item", &which));
    }
    body.append(&ui::lbl("What the agent will read", "strong"));
    let (view, scroll) = dialogs::agents::text_box(260);
    view.set_editable(false);
    view.set_cursor_visible(false);
    body.append(&scroll);
    let about = "Read it now: other people may have written parts of it, and you won’t be asked again. An item whose \
                 text changes after this waits until you add it again.";
    body.append(&ui::wrapped(about, "dim small", 76));
    body.append(&ui::wrapped(&agent_queue_notice(), "dim small", 76));
    let problem = ui::wrapped("", "problem small", 76);
    problem.set_visible(false);
    body.append(&problem);
    let ids: Rc<Vec<String>> = Rc::new(profiles.into_iter().map(|profile| profile.id).collect());
    let tasks = Rc::new(tasks);

    let write: Rc<dyn Fn()> = {
        let (a, ids, tasks) = (app.clone(), ids.clone(), tasks.clone());
        let (agent, which) = (agent.downgrade(), which.downgrade());
        Rc::new(move || {
            let (Some(agent), Some(which)) = (agent.upgrade(), which.upgrade()) else { return };
            let Some(agent) = ids.get(agent.selected() as usize) else { return };
            let at = if tasks.len() > 1 { which.selected() as usize } else { 0 };
            let Some(task) = tasks.get(at) else { return };
            let brief = openboard_core::worktree::branch_for(&a.store, &project, task)
                .and_then(|branch| a.agents.brief(task.id.clone(), agent.clone(), branch));
            view.buffer().set_text(&brief.unwrap_or_else(|error| error.to_string()));
        })
    };
    write();
    for list in [&agent, &which] {
        let write = write.clone();
        list.connect_selected_notify(move |_| write());
    }
    let (a, weak) = (app.clone(), window.downgrade());
    body.append(&dialogs::buttons(&window, "Add to Queue", move || {
        let chosen = ids.get(agent.selected() as usize).cloned();
        match a.agents.queue_add(tasks.iter().map(|task| task.id.clone()).collect(), chosen) {
            Ok(()) => {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                a.go(View::Agents);
            }
            Err(error) => {
                problem.set_text(&error.to_string());
                problem.set_visible(true);
            }
        }
    }));
    window.present();
}

fn set_limits(app: &A, now: openboard_core::agents::AgentQueueLimits) {
    let (window, body) = dialogs::modal(app, "Limits of the queue", 420);
    let number = |label: &str, value: i64, least: f64, most: f64, step: f64| {
        let spin = gtk::SpinButton::with_range(least, most, step);
        spin.set_value(value as f64);
        let row = ui::hbox(10);
        let name = ui::lbl(label, "");
        name.set_hexpand(true);
        row.append(&name);
        row.append(&spin);
        body.append(&row);
        spin
    };
    let at_once = number("Agents at once", now.at_once, 1.0, 8.0, 1.0);
    let minutes = number("Minutes for each", now.minutes, 5.0, 720.0, 5.0);
    let tries = number("More tries when the checks fail", now.tries, 0.0, 5.0, 1.0);
    let about = "An agent that takes longer is stopped, one that waits for your answer too. Its item then says that it \
                 needs you, and the next one starts.";
    body.append(&ui::wrapped(about, "dim small", 56));
    let (a, weak) = (app.clone(), window.downgrade());
    body.append(&dialogs::buttons(&window, "Save", move || {
        // A number that was typed counts once the field takes it.
        let of = |spin: &gtk::SpinButton| {
            spin.update();
            i64::from(spin.value_as_int())
        };
        let limits = openboard_core::agents::AgentQueueLimits {
            at_once: of(&at_once),
            minutes: of(&minutes),
            tries: of(&tries),
        };
        if a.act(a.agents.set_queue_limits(limits)).is_some()
            && let Some(window) = weak.upgrade()
        {
            window.close();
        }
    }));
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use openboard_core::agents::AgentQueueLimits;

    fn queue(is_going: bool, paused: &str, states: &[AgentQueueState]) -> AgentQueue {
        let item = |state: &AgentQueueState| AgentQueueItem {
            task_id: String::new(),
            agent: "claude".into(),
            state: *state,
            why: String::new(),
            warning: String::new(),
            tries: 0,
            since: 0,
        };
        AgentQueue {
            is_going,
            paused: paused.into(),
            is_served: true,
            limits: AgentQueueLimits { at_once: 2, minutes: 45, tries: 1 },
            items: states.iter().map(item).collect(),
        }
    }

    #[test]
    fn it_says_how_the_queue_stands() {
        use AgentQueueState::{Checking, NeedsYou, Review, Waiting, Working};
        assert_eq!(status(&queue(true, "", &[Working, Checking, Waiting])), "Going, 2 at work");
        assert_eq!(status(&queue(true, "", &[Waiting])), "Going");
        assert_eq!(status(&queue(true, "", &[Review, NeedsYou])), "Nothing left to start");
        assert_eq!(status(&queue(false, "", &[Working])), "Paused, 1 at work");
        assert_eq!(status(&queue(false, "Mugen was closed.", &[Waiting])), "Paused. Mugen was closed.");
        assert_eq!(limits(&queue(true, "", &[])), "Up to 2 at once, 45 minutes each, one more try when checks fail.");
    }
}
