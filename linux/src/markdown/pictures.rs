//! Diagrams, tables, and images in notes. The core lays them out; here they are drawn with Cairo and
//! put over the text view, which keeps the room for them free. With the caret in its text a picture
//! stands below it and follows each change, otherwise it takes the text's place.

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::{cairo, gdk, pango};
use gtk4 as gtk;
use openboard_core::picture::{
    Drawing, DrawnMark, DrawnPoint, DrawnShape, DrawnStroke, DrawnTone, NotePicture, NotePictureContent,
};

use crate::{A, ui};

/// A picture larger than this is shown smaller; the button on it opens it in full.
const MAX_HEIGHT: f64 = 420.0;
const GAP: i32 = 8;

/// What stands over the text. A text view doesn't let go of an overlay, so each picture sits in a
/// slot, and slots are used again.
struct Shown {
    content: NotePictureContent,
    width: i32,
    slot: gtk::Box,
    height: i32,
}

#[derive(Default)]
pub(super) struct Pictures {
    shown: RefCell<Vec<Shown>>,
    free: RefCell<Vec<gtk::Box>>,
}

/// Where a picture goes: below this line, or in place of the lines it stands for.
pub(super) struct Place {
    pub line: i32,
    pub is_below: bool,
    pub room: i32,
}

impl Pictures {
    /// Makes the widgets for the pictures, keeping those that didn't change, and says how much room
    /// each takes. `is_open` tells whether the caret is in a picture's text.
    pub fn update(
        &self,
        app: &A,
        view: &gtk::TextView,
        found: &[NotePicture],
        is_open: impl Fn(&NotePicture) -> bool,
    ) -> Vec<Place> {
        let width = view.visible_rect().width() - view.left_margin() - view.right_margin();
        // Not shown yet: it is called again once there is a width.
        if width <= 0 {
            return Vec::new();
        }
        let mut old = self.shown.take();
        let mut places = Vec::new();
        let mut shown = Vec::new();
        for picture in found {
            let kept = old.iter().position(|one| one.content == picture.content && one.width == width);
            let one = match kept {
                Some(at) => old.remove(at),
                None => {
                    let line = picture.first_line as i32;
                    let Some((widget, height)) = make(app, view, &picture.content, width, line) else { continue };
                    let slot = self.free.borrow_mut().pop().unwrap_or_else(|| {
                        let slot = ui::hbox(0);
                        view.add_overlay(&slot, 0, 0);
                        slot
                    });
                    slot.append(&widget);
                    slot.set_visible(true);
                    Shown { content: picture.content.clone(), width, slot, height }
                }
            };
            let is_below = is_open(picture) || matches!(picture.content, NotePictureContent::Problem { .. });
            let line = if is_below { picture.last_line } else { picture.first_line } as i32;
            places.push(Place { line, is_below, room: one.height + GAP });
            shown.push(one);
        }
        for one in old {
            ui::clear(&one.slot);
            one.slot.set_visible(false);
            self.free.borrow_mut().push(one.slot);
        }
        self.shown.replace(shown);
        places
    }

    /// Puts each picture where its room is, once the text view knows where its lines are.
    pub fn settle(&self, view: &gtk::TextView, places: &[Place]) {
        for (one, place) in self.shown.borrow().iter().zip(places) {
            let Some(line) = view.buffer().iter_at_line(place.line) else { continue };
            let (y, height) = view.line_yrange(&line);
            view.move_overlay(&one.slot, view.left_margin(), y + height - place.room + GAP / 2);
        }
        // Read-only text is as tall as its lines, but the text view goes on counting hidden ones.
        if !places.is_empty()
            && !view.is_editable()
            && let Some(scroller) = view.parent().and_downcast::<gtk::ScrolledWindow>()
        {
            let (y, height) = view.line_yrange(&view.buffer().end_iter());
            let most = scroller.max_content_height();
            if most < 0 || y + height < most {
                scroller.set_max_content_height(y + height);
            }
        }
    }
}

/// The widget of a picture and its height, or nothing for an image that isn't there.
fn make(
    app: &A,
    view: &gtk::TextView,
    content: &NotePictureContent,
    width: i32,
    line: i32,
) -> Option<(gtk::Widget, i32)> {
    let room = f64::from(width);
    let mut is_small = true;
    let (child, size, open): (gtk::Widget, (i32, i32), Box<dyn Fn()>) = match content {
        NotePictureContent::Problem { message } => {
            let label = ui::wrapped(message, "dim small", 30);
            label.set_size_request(width, -1);
            let height = label.measure(gtk::Orientation::Vertical, width).1;
            return Some((label.upcast(), height));
        }
        NotePictureContent::Drawing { drawing } => {
            let scale = (room / drawing.width).min(MAX_HEIGHT / drawing.height).min(1.0);
            is_small = scale < 1.0;
            let area = canvas(drawing, scale);
            let size = (area.content_width(), area.content_height());
            let (a, drawing) = (app.clone(), drawing.clone());
            (area.upcast(), size, Box::new(move || open_large(&a, &canvas(&drawing, 1.4))))
        }
        NotePictureContent::Image { name, alt } => {
            let path = app.store.note_image(name.clone())?;
            // Twice the size, for screens with small pixels.
            let most = (width * 2, MAX_HEIGHT as i32 * 2);
            let image = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(&path, most.0, most.1, true).ok()?;
            let (_, real_width, _) = gtk::gdk_pixbuf::Pixbuf::file_info(&path)?;
            let shrink = (f64::from(image.width()) / 2.0).min(f64::from(real_width)) / f64::from(image.width());
            let size = (f64::from(image.width()) * shrink, f64::from(image.height()) * shrink);
            let picture = gtk::Picture::for_paintable(&gdk::Texture::for_pixbuf(&image));
            picture.set_alternative_text(Some(alt));
            picture.set_size_request(size.0 as i32, size.1 as i32);
            let a = app.clone();
            let open = move || {
                let uri = gtk::gio::File::for_path(&path).uri();
                if let Err(error) = gtk::gio::AppInfo::launch_default_for_uri(&uri, gtk::gio::AppLaunchContext::NONE) {
                    a.error(&format!("Couldn't open the image: {error}"));
                }
            };
            (picture.upcast(), (size.0 as i32, size.1 as i32), Box::new(open))
        }
    };
    let over = gtk::Overlay::new();
    over.set_child(Some(&child));
    over.set_size_request(size.0.max(40), size.1);
    over.set_cursor_from_name(Some("default"));
    let button = ui::button(&ui::icon("expand"), "bare", "Open larger", open);
    button.add_css_class("ob-over");
    button.set_halign(gtk::Align::End);
    button.set_valign(gtk::Align::Start);
    // A drawing that is already at full size has nothing more to show.
    button.set_visible(is_small);
    over.add_overlay(&button);
    if view.is_editable() {
        over.set_tooltip_text(Some("Click to edit"));
        let weak = view.downgrade();
        ui::on_click(&child, move || {
            let Some(view) = weak.upgrade() else { return };
            view.grab_focus();
            if let Some(line) = view.buffer().iter_at_line(line) {
                view.buffer().place_cursor(&line);
            }
        });
    }
    Some((over.upcast(), size.1))
}

fn open_large(app: &A, area: &gtk::DrawingArea) {
    let (width, height) = (area.content_width(), area.content_height());
    let scroll = gtk::ScrolledWindow::builder().child(area).build();
    let window = gtk::Window::builder()
        .transient_for(&app.win)
        .modal(true)
        .title("Diagram")
        .default_width((width + 40).clamp(360, 1200))
        .default_height((height + 40).clamp(240, 820))
        .child(&scroll)
        .build();
    window.add_css_class("ob-dialog-ob");
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    for (side, set) in [
        (20, gtk::DrawingArea::set_margin_top as fn(&gtk::DrawingArea, i32)),
        (20, gtk::DrawingArea::set_margin_bottom),
        (20, gtk::DrawingArea::set_margin_start),
        (20, gtk::DrawingArea::set_margin_end),
    ] {
        set(area, side);
    }
    let keys = gtk::EventControllerKey::new();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape
            && let Some(window) = weak.upgrade()
        {
            window.close();
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    window.add_controller(keys);
    window.present();
}

fn canvas(drawing: &Drawing, scale: f64) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width((drawing.width * scale).ceil() as i32);
    area.set_content_height((drawing.height * scale).ceil() as i32);
    let words: Vec<&str> = drawing
        .shapes
        .iter()
        .filter_map(|shape| match shape {
            DrawnShape::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    area.set_accessible_role(gtk::AccessibleRole::Img);
    area.update_property(&[gtk::accessible::Property::Label(&words.join(", "))]);
    let drawing = drawing.clone();
    area.set_draw_func(move |area, cr, _, _| {
        cr.scale(scale, scale);
        // Apart from what is behind it, so words on a line can clear the line under them.
        cr.push_group();
        for shape in &drawing.shapes {
            draw(area, cr, shape);
        }
        if cr.pop_group_to_source().is_ok() {
            let _ = cr.paint();
        }
    });
    area
}

fn draw(area: &gtk::DrawingArea, cr: &cairo::Context, shape: &DrawnShape) {
    let ink = area.color();
    let set = |alpha: f64| cr.set_source_rgba(ink.red().into(), ink.green().into(), ink.blue().into(), alpha);
    match shape {
        DrawnShape::Box { x, y, width, height, radius, tone } => {
            let radius = radius.min(width / 2.0).min(height / 2.0);
            ui::rrect(cr, *x, *y, *width, *height, radius);
            fill(cr, *tone, &set);
        }
        DrawnShape::Polygon { points, tone } => {
            points.iter().for_each(|point| cr.line_to(point.x, point.y));
            cr.close_path();
            fill(cr, *tone, &set);
        }
        DrawnShape::Line { points, stroke, start, end, is_smooth } => {
            let (alpha, width) = match stroke {
                DrawnStroke::Faint => (0.25, 1.0),
                DrawnStroke::Thick => (0.75, 2.6),
                DrawnStroke::Plain | DrawnStroke::Dashed => (0.65, 1.3),
            };
            set(alpha);
            cr.set_line_width(width);
            cr.set_dash(if *stroke == DrawnStroke::Dashed { &[4.0, 4.0] } else { &[] }, 0.0);
            trace(cr, points, *is_smooth);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
            if let [first, second, ..] = points[..] {
                mark(cr, *start, second, first);
            }
            if let [.., before, last] = points[..] {
                mark(cr, *end, before, last);
            }
        }
        DrawnShape::Text { x, y, text, size, is_bold, is_dim, is_left } => {
            let layout = area.create_pango_layout(Some(text));
            let mut font = layout.context().font_description().unwrap_or_default();
            font.set_absolute_size(size * f64::from(pango::SCALE));
            font.set_weight(if *is_bold { pango::Weight::Semibold } else { pango::Weight::Normal });
            layout.set_font_description(Some(&font));
            let (width, height) = layout.pixel_size();
            let x = if *is_left { *x } else { x - f64::from(width) / 2.0 };
            let snapshot = gtk::Snapshot::new();
            snapshot.append_layout(&layout, &ink.with_alpha(ink.alpha() * if *is_dim { 0.7 } else { 1.0 }));
            let Some(node) = snapshot.to_node() else { return };
            let _ = cr.save();
            cr.translate(x, y - f64::from(height) / 2.0);
            node.draw(cr);
            let _ = cr.restore();
        }
    }
}

fn fill(cr: &cairo::Context, tone: DrawnTone, ink: &impl Fn(f64)) {
    let border = match tone {
        DrawnTone::Page => {
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.fill();
            cr.set_operator(cairo::Operator::Over);
            return;
        }
        DrawnTone::Node => {
            ink(0.09);
            0.5
        }
        DrawnTone::Group => {
            ink(0.04);
            0.2
        }
        DrawnTone::Head => {
            ink(0.09);
            0.0
        }
        DrawnTone::Note => {
            cr.set_source_rgba(1.0, 0.8, 0.0, 0.22);
            0.25
        }
    };
    let _ = cr.fill_preserve();
    ink(border);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

/// Straight from point to point, or in one curve that bends at them.
fn trace(cr: &cairo::Context, points: &[DrawnPoint], is_smooth: bool) {
    let Some(first) = points.first() else { return };
    cr.move_to(first.x, first.y);
    if !is_smooth || points.len() < 3 {
        points[1..].iter().for_each(|point| cr.line_to(point.x, point.y));
        return;
    }
    let mut from = *first;
    for at in 1..points.len() - 1 {
        let (bend, next) = (points[at], points[at + 1]);
        let to = if at == points.len() - 2 {
            next
        } else {
            DrawnPoint { x: (bend.x + next.x) / 2.0, y: (bend.y + next.y) / 2.0 }
        };
        let near = |end: DrawnPoint| (end.x + (bend.x - end.x) * 2.0 / 3.0, end.y + (bend.y - end.y) * 2.0 / 3.0);
        let ((ax, ay), (bx, by)) = (near(from), near(to));
        cr.curve_to(ax, ay, bx, by, to.x, to.y);
        from = to;
    }
}

fn mark(cr: &cairo::Context, mark: DrawnMark, from: DrawnPoint, at: DrawnPoint) {
    let length = (at.x - from.x).hypot(at.y - from.y);
    if mark == DrawnMark::None || length < 0.5 {
        return;
    }
    let (dx, dy) = ((at.x - from.x) / length, (at.y - from.y) / length);
    let step = |back: f64, side: f64| (at.x - dx * back - dy * side, at.y - dy * back + dx * side);
    let go = |(x, y): (f64, f64)| cr.line_to(x, y);
    cr.new_path();
    match mark {
        DrawnMark::Arrow => {
            [(0.0, 0.0), (8.0, 4.0), (8.0, -4.0)].into_iter().for_each(|(back, side)| go(step(back, side)));
            cr.close_path();
            let _ = cr.fill();
        }
        DrawnMark::Circle => {
            let (x, y) = step(4.0, 0.0);
            cr.arc(x, y, 3.5, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
        _ => {
            for side in [4.0, -4.0] {
                let ((ax, ay), (bx, by)) = (step(9.0, side), step(1.0, -side));
                cr.move_to(ax, ay);
                cr.line_to(bx, by);
            }
            let _ = cr.stroke();
        }
    }
}
