//! What agents and planning helpers used this week, and the person's limits for a week. What is counted,
//! and every word about it, comes from the core.

use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;
use openboard_core::usage::{AgentUsage, UsageLimits, UsageLine};

use crate::{A, App, dialogs, pages, ui};

/// Says once that a limit is close, and once that it's reached.
pub fn tell(app: &App) {
    let Some(application) = app.win.application() else { return };
    for words in app.store.agent_usage_to_tell().unwrap_or_default() {
        let note = gio::Notification::new("Weekly limit");
        note.set_body(Some(&words));
        note.set_default_action("app.show-agents");
        application.send_notification(Some("usage"), &note);
    }
}

fn lines(title: &str, lines: &[UsageLine]) -> gtk::Box {
    let list = ui::vbox(4);
    list.set_hexpand(true);
    list.append(&ui::lbl(title, "dim small"));
    for line in lines {
        let row = ui::vbox(0);
        row.append(&ui::wrapped(&line.name, "strong", 40));
        row.append(&ui::wrapped(&line.words, "dim small", 48));
        list.append(&row);
    }
    list
}

/// How far the limits are used up, or that there are none.
fn limits(usage: &AgentUsage) -> String {
    let set: Vec<&str> = [&usage.token_words, &usage.hour_words]
        .into_iter()
        .map(String::as_str)
        .filter(|words| !words.is_empty())
        .collect();
    if set.is_empty() { "No weekly limits".into() } else { set.join(" · ") }
}

/// The week on the Agents page.
pub fn block(app: &A, compact: bool) -> gtk::Box {
    let block = pages::block("clock", "This week");
    let usage = match app.store.agent_usage(None) {
        Ok(usage) => usage,
        Err(problem) => {
            block.append(&ui::wrapped(&problem.to_string(), "warn small", 80));
            return block;
        }
    };
    let top = ui::hbox(8);
    let said = ui::wrapped(&limits(&usage), "strong", 60);
    said.set_hexpand(true);
    top.append(&said);
    let a = app.clone();
    top.append(&ui::text_button("Weekly Limits…", "pill", move || set_limits(&a)));
    block.append(&top);
    if usage.by_project.is_empty() {
        block.append(&ui::wrapped("Nothing used since Monday.", "dim", 80));
        return block;
    }
    let both = if compact { ui::vbox(12) } else { ui::hbox(24) };
    both.set_homogeneous(!compact);
    both.append(&lines("By project", &usage.by_project));
    both.append(&lines("By agent and model", &usage.by_source));
    block.append(&both);
    if !usage.note.is_empty() {
        block.append(&ui::wrapped(&usage.note, "dim small", 90));
    }
    block
}

/// A typed limit: a whole number, with or without `,` or spaces in it. Nothing is no limit.
fn typed(text: &str) -> Result<Option<i64>, String> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    if digits.is_empty() {
        return Ok(None);
    }
    digits.parse().map(Some).map_err(|_| "Type a whole number, or leave the field empty for no limit.".into())
}

pub fn set_limits(app: &A) {
    let now = match app.store.agent_usage(None) {
        Ok(usage) => usage.limits,
        Err(problem) => return app.error(&problem.to_string()),
    };
    let (window, body) = dialogs::modal(app, "Weekly limits", 440);
    let number = |label: &str, value: Option<i64>| {
        let entry = gtk::Entry::builder().placeholder_text("No limit").width_chars(14).activates_default(true).build();
        entry.set_text(&value.map(|value| value.to_string()).unwrap_or_default());
        entry.update_property(&[gtk::accessible::Property::Label(label)]);
        let row = ui::hbox(10);
        let name = ui::lbl(label, "");
        name.set_hexpand(true);
        row.append(&name);
        row.append(&entry);
        body.append(&row);
        entry
    };
    let tokens = number("Tokens for planning helpers", now.tokens);
    let hours = number("Hours for the agents’ queue", now.hours);
    let about = "Mugen tells you at 80%. At 100% it sends nothing more to a provider with a key, and pauses the queue. \
                 Agents at work go on. A week begins on Monday.";
    body.append(&ui::wrapped(about, "dim small", 56));
    let problem = ui::wrapped("", "warn small", 56);
    problem.set_visible(false);
    body.append(&problem);
    let (a, weak) = (app.clone(), window.downgrade());
    body.append(&dialogs::buttons(&window, "Save", move || {
        let saved = typed(&tokens.text())
            .and_then(|tokens| Ok(UsageLimits { tokens, hours: typed(&hours.text())? }))
            .and_then(|limits| a.store.set_agent_usage_limits(limits).map_err(|problem| problem.to_string()));
        match saved {
            Ok(()) => {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                a.refresh();
            }
            Err(words) => {
                problem.set_text(&words);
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
    fn an_empty_field_is_no_limit() {
        assert_eq!(typed(" "), Ok(None));
        assert_eq!(typed("1,000 000"), Ok(Some(1_000_000)));
        assert!(typed("lots").is_err());
        assert!(typed("2.5").is_err());
    }

    #[test]
    fn only_limits_that_are_set_are_told() {
        let mut usage = AgentUsage {
            week: "2026-12-28".into(),
            by_project: vec![],
            by_source: vec![],
            limits: UsageLimits::default(),
            limited_tokens: 0,
            queue_minutes: 0,
            token_words: String::new(),
            hour_words: String::new(),
            note: String::new(),
        };
        assert_eq!(limits(&usage), "No weekly limits");
        usage.hour_words = "1 h of 5 h for the queue".into();
        assert_eq!(limits(&usage), "1 h of 5 h for the queue");
    }
}
