//! `flowchart` and `graph`: read into nodes, groups, and edges, then laid out in layers. A group is
//! laid out by itself and takes part in its parent as one box, so an edge into it runs to the node.

pub(crate) mod layers;
mod read;

use super::{
    Drawing, DrawnMark, DrawnPoint, DrawnShape, DrawnStroke, DrawnTone, LINE, SIZE, block_size, point, put_text,
    put_words, text_width,
};
use read::{Chart, Direction, Shape};

const EDGE: f64 = 10.0;
/// Inside a group, around what is in it.
const GROUP_PAD: f64 = 14.0;

#[derive(Clone, Copy, Default)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Rect {
    fn middle(&self) -> DrawnPoint {
        point(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Where everything of a chart is. Nodes come first, then groups, as in `Chart::parent`.
struct Laid {
    rects: Vec<Rect>,
    /// The bends of each edge, and the middle of its words.
    bends: Vec<(Vec<DrawnPoint>, Option<DrawnPoint>)>,
}

pub(super) fn draw(source: &[&str]) -> Result<Drawing, String> {
    let chart = read::read(source)?;
    let count = chart.nodes.len();
    let mut laid = Laid {
        rects: vec![Rect::default(); count + chart.groups.len()],
        bends: vec![(Vec::new(), None); chart.edges.len()],
    };
    // Room beside a node for the edges that come back to it.
    let mut loops = vec![0.0_f64; count];
    for edge in chart.edges.iter().filter(|edge| edge.from == edge.to && edge.from < count) {
        loops[edge.from] = loops[edge.from].max(30.0 + block_size(&edge.label).0);
    }
    for (at, node) in chart.nodes.iter().enumerate() {
        let (width, height) = node_size(node.shape, block_size(&node.label));
        laid.rects[at] = Rect { x: 0.0, y: 0.0, width: width + 2.0 * loops[at], height };
    }
    let (width, height) = place(&chart, None, &mut laid)?;
    for (rect, room) in laid.rects.iter_mut().zip(&loops) {
        rect.x += room;
        rect.width -= 2.0 * room;
    }
    shift(&chart, None, &mut laid, EDGE, EDGE);

    let mut shapes = Vec::new();
    // Outer groups first: a group is always read before those inside it.
    for (at, group) in chart.groups.iter().enumerate() {
        let Rect { x, y, width, height } = laid.rects[count + at];
        shapes.push(DrawnShape::Box { x, y, width, height, radius: 8.0, tone: DrawnTone::Group });
        shapes.push(DrawnShape::Text {
            x: x + width / 2.0,
            y: y + 6.0 + LINE / 2.0,
            text: group.title.clone(),
            size: SIZE,
            is_bold: true,
            is_dim: true,
            is_left: false,
        });
    }
    let mut words = Vec::new();
    for (at, edge) in chart.edges.iter().enumerate().filter(|(_, edge)| !edge.is_hidden) {
        let (from, to) = (laid.rects[edge.from], laid.rects[edge.to]);
        let shape = |at: usize| chart.nodes.get(at).map_or(Shape::Box, |node| node.shape);
        let points = if edge.from == edge.to {
            if edge.from >= count {
                continue;
            }
            let (right, y) = (from.x + from.width, from.middle().y);
            let (wide, _) = block_size(&edge.label);
            put_words(&mut words, &edge.label, right + 26.0 + wide / 2.0, y);
            vec![
                point(right, y - 7.0),
                point(right + 20.0, y - 7.0),
                point(right + 20.0, y + 7.0),
                point(right, y + 7.0),
            ]
        } else if chart.holds(edge.from, edge.to) || chart.holds(edge.to, edge.from) {
            // From a group to something inside it: there is no way to draw that.
            continue;
        } else {
            let (bends, middle) = &laid.bends[at];
            let next = bends.first().copied().unwrap_or(to.middle());
            let last = bends.last().copied().unwrap_or(from.middle());
            let mut points = vec![border(from, shape(edge.from), next)];
            points.extend(bends);
            points.push(border(to, shape(edge.to), last));
            if let Some(middle) = middle {
                put_words(&mut words, &edge.label, middle.x, middle.y);
            }
            points
        };
        shapes.push(DrawnShape::Line {
            points,
            stroke: edge.stroke,
            start: edge.start,
            end: edge.end,
            is_smooth: edge.from != edge.to,
        });
    }
    for (at, node) in chart.nodes.iter().enumerate() {
        put_node(&mut shapes, node.shape, laid.rects[at]);
        put_text(&mut shapes, &node.label, laid.rects[at].middle().x, laid.rects[at].middle().y, false);
    }
    shapes.append(&mut words);
    Ok(Drawing { width: width + 2.0 * EDGE, height: height + 2.0 * EDGE, shapes })
}

fn node_size(shape: Shape, (width, height): (f64, f64)) -> (f64, f64) {
    match shape {
        Shape::Box | Shape::Round => ((width + 28.0).max(50.0), height + 20.0),
        Shape::Pill | Shape::Hexagon | Shape::Slanted => ((width + 44.0).max(60.0), height + 18.0),
        Shape::Store => ((width + 32.0).max(60.0), height + 32.0),
        // The words sit where a diamond is wide enough for them.
        Shape::Diamond => (width + height + 44.0, (width + height + 44.0) * 0.55 + 10.0),
        Shape::Circle => {
            let side = (width * width + height * height).sqrt() + 14.0;
            (side, side)
        }
    }
}

fn put_node(shapes: &mut Vec<DrawnShape>, shape: Shape, rect: Rect) {
    let Rect { x, y, width, height } = rect;
    let tone = DrawnTone::Node;
    let boxed = |radius: f64| DrawnShape::Box { x, y, width, height, radius, tone };
    let (right, bottom, middle) = (x + width, y + height, rect.middle());
    match shape {
        Shape::Box => shapes.push(boxed(4.0)),
        Shape::Round => shapes.push(boxed(10.0)),
        Shape::Pill | Shape::Circle => shapes.push(boxed(height / 2.0)),
        Shape::Store => {
            shapes.push(boxed(10.0));
            let lid = [(x, y + 7.0), (x + width * 0.25, y + 12.0), (x + width * 0.75, y + 12.0), (right, y + 7.0)];
            shapes.push(DrawnShape::Line {
                points: lid.map(|(x, y)| point(x, y)).to_vec(),
                stroke: DrawnStroke::Plain,
                start: DrawnMark::None,
                end: DrawnMark::None,
                is_smooth: true,
            });
        }
        Shape::Diamond => shapes.push(DrawnShape::Polygon {
            points: vec![point(middle.x, y), point(right, middle.y), point(middle.x, bottom), point(x, middle.y)],
            tone,
        }),
        Shape::Hexagon => shapes.push(DrawnShape::Polygon {
            points: vec![
                point(x + 14.0, y),
                point(right - 14.0, y),
                point(right, middle.y),
                point(right - 14.0, bottom),
                point(x + 14.0, bottom),
                point(x, middle.y),
            ],
            tone,
        }),
        Shape::Slanted => shapes.push(DrawnShape::Polygon {
            points: vec![point(x + 12.0, y), point(right, y), point(right - 12.0, bottom), point(x, bottom)],
            tone,
        }),
    }
}

/// Where a line from the middle of a shape towards `to` leaves it.
fn border(rect: Rect, shape: Shape, to: DrawnPoint) -> DrawnPoint {
    let middle = rect.middle();
    let (dx, dy) = (to.x - middle.x, to.y - middle.y);
    let (across, down) = (dx.abs() / (rect.width / 2.0), dy.abs() / (rect.height / 2.0));
    let reach = match shape {
        Shape::Diamond => across + down,
        Shape::Circle => across.hypot(down),
        _ => across.max(down),
    };
    if reach < 1.0 { middle } else { point(middle.x + dx / reach, middle.y + dy / reach) }
}

/// Lays out what is directly in `group` (or in none), its groups first, from 0, 0. Returns its size.
fn place(chart: &Chart, group: Option<usize>, laid: &mut Laid) -> Result<(f64, f64), String> {
    let count = chart.nodes.len();
    let items: Vec<usize> = (0..chart.parent.len()).filter(|at| chart.parent[*at] == group).collect();
    for item in items.iter().copied().filter(|item| *item >= count) {
        let (width, height) = place(chart, Some(item), laid)?;
        let title = text_width(&chart.groups[item - count].title, SIZE) * 1.08;
        let inside = width.max(title).max(30.0);
        shift(chart, Some(item), laid, GROUP_PAD + (inside - width) / 2.0, GROUP_PAD + LINE);
        let height = height.max(10.0) + 2.0 * GROUP_PAD + LINE;
        laid.rects[item] = Rect { x: 0.0, y: 0.0, width: inside + 2.0 * GROUP_PAD, height };
    }
    let is_across = matches!(chart.direction, Direction::Right | Direction::Left);
    let turn = |(width, height): (f64, f64)| if is_across { (width, height) } else { (height, width) };
    let sizes: Vec<(f64, f64)> = items.iter().map(|at| turn((laid.rects[*at].width, laid.rects[*at].height))).collect();

    // The edges between two things here, or between what is inside them.
    let (mut edges, mut drawn) = (Vec::new(), Vec::new());
    for (at, edge) in chart.edges.iter().enumerate() {
        let find = |end| chart.child_of(group, end).and_then(|child| items.iter().position(|item| *item == child));
        if let (Some(from), Some(to)) = (find(edge.from), find(edge.to))
            && from != to
        {
            edges.push(layers::Edge { from, to, words: turn(block_size(&edge.label)) });
            drawn.push(at);
        }
    }
    let found = layers::layers(&sizes, &edges)?;
    let (long, wide) = found.size;
    let set = |(main, cross): (f64, f64)| match chart.direction {
        Direction::Down => point(cross, main),
        Direction::Up => point(cross, long - main),
        Direction::Right => point(main, cross),
        Direction::Left => point(long - main, cross),
    };
    for (item, middle) in items.iter().zip(&found.middles) {
        let (middle, old) = (set(*middle), laid.rects[*item]);
        let (x, y) = (middle.x - old.width / 2.0, middle.y - old.height / 2.0);
        laid.rects[*item] = Rect { x, y, ..old };
        if *item >= count {
            shift(chart, Some(*item), laid, x, y);
        }
    }
    for (edge, (bends, words)) in drawn.into_iter().zip(found.bends) {
        laid.bends[edge] = (bends.into_iter().map(set).collect(), words.map(set));
    }
    Ok(if is_across { (long, wide) } else { (wide, long) })
}

/// Moves everything inside `group`, not the group itself.
fn shift(chart: &Chart, group: Option<usize>, laid: &mut Laid, x: f64, y: f64) {
    for at in 0..laid.rects.len() {
        if chart.parent[at] == group {
            laid.rects[at].x += x;
            laid.rects[at].y += y;
            if at >= chart.nodes.len() {
                shift(chart, Some(at), laid, x, y);
            }
        }
    }
    for (at, edge) in chart.edges.iter().enumerate() {
        // Each edge was laid out in the innermost group that holds both ends.
        if chart.common(edge.from, edge.to) == group {
            let (bends, words) = &mut laid.bends[at];
            for point in bends.iter_mut().chain(words) {
                point.x += x;
                point.y += y;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_fits, texts};
    use super::*;

    fn boxes(drawing: &Drawing) -> Vec<Rect> {
        let node = |shape: &DrawnShape| match shape {
            DrawnShape::Box { x, y, width, height, tone: DrawnTone::Node, .. } => {
                Some(Rect { x: *x, y: *y, width: *width, height: *height })
            }
            _ => None,
        };
        drawing.shapes.iter().filter_map(node).collect()
    }

    #[test]
    fn nodes_never_overlap_and_follow_the_direction() {
        for (direction, is_after) in [
            ("TD", (|a: Rect, b: Rect| b.y > a.y + a.height) as fn(Rect, Rect) -> bool),
            ("BT", |a, b| b.y + b.height < a.y),
            ("LR", |a, b| b.x > a.x + a.width),
            ("RL", |a, b| b.x + b.width < a.x),
        ] {
            let source =
                format!("flowchart {direction}\nA[Start here] -->|yes| B & C & D\nB --> E\nC --> E\nD --> A\nE -.-> A");
            let drawing = draw(&source.split('\n').collect::<Vec<_>>()).unwrap();
            assert_fits(&drawing);
            let all = boxes(&drawing);
            assert_eq!(all.len(), 5);
            for (at, a) in all.iter().enumerate() {
                for b in &all[at + 1..] {
                    let apart =
                        a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
                    assert!(apart, "{direction}: two nodes overlap");
                }
            }
            assert!(is_after(all[0], all[1]) && is_after(all[1], all[4]), "{direction}");
        }
    }

    #[test]
    fn groups_hold_their_nodes_and_edges_reach_into_them() {
        let source = "flowchart LR\nsubgraph You[Your computer]\nApp --> Core\nsubgraph In\nStore[(File)]\nend\nCore --> Store\nend\nCore <-->|shared| Route\nYou ==> Mate";
        let drawing = draw(&source.split('\n').collect::<Vec<_>>()).unwrap();
        assert_fits(&drawing);
        let groups: Vec<Rect> = drawing
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                DrawnShape::Box { x, y, width, height, tone: DrawnTone::Group, .. } => {
                    Some(Rect { x: *x, y: *y, width: *width, height: *height })
                }
                _ => None,
            })
            .collect();
        let holds = |a: Rect, b: Rect| {
            b.x >= a.x && b.y >= a.y && b.x + b.width <= a.x + a.width && b.y + b.height <= a.y + a.height
        };
        let nodes = boxes(&drawing);
        assert!(holds(groups[0], groups[1]) && holds(groups[1], nodes[2]) && holds(groups[0], nodes[0]));
        assert!(!holds(groups[0], nodes[3]) && !holds(groups[0], nodes[4]));
        assert!(texts(&drawing).contains(&"Your computer"));
        let lines =
            drawing.shapes.iter().filter(|shape| matches!(shape, DrawnShape::Line { end: DrawnMark::Arrow, .. }));
        assert_eq!(lines.count(), 4);
    }
}
