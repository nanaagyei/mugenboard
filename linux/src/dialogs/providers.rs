use super::{field, modal};
use crate::{A, ui};
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;

const CHOICES: [&str; 5] = ["Anthropic", "OpenAI", "Google", "OpenRouter", "Custom"];

pub(super) fn open(app: &A, parent: &gtk::Window) {
    let (window, body) = modal(app, "Add Provider", 480);
    window.set_transient_for(Some(parent));
    let status = ui::wrapped("Test only requests the model list. Settings stay on this computer.", "dim", 47);
    let saved = ui::vbox(6);
    let scroll =
        gtk::ScrolledWindow::builder().propagate_natural_height(true).max_content_height(165).child(&saved).build();
    body.append(&scroll);
    match app.store.ai_providers() {
        Err(e) => status.set_text(&e.to_string()),
        Ok(rows) => {
            for p in rows {
                let line = ui::hbox(6);
                line.append(&ui::wrapped(
                    &format!("{}{} · {}", if p.active { "✓ " } else { "" }, p.name, p.model),
                    "",
                    30,
                ));
                line.append(&ui::spacer());
                for remove in [false, true] {
                    if !remove && p.active {
                        continue;
                    }
                    let (a, win, owner, message, id) =
                        (app.clone(), window.downgrade(), parent.downgrade(), status.clone(), p.id.clone());
                    line.append(&ui::text_button(if remove { "Remove" } else { "Use" }, "pill", move || {
                        let (Some(w), Some(parent)) = (win.upgrade(), owner.upgrade()) else { return };
                        w.set_sensitive(false);
                        let (a, store, message, id) = (a.clone(), a.store.clone(), message.clone(), id.clone());
                        glib::spawn_future_local(async move {
                            let result = gio::spawn_blocking(move || store.ai_select(id, remove)).await;
                            w.set_sensitive(true);
                            match result {
                                Ok(Ok(())) => {
                                    w.close();
                                    open(&a, &parent)
                                }
                                Ok(Err(e)) => message.set_text(&e.to_string()),
                                _ => message.set_text("Couldn't update the provider."),
                            }
                        });
                    }));
                }
                saved.append(&line);
            }
        }
    }
    let choice = gtk::DropDown::from_strings(&CHOICES);
    let address =
        gtk::Entry::builder().placeholder_text("OpenAI-compatible base URL, including /v1").visible(false).build();
    let key = gtk::PasswordEntry::builder().placeholder_text("Optional for local servers").build();
    let models = gtk::DropDown::from_strings(&[]);
    models.set_enable_search(true);
    let save = gtk::Button::with_label("Save and Use");
    save.set_sensitive(false);
    let test = gtk::Button::with_label("Test");
    body.append(&field("Provider", &choice));
    body.append(&address);
    body.append(&ui::wrapped(
        "HTTP is unencrypted. Use it only on this computer or a trusted private network.",
        "dim small",
        48,
    ));
    body.append(&field("API key", &key));
    body.append(&test);
    body.append(&field("Model", &models));
    body.append(&status);
    body.append(&save);
    let reset = {
        let (models, save) = (models.clone(), save.downgrade());
        move || {
            models.set_model(Some(&gtk::StringList::new(&[])));
            if let Some(s) = save.upgrade() {
                s.set_sensitive(false)
            }
        }
    };
    let clear = {
        let (key, reset) = (key.clone(), reset.clone());
        move || {
            key.set_text("");
            reset()
        }
    };
    key.connect_changed(move |_| reset());
    let addr = address.clone();
    let changed = clear.clone();
    choice.connect_selected_notify(move |d| {
        addr.set_visible(d.selected() == 4);
        changed()
    });
    address.connect_changed(move |_| clear());
    for (button, adding) in [(&test, false), (&save, true)] {
        let (win, owner, a, choice, address, key, models, message, save) = (
            window.downgrade(),
            parent.downgrade(),
            app.clone(),
            choice.clone(),
            address.clone(),
            key.clone(),
            models.clone(),
            status.clone(),
            save.downgrade(),
        );
        button.connect_clicked(move |_| {
            let (Some(w), Some(parent), Some(save)) = (win.upgrade(), owner.upgrade(), save.upgrade()) else { return };
            let name = if choice.selected() == 4 {
                address.text().to_string()
            } else {
                CHOICES[choice.selected() as usize].to_owned()
            };
            let secret = key.text().to_string();
            let model = models.selected_item().and_downcast::<gtk::StringObject>().map(|s| s.string().to_string());
            let (a, store, message, models) = (a.clone(), a.store.clone(), message.clone(), models.clone());
            w.set_sensitive(false);
            message.set_text("Checking…");
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || {
                    if adding {
                        store.ai_add(name, secret, model.unwrap_or_default()).map(|_| Vec::new())
                    } else {
                        store.ai_test(name, secret)
                    }
                })
                .await;
                w.set_sensitive(true);
                if !w.is_visible() {
                    return;
                }
                match result {
                    Ok(Ok(_)) if adding => {
                        w.close();
                        open(&a, &parent)
                    }
                    Ok(Ok(list)) => {
                        models.set_model(Some(&gtk::StringList::new(
                            &list.iter().map(String::as_str).collect::<Vec<_>>(),
                        )));
                        models.set_selected(0);
                        save.set_sensitive(true);
                        message.set_text("Choose a model for planning helpers.")
                    }
                    Ok(Err(e)) => message.set_text(&e.to_string()),
                    _ => message.set_text("Couldn't contact the provider."),
                }
            });
        });
    }
    window.present();
}
