//! `sequenceDiagram`: people side by side, and what they send each other from top to bottom.

use super::{
    Drawing, DrawnMark, DrawnShape, DrawnStroke, DrawnTone, LINE, SIZE, block_size, label_lines, point, put_text,
    put_words, text_width,
};

const MAX_PEOPLE: usize = 30;
const MAX_STEPS: usize = 300;
const EDGE: f64 = 10.0;

struct Person {
    id: String,
    label: Vec<String>,
}

enum Step {
    Message { from: usize, to: usize, text: Vec<String>, is_dashed: bool, end: DrawnMark },
    Note { first: usize, last: usize, side: Side, text: Vec<String> },
    Open(String),
    Else(String),
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Over,
    Left,
    Right,
}

const ARROWS: &[(&str, bool, DrawnMark)] = &[
    ("-->>", true, DrawnMark::Arrow),
    ("->>", false, DrawnMark::Arrow),
    ("--x", true, DrawnMark::Cross),
    ("-x", false, DrawnMark::Cross),
    ("--)", true, DrawnMark::Arrow),
    ("-)", false, DrawnMark::Arrow),
    ("-->", true, DrawnMark::None),
    ("->", false, DrawnMark::None),
];

fn person(people: &mut Vec<Person>, id: &str) -> usize {
    let id = id.trim();
    people.iter().position(|one| one.id == id).unwrap_or_else(|| {
        people.push(Person { id: id.into(), label: label_lines(id) });
        people.len() - 1
    })
}

fn read(source: &[&str]) -> Result<(Vec<Person>, Vec<Step>), String> {
    let (mut people, mut steps, mut depth) = (Vec::new(), Vec::new(), 0);
    let mut has_begun = false;
    for line in source {
        let line = line.trim().trim_end_matches(';');
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        if !has_begun {
            has_begun = true;
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match word {
            "participant" | "actor" if !rest.is_empty() => {
                let (id, name) = rest.split_once(" as ").unwrap_or((rest, rest));
                let at = person(&mut people, id);
                people[at].label = label_lines(name);
            }
            "loop" | "alt" | "opt" | "par" | "critical" | "break" | "rect" | "box" => {
                depth += 1;
                let title = if matches!(word, "rect" | "box") { String::new() } else { format!("{word} {rest}") };
                steps.push(Step::Open(title));
            }
            "else" | "and" | "option" if depth > 0 => steps.push(Step::Else(rest.into())),
            "end" if depth > 0 => {
                depth -= 1;
                steps.push(Step::Close);
            }
            "Note" | "note" => {
                let (place, text) = rest.split_once(':').ok_or_else(|| cannot(line))?;
                let place = place.trim();
                let (side, names) = [("over ", Side::Over), ("left of ", Side::Left), ("right of ", Side::Right)]
                    .iter()
                    .find_map(|(words, side)| Some((*side, place.strip_prefix(words)?)))
                    .ok_or_else(|| cannot(line))?;
                let all: Vec<usize> = names.split(',').map(|name| person(&mut people, name)).collect();
                let first = all.iter().copied().min().unwrap_or_default();
                let last = all.iter().copied().max().unwrap_or_default();
                steps.push(Step::Note { first, last, side, text: label_lines(text) });
            }
            "autonumber" | "activate" | "deactivate" | "title" | "create" | "destroy" | "links" | "link" | "end"
            | "else" | "and" | "option" => {}
            _ => {
                // The arrow that comes first, and of those the longest.
                let found = ARROWS.iter().filter_map(|arrow| Some((line.find(arrow.0)?, arrow)));
                let (at, (arrow, is_dashed, end)) =
                    found.min_by_key(|(at, arrow)| (*at, usize::MAX - arrow.0.len())).ok_or_else(|| cannot(line))?;
                let (from, rest) = (&line[..at], &line[at + arrow.len()..]);
                let (to, text) = rest.split_once(':').unwrap_or((rest, ""));
                let to = to.trim().trim_start_matches(['+', '-']);
                if from.trim().is_empty() || to.is_empty() {
                    return Err(cannot(line));
                }
                let (from, to) = (person(&mut people, from), person(&mut people, to));
                steps.push(Step::Message { from, to, text: label_lines(text), is_dashed: *is_dashed, end: *end });
            }
        }
        if people.len() > MAX_PEOPLE || steps.len() > MAX_STEPS {
            return Err("This diagram is too large to draw.".into());
        }
    }
    steps.extend((0..depth).map(|_| Step::Close));
    if people.is_empty() {
        return Err("This diagram has nobody in it yet.".into());
    }
    Ok((people, steps))
}

fn cannot(line: &str) -> String {
    format!("Can’t read this line: {line}")
}

fn line(points: Vec<super::DrawnPoint>, stroke: DrawnStroke, end: DrawnMark) -> DrawnShape {
    DrawnShape::Line { points, stroke, start: DrawnMark::None, end, is_smooth: false }
}

pub(super) fn draw(source: &[&str]) -> Result<Drawing, String> {
    let (people, steps) = read(source)?;
    let sizes: Vec<(f64, f64)> = people
        .iter()
        .map(|one| {
            let (width, height) = block_size(&one.label);
            ((width + 24.0).max(70.0), height + 16.0)
        })
        .collect();
    let deepest = steps.iter().fold((0_i32, 0_i32), |(now, most), step| match step {
        Step::Open(_) => (now + 1, most.max(now + 1)),
        Step::Close => (now - 1, most),
        _ => (now, most),
    });
    let frame = f64::from(deepest.1) * 8.0;

    // The room between neighbors: for their names, and for the words and notes between them. What
    // reaches over several people is spread over the gaps.
    let count = people.len();
    let mut gaps: Vec<f64> =
        (1..count).map(|at| (sizes[at - 1].0 + sizes[at].0) / 2.0 + 24.0).chain([sizes[count - 1].0 / 2.0]).collect();
    let mut before = sizes[0].0 / 2.0;
    for step in &steps {
        match step {
            Step::Message { from, to, text, .. } if from == to => {
                gaps[*from] = gaps[*from].max(block_size(text).0 + 56.0);
            }
            Step::Message { from, to, text, .. } => {
                let (low, high) = (*from.min(to), *from.max(to));
                let share = (block_size(text).0 + 36.0) / (high - low) as f64;
                gaps[low..high].iter_mut().for_each(|gap| *gap = gap.max(share));
            }
            Step::Note { first, last, side, text } => {
                let width = block_size(text).0 + 24.0;
                match side {
                    Side::Left if *first == 0 => before = before.max(width + 12.0),
                    Side::Left => gaps[first - 1] = gaps[first - 1].max(width + 24.0),
                    Side::Right => gaps[*last] = gaps[*last].max(width + 24.0),
                    Side::Over => {
                        let half = width / 2.0 + 8.0;
                        if *first == 0 {
                            before = before.max(half)
                        } else {
                            gaps[first - 1] = gaps[first - 1].max(half)
                        }
                        gaps[*last] = gaps[*last].max(half);
                    }
                }
            }
            _ => {}
        }
    }
    let titles = steps.iter().map(|step| match step {
        Step::Open(text) | Step::Else(text) => text_width(text, SIZE) + 24.0,
        _ => 0.0,
    });
    let mut xs = vec![EDGE + frame + before];
    for at in 1..count {
        xs.push(xs[at - 1] + gaps[at - 1]);
    }
    let right = xs[count - 1] + gaps[count - 1];
    let width = (right + frame + EDGE).max(titles.fold(0.0, f64::max) + 2.0 * (EDGE + frame));

    let head = sizes.iter().map(|size| size.1).fold(0.0, f64::max);
    let (mut back, mut front) = (Vec::new(), Vec::new());
    let mut y = EDGE + head + 14.0;
    let mut open: Vec<f64> = Vec::new();
    for step in &steps {
        match step {
            Step::Message { from, to, text, is_dashed, end } => {
                let stroke = if *is_dashed { DrawnStroke::Dashed } else { DrawnStroke::Plain };
                let (words, high) = block_size(text);
                if from == to {
                    let x = xs[*from];
                    let height = high.max(20.0);
                    let points = vec![
                        point(x, y + 4.0),
                        point(x + 28.0, y + 4.0),
                        point(x + 28.0, y + height),
                        point(x, y + height),
                    ];
                    front.push(line(points, stroke, *end));
                    put_text(&mut front, text, x + 38.0 + words / 2.0, y + height / 2.0 + 2.0, true);
                    y += height + 16.0;
                } else {
                    let room = if words > 0.0 { high } else { 4.0 };
                    if words > 0.0 {
                        put_words(&mut front, text, (xs[*from] + xs[*to]) / 2.0, y + room / 2.0);
                    }
                    y += room + 5.0;
                    front.push(line(vec![point(xs[*from], y), point(xs[*to], y)], stroke, *end));
                    y += 15.0;
                }
            }
            Step::Note { first, last, side, text } => {
                let (words, high) = block_size(text);
                let (least, height) = (words + 16.0, high + 12.0);
                let (x, wide) = match side {
                    Side::Left => (xs[*first] - 10.0 - least, least),
                    Side::Right => (xs[*last] + 10.0, least),
                    Side::Over => {
                        let wide = (xs[*last] - xs[*first] + 40.0).max(least);
                        let wide = if first == last { least } else { wide };
                        ((xs[*first] + xs[*last] - wide) / 2.0, wide)
                    }
                };
                front.push(DrawnShape::Box { x, y, width: wide, height, radius: 3.0, tone: DrawnTone::Note });
                put_text(&mut front, text, x + wide / 2.0, y + height / 2.0, false);
                y += height + 12.0;
            }
            Step::Open(title) => {
                open.push(y);
                y += 6.0;
                y = put_title(&mut front, title, EDGE + open.len() as f64 * 8.0, y);
            }
            Step::Else(title) => {
                let inset = EDGE + (open.len() as f64 - 1.0) * 8.0;
                front.push(line(vec![point(inset, y), point(width - inset, y)], DrawnStroke::Faint, DrawnMark::None));
                y = put_title(&mut front, title, inset + 8.0, y + 6.0);
            }
            Step::Close => {
                let top = open.pop().unwrap_or(y);
                let inset = EDGE + open.len() as f64 * 8.0;
                let (wide, height) = (width - 2.0 * inset, y - top);
                back.push(DrawnShape::Box {
                    x: inset,
                    y: top,
                    width: wide,
                    height,
                    radius: 6.0,
                    tone: DrawnTone::Group,
                });
                y += 12.0;
            }
        }
    }
    // The outer frames were closed last and belong at the very back.
    back.reverse();
    let bottom = y + 4.0;
    for x in &xs {
        back.push(line(vec![point(*x, EDGE + head), point(*x, bottom)], DrawnStroke::Faint, DrawnMark::None));
    }
    for (at, one) in people.iter().enumerate() {
        let (wide, _) = sizes[at];
        let x = xs[at] - wide / 2.0;
        back.push(DrawnShape::Box { x, y: EDGE, width: wide, height: head, radius: 6.0, tone: DrawnTone::Node });
        put_text(&mut back, &one.label, xs[at], EDGE + head / 2.0, false);
    }
    back.append(&mut front);
    Ok(Drawing { width, height: bottom + EDGE, shapes: back })
}

fn put_title(shapes: &mut Vec<DrawnShape>, title: &str, x: f64, y: f64) -> f64 {
    if title.trim().is_empty() {
        return y + 4.0;
    }
    shapes.push(DrawnShape::Text {
        x,
        y: y + LINE / 2.0,
        text: title.trim().into(),
        size: SIZE,
        is_bold: true,
        is_dim: true,
        is_left: true,
    });
    y + LINE + 6.0
}

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_fits, texts};
    use super::*;

    #[test]
    fn people_messages_notes_and_frames_are_drawn() {
        let source = "sequenceDiagram\nparticipant App as The app\nApp->>+Core: Save the task\nCore-->>-App: Saved\nCore->>Core: Check\nNote over App,Core: Both see it\nloop each second\nApp-xCore: Look\nelse later\nend";
        let drawing = draw(&source.split('\n').collect::<Vec<_>>()).unwrap();
        assert_fits(&drawing);
        let told = texts(&drawing);
        for text in
            ["The app", "Core", "Save the task", "Saved", "Check", "Both see it", "loop each second", "later", "Look"]
        {
            assert!(told.contains(&text), "{text} in {told:?}");
        }
        let ends = |mark| {
            let is = |shape: &&DrawnShape| matches!(shape, DrawnShape::Line { end, .. } if *end == mark);
            drawing.shapes.iter().filter(is).count()
        };
        assert_eq!((ends(DrawnMark::Arrow), ends(DrawnMark::Cross)), (3, 1));
        assert!(draw(&["sequenceDiagram", "what is this"]).unwrap_err().contains("what is this"));
    }
}
