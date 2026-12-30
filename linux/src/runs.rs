//! Agents at work: the Agents page over every project, the task panel's Runs tab, and what a card
//! says about its item's newest run.

use std::path::Path;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::agents::{AgentCheckSummary, AgentFileChange, AgentHub, AgentRun, AgentRunState};
use openboard_core::picture::note_gist;
use openboard_core::usage::duration_words;
use openboard_core::{CoreError, ProjectStore, TaskItem};

use crate::panel::github::open_folder;
use crate::ui::{self, Glyph};
use crate::{A, App, State, dialogs, pages};

/// Longer lists of files end with how many more there are; the folder has them all.
const MAX_FILES: usize = 40;

fn hub(app: &App) -> Arc<AgentHub> {
    AgentHub::new(app.store.clone())
}

/// Every run on this computer, those that wait for the person first.
pub fn load(app: &App) -> Vec<AgentRun> {
    hub(app).runs(None).unwrap_or_default()
}

/// Its program may end without a word, so the window has to look.
pub fn needs_watching(runs: &[AgentRun]) -> bool {
    runs.iter().any(|run| {
        run.is_running
            || run.state == AgentRunState::Starting
            || matches!(run.checks, AgentCheckSummary::Due | AgentCheckSummary::Running)
    })
}

pub fn title(state: AgentRunState) -> &'static str {
    match state {
        AgentRunState::Starting => "Starting",
        AgentRunState::Working => "Working",
        AgentRunState::Waiting => "Waiting for you",
        AgentRunState::Review => "Ready for review",
        AgentRunState::Done => "Done",
        AgentRunState::Stopped => "Stopped",
        AgentRunState::Failed => "Didn’t start",
        AgentRunState::Lost => "Ended unexpectedly",
    }
}

/// The icon, and the class of its color.
fn look(state: AgentRunState) -> (&'static str, &'static str) {
    match state {
        AgentRunState::Starting => ("clock", ""),
        AgentRunState::Working => ("spark", ""),
        AgentRunState::Waiting | AgentRunState::Lost | AgentRunState::Failed => ("alert", "warn"),
        AgentRunState::Review => ("spark", "good"),
        AgentRunState::Done => ("spark", "merged"),
        AgentRunState::Stopped => ("clock", ""),
    }
}

/// "12 min", "3 h", "2 d".
pub fn span(millis: i64) -> String {
    match millis.max(0) / 60_000 {
        0 => "under a minute".into(),
        minutes @ 1..60 => format!("{minutes} min"),
        minutes @ 60..1440 => format!("{} h", minutes / 60),
        minutes => format!("{} d", minutes / 1440),
    }
}

fn now() -> i64 {
    glib::real_time() / 1000
}

fn took(run: &AgentRun) -> Option<String> {
    if run.is_running { Some(span(now() - run.started_at)) } else { Some(span(run.ended_at? - run.started_at)) }
}

/// The item's newest run, while there is something to say about it.
pub fn current<'a>(s: &'a State, task: &TaskItem) -> Option<&'a AgentRun> {
    let run = s.runs.iter().filter(|run| run.task_id == task.id).max_by_key(|run| run.started_at)?;
    let is_over = matches!(run.state, AgentRunState::Done | AgentRunState::Stopped);
    // Another agent may have the item by now, one that wasn't started from here.
    let is_other = task.agent_session.holds() && task.agent != run.agent;
    (!is_over && !is_other).then_some(run)
}

/// `claude · 12 min`, or what it waits for.
pub fn chip(run: &AgentRun) -> (gtk::Box, i32) {
    let (icon, class) = look(run.state);
    let text = match run.state {
        AgentRunState::Working => format!("{} · {}", run.agent, span(now() - run.started_at)),
        AgentRunState::Review if checks_text(run.checks).is_some() => {
            format!("{} · {}", title(run.state), checks_text(run.checks).unwrap_or_default().0.to_lowercase())
        }
        state => format!("{} · {}", run.agent, title(state)),
    };
    let (chip, width) = ui::chip(Some(ui::tinted(icon, class, 12)), &text, "");
    chip.set_tooltip_text(Some(&format!("{}, started {}", title(run.state), ui::stamp(run.started_at))));
    (chip, width)
}

/// The first line of that, for a card or a list.
pub fn gist(run: &AgentRun) -> String {
    note_gist(words(run).into())
}

/// What it said last: its summary once it ended, its note until then.
pub fn words(run: &AgentRun) -> &str {
    if run.summary.is_empty() { &run.note } else { &run.summary }
}

/// Runs `job` with a store of its own on another thread, since it starts programs or asks Git.
pub(crate) fn away<T: Send + 'static>(
    app: &A,
    job: impl FnOnce(&AgentHub) -> Result<T, CoreError> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let path = app.store_path.clone();
    glib::spawn_future_local(async move {
        let answer = gio::spawn_blocking(move || job(&AgentHub::new(ProjectStore::open(path)?))).await;
        done(match answer {
            Ok(answer) => answer.map_err(|error| error.to_string()),
            Err(_) => Err("Something went wrong. Try again.".into()),
        });
    });
}

/// Runs the checks of agents that just finished. The core makes sure each runs once.
pub fn check_finished(app: &A, runs: &[AgentRun]) {
    for run in runs.iter().filter(|run| run.checks == AgentCheckSummary::Due) {
        // Once a session: one that can't run at all must not be tried each second.
        if !app.checking.borrow_mut().insert((run.id.clone(), run.ended_at, run.summary.clone())) {
            continue;
        }
        let (a, id) = (app.clone(), run.id.clone());
        away(app, move |hub| hub.run_checks(id, false), move |_| a.refresh());
    }
}

fn checks_text(checks: AgentCheckSummary) -> Option<(&'static str, &'static str)> {
    Some(match checks {
        AgentCheckSummary::None => return None,
        AgentCheckSummary::Due | AgentCheckSummary::Running => ("Checks running", ""),
        AgentCheckSummary::Held => ("Checks not run", "warn"),
        AgentCheckSummary::Passed => ("Checks passed", "good"),
        AgentCheckSummary::Failed => ("Checks failed", "warn"),
    })
}

/// Review, Resume, Stop, and its folder.
fn actions(app: &A, run: &AgentRun) -> gtk::Box {
    let row = ui::hbox(6);
    if run.state == AgentRunState::Review {
        let (a, id) = (app.clone(), run.id.clone());
        let tip = "Look at what it changed, then accept it, ask for changes, or discard it";
        row.append(&ui::button(&gtk::Label::new(Some("Review…")), "pill primary", tip, move || {
            dialogs::review::show(&a, &id)
        }));
    } else if run.can_resume {
        let (a, id) = (app.clone(), run.id.clone());
        let tip = "Opens your terminal, where the agent goes on with the same session";
        let class = if run.state == AgentRunState::Lost { "pill primary" } else { "pill" };
        let button = ui::button(&gtk::Label::new(Some("Resume")), class, tip, || {});
        button.connect_clicked(move |button| {
            button.set_sensitive(false);
            let (a, id, button) = (a.clone(), id.clone(), button.downgrade());
            away(
                &a.clone(),
                move |hub| hub.resume(id),
                move |resumed| {
                    if let Some(button) = button.upgrade() {
                        button.set_sensitive(true);
                    }
                    a.refresh();
                    if let Err(problem) = resumed {
                        a.error(&problem);
                    }
                },
            );
        });
        row.append(&button);
    }
    if run.is_running {
        let (a, id, agent) = (app.clone(), run.id.clone(), run.agent.clone());
        row.append(&ui::text_button("Stop…", "pill", move || {
            let (b, id) = (a.clone(), id.clone());
            let detail = "Its item is handed back. What it did stays in the branch’s folder, and you can resume it.";
            dialogs::confirm(&a, &format!("Stop {agent}?"), detail, "Stop", move || {
                b.act(hub(&b).stop(id.clone()));
            });
        }));
    }
    if Path::new(&run.folder).is_dir() {
        let (a, folder) = (app.clone(), run.folder.clone());
        let tip = format!("Open its folder, {folder}");
        row.append(&ui::button(&ui::icon("folder"), "bare", &tip, move || open_folder(&a, &folder)));
    }
    row
}

fn state_label(run: &AgentRun) -> gtk::Box {
    let (icon, class) = look(run.state);
    let row = ui::hbox(6);
    if let Some((text, class)) = checks_text(run.checks) {
        let checks = ui::lbl(text, &format!("small {class}"));
        checks.set_ellipsize(gtk::pango::EllipsizeMode::None);
        checks.set_margin_end(6);
        row.append(&checks);
    }
    row.append(&ui::tinted(icon, class, 14));
    let name = ui::lbl(title(run.state), "small strong");
    name.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&name);
    row
}

/// The files it changed, once Git has told.
fn files(app: &A, run: &AgentRun) -> gtk::Box {
    let slot = ui::vbox(0);
    if !Path::new(&run.folder).is_dir() {
        return slot;
    }
    let (id, shown) = (run.id.clone(), slot.downgrade());
    away(
        app,
        move |hub| hub.run_files(id),
        move |files| {
            let Some(slot) = shown.upgrade() else { return };
            let files = match files {
                Ok(files) => files,
                Err(problem) => return slot.append(&ui::wrapped(&problem, "dim small", 44)),
            };
            if files.is_empty() {
                return slot.append(&ui::lbl("No files changed", "dim small"));
            }
            let list = ui::vbox(2);
            list.set_margin_top(4);
            for file in files.iter().take(MAX_FILES) {
                let mark = match file.change {
                    AgentFileChange::Added => "Added",
                    AgentFileChange::Changed => "Changed",
                    AgentFileChange::Deleted => "Deleted",
                };
                let row = ui::hbox(8);
                let name = ui::lbl(&file.path, "small");
                name.set_ellipsize(gtk::pango::EllipsizeMode::Start);
                name.set_tooltip_text(Some(&file.path));
                name.set_hexpand(true);
                row.append(&name);
                row.append(&ui::lbl(mark, "dim small"));
                list.append(&row);
            }
            if files.len() > MAX_FILES {
                list.append(&ui::lbl(&format!("and {} more", files.len() - MAX_FILES), "dim small"));
            }
            let count =
                if files.len() == 1 { "1 file changed".into() } else { format!("{} files changed", files.len()) };
            let expander = gtk::Expander::new(Some(&count));
            expander.set_child(Some(&list));
            slot.append(&expander);
        },
    );
    slot
}

/// The Runs tab: every start of an agent on the item, newest first.
pub fn tab(app: &A, runs: &[AgentRun]) -> gtk::Widget {
    let list = ui::vbox(10);
    for run in runs {
        let card = ui::vbox(8);
        card.add_css_class("ob-inner");
        let top = ui::hbox(8);
        let name = ui::lbl(&run.agent, "strong");
        name.set_hexpand(true);
        top.append(&name);
        top.append(&state_label(run));
        card.append(&top);
        let mut when = format!("Started {}", ui::stamp(run.started_at));
        // While it runs the card on the board counts; here that would redraw the list each minute.
        if let Some(took) = took(run).filter(|_| !run.is_running) {
            when = format!("{when}, ran {took}");
        }
        card.append(&ui::wrapped(&when, "dim small", 44));
        if let Some(minutes) = run.minutes {
            let open = format!("Open for {} in all. Tokens not reported.", duration_words(minutes));
            card.append(&ui::wrapped(&open, "dim small", 44));
        }
        let branch = ui::lbl(&run.branch, "small");
        branch.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        branch.set_tooltip_text(Some(&run.branch));
        card.append(&branch);
        if !words(run).is_empty() {
            card.append(&crate::markdown::reader(app, words(run), -1));
        }
        card.append(&files(app, run));
        let actions = actions(app, run);
        if actions.first_child().is_some() {
            card.append(&actions);
        }
        list.append(&card);
    }
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vadjustment(&app.adjustment("runs"))
        .vexpand(true)
        .child(&list)
        .build()
        .upcast()
}

/// The Agents page.
pub fn page(app: &A, s: &State) -> gtk::Widget {
    let body = ui::vbox(20);
    body.set_margin_top(36);
    body.set_margin_bottom(36);
    body.set_margin_start(if s.compact { 20 } else { 48 });
    body.set_margin_end(if s.compact { 20 } else { 48 });
    let title = ui::vbox(2);
    title.append(&ui::lbl("Agents", "h1"));
    title.append(&ui::lbl("Agents you started on this computer. Nobody else sees this list.", "dim"));
    body.append(&title);
    body.append(&crate::queue::block(app, s));
    body.append(&crate::usage::block(app, s.compact));
    let (waiting, working, earlier) =
        (pages::block("alert", "Waiting for you"), pages::block("spark", "At work"), pages::block("clock", "Earlier"));
    let mut counts = [0; 3];
    for run in &s.runs {
        // An item in an archived project, or archived itself, has no place to open.
        let Some(task) = app.store.task(run.task_id.clone()).ok().flatten() else { continue };
        let Some(project) = s.projects.iter().find(|project| project.id == task.project_id) else { continue };
        if task.archived_at.is_some() {
            continue;
        }
        let at =
            if run.needs_you { 0 } else { usize::from(!run.is_running && run.state != AgentRunState::Starting) + 1 };
        counts[at] += 1;
        [&waiting, &working, &earlier][at].append(&line(app, &pages::task_id(&project.key, &task), &task, run));
    }
    if s.runs.is_empty() {
        let text = "No agent has been started here yet. Choose Start with Agent on a work item.";
        body.append(&ui::wrapped(text, "dim", 60));
    }
    for (count, block) in counts.into_iter().zip([&waiting, &working, &earlier]) {
        if count > 0 {
            body.append(block);
        }
    }
    let page = pages::scrolled(app, "agents", &body);
    page.set_vexpand(true);
    page
}

fn line(app: &A, number: &str, task: &TaskItem, run: &AgentRun) -> gtk::Box {
    let row = ui::tab_stop(gtk::Orientation::Horizontal, 12);
    row.add_css_class("ob-lrow");
    let text = ui::vbox(3);
    text.set_hexpand(true);
    let top = ui::hbox(10);
    top.append(&ui::glyph(Glyph::Kind(task.kind), 16));
    top.append(&ui::lbl(number, "dim"));
    let title = ui::lbl(&task.title, "strong");
    title.set_hexpand(true);
    top.append(&title);
    text.append(&top);
    // The rest of a long summary, with its code and diagrams, is in the review.
    let gist = gist(run);
    if !gist.is_empty() {
        text.append(&ui::wrapped(&gist, "small", 80));
    }
    let when = match took(run) {
        Some(took) if run.is_running => format!("{} · at it for {took}", run.agent),
        Some(took) => format!("{} · {} · ran {took}", run.agent, ui::stamp(run.started_at)),
        None => format!("{} · {}", run.agent, ui::stamp(run.started_at)),
    };
    text.append(&ui::lbl(&when, "dim small"));
    let (a, t) = (app.clone(), task.clone());
    ui::on_click(&row, move || {
        a.st.borrow_mut().tab = crate::Tab::Runs;
        a.open_task(&t);
    });
    row.append(&text);
    for widget in [state_label(run), actions(app, run)] {
        widget.set_valign(gtk::Align::Center);
        row.append(&widget);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::span;

    #[test]
    fn time_is_told_in_one_unit() {
        let minute = 60_000;
        let told = [-5, 0, minute, 59 * minute, 60 * minute, 1439 * minute, 2880 * minute].map(span);
        assert_eq!(told, ["under a minute", "under a minute", "1 min", "59 min", "1 h", "23 h", "2 d"]);
    }
}
