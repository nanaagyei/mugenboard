//! What the Insert menu puts into notes, the same in every app.

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NoteSnippet {
    CodeBlock,
    Flowchart,
    Sequence,
    Table,
    Checklist,
    BulletList,
    Heading,
    Quote,
}

/// The text to insert, in three parts: the middle one is selected afterwards.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NoteInsert {
    pub before: String,
    pub selected: String,
    pub after: String,
}

/// `selection` is what the snippet replaces. The snippets stand on lines of their own, so it matters
/// whether something is before the selection on its first line or after it on its last.
#[uniffi::export]
pub fn note_insert(snippet: NoteSnippet, selection: String, has_before: bool, has_after: bool) -> NoteInsert {
    let prefixed = |mark: &str| {
        let lines: Vec<String> = selection.split('\n').map(|line| format!("{mark}{line}")).collect();
        let text = lines.join("\n");
        // The first mark stays out of what is selected, so typing goes after it.
        (mark.to_string(), text[mark.len()..].to_string(), String::new())
    };
    let (before, selected, after) = match snippet {
        NoteSnippet::CodeBlock => {
            // A longer fence isn't read by the editors, so a fence in the selection stays as it is.
            ("```\n".to_string(), selection.trim_end_matches('\n').to_string(), "\n```".to_string())
        }
        NoteSnippet::Flowchart => (
            "```mermaid\nflowchart LR\n  A[".into(),
            words(&selection, "Start"),
            "] --> B{Ready?}\n  B -->|yes| C[Go on]\n  B -->|no| D[Wait]\n```".into(),
        ),
        NoteSnippet::Sequence => (
            "```mermaid\nsequenceDiagram\n  You->>App: ".into(),
            words(&selection, "Save"),
            "\n  App-->>You: Saved\n```".into(),
        ),
        NoteSnippet::Table => (
            "| ".into(),
            words(&selection, "Name"),
            " | State |\n| --- | --- |\n| First | Open |\n| Second | Done |".into(),
        ),
        NoteSnippet::Checklist => prefixed("- [ ] "),
        NoteSnippet::BulletList => prefixed("- "),
        NoteSnippet::Heading => ("## ".into(), selection.replace('\n', " "), String::new()),
        NoteSnippet::Quote => prefixed("> "),
    };
    NoteInsert {
        before: format!("{}{before}", if has_before { "\n" } else { "" }),
        selected,
        after: format!("{after}{}", if has_after { "\n" } else { "" }),
    }
}

/// The selection where it can stand inside a drawing, or the example's own words.
fn words(selection: &str, example: &str) -> String {
    let words = selection.trim();
    let fits = !words.is_empty() && words.len() < 60 && !words.contains(['\n', '[', ']', '"', '|', '`', ';']);
    if fits { words.into() } else { example.into() }
}

#[cfg(test)]
mod tests {
    use super::super::{NotePictureContent, note_pictures};
    use super::*;

    fn text(snippet: NoteSnippet, selection: &str) -> String {
        let NoteInsert { before, selected, after } = note_insert(snippet, selection.into(), true, true);
        format!("Intro{before}{selected}{after}Rest")
    }

    #[test]
    fn what_is_inserted_can_be_drawn() {
        for snippet in [NoteSnippet::Flowchart, NoteSnippet::Sequence, NoteSnippet::Table] {
            for selection in ["", "My words", "a | [b]"] {
                let found = note_pictures(text(snippet, selection));
                assert!(
                    matches!(&found[..], [one] if matches!(one.content, NotePictureContent::Drawing { .. })),
                    "{found:?}"
                );
            }
        }
    }

    #[test]
    fn the_selection_is_kept_and_marked() {
        assert_eq!(text(NoteSnippet::CodeBlock, "a\nb\n"), "Intro\n```\na\nb\n```\nRest");
        assert_eq!(text(NoteSnippet::Checklist, "a\nb"), "Intro\n- [ ] a\n- [ ] b\nRest");
        assert_eq!(note_insert(NoteSnippet::Quote, "a".into(), false, false).before, "> ");
    }
}
