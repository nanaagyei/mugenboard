//! A single line, with the exact interpretation that Return will save.
use super::*;
use openboard_core::quick;

pub(crate) fn show(app: &A) {
    let (window, body) = modal(app, "Quick Add", 520);
    fill(app, window, body, None);
}
pub fn global(app: &A, token: Option<String>) {
    if let Some(w) = app.quick_window.upgrade() {
        if let Some(t) = token {
            w.set_startup_id(&t)
        }
        w.present();
        return;
    }
    let (w, b) = modal(app, "Quick Add", 520);
    w.set_modal(false);
    w.set_transient_for(gtk::Window::NONE);
    app.quick_window.set(Some(&w));
    fill(app, w, b, token);
}
fn fill(app: &A, window: gtk::Window, body: gtk::Box, token: Option<String>) {
    if let Some(t) = token {
        window.set_startup_id(&t)
    }
    let entry = gtk::Entry::builder().placeholder_text("Fix header #WEB !high tomorrow *Bug").build();
    body.append(&entry);
    let chips = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(4)
        .column_spacing(4)
        .row_spacing(4)
        .build();
    body.append(&chips);
    let hint = ui::wrapped("", "dim small", 60);
    body.append(&hint);
    let draft = Rc::new(RefCell::new(None));
    let preview = draft.clone();
    let store = app.store.clone();
    let message = hint.clone();
    let literal = Rc::new(RefCell::new(Vec::<(usize, String)>::new()));
    entry.connect_changed(move |entry| {
        while let Some(child) = chips.child_at_index(0) {
            chips.remove(&child);
        }
        let line = entry.text();
        let mut ignored = literal.borrow_mut();
        ignored.retain(|(i, text)| line.get(*i..).and_then(|s| s.split_whitespace().next()) == Some(text.as_str()));
        let offsets: Vec<_> = ignored.iter().map(|(i, _)| *i).collect();
        drop(ignored);
        let parsed = match quick::parse(&store, &line, &quick::today(), &offsets) {
            Ok(d) => d,
            Err(e) => {
                message.set_text(&e.to_string());
                preview.take();
                return;
            }
        };
        let mut unknown = vec![];
        for piece in &parsed.pieces {
            if piece.kind == "title" {
                continue;
            }
            if piece.kind.starts_with("unknown") {
                unknown.push(piece.value.as_str());
                continue;
            }
            let start = piece.start;
            let token = line[start..piece.end].to_string();
            let weak = entry.downgrade();
            let ignored = literal.clone();
            let label = format!("{}  {} ×", piece.kind, piece.value);
            let button = ui::text_button(&label, "flat", move || {
                if let Some(entry) = weak.upgrade() {
                    ignored.borrow_mut().push((start, token.clone()));
                    entry.emit_by_name::<()>("changed", &[]);
                    entry.grab_focus_without_selecting();
                }
            });
            button.set_tooltip_text(Some("Keep this word in the title"));
            chips.insert(&button, -1);
        }
        let mut text = match &parsed.project {
            Some(key) => format!("Enter adds to {key} · To Do"),
            None if parsed.keys.is_empty() => "Create a project first.".into(),
            None => format!("Choose a project with #KEY ({})", parsed.keys.join(", ")),
        };
        if !unknown.is_empty() {
            text.push_str(&format!("\nUnrecognized, kept in title: {}", unknown.join(" ")));
        }
        message.set_text(&text);
        preview.replace(Some(parsed));
    });
    let weak = window.downgrade();
    let app = app.clone();
    entry.connect_activate(move |entry| {
        let Some(parsed) = draft.take() else { return };
        match quick::create(&app.store, parsed) {
            Ok(_) => {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
                app.refresh();
            }
            Err(e) => {
                entry.emit_by_name::<()>("changed", &[]);
                hint.set_text(&e.to_string());
            }
        }
    });
    entry.emit_by_name::<()>("changed", &[]);
    window.present();
    entry.grab_focus();
}
