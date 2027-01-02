//! Pictures inside notes: Mermaid flowcharts and sequence diagrams, tables, and images, attached or on
//! the web.
//!
//! `note_pictures` finds them by line and lays each drawing out as plain boxes, lines, and text, so
//! an app only draws. Nothing is loaded and nothing runs: what can't be drawn says why, and the app
//! goes on showing its text.

pub(crate) mod flow;
mod image;
mod sequence;
mod snippet;
mod table;

pub use snippet::{NoteInsert, NoteSnippet, note_insert};

/// One picture and the lines of the notes it stands for, counted from 0, the last one included. A line
/// with several images has as many of them.
#[derive(Debug, Clone, PartialEq, serde::Serialize, uniffi::Record)]
pub struct NotePicture {
    pub first_line: u32,
    pub last_line: u32,
    /// The line says something else too: the picture goes below it, never in its place.
    pub keeps_text: bool,
    pub content: NotePictureContent,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, uniffi::Enum)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotePictureContent {
    Drawing {
        drawing: Drawing,
    },
    /// A file in the `attachments` folder beside the store. `name` is never a path.
    Image {
        name: String,
        alt: String,
    },
    /// An image to ask `WebImages` for. `width` is how wide its author wants it, when they said so.
    WebImage {
        url: String,
        alt: String,
        width: Option<u32>,
    },
    /// A diagram that can't be drawn, and why.
    Problem {
        message: String,
    },
}

/// Shapes in points, from the top left, in the order to draw them.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, uniffi::Record)]
pub struct Drawing {
    pub width: f64,
    pub height: f64,
    pub shapes: Vec<DrawnShape>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, uniffi::Record)]
pub struct DrawnPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, uniffi::Enum)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DrawnShape {
    Box {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        tone: DrawnTone,
    },
    Polygon {
        points: Vec<DrawnPoint>,
        tone: DrawnTone,
    },
    Line {
        points: Vec<DrawnPoint>,
        stroke: DrawnStroke,
        start: DrawnMark,
        end: DrawnMark,
        is_smooth: bool,
    },
    /// One line of text. `x` is its middle, or its left end when `is_left`; `y` is its middle.
    Text {
        x: f64,
        y: f64,
        text: String,
        size: f64,
        is_bold: bool,
        is_dim: bool,
        is_left: bool,
    },
}

/// What a filled shape is, for the app to color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DrawnTone {
    Node,
    Group,
    Note,
    /// Behind words on a line, in the color of the page.
    Page,
    /// The first row of a table.
    Head,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DrawnStroke {
    Plain,
    Dashed,
    Thick,
    /// The lines of a table, or under a person in a sequence.
    Faint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum DrawnMark {
    None,
    Arrow,
    Cross,
    Circle,
}

/// Longer ones aren't drawn: notes can come from other people, and drawing runs as they are typed.
const MAX_SOURCE: usize = 20_000;
const MAX_PICTURES: usize = 40;

/// The pictures in Markdown notes, from the top.
#[uniffi::export]
pub fn note_pictures(notes: String) -> Vec<NotePicture> {
    let lines: Vec<&str> = notes.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    let mut pictures = Vec::new();
    let mut at = 0;
    while at < lines.len() && pictures.len() < MAX_PICTURES {
        let line = lines[at].trim();
        let (last, content) = if let Some(info) = opens_fence(line) {
            let end = (at + 1..lines.len()).find(|end| lines[*end].trim().starts_with("```"));
            // One that isn't closed yet is still being typed.
            let Some(end) = end else { break };
            let source = &lines[at + 1..end];
            let is_diagram = info.split_whitespace().next().is_some_and(|word| word.eq_ignore_ascii_case("mermaid"));
            let is_empty = source.iter().all(|line| line.trim().is_empty());
            (end, (is_diagram && !is_empty).then(|| diagram(source)))
        } else if let Some(last) = table::end(&lines, at) {
            (last, table::draw(&lines[at..=last]).map(|drawing| NotePictureContent::Drawing { drawing }))
        } else {
            let (found, keeps_text) = image::find(line);
            let line = at as u32;
            let found =
                found.into_iter().map(|content| NotePicture { first_line: line, last_line: line, keeps_text, content });
            pictures.extend(found.take(MAX_PICTURES - pictures.len()));
            (at, None)
        };
        if let Some(content) = content {
            pictures.push(NotePicture { first_line: at as u32, last_line: last as u32, keeps_text: false, content });
        }
        at = last + 1;
    }
    pictures
}

/// What follows the backticks. ```code``` on one line is inline code.
pub(crate) fn opens_fence(line: &str) -> Option<&str> {
    line.strip_prefix("```").filter(|info| !info.contains("```"))
}

fn diagram(source: &[&str]) -> NotePictureContent {
    let problem = |message: String| NotePictureContent::Problem { message };
    if source.iter().map(|line| line.len()).sum::<usize>() > MAX_SOURCE {
        return problem("This diagram is too long to draw.".into());
    }
    let is_said = |line: &&&str| !line.trim().is_empty() && !line.trim().starts_with("%%");
    let kind = source.iter().find(is_said).and_then(|line| line.split_whitespace().next()).unwrap_or_default();
    let drawn = match kind.trim_end_matches(';') {
        "flowchart" | "graph" => flow::draw(source),
        "sequenceDiagram" => sequence::draw(source),
        kind => Err(format!("Mugen draws flowchart and sequenceDiagram, not {kind} yet.")),
    };
    drawn.map_or_else(problem, |drawing| NotePictureContent::Drawing { drawing })
}

// MARK: Text

const SIZE: f64 = 13.0;
const LINE: f64 = 17.0;
/// Letters after which a label goes on in the next line.
const WRAP: usize = 30;

/// About how wide a line is in the system's font: the core has no fonts, so it leans to wide.
fn text_width(text: &str, size: f64) -> f64 {
    let width = |letter: char| match letter {
        'i' | 'l' | 'j' | '.' | ',' | '\'' | '|' | '!' | ':' | ';' | ' ' | 'I' | '(' | ')' | '[' | ']' => 0.33,
        'f' | 't' | 'r' | '-' | '/' => 0.42,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.92,
        'A'..='Z' => 0.72,
        letter if (letter as u32) < 0x1100 => 0.61,
        // East Asian letters and emoji are as wide as they are high.
        _ => 1.05,
    };
    text.chars().map(width).sum::<f64>() * size
}

/// The lines of a label: `<br>` breaks one, and long ones break between words.
fn label_lines(label: &str) -> Vec<String> {
    let label = label.trim();
    let label = label.strip_prefix('"').and_then(|label| label.strip_suffix('"')).unwrap_or(label);
    let label = label.trim_matches('`').replace("**", "").replace("\\n", "\n");
    let label = ["<br/>", "<br />", "<br>"].iter().fold(label, |label, tag| label.replace(tag, "\n"));
    let label = [("#quot;", "\""), ("#lt;", "<"), ("#gt;", ">"), ("#amp;", "&"), ("#35;", "#")]
        .iter()
        .fold(label, |label, (name, letter)| label.replace(name, letter));
    wrap(&label, WRAP)
}

fn wrap(text: &str, most: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        let mut length = 0;
        for word in part.split_whitespace() {
            let letters: Vec<char> = word.chars().filter(|letter| !letter.is_control()).collect();
            if length > 0 && length + 1 + letters.len() > most {
                lines.push(std::mem::take(&mut line));
                length = 0;
            }
            if length > 0 {
                line.push(' ');
                length += 1;
            }
            // A word longer than a line, such as an address.
            for piece in letters.chunks(most) {
                if length + piece.len() > most {
                    lines.push(std::mem::take(&mut line));
                    length = 0;
                }
                line.extend(piece);
                length += piece.len();
            }
        }
        lines.push(line);
    }
    lines
}

fn block_size(lines: &[String]) -> (f64, f64) {
    (lines.iter().map(|line| text_width(line, SIZE)).fold(0.0, f64::max), lines.len() as f64 * LINE)
}

/// Lines of text around a middle point.
fn put_text(shapes: &mut Vec<DrawnShape>, lines: &[String], x: f64, y: f64, is_dim: bool) {
    let top = y - (lines.len() as f64 - 1.0) * LINE / 2.0;
    for (at, line) in lines.iter().enumerate().filter(|(_, line)| !line.is_empty()) {
        shapes.push(DrawnShape::Text {
            x,
            y: top + at as f64 * LINE,
            text: line.clone(),
            size: SIZE,
            is_bold: false,
            is_dim,
            is_left: false,
        });
    }
}

/// Words on a line, with the page behind them so they can be read.
fn put_words(shapes: &mut Vec<DrawnShape>, lines: &[String], x: f64, y: f64) {
    let (width, height) = block_size(lines);
    if width > 0.0 {
        shapes.push(DrawnShape::Box {
            x: x - width / 2.0 - 4.0,
            y: y - height / 2.0,
            width: width + 8.0,
            height,
            radius: 3.0,
            tone: DrawnTone::Page,
        });
        put_text(shapes, lines, x, y, true);
    }
}

fn point(x: f64, y: f64) -> DrawnPoint {
    DrawnPoint { x, y }
}

/// The first line of Markdown that is words, without its marks: what a card has room for.
#[uniffi::export]
pub fn note_gist(notes: String) -> String {
    let mut is_code = false;
    for line in notes.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("```") {
            // A block that opens and closes on one line leaves things as they are.
            is_code ^= !rest.contains("```");
            continue;
        }
        let words = line.trim_start_matches(['#', '>', '-', '*', '+', ' ']);
        if is_code || words.is_empty() || line.starts_with(['|', '!']) {
            continue;
        }
        let words = words.trim_start_matches("[ ] ").trim_start_matches("[x] ");
        return words.replace("**", "").replace('`', "");
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn texts(drawing: &Drawing) -> Vec<&str> {
        drawing
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                DrawnShape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Every shape stays on the picture, or the app would cut it off.
    pub(super) fn assert_fits(drawing: &Drawing) {
        let inside = |x: f64, y: f64| {
            x.is_finite()
                && y.is_finite()
                && x >= -0.5
                && y >= -0.5
                && x <= drawing.width + 0.5
                && y <= drawing.height + 0.5
        };
        for shape in &drawing.shapes {
            let is_in = match shape {
                DrawnShape::Box { x, y, width, height, .. } => inside(*x, *y) && inside(x + width, y + height),
                DrawnShape::Polygon { points, .. } | DrawnShape::Line { points, .. } => {
                    points.iter().all(|point| inside(point.x, point.y))
                }
                DrawnShape::Text { x, y, text, size, is_left, .. } => {
                    let half = if *is_left { 0.0 } else { text_width(text, *size) / 2.0 };
                    inside(x - half, *y) && inside(x + text_width(text, *size) - half, *y)
                }
            };
            assert!(is_in, "{shape:?} leaves {} by {}", drawing.width, drawing.height);
        }
    }

    #[test]
    fn the_gist_is_the_first_words() {
        let gist = |notes: &str| note_gist(notes.into());
        assert_eq!(
            gist("```mermaid\nflowchart LR\n```\n| a |\n\n## Moved **colors** to `page.css`\nMore"),
            "Moved colors to page.css"
        );
        assert_eq!(gist("- [ ] Try it"), "Try it");
        assert_eq!(gist("keep my_name * 2"), "keep my_name * 2");
        assert_eq!(gist("```\nonly code"), "");
        assert_eq!(gist("```é"), "");
    }

    #[test]
    fn pictures_are_found_by_line() {
        let notes = "Intro\n```mermaid\nflowchart LR\nA-->B\n```\n```rust\n|a|b|\n|-|-|\n```\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n![Shot](attachments/x y.png)\n```mermaid\npie\n```\n```mermaid\nflowchart TD";
        let found = note_pictures(notes.into());
        let lines: Vec<_> = found.iter().map(|one| (one.first_line, one.last_line)).collect();
        assert_eq!(lines, [(1, 4), (10, 12), (13, 13), (14, 16)]);
        assert!(
            matches!(&found[2].content, NotePictureContent::Image { name, alt } if name == "x y.png" && alt == "Shot")
        );
        assert!(matches!(&found[3].content, NotePictureContent::Problem { message } if message.contains("pie")));
    }

    #[test]
    fn labels_break_between_words_and_inside_long_ones() {
        assert_eq!(label_lines("\"One<br/>two #quot;x#quot;\""), ["One", "two \"x\""]);
        assert!(wrap(&"ab ".repeat(40), 10).iter().all(|line| line.len() <= 10));
        assert_eq!(wrap(&"x".repeat(25), 10).len(), 3);
    }

    #[test]
    fn strange_sources_never_break_it() {
        let pieces = [
            "flowchart LR",
            "sequenceDiagram",
            "A-->",
            "-->B",
            "A[",
            "A((x))-->|",
            "end",
            "subgraph",
            "subgraph a",
            "A-->A",
            "a & b --> c & a",
            "loop",
            "Note over",
            "a->>",
            "A->>B: x",
            "|",
            "|-|",
            "A{{x}}-.->B[(d)]",
            "é-->ß",
            "&",
            "A@{x}",
            "else",
        ];
        for first in pieces {
            for second in pieces {
                for third in pieces {
                    for kind in ["flowchart TB", "sequenceDiagram"] {
                        let notes = format!("```mermaid\n{kind}\n{first}\n{second}\n{third}\n```");
                        for picture in note_pictures(notes) {
                            if let NotePictureContent::Drawing { drawing } = picture.content {
                                assert_fits(&drawing);
                            }
                        }
                    }
                }
            }
        }
    }
}
