//! What the person looks at when an agent says it's finished: the files it changed, compared with
//! where its branch began, and the changed lines of each.

use std::io::Read;
use std::path::Path;

use serde::Serialize;

use super::checks::AgentCheck;
use super::runs::{self, AgentFileChange, Kept};
use crate::error::CoreError;
use crate::git;

/// A file with more changed lines, or a new one with more bytes, shows as one line.
const MAX_LINES: u32 = 1_500;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentReview {
    pub run_id: String,
    pub task_id: String,
    pub agent: String,
    pub branch: String,
    pub folder: String,
    pub summary: String,
    pub files: Vec<AgentReviewFile>,
    /// The checks as they went, or as they will be run.
    pub checks: Vec<AgentCheck>,
    /// Changed files the checks are made of, so passing may mean less.
    pub changed_checks: Vec<String>,
    /// Files with changes that aren't committed.
    pub uncommitted: u32,
    /// What others changed in the title and notes since the agent got them: lines added and removed.
    pub task_changes: Vec<AgentDiffLine>,
    /// A message to commit them with, for the person to edit.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentReviewFile {
    pub path: String,
    pub change: AgentFileChange,
    pub added: u32,
    pub removed: u32,
    /// Why its lines aren't shown ("Picture", "Large file"), or empty.
    pub skipped: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum AgentDiffKind {
    Same,
    Added,
    Removed,
    /// Lines between this and the last were left out.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AgentDiffLine {
    pub kind: AgentDiffKind,
    /// In the new file, or in the old one for a removed line.
    pub number: u32,
    pub text: String,
}

/// Files a tool writes, which nobody reads line by line.
fn is_generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let locks = [
        "Cargo.lock",
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "poetry.lock",
        "uv.lock",
        "Gemfile.lock",
        "composer.lock",
        "go.sum",
        "Package.resolved",
        "packages.lock.json",
    ];
    locks.contains(&name) || [".min.js", ".min.css", ".map", ".snap"].iter().any(|ending| name.ends_with(ending))
}

fn is_picture(path: &str) -> bool {
    let ending = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "ico", "icns", "bmp", "tiff", "svg", "pdf"]
        .contains(&ending.as_str())
}

/// A new file's text, or why it isn't shown. A link isn't followed: it may lead out of the folder.
fn new_text(folder: &str, path: &str) -> Result<String, &'static str> {
    let path = Path::new(folder).join(path);
    let is_file = path.symlink_metadata().map_err(|_| "Can't be read")?;
    if is_file.is_symlink() {
        return Err("Link");
    }
    if !is_file.is_file() {
        return Err("Not a file");
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(&path).map_err(|_| "Can't be read")?;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "Can't be read")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Large file");
    }
    if bytes.contains(&0) {
        return Err("Not text");
    }
    String::from_utf8(bytes).map_err(|_| "Not text")
}

fn untracked(folder: &str) -> Result<Vec<String>, CoreError> {
    let new = git::succeed(folder, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    Ok(new.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect())
}

/// The changed files with how much changed in each.
pub(super) fn files(run: &Kept) -> Result<Vec<AgentReviewFile>, CoreError> {
    let mut files: Vec<AgentReviewFile> = runs::files(run)?
        .into_iter()
        .map(|file| AgentReviewFile {
            path: file.path,
            change: file.change,
            added: 0,
            removed: 0,
            skipped: String::new(),
        })
        .collect();
    let counted =
        git::succeed(&run.folder, &["diff", "--numstat", "--no-renames", "--no-ext-diff", "-z", &run.base, "--"])?;
    let mut counts = std::collections::HashMap::new();
    for line in counted.split('\0') {
        let mut words = line.splitn(3, '\t');
        if let (Some(added), Some(removed), Some(path)) = (words.next(), words.next(), words.next()) {
            // A dash stands for a file that isn't text.
            counts.insert(path.to_string(), added.parse::<u32>().ok().zip(removed.parse::<u32>().ok()));
        }
    }
    for file in &mut files {
        let (added, removed, problem) = match counts.get(&file.path) {
            Some(Some((added, removed))) => (*added, *removed, ""),
            Some(None) => (0, 0, "Not text"),
            None => match new_text(&run.folder, &file.path) {
                Ok(text) => (text.lines().count() as u32, 0, ""),
                Err(problem) => (0, 0, problem),
            },
        };
        (file.added, file.removed) = (added, removed);
        file.skipped = if is_picture(&file.path) {
            "Picture"
        } else if is_generated(&file.path) {
            "Written by a tool"
        } else if problem.is_empty() && added.saturating_add(removed) > MAX_LINES {
            "Large file"
        } else {
            problem
        }
        .into();
    }
    Ok(files)
}

/// The changed lines of one file, with a few around them.
pub(super) fn diff(run: &Kept, path: &str) -> Result<Vec<AgentDiffLine>, CoreError> {
    let file = files(run)?.into_iter().find(|file| file.path == path);
    let file = file.ok_or_else(|| CoreError::invalid(format!("{path} isn't changed any more.")))?;
    if !file.skipped.is_empty() {
        return Err(CoreError::invalid(format!("{}: open the folder to look at it.", file.skipped)));
    }
    if untracked(&run.folder)?.iter().any(|new| new == path) {
        let text = new_text(&run.folder, path).map_err(CoreError::invalid)?;
        let line = |(at, text): (usize, &str)| AgentDiffLine {
            kind: AgentDiffKind::Added,
            number: at as u32 + 1,
            text: shown(text),
        };
        return Ok(text.lines().enumerate().map(line).collect());
    }
    // The path as it is: `*` in a name is no pattern.
    let args =
        ["--literal-pathspecs", "diff", "--no-color", "--no-renames", "--no-ext-diff", "--no-textconv", "--unified=3"];
    let text = git::succeed(&run.folder, &[&args[..], &[&run.base, "--", path]].concat())?;
    Ok(lines(&text))
}

/// Control characters would draw something else than what is in the file.
fn shown(text: &str) -> String {
    text.trim_end_matches('\r').replace('\t', "    ").replace(char::is_control, "\u{fffd}")
}

fn lines(diff: &str) -> Vec<AgentDiffLine> {
    let mut lines = Vec::new();
    let (mut old, mut new, mut is_inside) = (0, 0, false);
    for line in diff.split('\n') {
        // @@ -12,7 +12,9 @@
        if let Some(place) = line.strip_prefix("@@ -") {
            let mut starts = place.split(" +").map(|part| {
                let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
                digits.parse::<u32>().unwrap_or_default()
            });
            (old, new) = (starts.next().unwrap_or_default(), starts.next().unwrap_or_default());
            if is_inside || new > 1 {
                lines.push(AgentDiffLine { kind: AgentDiffKind::Gap, number: new, text: String::new() });
            }
            is_inside = true;
            continue;
        }
        if !is_inside {
            continue;
        }
        let (kind, number) = match line.as_bytes().first() {
            Some(b'+') => (AgentDiffKind::Added, &mut new),
            Some(b'-') => (AgentDiffKind::Removed, &mut old),
            // "\ No newline at end of file"
            Some(b'\\') => continue,
            _ => {
                old += 1;
                (AgentDiffKind::Same, &mut new)
            }
        };
        lines.push(AgentDiffLine { kind, number: *number, text: shown(line.get(1..).unwrap_or_default()) });
        *number += 1;
    }
    lines
}

/// How many files have changes that aren't committed.
pub(super) fn uncommitted(folder: &str) -> Result<u32, CoreError> {
    let status = git::succeed(folder, &["status", "--porcelain", "--no-renames", "--untracked-files=all", "-z"])?;
    Ok(status.split('\0').filter(|line| !line.is_empty()).count() as u32)
}

/// Commits everything the review showed. The repository's own hooks run, as they would by hand.
pub(super) fn commit(folder: &str, message: &str) -> Result<(), CoreError> {
    if message.trim().is_empty() {
        return Err(CoreError::invalid("Write a message for the commit."));
    }
    git::succeed(folder, &["add", "--all"])?;
    git::succeed(folder, &["commit", "--quiet", "--cleanup=whitespace", "-m", message.trim()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_reads_as_numbered_lines() {
        let diff = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n@@ -20,2 +20,3 @@ fn x\n a\n+++b\n\\ No newline at end of file";
        let told: Vec<_> = lines(diff).into_iter().map(|line| (line.kind, line.number, line.text)).collect();
        use AgentDiffKind::*;
        let wanted = [
            (Same, 1, "one"),
            (Removed, 2, "two"),
            (Added, 2, "2"),
            (Same, 3, "three"),
            (Gap, 20, ""),
            (Same, 20, "a"),
            (Added, 21, "++b"),
        ];
        assert_eq!(told, wanted.map(|(kind, number, text)| (kind, number, text.to_string())));
    }

    #[test]
    fn a_review_counts_shows_and_commits_what_changed() {
        let folder = git::test_repository().0;
        let git = |args: &[&str]| git::succeed(&folder, args).unwrap();
        for (key, value) in [("user.name", "Ama"), ("user.email", "ama@example.invalid"), ("core.autocrlf", "false")] {
            git(&["config", key, value]);
        }
        let write = |name: &str, bytes: &[u8]| std::fs::write(Path::new(&folder).join(name), bytes).unwrap();
        write("old.txt", b"one\ntwo\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Base", "--no-gpg-sign"]);
        let run = Kept { folder: folder.clone(), base: git(&["rev-parse", "HEAD"]), ..Kept::default() };
        write("old.txt", b"one\n2\n");
        write("new [x].txt", b"a\tb\n\x1b[31mred\n");
        write("Cargo.lock", b"x\n");
        write("a.bin", b"\0\x01");
        write("big.txt", "x\n".repeat(2_000).as_bytes());
        let files = files(&run).unwrap();
        let told: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.added, f.removed, f.skipped.as_str())).collect();
        assert_eq!(
            told,
            [
                ("Cargo.lock", 1, 0, "Written by a tool"),
                ("a.bin", 0, 0, "Not text"),
                ("big.txt", 2_000, 0, "Large file"),
                ("new [x].txt", 2, 0, ""),
                ("old.txt", 1, 1, ""),
            ]
        );
        assert_eq!(diff(&run, "old.txt").unwrap().len(), 3);
        let new: Vec<_> = diff(&run, "new [x].txt").unwrap().into_iter().map(|line| line.text).collect();
        assert_eq!(new, ["a    b", "\u{fffd}[31mred"]);
        assert!(diff(&run, "a.bin").is_err() && diff(&run, "../secret").is_err());
        assert_eq!(uncommitted(&folder).unwrap(), 5);
        assert!(commit(&folder, " ").is_err());
        git(&["config", "commit.gpgsign", "false"]);
        commit(&folder, "Header\n\nFits phones.").unwrap();
        assert_eq!((uncommitted(&folder).unwrap(), super::files(&run).unwrap().len()), (0, 5));
        assert_eq!(git(&["log", "-1", "--format=%B"]), "Header\n\nFits phones.");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let folder = git::test_repository().0;
        std::os::unix::fs::symlink("/etc/hostname", Path::new(&folder).join("link")).unwrap();
        assert_eq!(new_text(&folder, "link"), Err("Link"));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
