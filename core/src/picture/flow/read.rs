//! Reading a flowchart. Colors and clicks (`style`, `classDef`, `click`) are left out.

use super::super::{DrawnMark, DrawnStroke, label_lines};

const MAX_NODES: usize = 120;
const MAX_EDGES: usize = 240;
const MAX_GROUPS: usize = 30;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Direction {
    Down,
    Up,
    Right,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Shape {
    Box,
    Round,
    Pill,
    Circle,
    Store,
    Diamond,
    Hexagon,
    Slanted,
}

pub(super) struct Node {
    id: String,
    pub label: Vec<String>,
    pub shape: Shape,
}

pub(super) struct Group {
    id: String,
    pub title: String,
}

pub(super) struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: Vec<String>,
    pub stroke: DrawnStroke,
    pub start: DrawnMark,
    pub end: DrawnMark,
    pub is_hidden: bool,
}

pub(super) struct Chart {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub groups: Vec<Group>,
    pub edges: Vec<Edge>,
    /// The group each node, and after them each group, is in: a group counts on from the nodes.
    pub parent: Vec<Option<usize>>,
}

impl Chart {
    /// Which direct child of `group` is or holds `at`.
    pub fn child_of(&self, group: Option<usize>, mut at: usize) -> Option<usize> {
        while self.parent[at] != group {
            at = self.parent[at]?;
        }
        Some(at)
    }

    pub fn holds(&self, group: usize, at: usize) -> bool {
        group != at && self.child_of(Some(group), at).is_some()
    }

    /// The innermost group both are in.
    pub fn common(&self, a: usize, b: usize) -> Option<usize> {
        let mut group = self.parent[a];
        while let Some(at) = group {
            if self.holds(at, b) {
                break;
            }
            group = self.parent[at];
        }
        group
    }
}

const SHAPES: &[(&str, &[&str], Shape)] = &[
    ("(((", &[")))"], Shape::Circle),
    ("((", &["))"], Shape::Circle),
    ("([", &["])"], Shape::Pill),
    ("[[", &["]]"], Shape::Box),
    ("[(", &[")]"], Shape::Store),
    ("[/", &["/]", "\\]"], Shape::Slanted),
    ("[\\", &["\\]", "/]"], Shape::Slanted),
    ("{{", &["}}"], Shape::Hexagon),
    ("{", &["}"], Shape::Diamond),
    ("[", &["]"], Shape::Box),
    ("(", &[")"], Shape::Round),
    (">", &["]"], Shape::Box),
];

/// The rest of one statement.
struct Text<'a> {
    whole: &'a str,
    rest: &'a str,
}

type Read<T> = Result<T, String>;

impl<'a> Text<'a> {
    fn cannot<T>(&self) -> Read<T> {
        Err(format!("Can’t read this line: {}", self.whole))
    }

    fn skip(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, start: &str) -> bool {
        let rest = self.rest.strip_prefix(start);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn take_all(&mut self, letter: char) -> usize {
        let rest = self.rest.trim_start_matches(letter);
        let count = (self.rest.len() - rest.len()) / letter.len_utf8();
        self.rest = rest;
        count
    }

    /// Up to the first of `ends`, which is taken too.
    fn until(&mut self, ends: &[&str]) -> Read<&'a str> {
        let found = ends.iter().filter_map(|end| Some((self.rest.find(end)?, end.len()))).min();
        let Some((at, length)) = found else { return self.cannot() };
        let text = &self.rest[..at];
        self.rest = &self.rest[at + length..];
        Ok(text)
    }

    /// Letters, digits, and `_`; `-` and `.` only inside a name, since they start edges too.
    fn id(&mut self) -> &'a str {
        let mut end = 0;
        for (at, letter) in self.rest.char_indices() {
            let next = self.rest[at + letter.len_utf8()..].chars().next();
            let joins = matches!(letter, '-' | '.') && at > 0 && next.is_some_and(char::is_alphanumeric);
            if !(letter.is_alphanumeric() || letter == '_' || joins) {
                break;
            }
            end = at + letter.len_utf8();
        }
        let id = &self.rest[..end];
        self.rest = &self.rest[end..];
        id
    }

    /// `[label]` and its shape, when one follows.
    fn shape(&mut self) -> Read<Option<(Shape, Vec<String>)>> {
        for (open, closes, shape) in SHAPES {
            if self.take(open) {
                self.skip();
                let label = if self.take("\"") {
                    let label = self.until(&["\""])?;
                    self.until(closes)?;
                    label
                } else {
                    self.until(closes)?
                };
                return Ok(Some((*shape, label_lines(label))));
            }
        }
        Ok(None)
    }

    /// The arrow, cross, or circle at the end of an edge.
    fn mark(&mut self) -> DrawnMark {
        for (letter, mark) in [(">", DrawnMark::Arrow), ("x", DrawnMark::Cross), ("o", DrawnMark::Circle)] {
            // `--o` is a circle, `--other` the start of a name.
            let is_mark = |rest: &str| letter == ">" || rest.starts_with([' ', '|']) || rest.is_empty();
            if self.rest.strip_prefix(letter).is_some_and(is_mark) {
                self.take(letter);
                return mark;
            }
        }
        DrawnMark::None
    }

    fn edge(&mut self) -> Read<Edge> {
        let line = |rest: &str| rest.starts_with(['-', '=']);
        let mut start = DrawnMark::None;
        for (letter, mark) in [("<", DrawnMark::Arrow), ("x", DrawnMark::Cross), ("o", DrawnMark::Circle)] {
            if self.rest.strip_prefix(letter).is_some_and(line) {
                self.take(letter);
                start = mark;
                break;
            }
        }
        let mut edge = Edge {
            from: 0,
            to: 0,
            label: Vec::new(),
            stroke: DrawnStroke::Plain,
            start,
            end: DrawnMark::None,
            is_hidden: false,
        };
        let mut label = "";
        if self.take("~~~") {
            edge.is_hidden = true;
        } else if self.take("-.") {
            edge.stroke = DrawnStroke::Dashed;
            self.take_all('.');
            if !self.take("-") {
                label = self.until(&[".-"])?;
            }
            edge.end = self.mark();
        } else {
            let letter = if self.rest.starts_with('=') { '=' } else { '-' };
            if letter == '=' {
                edge.stroke = DrawnStroke::Thick;
            }
            let count = self.take_all(letter);
            if count < 2 {
                return self.cannot();
            }
            edge.end = self.mark();
            if count == 2 && edge.end == DrawnMark::None {
                // `-- words -->`
                label = self.until(&[if letter == '=' { "==" } else { "--" }])?;
                self.take_all(letter);
                edge.end = self.mark();
            }
        }
        self.skip();
        if self.take("|") {
            label = self.until(&["|"])?;
        }
        if !label.trim().is_empty() {
            edge.label = label_lines(label);
        }
        Ok(edge)
    }
}

/// The end of an edge: a node, or a group named by its id.
#[derive(Clone, Copy)]
enum End {
    Node(usize),
    Group(usize),
}

#[derive(Default)]
struct Reader {
    nodes: Vec<Node>,
    node_groups: Vec<Option<usize>>,
    groups: Vec<Group>,
    group_groups: Vec<Option<usize>>,
    edges: Vec<(End, End, Edge)>,
    open: Vec<usize>,
}

impl Reader {
    fn node(&mut self, text: &mut Text) -> Read<End> {
        text.skip();
        let id = text.id();
        if id.is_empty() {
            return text.cannot();
        }
        let shape = text.shape()?;
        if text.take(":::") {
            text.id();
        }
        if shape.is_none()
            && let Some(group) = self.groups.iter().position(|group| group.id == id)
        {
            return Ok(End::Group(group));
        }
        let at = self.nodes.iter().position(|node| node.id == id).unwrap_or_else(|| {
            self.nodes.push(Node { id: id.into(), label: label_lines(id), shape: Shape::Box });
            self.node_groups.push(None);
            self.nodes.len() - 1
        });
        if let Some((shape, label)) = shape {
            (self.nodes[at].shape, self.nodes[at].label) = (shape, label);
        }
        if self.node_groups[at].is_none() {
            self.node_groups[at] = self.open.last().copied();
        }
        Ok(End::Node(at))
    }

    /// `A & B`
    fn nodes(&mut self, text: &mut Text) -> Read<Vec<End>> {
        let mut all = vec![self.node(text)?];
        loop {
            text.skip();
            if !text.take("&") {
                return Ok(all);
            }
            all.push(self.node(text)?);
        }
    }

    fn statement(&mut self, line: &str) -> Read<()> {
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word {
            "subgraph" => {
                let mut text = Text { whole: line, rest: rest.trim() };
                let whole = text.rest;
                let id = text.id();
                text.skip();
                let title = match text.shape()? {
                    Some((_, label)) if !id.is_empty() => label.join(" "),
                    _ => label_lines(whole).join(" "),
                };
                // Without a title of its own, all the words are both.
                let id = if text.rest.is_empty() && !id.is_empty() { id } else { whole };
                self.groups.push(Group { id: id.into(), title });
                self.group_groups.push(self.open.last().copied());
                self.open.push(self.groups.len() - 1);
                return Ok(());
            }
            "end" => {
                self.open.pop();
                return Ok(());
            }
            "direction" | "style" | "classDef" | "class" | "click" | "linkStyle" | "accTitle:" | "accDescr:" => {
                return Ok(());
            }
            _ => {}
        }
        let mut text = Text { whole: line, rest: line };
        let mut from = self.nodes(&mut text)?;
        text.skip();
        while !text.rest.is_empty() {
            let edge = text.edge()?;
            let to = self.nodes(&mut text)?;
            text.skip();
            for a in &from {
                for b in &to {
                    let Edge { label, stroke, start, end, is_hidden, .. } = &edge;
                    let (label, stroke, start, end) = (label.clone(), *stroke, *start, *end);
                    self.edges.push((
                        *a,
                        *b,
                        Edge { from: 0, to: 0, label, stroke, start, end, is_hidden: *is_hidden },
                    ));
                }
            }
            from = to;
        }
        Ok(())
    }
}

/// The statements of a line: `;` ends one, except in a label.
fn statements(line: &str) -> Vec<&str> {
    let (mut found, mut start, mut depth, mut is_quoted) = (Vec::new(), 0, 0_i32, false);
    for (at, letter) in line.char_indices() {
        match letter {
            '"' => is_quoted = !is_quoted,
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            ';' if depth <= 0 && !is_quoted => {
                found.push(&line[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    found.push(&line[start..]);
    found.into_iter().map(str::trim).filter(|text| !text.is_empty()).collect()
}

pub(super) fn read(source: &[&str]) -> Read<Chart> {
    let mut reader = Reader::default();
    let mut direction = None;
    for line in source.iter().map(|line| line.trim()).filter(|line| !line.starts_with("%%")) {
        for statement in statements(line) {
            if direction.is_none() {
                direction = Some(match statement.split_whitespace().nth(1) {
                    Some("LR") => Direction::Right,
                    Some("RL") => Direction::Left,
                    Some("BT") => Direction::Up,
                    _ => Direction::Down,
                });
                continue;
            }
            reader.statement(statement)?;
            if reader.nodes.len() > MAX_NODES || reader.edges.len() > MAX_EDGES || reader.groups.len() > MAX_GROUPS {
                return Err("This diagram is too large to draw.".into());
            }
        }
    }
    let Reader { nodes, node_groups, groups, group_groups, edges, .. } = reader;
    if nodes.is_empty() && groups.is_empty() {
        return Err("This diagram is empty.".into());
    }
    let count = nodes.len();
    let parent = node_groups.into_iter().chain(group_groups).map(|group| group.map(|at| count + at)).collect();
    // A node may have been named before the group of that id was.
    let place = |end: End| match end {
        End::Node(at) => at,
        End::Group(at) => count + at,
    };
    let edges = edges.into_iter().map(|(from, to, edge)| Edge { from: place(from), to: place(to), ..edge }).collect();
    Ok(Chart { direction: direction.unwrap_or(Direction::Down), nodes, groups, edges, parent })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(source: &str) -> Chart {
        read(&source.split('\n').collect::<Vec<_>>()).unwrap_or_else(|problem| panic!("{problem}"))
    }

    #[test]
    fn shapes_and_labels_are_read() {
        let chart = chart(
            "graph TD;\nA[Box];B(Round); C([Pill]) --> D((Circle))\nE[(Store)]-->F{Ask; now?}-->G{{Six}}\nH[/In/]:::big\nI[\"a [b] (c)\"]\nmy-node.v2",
        );
        let told: Vec<_> = chart.nodes.iter().map(|node| (node.label.join("/"), node.shape)).collect();
        let wanted = [
            ("Box", Shape::Box),
            ("Round", Shape::Round),
            ("Pill", Shape::Pill),
            ("Circle", Shape::Circle),
            ("Store", Shape::Store),
            ("Ask; now?", Shape::Diamond),
            ("Six", Shape::Hexagon),
            ("In", Shape::Slanted),
            ("a [b] (c)", Shape::Box),
            ("my-node.v2", Shape::Box),
        ];
        assert_eq!(told, wanted.map(|(label, shape)| (label.to_string(), shape)));
    }

    #[test]
    fn edges_are_read_with_their_words_and_marks() {
        use DrawnMark::{Arrow, Circle, Cross, None as Bare};
        use DrawnStroke::{Dashed, Plain, Thick};
        for (line, stroke, start, end, label) in [
            ("A-->B", Plain, Bare, Arrow, ""),
            ("A --- B", Plain, Bare, Bare, ""),
            ("A---|x y|B", Plain, Bare, Bare, "x y"),
            ("A -- x y --> B", Plain, Bare, Arrow, "x y"),
            ("A--say y---B", Plain, Bare, Bare, "say y"),
            ("A-.->B", Dashed, Bare, Arrow, ""),
            ("A -. x .-> B", Dashed, Bare, Arrow, "x"),
            ("A ==>|x| B", Thick, Bare, Arrow, "x"),
            ("A == x ==> B", Thick, Bare, Arrow, "x"),
            ("A <--> B", Plain, Arrow, Arrow, ""),
            ("A --x B", Plain, Bare, Cross, ""),
            ("A o--o B", Plain, Circle, Circle, ""),
            ("A ----> B", Plain, Bare, Arrow, ""),
        ] {
            let chart = chart(&format!("flowchart LR\n{line}"));
            let edge = &chart.edges[0];
            assert_eq!(
                (edge.stroke, edge.start, edge.end, edge.label.join("/")),
                (stroke, start, end, label.into()),
                "{line}"
            );
            assert_eq!(chart.nodes.len(), 2, "{line}");
        }
        assert_eq!(chart("flowchart\nA & B --> C & D --> E").edges.len(), 6);
    }

    #[test]
    fn what_cannot_be_read_is_named() {
        for line in ["A -", "A --> ", "A[open", "-->", "A@{shape: x}"] {
            let problem = read(&["flowchart", line]).err().unwrap_or_else(|| panic!("{line} was read"));
            assert!(problem.contains(line.trim()), "{problem}");
        }
    }
}
