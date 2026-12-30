use super::{agents, modal};
use crate::{A, ui};
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::{
    TaskStatus,
    planning::{PlanPreview, PlanRow},
};

pub(crate) fn open(app: &A) {
    let (window, body) = modal(app, "Planning Helpers", 510);
    let project = app.st.borrow().pid.clone();
    let Some(helpers) = app.act(app.store.planning_helpers(project.clone())) else { return };
    let Some(providers) = app.act(app.store.ai_providers()) else { return };
    let provider = providers.iter().find(|p| p.active);
    let choice = gtk::DropDown::from_strings(&helpers.iter().map(|h| h.label.as_str()).collect::<Vec<_>>());
    let s = app.st.borrow();
    let tasks =
        s.tasks.iter().filter(|t| t.project_id == project && t.status != TaskStatus::Done).cloned().collect::<Vec<_>>();
    let source = gtk::DropDown::from_strings(&tasks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>());
    source.set_enable_search(true);
    if let Some(index) = tasks.iter().position(|t| Some(&t.id) == s.selected.as_ref()) {
        source.set_selected(index as u32)
    }
    drop(s);
    let input = gtk::Entry::new();
    let disclosure = ui::wrapped("", "dim", 50);
    let send = gtk::Button::with_label("Send and Preview");
    send.set_sensitive(provider.is_some());
    let status = ui::wrapped("", "", 50);
    body.append(&choice);
    body.append(&source);
    body.append(&input);
    body.append(&disclosure);
    body.append(&send);
    body.append(&status);
    let destination = provider.map(|p| format!("{} ({})", p.name, p.model));
    let update = {
        let (input, source, helpers) = (
            input.clone(),
            source.clone(),
            std::rc::Rc::new(helpers.iter().map(|h| (h.kind.clone(), h.notice.clone())).collect::<Vec<_>>()),
        );
        move |d: &gtk::DropDown| {
            let (kind, notice) = &helpers[d.selected() as usize];
            input.set_visible(matches!(kind.as_str(), "draft" | "ask"));
            input.set_placeholder_text(Some(if kind == "draft" { "Write a rough line" } else { "Ask a question" }));
            source.set_visible(kind == "break");
            disclosure.set_text(&destination.as_ref().map_or_else(
                || "Choose a provider in Settings › Agents first.".to_owned(),
                |name| format!("Send {notice} to {name}? Review the answer before using it."),
            ));
        }
    };
    update(&choice);
    choice.connect_selected_notify(update);
    let (a, weak) = (app.clone(), window.downgrade());
    if let Some(provider) = provider {
        let provider = provider.id.clone();
        send.connect_clicked(move |_| {
            let Some(win) = weak.upgrade() else { return };
            let (kind, id, p, provider, text) = (
                helpers[choice.selected() as usize].kind.clone(),
                tasks.get(source.selected() as usize).map(|t| t.id.clone()).unwrap_or_default(),
                project.clone(),
                provider.clone(),
                input.text().to_string(),
            );
            let (store, a, status) = (a.store.clone(), a.clone(), status.clone());
            win.set_sensitive(false);
            status.set_text("Waiting for the provider…");
            glib::spawn_future_local(async move {
                let project = p.clone();
                let result = gio::spawn_blocking(move || store.plan(p, provider, kind, id, text)).await;
                if !win.is_visible() {
                    return;
                }
                win.set_sensitive(true);
                match result {
                    Ok(Ok(preview)) => {
                        win.close();
                        show(&a, &project, preview)
                    }
                    Ok(Err(e)) => status.set_text(&e.to_string()),
                    _ => status.set_text("Couldn't finish the preview."),
                }
            });
        });
    }
    window.present();
}

fn show(app: &A, project: &str, preview: PlanPreview) {
    let (window, body) = modal(app, "Review Suggestions", 530);
    let list = ui::vbox(10);
    body.append(&gtk::ScrolledWindow::builder().child(&list).min_content_height(340).build());
    let mut edits = Vec::new();
    let s = app.st.borrow();
    let prefix = s.projects.iter().find(|p| p.id == project).map(|p| p.key.as_str()).unwrap_or("");
    for (i, row) in preview.rows.into_iter().enumerate() {
        let check = gtk::CheckButton::with_label(&format!("Include {}", i + 1));
        check.set_active(true);
        list.append(&check);
        let title = gtk::Entry::builder().text(&row.title).build();
        list.append(&title);
        let (notes, area) = agents::text_box(85);
        notes.buffer().set_text(&row.notes);
        list.append(&area);
        if !row.blocks.is_empty() {
            list.append(&ui::lbl(
                &format!("Blocks {}", row.blocks.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
                "dim",
            ))
        }
        for id in &row.references {
            if let Some(t) = s.tasks.iter().find(|t| t.project_id == project && format!("{prefix}-{}", t.number) == *id)
            {
                let (a, t, weak) = (app.clone(), t.clone(), window.downgrade());
                list.append(&ui::text_button(id, "pill", move || {
                    if let Some(w) = weak.upgrade() {
                        w.close();
                        a.open_task(&t)
                    }
                }));
            }
        }
        edits.push((row, check, title, notes));
    }
    drop(s);
    let read = std::rc::Rc::new(move || {
        edits
            .iter()
            .map(|(r, c, t, n)| PlanRow {
                title: t.text().to_string(),
                notes: agents::text_of(n),
                selected: c.is_active(),
                ..r.clone()
            })
            .collect::<Vec<_>>()
    });
    let status = ui::wrapped(&preview.warning, "dim", 52);
    body.append(&status);
    if !preview.usage.is_empty() {
        body.append(&ui::wrapped(&preview.usage, "dim small", 52));
    }
    let copy = read.clone();
    let weak = window.downgrade();
    body.append(&ui::text_button("Copy Selected", "pill", move || {
        let text = copy()
            .into_iter()
            .filter(|r| r.selected)
            .map(|r| format!("{}\n{}\n{}", r.title, r.notes, r.references.join(", ")))
            .collect::<Vec<_>>()
            .join("\n\n");
        if let Some(w) = weak.upgrade() {
            w.clipboard().set_text(&text)
        }
    }));
    if !preview.token.is_empty() {
        let (a, weak) = (app.clone(), window.downgrade());
        body.append(&ui::text_button("Add Selected", "pill", move || {
            let Some(win) = weak.upgrade() else { return };
            match a.store.add_plan(preview.token.clone(), read()) {
                Err(e) => status.set_text(&e.to_string()),
                Ok(token) => {
                    win.close();
                    a.refresh();
                    let (done, body) = modal(&a, "Added to To Do", 340);
                    let (app, weak) = (a.clone(), done.downgrade());
                    body.append(&ui::text_button("Undo", "pill", move || {
                        if app.act(app.store.undo_plan(token.clone())).is_some() {
                            app.refresh();
                            if let Some(w) = weak.upgrade() {
                                w.close()
                            }
                        }
                    }));
                    let weak = done.downgrade();
                    body.append(&ui::text_button("Close", "pill", move || {
                        if let Some(w) = weak.upgrade() {
                            w.close()
                        }
                    }));
                    done.present();
                }
            }
        }));
    }
    window.present();
}
