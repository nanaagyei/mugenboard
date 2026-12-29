//! A viewport of boxes and directed or undirected lines. All coordinates sent
//! to a renderer are in screen points. Pointer input uses the same space.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Default, Serialize, uniffi::Record)]
pub struct CanvasBox {
    pub id: String,
    pub caption: String,
    pub title: String,
    pub x: f64,
    pub y: f64,
    pub selected: bool,
    pub highlighted: bool,
    pub dim: bool,
}
#[derive(Clone, Default, Serialize, uniffi::Record)]
pub struct CanvasLine {
    pub x: f64,
    pub y: f64,
    pub end_x: f64,
    pub end_y: f64,
    pub highlighted: bool,
    pub directed: bool,
}
#[derive(Clone, Default, Serialize, uniffi::Record)]
pub struct CanvasFrame {
    pub boxes: Vec<CanvasBox>,
    pub lines: Vec<CanvasLine>,
    pub zoom: f64,
    pub selected_id: String,
    pub message: String,
    pub text: String,
    pub removals: Vec<String>,
}
pub(crate) struct Edge {
    pub from: usize,
    pub to: usize,
    pub directed: bool,
    pub highlighted: bool,
    pub id: String,
}
#[derive(Default)]
pub(crate) struct Canvas {
    pub key: String,
    pub nodes: Vec<CanvasBox>,
    pub edges: Vec<Edge>,
    pub selected: usize,
    pub source: Option<usize>,
    pub zoom: f64,
    pub left: f64,
    pub top: f64,
    pub(crate) drag: Option<Drag>,
}
#[derive(Clone, Copy)]
pub(crate) enum Drag {
    Pan(f64, f64),
    Move(f64, f64),
    Link(f64, f64),
}
pub(crate) enum Action {
    Place(usize, Position),
    Connect(usize, usize),
    None,
}
pub(crate) const W: f64 = 196.;
pub(crate) const H: f64 = 68.;

impl Canvas {
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        self.nodes.iter().rposition(|n| (n.x..=n.x + W).contains(&x) && (n.y..=n.y + H).contains(&y))
    }
    pub fn navigate(&mut self, op: &str, x: f64, y: f64, width: f64, height: f64) -> Action {
        if self.nodes.is_empty() {
            return Action::None;
        }
        let (u, v) = (x / self.zoom + self.left, y / self.zoom + self.top);
        match op {
            "press" => {
                self.drag = Some(if let Some(i) = self.hit(u, v) {
                    self.selected = i;
                    let n = &self.nodes[i];
                    if u >= n.x + W - 26. { Drag::Link(u, v) } else { Drag::Move(u - n.x, v - n.y) }
                } else {
                    Drag::Pan(u, v)
                });
            }
            "drag" | "release" => {
                match self.drag {
                    Some(Drag::Pan(a, b)) => {
                        self.left += a - u;
                        self.top += b - v;
                    }
                    Some(Drag::Move(a, b)) => {
                        let n = &mut self.nodes[self.selected];
                        let (nx, ny) = ((u - a).round(), (v - b).round());
                        if op == "release" {
                            self.drag = None;
                            if nx != n.x || ny != n.y || n.selected {
                                n.selected = false;
                                return Action::Place(self.selected, Position { x: nx as i32, y: ny as i32 });
                            }
                        } else if nx != n.x || ny != n.y {
                            n.x = nx;
                            n.y = ny;
                            n.selected = true;
                        }
                    }
                    Some(Drag::Link(..)) => {
                        if op == "release" {
                            self.drag = None;
                            if let Some(i) = self.hit(u, v).filter(|i| *i != self.selected) {
                                return Action::Connect(self.selected, i);
                            }
                        } else {
                            self.drag = Some(Drag::Link(u, v));
                        }
                    }
                    None => {}
                }
                if op == "release" {
                    self.drag = None;
                }
            }
            "link" => self.source = Some(self.selected),
            "cancel" => self.source = None,
            "connect" => {
                if let Some(from) = self.source.take() {
                    return Action::Connect(from, self.selected);
                }
            }
            "next" | "previous" | "in" | "out" => {
                let count = self.nodes.len();
                match op {
                    "next" => self.selected = (self.selected + 1) % count,
                    "previous" => self.selected = (self.selected + count - 1) % count,
                    "in" => self.zoom = (self.zoom * 1.25).min(3.),
                    _ => self.zoom = (self.zoom / 1.25).max(0.25),
                }
                let n = &self.nodes[self.selected];
                self.left = n.x + W / 2. - width / (2. * self.zoom);
                self.top = n.y + H / 2. - height / (2. * self.zoom);
            }
            op if op.starts_with("move-") => {
                let n = &self.nodes[self.selected];
                let (dx, dy) = match op {
                    "move-left" => (-20, 0),
                    "move-right" => (20, 0),
                    "move-up" => (0, -20),
                    _ => (0, 20),
                };
                return Action::Place(self.selected, Position { x: n.x as i32 + dx, y: n.y as i32 + dy });
            }
            _ => {}
        }
        Action::None
    }

    pub fn frame(&self, width: f64, height: f64) -> CanvasFrame {
        let z = self.zoom;
        let mut out = CanvasFrame { zoom: z, ..Default::default() };
        let Some(current) = self.nodes.get(self.selected) else {
            out.message = "No cards".into();
            return out;
        };
        out.selected_id = current.id.clone();
        out.message = match self.source {
            Some(i) => format!("{} → {} · Connect to finish", self.nodes[i].caption, current.caption),
            None => format!("{} · {}%", current.caption, (z * 100.).round()),
        };
        let mut line = |a: &CanvasBox, x: f64, y: f64, directed, highlighted| {
            let (x1, y1) = ((a.x + W - self.left) * z, (a.y + H / 2. - self.top) * z);
            let (x2, y2) = ((x - self.left) * z, (y - self.top) * z);
            if x1.max(x2) >= 0. && y1.max(y2) >= 0. && x1.min(x2) <= width && y1.min(y2) <= height {
                out.lines.push(CanvasLine { x: x1, y: y1, end_x: x2, end_y: y2, highlighted, directed });
            }
        };
        for e in &self.edges {
            let (a, b) = (&self.nodes[e.from], &self.nodes[e.to]);
            line(a, b.x, b.y + H / 2., e.directed, e.highlighted);
            if e.from == self.selected || e.to == self.selected {
                out.removals.push(format!("{} {} {}", a.caption, if e.directed { "→" } else { "—" }, b.caption));
            }
        }
        if let Some(Drag::Link(x, y)) = self.drag {
            line(current, x, y, true, true);
        }
        for (i, n) in self.nodes.iter().enumerate() {
            let (x, y) = ((n.x - self.left) * z, (n.y - self.top) * z);
            if x + W * z >= 0. && y + H * z >= 0. && x <= width && y <= height {
                out.boxes.push(CanvasBox { x, y, selected: i == self.selected, ..n.clone() });
            }
        }
        out
    }
}
