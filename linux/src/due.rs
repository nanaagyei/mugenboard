//! The due date field of the task panel and the work item form: typed as `YYYY-MM-DD` or picked from
//! a calendar. A date that can't be read is marked in the field. It never opens an alert: the alert
//! takes the focus, which makes a field that saves as it loses focus save again.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;

use crate::ui;

/// What to do with a date that can't be read when the focus leaves the field.
#[derive(Clone, Copy, PartialEq)]
pub enum Leaving {
    /// Put the last good date back (the panel, which saves field by field).
    Restore,
    /// Keep the text, marked, for the form's main button to refuse.
    Keep,
}

#[derive(Clone)]
pub struct DueField {
    pub row: gtk::Box,
    pub entry: gtk::Entry,
}

/// The date typed in a field: none when it's empty, an error when it isn't a day as `YYYY-MM-DD`.
fn parse(text: &str) -> Result<Option<String>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let shaped = text.len() == 10 && text.bytes().enumerate().all(|(i, b)| b.is_ascii_digit() != (i == 4 || i == 7));
    if shaped && ui::parse_day(text).is_some() { Ok(Some(text.to_string())) } else { Err(()) }
}

fn mark(entry: &gtk::Entry, wrong: bool) {
    if wrong {
        entry.add_css_class("ob-wrong");
        entry.set_tooltip_text(Some("Enter a date as YYYY-MM-DD, like 2026-12-31"));
    } else {
        entry.remove_css_class("ob-wrong");
        entry.set_tooltip_text(None);
    }
}

impl DueField {
    /// `save` gets each new date, on Enter, on leaving the field, or from the calendar.
    pub fn new(initial: Option<&str>, leaving: Leaving, save: impl Fn(Option<String>) + 'static) -> Self {
        let entry = gtk::Entry::new();
        entry.set_text(initial.unwrap_or(""));
        entry.set_placeholder_text(Some("YYYY-MM-DD"));
        entry.set_max_width_chars(14);
        entry.set_width_chars(14);
        entry.set_valign(gtk::Align::Center);
        entry.connect_changed(|entry| mark(entry, false));

        let saved = Rc::new(RefCell::new(initial.map(str::to_string)));
        let commit = {
            let saved = saved.clone();
            Rc::new(move |date: Option<String>| {
                if *saved.borrow() != date {
                    saved.replace(date.clone());
                    save(date);
                }
            })
        };
        let on_enter = commit.clone();
        entry.connect_activate(move |entry| match parse(&entry.text()) {
            Ok(date) => on_enter(date),
            Err(()) => mark(entry, true),
        });
        let focus = gtk::EventControllerFocus::new();
        let (field, on_leave) = (entry.downgrade(), commit.clone());
        focus.connect_leave(move |_| {
            let Some(entry) = field.upgrade() else { return };
            match parse(&entry.text()) {
                Ok(date) => on_leave(date),
                Err(()) if leaving == Leaving::Restore => {
                    let last = saved.borrow().clone().unwrap_or_default();
                    entry.set_text(&last);
                }
                Err(()) => mark(&entry, true),
            }
        });
        entry.add_controller(focus);

        let calendar = gtk::Calendar::new();
        let picker = ui::vbox(6);
        picker.append(&calendar);
        let pop = gtk::Popover::new();
        pop.set_child(Some(&picker));
        let (field, grid) = (entry.downgrade(), calendar.downgrade());
        pop.connect_show(move |_| {
            let (Some(field), Some(grid)) = (field.upgrade(), grid.upgrade()) else { return };
            if let Some(day) = ui::parse_day(&field.text()).or_else(|| ui::parse_day(&ui::today())) {
                grid.select_day(&day);
            }
        });
        let actions = ui::hbox(6);
        for label in ["Clear", "Today", "Apply"] {
            let (field, grid, popup, pick) = (entry.downgrade(), calendar.downgrade(), pop.downgrade(), commit.clone());
            actions.append(&ui::text_button(label, "pill", move || {
                let (Some(field), Some(grid)) = (field.upgrade(), grid.upgrade()) else { return };
                let date = match label {
                    "Clear" => None,
                    "Today" => Some(ui::today()),
                    _ => grid.date().format("%Y-%m-%d").ok().map(|day| day.to_string()),
                };
                if let Some(pop) = popup.upgrade() {
                    pop.popdown();
                }
                field.set_text(date.as_deref().unwrap_or(""));
                pick(date);
            }));
        }
        picker.append(&actions);
        let button = gtk::MenuButton::builder().tooltip_text("Choose due date").popover(&pop).build();
        button.set_child(Some(&ui::icon("calendar")));
        let row = ui::hbox(4);
        row.append(&entry);
        row.append(&button);
        Self { row, entry }
    }

    /// The date in the field. One that can't be read is marked and gets the focus.
    pub fn value(&self) -> Result<Option<String>, ()> {
        parse(&self.entry.text()).inspect_err(|()| {
            self.entry.grab_focus();
            mark(&self.entry, true);
        })
    }
}

pub fn repeat(
    initial: Option<String>,
    save: impl Fn(Option<String>) + 'static,
) -> (gtk::MenuButton, Rc<RefCell<Option<String>>>) {
    let value = Rc::new(RefCell::new(initial));
    let button = gtk::MenuButton::new();
    let label = gtk::Label::new(Some(value.borrow().as_deref().unwrap_or("Never")));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(18);
    button.set_child(Some(&label));
    let pop = gtk::Popover::new();
    button.set_popover(Some(&pop));
    let current = value.clone();
    let save = Rc::new(save);
    pop.connect_show(move |pop| {
        let list = ui::vbox(0);
        for item in openboard_core::repeat::repeat_choices(current.borrow().clone()) {
            let (weak, label, save, current) = (pop.downgrade(), label.clone(), save.clone(), current.clone());
            list.append(&ui::text_button(&item.title, "bare menu-item", move || {
                if let Some(p) = weak.upgrade() {
                    p.popdown();
                }
                label.set_text(item.rule.as_deref().unwrap_or("Never"));
                current.replace(item.rule.clone());
                save(item.rule.clone());
            }));
        }
        pop.set_child(Some(
            &gtk::ScrolledWindow::builder().min_content_width(198).min_content_height(300).child(&list).build(),
        ));
    });
    (button, value)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn only_real_days_are_dates() {
        assert_eq!(parse("  "), Ok(None));
        assert_eq!(parse(" 2026-12-31 "), Ok(Some("2026-12-31".into())));
        assert_eq!(parse("2028-02-29"), Ok(Some("2028-02-29".into())));
        for wrong in
            ["abc", "2026-12-3a", "2026-02-30", "2026-13-01", "2026-1-5", "31-12-2026", "2026/12/31", "٢٠٢٦-12-31"]
        {
            assert_eq!(parse(wrong), Err(()), "{wrong}");
        }
    }
}
