//! The images in one line of notes: `![alt](target)`, also inside a link, and the `<img>` tags GitHub writes.

use super::NotePictureContent;
use crate::web_image;

/// Tags that only hold or place an image.
const AROUND: [&str; 10] = ["a", "p", "br", "div", "center", "picture", "source", "span", "kbd", "figure"];

/// The images of a line, and whether it says anything besides them.
pub(super) fn find(line: &str) -> (Vec<NotePictureContent>, bool) {
    let mut found = Vec::new();
    if !line.contains("![") && !line.contains('<') {
        return (found, true);
    }
    let (mut rest, mut says, mut is_code) = (line, String::new(), false);
    while let Some(next) = rest.chars().next() {
        if next == '`' {
            is_code = !is_code;
        }
        if !is_code {
            if let Some((content, after)) = markdown(rest) {
                found.push(content);
                rest = after;
                continue;
            }
            if let Some((name, tag, after)) = tag(rest) {
                let image = if name == "img" { html(tag) } else { None };
                if image.is_some() || AROUND.contains(&name.as_str()) {
                    found.extend(image);
                    rest = after;
                    continue;
                }
            }
        }
        says.push(next);
        rest = &rest[next.len_utf8()..];
    }
    // [![alt](image)](link) leaves its link behind.
    let mut says = says.trim();
    while let Some(link) = says.strip_prefix("[](") {
        let Some(end) = link.find(')') else { break };
        says = link[end + 1..].trim_start();
    }
    let keeps_text = !says.is_empty();
    (found, keeps_text)
}

/// `![alt](target "title")` at the start of `text`, and what follows it.
fn markdown(text: &str) -> Option<(NotePictureContent, &str)> {
    let (alt, rest) = text.strip_prefix("![")?.split_once("](")?;
    if alt.contains("![") {
        return None;
    }
    // An address may hold pairs of its own: /wiki/Cat_(animal).png
    let mut depth = 0;
    let end = rest.char_indices().find_map(|(at, letter)| {
        match letter {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
        None
    })?;
    let inside = rest[..end].trim();
    let target = inside.split_once(" \"").map_or(inside, |(target, _)| target.trim_end());
    let target = target.strip_prefix('<').and_then(|target| target.strip_suffix('>')).unwrap_or(target);
    Some((content(target, alt, None)?, &rest[end + 1..]))
}

/// A tag at the start of `text`: its name, what it says, and what follows it.
fn tag(text: &str) -> Option<(String, &str, &str)> {
    let inside = text.strip_prefix('<')?;
    let mut quote = None;
    let end = inside.char_indices().find_map(|(at, letter)| {
        match quote {
            Some(open) if open == letter => quote = None,
            Some(_) => {}
            None if letter == '>' => return Some(at),
            None if matches!(letter, '"' | '\'') => quote = Some(letter),
            None => {}
        }
        None
    })?;
    let tag = &inside[..end];
    let name = tag.trim_start_matches('/').split(|letter: char| !letter.is_ascii_alphanumeric()).next()?;
    (!name.is_empty()).then(|| (name.to_ascii_lowercase(), tag, &inside[end + 1..]))
}

fn html(tag: &str) -> Option<NotePictureContent> {
    let width = attribute(tag, "width").and_then(|width| width.trim_end_matches("px").parse().ok());
    content(&attribute(tag, "src")?, &attribute(tag, "alt").unwrap_or_default(), width.filter(|width| *width > 0))
}

fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag.split_once(char::is_whitespace)?.1.trim_start();
    while !rest.is_empty() {
        let end = rest.find(|letter: char| letter == '=' || letter.is_whitespace()).unwrap_or(rest.len());
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let Some(said) = rest.strip_prefix('=') else {
            // One without a value, or a stray sign, which has to go for the next one to come.
            rest = rest.strip_prefix('/').unwrap_or(rest).trim_start();
            continue;
        };
        let said = said.trim_start();
        let (value, after) = match said.chars().next() {
            Some(quote @ ('"' | '\'')) => said[1..].split_once(quote)?,
            _ => said.split_at(said.find(char::is_whitespace).unwrap_or(said.len())),
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value.to_string());
        }
        rest = after.trim_start();
    }
    None
}

fn content(target: &str, alt: &str, width: Option<u32>) -> Option<NotePictureContent> {
    if let Some(name) = target.strip_prefix("attachments/") {
        let is_name = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':', '\0']);
        return is_name.then(|| NotePictureContent::Image { name: name.into(), alt: alt.into() });
    }
    Some(NotePictureContent::WebImage { url: web_image::address(target)?, alt: alt.into(), width })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(url: &str, alt: &str, width: Option<u32>) -> NotePictureContent {
        NotePictureContent::WebImage { url: url.into(), alt: alt.into(), width }
    }

    #[test]
    fn an_attached_image_is_only_ever_a_name_in_its_folder() {
        for target in
            ["attachments/../x.png", "/etc/x.png", "attachments/", "attachments/C:x", "attachments/.x", "file:///x.png"]
        {
            assert_eq!(find(&format!("![a]({target})")).0, [], "{target}");
        }
        let found = NotePictureContent::Image { name: "x y.png".into(), alt: "a".into() };
        assert_eq!(find("![a](attachments/x y.png)"), (vec![found], false));
    }

    #[test]
    fn images_on_the_web_are_found_as_people_and_github_write_them() {
        let shot = "https://github.com/user-attachments/assets/1-2";
        let html = format!("<img width=\"1200\" height=\"630\" alt=\"Image\" src=\"{shot}\" />");
        assert_eq!(find(&html), (vec![web(shot, "Image", Some(1200))], false));
        assert_eq!(
            find(&format!("<p align=\"center\"><a href='x'><IMG SRC='{shot}'></a></p>")).0,
            [web(shot, "", None)]
        );
        assert_eq!(find(&format!("![a]({shot} \"A title\")")), (vec![web(shot, "a", None)], false));
        assert_eq!(find(&format!("[![a]({shot})](https://x.y)")), (vec![web(shot, "a", None)], false));
        assert_eq!(find("![c](https://a.b/Cat_(x).png)").0, [web("https://a.b/Cat_(x).png", "c", None)]);
        assert_eq!(find(&format!("Before: ![a]({shot})")), (vec![web(shot, "a", None)], true));
        assert_eq!(
            find(&format!("![a]({shot}) ![b]({shot})")),
            (vec![web(shot, "a", None), web(shot, "b", None)], false)
        );
    }

    #[test]
    fn what_only_looks_like_an_image_stays_text() {
        for line in [
            "`![a](https://a.b/x.png)`",
            "`<img src=\"https://a.b/x.png\">`",
            "![a](",
            "![a](https://a.b/x.png",
            "<img>",
            "<img src>",
            "<img src=>",
            "<img src=\"https://a.b",
            "<img / src = ",
            "a < b",
            "<é>",
            "<",
            "![é",
            "<script src=\"https://a.b/x.png\"></script>",
        ] {
            assert_eq!(find(line).0, [], "{line}");
        }
    }
}
