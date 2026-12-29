use crate::{A, ui};
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use openboard_core::canvas::CanvasFrame;
use std::{cell::RefCell, rc::Rc};

pub fn page(app: &A, pid: &str) -> gtk::Box {
    let page = ui::vbox(8);
    let tools = ui::hbox(6);
    tools.add_css_class("ob-page-head");
    let area = gtk::DrawingArea::builder().hexpand(true).vexpand(true).focusable(true).build();
    let status = ui::lbl("", "");
    status.set_margin_start(18);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let info = status.clone();
    let (a, id, weak) = (app.clone(), pid.to_string(), area.downgrade());
    let frame = Rc::new(RefCell::new(CanvasFrame::default()));
    let data = frame.clone();
    let send = Rc::new(move |op: &str, x: f64, y: f64| {
        let Some(area) = weak.upgrade() else { return };
        match a.store.dependencies(id.clone(), op.into(), x, y, area.width() as f64, area.height() as f64) {
            Ok(next) => {
                if op == "copy" {
                    area.clipboard().set_text(&next.text);
                }
                if op == "open" && !next.selected_id.is_empty() {
                    a.select(Some(next.selected_id));
                    return;
                }
                info.set_text(&next.message);
                data.replace(next);
                area.queue_draw();
            }
            Err(e) => a.error(&e.to_string()),
        }
    });
    for (title, op) in [("−", "out"), ("+", "in"), ("Tidy Up", "tidy"), ("Copy as Mermaid", "copy"), ("Open", "open")]
    {
        let run = send.clone();
        tools.append(&ui::text_button(title, "pill", move || run(op, 0., 0.)));
    }
    let menu = gtk::MenuButton::builder().label("Links").build();
    let pop = gtk::Popover::new();
    let (run, data) = (send.clone(), frame.clone());
    pop.connect_show(move |p| {
        let list = ui::vbox(0);
        let add = |title: &str, op: String| {
            let (weak, run) = (p.downgrade(), run.clone());
            list.append(&ui::text_button(title, "bare menu-item", move || {
                if let Some(p) = weak.upgrade() {
                    p.popdown();
                }
                run(&op, 0., 0.);
            }));
        };
        add("Start blocking link", "link".into());
        add("Connect to selection", "connect".into());
        add("Cancel link", "cancel".into());
        for (i, label) in data.borrow().removals.iter().enumerate() {
            add(&format!("Remove {label}"), format!("remove-{i}"));
        }
        p.set_child(Some(&list));
    });
    menu.set_popover(Some(&pop));
    tools.append(&menu);
    page.append(&tools);
    page.append(&status);
    // Keep the status visible at narrow window widths.
    let help = ui::lbl(
        "Drag a dot to link · Arrows select · Shift + arrows move · Bold lines show the longest open chain",
        "dim",
    );
    help.set_wrap(true);
    help.set_margin_start(18);
    page.append(&help);
    page.append(&area);
    let run = send.clone();
    area.connect_resize(move |_, _, _| run("frame", 0., 0.));
    let accent = app.accent().rgba();
    area.set_draw_func(move |area, cr, _, _| draw(area, cr, &frame.borrow(), accent));
    let drag = gtk::GestureDrag::new();
    let run = send.clone();
    drag.connect_drag_begin(move |g, x, y| {
        if let Some(w) = g.widget() {
            w.grab_focus();
        }
        run("press", x, y);
    });
    let run = send.clone();
    drag.connect_drag_update(move |g, x, y| {
        if let Some((u, v)) = g.start_point() {
            run("drag", u + x, v + y)
        }
    });
    let run = send.clone();
    drag.connect_drag_end(move |g, x, y| {
        if let Some((u, v)) = g.start_point() {
            run("release", u + x, v + y)
        }
    });
    area.add_controller(drag);
    let keys = gtk::EventControllerKey::new();
    let run = send.clone();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        let op = match key {
            gdk::Key::Left => {
                if shift {
                    "move-left"
                } else {
                    "previous"
                }
            }
            gdk::Key::Right => {
                if shift {
                    "move-right"
                } else {
                    "next"
                }
            }
            gdk::Key::Up => {
                if shift {
                    "move-up"
                } else {
                    "previous"
                }
            }
            gdk::Key::Down => {
                if shift {
                    "move-down"
                } else {
                    "next"
                }
            }
            gdk::Key::Return => "open",
            gdk::Key::Escape => "cancel",
            _ => return glib::Propagation::Proceed,
        };
        run(op, 0., 0.);
        glib::Propagation::Stop
    });
    area.add_controller(keys);
    area.connect_map(|a| {
        a.grab_focus();
    });
    send("load", 0., 0.);
    page
}

fn draw(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, f: &CanvasFrame, accent: gdk::RGBA) {
    let ink = area.color();
    let color = |active: bool, alpha| {
        let c = if active { accent } else { ink };
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), alpha);
    };
    for l in &f.lines {
        color(l.highlighted, 0.85);
        cr.set_line_width(if l.highlighted { 4. } else { 1.5 });
        cr.move_to(l.x, l.y);
        cr.line_to(l.end_x, l.end_y);
        if l.directed {
            let angle = (l.end_y - l.y).atan2(l.end_x - l.x);
            for a in [angle - 0.5, angle + 0.5] {
                cr.move_to(l.end_x, l.end_y);
                cr.line_to(l.end_x - a.cos() * 10., l.end_y - a.sin() * 10.);
            }
        }
        let _ = cr.stroke();
    }
    for n in &f.boxes {
        let _ = cr.save();
        cr.translate(n.x, n.y);
        cr.scale(f.zoom, f.zoom);
        ui::rrect(cr, 0., 0., 196., 68., 9.);
        color(n.highlighted, if n.selected { 0.18 } else { 0.05 });
        let _ = cr.fill_preserve();
        color(n.highlighted || n.selected, if n.selected { 1. } else { 0.55 });
        cr.set_line_width(if n.selected { 3. } else { 1. });
        let _ = cr.stroke();
        cr.arc(185., 34., 6., 0., std::f64::consts::TAU);
        let _ = cr.fill();
        color(false, if n.dim { 0.55 } else { 1. });
        cr.rectangle(9., 5., 163., 58.);
        cr.clip();
        for (text, y, size) in [(&n.caption, 23., 12.), (&n.title, 48., 15.)] {
            cr.set_font_size(size);
            cr.move_to(11., y);
            let _ = cr.show_text(text);
        }
        let _ = cr.restore();
    }
}
