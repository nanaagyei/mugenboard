//! Comments below a work item: what people and agents wrote, and the field to write one, where `@`
//! lists the people of the project.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use openboard_core::comments::Comment;
use openboard_core::{Member, TaskItem};

use crate::{A, App, dialogs, markdown, people, ui};

pub fn read(app: &A, task_id: &str) -> Vec<Comment> {
    app.store.comments(task_id.into()).unwrap_or_default()
}

/// What is typed and not sent yet, and the comment it changes, if any.
#[derive(Clone, Default, PartialEq)]
pub struct Draft {
    text: String,
    editing: Option<String>,
}

/// The field below the comments. It stays while they are drawn again, so typing isn't disturbed.
pub struct Composer {
    app: Weak<App>,
    task: String,
    project: String,
    pub root: gtk::Box,
    view: gtk::TextView,
    editing: RefCell<Option<String>>,
    send: gtk::Button,
    cancel: gtk::Button,
    hint: gtk::Label,
    popup: gtk::Popover,
    list: gtk::ListBox,
    /// Who the list shows, and how many letters the chosen one takes the place of.
    choices: RefCell<(Vec<Member>, i32)>,
    /// Text put in by the program isn't someone typing.
    quiet: Cell<bool>,
}

impl Composer {
    pub fn new(app: &A, task: &TaskItem) -> Rc<Self> {
        let root = ui::vbox(6);
        let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).build();
        view.add_css_class("ob-plain");
        view.update_property(&[gtk::accessible::Property::Label("Write a comment")]);
        let hint = ui::lbl("Write a comment, @ to mention someone", "dim");
        hint.set_can_target(false);
        hint.set_valign(gtk::Align::Start);
        let field = gtk::Overlay::new();
        field.set_child(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .min_content_height(40)
                .max_content_height(200)
                .child(&view)
                .build(),
        ));
        field.add_overlay(&hint);
        field.add_css_class("ob-composer");
        root.append(&field);
        let send = gtk::Button::new();
        send.add_css_class("ob-pill");
        send.add_css_class("ob-primary");
        send.set_tooltip_text(Some("Ctrl Enter"));
        let cancel = gtk::Button::with_label("Cancel");
        cancel.add_css_class("ob-pill");
        let actions = ui::hbox(6);
        actions.append(&ui::spacer());
        actions.append(&cancel);
        actions.append(&send);
        root.append(&actions);
        let list = gtk::ListBox::new();
        list.add_css_class("ob-people");
        let popup = gtk::Popover::builder().autohide(false).has_arrow(false).child(&list).build();
        popup.set_position(gtk::PositionType::Top);
        popup.set_can_focus(false);
        popup.set_parent(&view);

        let composer = Rc::new(Self {
            app: Rc::downgrade(app),
            task: task.id.clone(),
            project: task.project_id.clone(),
            root,
            view,
            editing: RefCell::default(),
            send,
            cancel,
            hint,
            popup,
            list,
            choices: RefCell::default(),
            quiet: Cell::new(false),
        });
        composer.connect();
        let draft = app.drafts.borrow().get(&task.id).cloned().unwrap_or_default();
        composer.put(&draft.text, draft.editing);
        composer
    }

    fn connect(self: &Rc<Self>) {
        let on = |act: fn(&Rc<Self>)| {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(composer) = weak.upgrade() {
                    act(&composer);
                }
            }
        };
        let send = on(|composer| composer.send());
        self.send.connect_clicked(move |_| send());
        let cancel = on(|composer| composer.put("", None));
        self.cancel.connect_clicked(move |_| cancel());
        let typed = on(|composer| {
            composer.show_buttons();
            if !composer.quiet.get() {
                composer.keep();
                // The caret moves after the text does.
                let weak = Rc::downgrade(composer);
                glib::idle_add_local_once(move || {
                    if let Some(composer) = weak.upgrade() {
                        composer.suggest();
                    }
                });
            }
        });
        self.view.buffer().connect_changed(move |_| typed());
        let weak = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, row| {
            if let Some(composer) = weak.upgrade() {
                composer.choose(row.index());
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| match weak.upgrade() {
            Some(composer) if composer.pick(key, mods) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        self.view.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let popup = self.popup.clone();
        focus.connect_leave(move |_| popup.popdown());
        self.view.add_controller(focus);
    }

    /// The comments, which stand above the field.
    fn above(&self) -> Option<gtk::Widget> {
        self.root.prev_sibling()
    }

    fn text(&self) -> String {
        let buffer = self.view.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string()
    }

    /// Puts a text in the field: a draft, a comment to edit, or nothing.
    fn put(&self, text: &str, editing: Option<String>) {
        self.editing.replace(editing);
        self.quiet.set(true);
        self.view.buffer().set_text(text);
        self.quiet.set(false);
        self.popup.popdown();
        self.show_buttons();
        self.keep();
    }

    fn keep(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let draft = Draft { text: self.text(), editing: self.editing.borrow().clone() };
        if draft == Draft::default() {
            app.drafts.borrow_mut().remove(&self.task);
        } else {
            app.drafts.borrow_mut().insert(self.task.clone(), draft);
        }
    }

    fn show_buttons(&self) {
        let (is_empty, edits) = (self.text().trim().is_empty(), self.editing.borrow().is_some());
        self.hint.set_visible(self.text().is_empty());
        self.send.set_label(if edits { "Save" } else { "Comment" });
        self.send.set_sensitive(!is_empty);
        self.send.set_visible(edits || !is_empty);
        self.cancel.set_visible(edits);
    }

    fn send(&self) {
        let text = self.text();
        let (Some(app), false) = (self.app.upgrade(), text.trim().is_empty()) else { return };
        let editing = self.editing.borrow().clone();
        let sent = match editing {
            Some(id) => app.store.edit_comment(id, text),
            None => app.store.add_comment(self.task.clone(), text),
        };
        if app.act(sent).is_some() {
            self.put("", None);
        }
    }

    /// Lists the people the `@` before the caret can mean.
    fn suggest(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let buffer = self.view.buffer();
        let caret = buffer.iter_at_mark(&buffer.get_insert());
        let before = buffer.text(&buffer.start_iter(), &caret, true).to_string();
        let found = app.store.mention_choices(self.project.clone(), before).unwrap_or_default();
        if found.people.is_empty() || !self.view.has_focus() {
            self.choices.replace(Default::default());
            return self.popup.popdown();
        }
        self.list.remove_all();
        for member in &found.people {
            self.list.append(&people::named(member, 20));
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        self.choices.replace((found.people, found.typed.chars().count() as i32));
        let place = self.view.iter_location(&caret);
        let (x, y) = self.view.buffer_to_window_coords(gtk::TextWindowType::Widget, place.x(), place.y());
        self.popup.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, place.height())));
        self.popup.popup();
    }

    fn choose(&self, index: i32) {
        let chosen = {
            let (people, typed) = &*self.choices.borrow();
            people.get(index as usize).map(|member| (member.name.clone(), *typed))
        };
        let Some((name, typed)) = chosen else { return };
        let buffer = self.view.buffer();
        let mut caret = buffer.iter_at_mark(&buffer.get_insert());
        let mut from = caret;
        from.backward_chars(typed);
        buffer.begin_user_action();
        buffer.delete(&mut from, &mut caret);
        buffer.insert(&mut from, &format!("@{name} "));
        buffer.end_user_action();
        self.popup.popdown();
        self.view.grab_focus();
    }

    /// The keys that go to the list of people while it shows.
    fn pick(&self, key: gdk::Key, mods: gdk::ModifierType) -> bool {
        if !self.popup.is_visible() || mods.intersects(gtk::accelerator_get_default_mod_mask()) {
            return false;
        }
        let at = self.list.selected_row().map_or(0, |row| row.index());
        let count = self.choices.borrow().0.len() as i32;
        match key {
            gdk::Key::Down => self.list.select_row(self.list.row_at_index((at + 1) % count.max(1)).as_ref()),
            gdk::Key::Up => self.list.select_row(self.list.row_at_index((at + count - 1) % count.max(1)).as_ref()),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::Tab => self.choose(at),
            _ => return false,
        }
        true
    }
}

impl Drop for Composer {
    /// The text view doesn't let go of the list by itself.
    fn drop(&mut self) {
        self.popup.unparent();
    }
}

fn composer(app: &A) -> Option<Rc<Composer>> {
    app.panel_key.borrow().as_ref().map(|shown| shown.composer.clone()).filter(|composer| composer.view.has_focus())
}

/// Scrolls the panel to the comments once it is drawn.
pub fn reveal(app: &A) {
    // The panel changes on the next idle and gets its size some frames later.
    let frames = Cell::new(0);
    let weak = Rc::downgrade(app);
    app.panel.add_tick_callback(move |_, _| {
        frames.set(frames.get() + 1);
        if frames.get() < 4 {
            return glib::ControlFlow::Continue;
        }
        let slot = weak.upgrade().and_then(|app| app.panel_key.borrow().as_ref().map(|shown| shown.composer.above()));
        let Some(slot) = slot.flatten() else { return glib::ControlFlow::Break };
        let whole = slot.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
        let at = whole.as_ref().and_then(|whole| slot.compute_point(whole, &gtk::graphene::Point::zero()));
        if let (Some(whole), Some(at)) = (whole, at) {
            let scroll = whole.vadjustment();
            if slot.height() == 0 && frames.get() < 60 {
                return glib::ControlFlow::Continue;
            }
            scroll.set_value(scroll.value() + at.y() as f64 - 12.0);
        }
        glib::ControlFlow::Break
    });
}

/// Ctrl Enter while a comment is being written sends it. False anywhere else.
pub fn send_typed(app: &A) -> bool {
    composer(app).map(|composer| composer.send()).is_some()
}

/// Esc closes the list of people, then leaves an edit. False when there is neither.
pub fn leave_typed(app: &A) -> bool {
    let Some(composer) = composer(app) else { return false };
    if composer.popup.is_visible() {
        composer.popup.popdown();
        return true;
    }
    let edits = composer.editing.borrow().is_some();
    if edits {
        composer.put("", None);
    }
    edits
}

pub fn fill(app: &A, slot: &gtk::Box, people: &[Member], comments: &[Comment], composer: &Rc<Composer>) {
    ui::clear(slot);
    let head = ui::hbox(6);
    head.set_margin_top(8);
    head.append(&ui::lbl("Comments", "strong small"));
    if !comments.is_empty() {
        head.append(&ui::lbl(&comments.len().to_string(), "count"));
    }
    slot.append(&head);
    for comment in comments {
        slot.append(&line(app, people, comment, composer));
    }
}

fn line(app: &A, people: &[Member], comment: &Comment, composer: &Rc<Composer>) -> gtk::Box {
    let row = ui::hbox(8);
    row.add_css_class("ob-comment");
    let picture = match people.iter().find(|member| member.id == comment.member_id) {
        Some(member) => people::avatar(member, 22),
        None => ui::icon("person").upcast(),
    };
    picture.set_valign(gtk::Align::Start);
    row.append(&picture);
    let side = ui::vbox(1);
    side.set_hexpand(true);
    let top = ui::hbox(6);
    top.append(&ui::lbl(&comment.who, "strong small"));
    let edited = if comment.edited_at.is_some() { " · edited" } else { "" };
    let when = ui::lbl(&format!("{}{edited}", ui::stamp(comment.created_at)), "dim small");
    when.set_hexpand(true);
    top.append(&when);
    if comment.is_mine {
        let (weak, id, text) = (Rc::downgrade(composer), comment.id.clone(), comment.text.clone());
        let edit = ui::item("Edit", move || {
            if let Some(composer) = weak.upgrade() {
                composer.put(&text, Some(id.clone()));
                composer.view.grab_focus();
            }
        });
        let (a, id, weak) = (app.clone(), comment.id.clone(), Rc::downgrade(composer));
        let delete = ui::item("Delete…", move || {
            let (b, id, weak) = (a.clone(), id.clone(), weak.clone());
            dialogs::confirm(&a, "Delete this comment?", "It goes for everyone in the project.", "Delete", move || {
                if b.act(b.store.delete_comment(id.clone())).is_some()
                    && let Some(composer) = weak.upgrade()
                    && composer.editing.borrow().as_ref() == Some(&id)
                {
                    composer.put("", None);
                }
            });
        });
        top.append(&ui::menu_button(&ui::icon("dots"), "Edit or delete this comment", vec![edit, delete]));
    }
    side.append(&top);
    side.append(&markdown::words(app, &comment.text, &comment.mentions));
    row.append(&side);
    row
}
