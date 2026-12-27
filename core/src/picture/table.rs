//! Tables: `| a | b |`, a line of dashes under the names, then the rows.

use super::{Drawing, DrawnMark, DrawnShape, DrawnStroke, DrawnTone, LINE, SIZE, point, text_width, wrap};

/// Letters after which a cell goes on in the next line.
const WRAP: usize = 34;
const PAD: f64 = 10.0;
const MAX_COLUMNS: usize = 20;
const MAX_ROWS: usize = 200;

/// The last line of the table that starts at `at`, if one does.
pub(super) fn end(lines: &[&str], at: usize) -> Option<usize> {
    let names = lines[at].trim();
    if !names.contains('|') || !is_rule(lines.get(at + 1)?) || cells(names).len() != cells(lines[at + 1]).len() {
        return None;
    }
    let rows = lines[at + 2..].iter().take_while(|line| line.contains('|') && !line.trim().starts_with("```")).count();
    Some(at + 1 + rows)
}

fn is_rule(line: &str) -> bool {
    line.contains('|')
        && cells(line).iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            !dashes.is_empty() && dashes.chars().all(|letter| letter == '-')
        })
}

/// The cells of a row. `\|` is a bar inside one.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').filter(|rest| !rest.ends_with('\\')).unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        let cell = cells.last_mut().expect("there is always one");
        match letter {
            '\\' if letters.next_if_eq(&'|').is_some() => cell.push('|'),
            '|' => cells.push(String::new()),
            letter => cell.push(letter),
        }
    }
    cells.iter().map(|cell| cell.trim().to_string()).collect()
}

/// A cell without the marks of bold, code, and links: a picture shows words only.
fn words(cell: &str) -> String {
    let mut text = cell.replace("**", "").replace("~~", "").replace('`', "").replace("<br>", "\n");
    while let Some((start, middle, end)) = link(&text) {
        text = format!("{}{}{}", &text[..start], &text[start + 1..middle], &text[end + 1..]);
    }
    text
}

fn link(text: &str) -> Option<(usize, usize, usize)> {
    let middle = text.find("](")?;
    let start = text[..middle].rfind('[')?;
    Some((start, middle, middle + text[middle..].find(')')?))
}

/// Nothing for one too large to be a picture; it stays text.
pub(super) fn draw(lines: &[&str]) -> Option<Drawing> {
    let names = cells(lines[0]);
    if names.len() > MAX_COLUMNS || lines.len() > MAX_ROWS {
        return None;
    }
    let sides: Vec<(bool, bool)> =
        cells(lines[1]).iter().map(|cell| (cell.starts_with(':'), cell.ends_with(':'))).collect();
    let rows: Vec<Vec<Vec<String>>> = std::iter::once(names.clone())
        .chain(lines[2..].iter().map(|line| cells(line)))
        .map(|mut row| {
            row.resize(names.len(), String::new());
            row.iter().map(|cell| wrap(&words(cell), WRAP)).collect()
        })
        .collect();
    // Names are bold, which is wider.
    let width_of = |row: usize, line: &str| text_width(line, SIZE) * if row == 0 { 1.08 } else { 1.0 };
    let widths: Vec<f64> = (0..names.len())
        .map(|column| {
            let lines = rows.iter().enumerate().flat_map(|(at, row)| row[column].iter().map(move |line| (at, line)));
            lines.map(|(at, line)| width_of(at, line)).fold(24.0, f64::max) + 2.0 * PAD
        })
        .collect();
    let width: f64 = widths.iter().sum();
    let mut shapes = Vec::new();
    let mut y = 0.0;
    for (at, row) in rows.iter().enumerate() {
        let height = row.iter().map(Vec::len).max().unwrap_or(1) as f64 * LINE + 12.0;
        if at == 0 {
            shapes.push(DrawnShape::Box { x: 0.0, y, width, height, radius: 6.0, tone: DrawnTone::Head });
        } else {
            shapes.push(DrawnShape::Line {
                points: vec![point(0.0, y), point(width, y)],
                stroke: DrawnStroke::Faint,
                start: DrawnMark::None,
                end: DrawnMark::None,
                is_smooth: false,
            });
        }
        let mut x = 0.0;
        for (column, cell) in row.iter().enumerate() {
            let (left, right) = sides[column];
            for (line, text) in cell.iter().enumerate().filter(|(_, text)| !text.is_empty()) {
                let half = width_of(at, text) / 2.0;
                let (x, is_left) = match (left, right) {
                    (true, true) => (x + widths[column] / 2.0, false),
                    (false, true) => (x + widths[column] - PAD - half, false),
                    _ => (x + PAD, true),
                };
                shapes.push(DrawnShape::Text {
                    x,
                    y: y + 6.0 + LINE * (line as f64 + 0.5),
                    text: text.clone(),
                    size: SIZE,
                    is_bold: at == 0,
                    is_dim: false,
                    is_left,
                });
            }
            x += widths[column];
        }
        y += height;
    }
    Some(Drawing { width, height: y, shapes })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_fits, texts};
    use super::*;

    #[test]
    fn a_table_is_drawn_without_its_marks() {
        let lines = ["| Part | State |", "|---|---:|", "| **Core** | [done](https://a.b) |", "| a \\| b |", "after"];
        assert_eq!(end(&lines, 0), Some(3));
        let drawing = draw(&lines[..4]).unwrap();
        assert_eq!(texts(&drawing), ["Part", "State", "Core", "done", "a | b"]);
        assert_fits(&drawing);
        for not in [["a | b", "text"], ["| a |", "|---|---|"], ["a", "---"]] {
            assert_eq!(end(&not, 0), None, "{not:?}");
        }
    }
}
