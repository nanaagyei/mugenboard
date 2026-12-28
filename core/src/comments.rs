//! Comments on tasks, mentions in them, and the Inbox of the person at this device.
//!
//! A comment is a row and a kind of change of its own (`comment`), so nobody overwrites anybody and a
//! version that doesn't know it refuses those lines and nothing else. Only its author edits or deletes
//! it. It belongs to the project it was written in: when its task moves to another one it stays on the
//! task here, and isn't sent to the people there.
//!
//! A mention is stored as the person's member id (`<@id>`), so it follows them when they are renamed.
//! People and agents only ever write and read `@Ben`; `to_stored` and `to_shown` go between the two.
//!
//! The Inbox is read from the change feed. What was read, and what a notification told, is personal:
//! it's kept in tables that are never in the feed or an export.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db;
use crate::error::CoreError;
use crate::feed::{self, Target};
use crate::people::{self, Member};
use crate::share::is_shared;
use crate::store::ProjectStore;

/// The longest comment, in characters.
const MAX_TEXT: usize = 20_000;
/// What was read stays in the Inbox this long.
const KEPT: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_ENTRIES: usize = 200;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE comment (
            id         TEXT PRIMARY KEY,
            -- Where it was written; its task can be in another project by now.
            project_id TEXT NOT NULL,
            task_id    TEXT NOT NULL REFERENCES task(id) ON DELETE CASCADE,
            member_id  TEXT NOT NULL DEFAULT '',
            actor      TEXT NOT NULL DEFAULT '',
            text       TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            edited_at  INTEGER
         );
         CREATE INDEX comment_by_task ON comment (task_id, created_at);
         CREATE INDEX change_feed_by_comment ON change_feed (entity_id) WHERE entity = 'comment';
         CREATE INDEX change_feed_for_inbox ON change_feed (seq)
             WHERE origin != '' AND entity IN ('comment', 'assignee');
         -- Up to which change the Inbox starts, was read, and was told in a notification.
         CREATE TABLE inbox (
            one   INTEGER PRIMARY KEY CHECK (one = 1),
            since INTEGER NOT NULL,
            read  INTEGER NOT NULL,
            told  INTEGER NOT NULL
         );
         INSERT INTO inbox (one, since, read, told)
             SELECT 1, newest, newest, newest FROM (SELECT COALESCE(MAX(seq), 0) AS newest FROM change_feed);
         -- Read one by one since.
         CREATE TABLE inbox_read (seq INTEGER PRIMARY KEY);",
    )?;
    Ok(())
}

// MARK: Rows

/// A comment as it's stored and travels, with mentions as ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CommentRow {
    pub id: String,
    pub project_id: String,
    pub task_id: String,
    /// Empty when nobody had set a name yet.
    #[serde(default)]
    pub member_id: String,
    /// What it was written with: empty for the app, or an agent's name.
    #[serde(default)]
    pub actor: String,
    pub text: String,
    pub created_at: i64,
    #[serde(default)]
    pub edited_at: Option<i64>,
}

const COLUMNS: &str = "id, project_id, task_id, member_id, actor, text, created_at, edited_at";

fn from_row(row: &Row) -> rusqlite::Result<CommentRow> {
    Ok(CommentRow {
        id: row.get(0)?,
        project_id: row.get(1)?,
        task_id: row.get(2)?,
        member_id: row.get(3)?,
        actor: row.get(4)?,
        text: row.get(5)?,
        created_at: row.get(6)?,
        edited_at: row.get(7)?,
    })
}

pub(crate) fn row(conn: &Connection, id: &str) -> Result<CommentRow, CoreError> {
    conn.prepare_cached(&format!("SELECT {COLUMNS} FROM comment WHERE id = ?1"))?
        .query_row([id], from_row)
        .optional()?
        .ok_or_else(|| CoreError::not_found(id))
}

/// The comments of a task, or of every task, in the order they were written.
pub(crate) fn rows(conn: &Connection, task_id: Option<&str>) -> Result<Vec<CommentRow>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM comment WHERE ?1 IS NULL OR task_id = ?1 ORDER BY created_at, id"
    ))?;
    let rows = statement.query_map([task_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The time of a comment written now. Later than every comment that is there, so an answer stands below
/// what it answers on every computer: within the same millisecond, or when the other clock is ahead.
fn after_the_last(conn: &Connection, task_id: &str) -> Result<i64, CoreError> {
    let last: Option<i64> = conn
        .prepare_cached("SELECT MAX(created_at) FROM comment WHERE task_id = ?1")?
        .query_row([task_id], |row| row.get(0))?;
    Ok(db::now_millis().max(last.map_or(0, |last| last + 1)))
}

pub(crate) fn write(conn: &Connection, row: &CommentRow) -> Result<(), CoreError> {
    conn.prepare_cached(
        "INSERT INTO comment (id, project_id, task_id, member_id, actor, text, created_at, edited_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (id) DO UPDATE SET text = excluded.text, edited_at = excluded.edited_at",
    )?
    .execute(params![
        row.id,
        row.project_id,
        row.task_id,
        row.member_id,
        row.actor,
        row.text,
        row.created_at,
        row.edited_at
    ])?;
    Ok(())
}

/// Saves a comment and records it in the change feed.
pub(crate) fn upsert(conn: &Connection, new: &CommentRow) -> Result<(), CoreError> {
    db::in_write(conn, || {
        let before = row(conn, &new.id).ok();
        write(conn, new)?;
        let after = row(conn, &new.id)?;
        let target = Target { entity: "comment", id: &new.id, project_id: &new.project_id };
        feed::record_row(conn, &target, before.as_ref(), &after, &[])
    })
}

pub(crate) fn checked_text(text: &str) -> Result<String, CoreError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(CoreError::invalid("A comment can't be empty."));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(CoreError::invalid(format!("A comment has at most {MAX_TEXT} characters.")));
    }
    Ok(text.to_string())
}

/// Who wrote a comment, also one that went with its task: the feed still knows. `None` when this
/// device never heard of it.
pub(crate) fn author(conn: &Connection, id: &str) -> Result<Option<String>, CoreError> {
    if let Some(member) = conn
        .prepare_cached("SELECT member_id FROM comment WHERE id = ?1")?
        .query_row([id], |row| row.get(0))
        .optional()?
    {
        return Ok(Some(member));
    }
    Ok(conn
        .prepare_cached(
            "SELECT COALESCE(json_extract(new, '$.member_id'), '') FROM change_feed
             WHERE entity = 'comment' AND entity_id = ?1 AND op = 'create' ORDER BY seq LIMIT 1",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?)
}

/// Whether its author deleted it. One that went with its task wasn't, and comes back with it.
pub(crate) fn was_deleted(conn: &Connection, id: &str) -> Result<bool, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT op = 'delete' FROM change_feed
             WHERE entity = 'comment' AND entity_id = ?1 AND op IN ('create', 'delete') ORDER BY clock DESC LIMIT 1",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?
        .unwrap_or_default())
}

/// Whether the person here wrote it. In a project of one's own that also goes for comments from
/// before there was a name.
fn is_mine(conn: &Connection, row: &CommentRow) -> Result<bool, CoreError> {
    if row.member_id.is_empty() {
        return Ok(!is_shared(conn, &row.project_id)?);
    }
    Ok(people::known_me(conn, &row.project_id)?.as_deref() == Some(row.member_id.as_str()))
}

pub(crate) fn check_mine(conn: &Connection, row: &CommentRow) -> Result<(), CoreError> {
    if is_mine(conn, row)? {
        return Ok(());
    }
    let name = people::member(conn, &row.member_id).map_or("someone else".into(), |member| member.name);
    Err(CoreError::invalid(format!("This comment is from {name}. Only they can change it.")))
}

// MARK: Mentions

/// The text in pieces, and whether each is code: between runs of as many backticks.
fn pieces(text: &str) -> Vec<(bool, &str)> {
    let run = |at: usize| text[at..].bytes().take_while(|byte| *byte == b'`').count();
    let mut pieces = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(tick) = text[at..].find('`').map(|found| at + found) {
        let ticks = run(tick);
        let mut end = tick + ticks;
        let close = loop {
            let Some(found) = text[end..].find('`').map(|found| end + found) else { break None };
            let length = run(found);
            end = found + length;
            if length == ticks {
                break Some(end);
            }
        };
        match close {
            Some(close) => {
                pieces.push((false, &text[from..tick]));
                pieces.push((true, &text[tick..close]));
                (from, at) = (close, close);
            }
            None => at = tick + ticks,
        }
    }
    pieces.push((false, &text[from..]));
    pieces.retain(|(_, piece)| !piece.is_empty());
    pieces
}

/// The id of a mention at the start of `text`, and how long the mention is.
fn mention(text: &str) -> Option<(&str, usize)> {
    let id = text.strip_prefix("<@")?;
    let end = id.find('>')?;
    // A member who joined a shared project has an id in base64, others a UUID.
    let is_id =
        (1..=64).contains(&end) && id[..end].bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte));
    is_id.then(|| (&id[..end], end + 3))
}

/// Everyone mentioned, by id, once.
fn mentioned(text: &str) -> Vec<&str> {
    let mut ids = Vec::new();
    for (_, piece) in pieces(text).into_iter().filter(|(is_code, _)| !is_code) {
        for (at, _) in piece.match_indices("<@") {
            if let Some((id, _)) = mention(&piece[at..])
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
    }
    ids
}

/// How much of `text` is `name`, whatever the case, when no word goes on after it.
fn starts_with_name(text: &str, name: &str) -> Option<usize> {
    let mut rest = text.chars();
    for wanted in name.chars() {
        if !rest.next()?.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    let after = rest.as_str();
    (!after.chars().next().is_some_and(char::is_alphanumeric)).then_some(text.len() - after.len())
}

/// `@Ben` as people write it becomes his id. The longest name counts, so `@Ben Adu` isn't Ben. `before`
/// is the comment as it was: whoever it named is still meant, also when they left since.
pub(crate) fn to_stored(text: &str, members: &[Member], before: &str) -> Result<String, CoreError> {
    let named = mentioned(before);
    let mut stored = String::with_capacity(text.len());
    for (is_code, piece) in pieces(text) {
        if is_code {
            stored.push_str(piece);
            continue;
        }
        let mut last = None;
        let mut rest = piece;
        while let Some(letter) = rest.chars().next() {
            let in_word = last.is_some_and(char::is_alphanumeric) || last == Some('<');
            if letter == '@' && !in_word {
                let mut found: Vec<(usize, &Member)> = members
                    .iter()
                    .filter(|member| member.active() || named.contains(&member.id.as_str()))
                    .filter_map(|member| Some((starts_with_name(&rest[1..], &member.name)?, member)))
                    .collect();
                let longest = found.iter().map(|(length, _)| *length).max().unwrap_or_default();
                found.retain(|(length, _)| *length == longest);
                if found.len() > 1
                    && let Some(known) = found.iter().position(|(_, member)| named.contains(&member.id.as_str()))
                {
                    found = vec![found[known]];
                }
                match found[..] {
                    [] => {}
                    [(length, member)] => {
                        stored.push_str(&format!("<@{}>", member.id));
                        last = rest[1..=length].chars().next_back();
                        rest = &rest[1 + length..];
                        continue;
                    }
                    _ => {
                        return Err(CoreError::invalid(format!(
                            "Two people here are called '{}'. Rename one of them first.",
                            found[0].1.name
                        )));
                    }
                }
            }
            stored.push(letter);
            last = Some(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    Ok(stored)
}

/// The comment as people read it, with today's names, and each `@Name` in it once.
pub(crate) fn to_shown(text: &str, members: &[Member]) -> (String, Vec<String>) {
    let (mut shown, mut names) = (String::with_capacity(text.len()), Vec::new());
    for (is_code, piece) in pieces(text) {
        let mut rest = piece;
        while let Some(at) = rest.find("<@").filter(|_| !is_code) {
            shown.push_str(&rest[..at]);
            rest = &rest[at..];
            let known =
                mention(rest).and_then(|(id, length)| Some((members.iter().find(|member| member.id == id)?, length)));
            let Some((member, length)) = known else {
                shown.push_str("<@");
                rest = &rest[2..];
                continue;
            };
            let name = format!("@{}", member.name);
            shown.push_str(&name);
            if !names.contains(&name) {
                names.push(name);
            }
            rest = &rest[length..];
        }
        shown.push_str(rest);
    }
    (shown, names)
}

/// For a change of the feed, whose people can be of any project.
pub(crate) fn shown_text(conn: &Connection, text: &str) -> Result<String, CoreError> {
    let members: Vec<Member> = mentioned(text).into_iter().filter_map(|id| people::member(conn, id).ok()).collect();
    Ok(to_shown(text, &members).0)
}

// MARK: For the apps

/// A comment as people see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Comment {
    pub id: String,
    pub task_id: String,
    /// Empty when it isn't known who it was.
    pub member_id: String,
    /// "Ben", or "Claude for Ben".
    pub who: String,
    /// Markdown, with mentions as `@Ben`.
    pub text: String,
    /// Every `@Name` in the text that is a mention.
    pub mentions: Vec<String>,
    pub created_at: i64,
    pub edited_at: Option<i64>,
    /// Whether the person here can edit and delete it.
    pub is_mine: bool,
}

/// How much of a comment a list shows, in characters.
const MAX_SHORT: usize = 220;

/// The start of a comment on one line, without Markdown marks. Close enough to skim, not a parser.
fn short(text: &str) -> String {
    let mut words = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.starts_with("```")) {
        let mut line = line.trim_start_matches(['#', '>']).trim_start();
        for mark in ["- ", "* ", "+ ", "[ ] ", "[x] ", "[X] "] {
            line = line.strip_prefix(mark).unwrap_or(line);
        }
        words.extend(without_marks(line).split_whitespace().map(str::to_string));
    }
    let words = words.join(" ");
    match words.char_indices().nth(MAX_SHORT) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
    }
}

/// A line without the marks of bold, italic, code, and links, whose names stay.
fn without_marks(line: &str) -> String {
    let mut plain = String::new();
    let mut rest = line;
    while let Some(one) = rest.chars().next() {
        let link = rest.strip_prefix("![").or_else(|| rest.strip_prefix('[')).and_then(|inside| {
            let (name, after) = inside.split_once("](")?;
            let (_, after) = after.split_once(')')?;
            (!name.contains('[')).then_some((name, after))
        });
        if let Some((name, after)) = link {
            plain.push_str(&without_marks(name));
            rest = after;
            continue;
        }
        rest = &rest[one.len_utf8()..];
        // A star between spaces is a star, as in 2 * 3.
        let is_alone = plain.ends_with(' ') && rest.starts_with(' ');
        if one == '`' || (one == '*' && !is_alone) {
            continue;
        }
        plain.push(one);
    }
    plain.replace("~~", "")
}

/// Who can be meant by the `@` someone is typing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct MentionChoices {
    /// `@be`, the end of the text, which the chosen `@Ben ` takes the place of.
    pub typed: String,
    pub people: Vec<Member>,
}

fn choices(before: &str, members: Vec<Member>) -> MentionChoices {
    let Some(at) = before.rfind('@') else { return MentionChoices::default() };
    let (typed, wanted) = (&before[at..], before[at + 1..].to_lowercase());
    let in_word = before[..at].chars().next_back().is_some_and(char::is_alphanumeric);
    if in_word || wanted.contains('\n') || wanted.starts_with(' ') {
        return MentionChoices::default();
    }
    // By the start of the name, or of a later word in it.
    let fits = |name: String| name.starts_with(&wanted) || name.contains(&format!(" {wanted}"));
    let people: Vec<Member> = members
        .into_iter()
        .filter(|member| member.active() && !member.is_me && fits(member.name.to_lowercase()))
        .collect();
    if people.is_empty() { MentionChoices::default() } else { MentionChoices { typed: typed.into(), people } }
}

fn shown(conn: &Connection, row: CommentRow, members: &[Member]) -> Result<Comment, CoreError> {
    let name = members.iter().find(|member| member.id == row.member_id).map_or("", |member| &member.name);
    let who = people::who(name, &row.actor);
    let (text, mentions) = to_shown(&row.text, members);
    Ok(Comment {
        is_mine: is_mine(conn, &row)?,
        // Written in the app before there was a name.
        who: if who.is_empty() { "Someone".into() } else { who },
        text,
        mentions,
        id: row.id,
        task_id: row.task_id,
        member_id: row.member_id,
        created_at: row.created_at,
        edited_at: row.edited_at,
    })
}

/// Why something is in the Inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum InboxReason {
    /// A comment mentions you.
    Mention,
    /// A comment on a task that is yours.
    Comment,
    /// A comment on a task where you wrote one before.
    Answer,
    /// Someone assigned the task to you.
    Assigned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct InboxEntry {
    /// For `see_inbox_entry`.
    pub id: i64,
    pub reason: InboxReason,
    /// Goes on after the name: "mentioned you".
    pub what: String,
    pub who: String,
    pub member_id: String,
    pub project_id: String,
    pub task_id: String,
    /// `WEB-12`.
    pub name: String,
    pub title: String,
    /// The comment, empty for an assignment.
    pub text: String,
    /// Its start on one line without Markdown marks, for a list or a notification.
    pub short: String,
    pub comment_id: String,
    pub at: i64,
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct Inbox {
    /// Newest first: what is unread, and what was read in the last month.
    pub entries: Vec<InboxEntry>,
    pub unread: u32,
    /// For `see_inbox`: what arrives after this was read stays unread.
    pub through: i64,
}

/// A comment or an assignment someone else made, from the feed.
struct Arrived {
    seq: i64,
    at: i64,
    actor: String,
    member_id: String,
    /// The comment it is about, or else the task that was assigned.
    comment_id: String,
    task_id: String,
}

fn arrived(conn: &Connection) -> Result<Vec<Arrived>, CoreError> {
    let since: i64 = conn.query_row("SELECT since FROM inbox", [], |row| row.get(0))?;
    let me: HashSet<String> =
        people::members(conn, None)?.into_iter().filter(|member| member.is_me).map(|member| member.id).collect();
    let mut statement = conn.prepare_cached(
        "SELECT seq, at, actor, entity, entity_id, op, field, new,
                (SELECT member_id FROM change_member WHERE kind = 'feed' AND change_member.seq = change_feed.seq)
         FROM change_feed
         WHERE origin != '' AND entity IN ('comment', 'assignee') AND seq > ?1 ORDER BY seq",
    )?;
    let mut rows = statement.query([since])?;
    // By comment or task: when it began to be about the person here.
    let mut found: HashMap<String, (Arrived, bool)> = HashMap::new();
    while let Some(row) = rows.next()? {
        // Without a member it's from the copy someone gets who joins: that was there before them.
        let Some(member_id) = row.get::<_, Option<String>>(8)? else { continue };
        if me.contains(&member_id) {
            continue;
        }
        let (entity, id, op, field) =
            (row.get::<_, String>(3)?, row.get::<_, String>(4)?, row.get::<_, String>(5)?, row.get::<_, String>(6)?);
        let new: Value = serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or(Value::Null);
        let one = |comment_id: String, task_id: String| -> Result<Arrived, CoreError> {
            Ok(Arrived { seq: row.get(0)?, at: row.get(1)?, actor: row.get(2)?, member_id, comment_id, task_id })
        };
        let names_me = |text: &Value| mentioned(text.as_str().unwrap_or_default()).iter().any(|id| me.contains(*id));
        match (entity.as_str(), op.as_str(), field.as_str()) {
            ("assignee", ..) if new.as_str().is_some_and(|id| me.contains(id)) => {
                found.insert(id.clone(), (one(String::new(), id)?, true));
            }
            ("comment", "create", _) => {
                let task = new["task_id"].as_str().unwrap_or_default().to_string();
                found.insert(id.clone(), (one(id, task)?, names_me(&new["text"])));
            }
            // Someone who is mentioned only in an edit hears of it then.
            ("comment", "set", "text") if names_me(&new) => {
                if let Some((known, named)) = found.get_mut(&id).filter(|(_, named)| !named) {
                    (known.seq, known.at, *named) = (row.get(0)?, row.get(1)?, true);
                }
            }
            _ => {}
        }
    }
    Ok(found.into_values().map(|(one, _)| one).collect())
}

fn inbox(conn: &Connection) -> Result<Inbox, CoreError> {
    let through = feed::latest(conn)?;
    let read: i64 = conn.query_row("SELECT read FROM inbox", [], |row| row.get(0))?;
    let one_by_one: HashSet<i64> = conn
        .prepare_cached("SELECT seq FROM inbox_read")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let projects: HashMap<String, String> =
        db::projects(conn, false)?.into_iter().map(|project| (project.id, project.key)).collect();
    let long_ago = db::now_millis() - KEPT;
    let mut people: HashMap<String, Vec<Member>> = HashMap::new();
    let mut entries = Vec::new();
    for one in arrived(conn)? {
        let unread = one.seq > read && !one_by_one.contains(&one.seq);
        if !unread && one.at < long_ago {
            continue;
        }
        let Ok(task) = db::task(conn, &one.task_id) else { continue };
        let Some(key) = projects.get(&task.project_id).filter(|_| task.archived_at.is_none()) else { continue };
        if !people.contains_key(&task.project_id) {
            people.insert(task.project_id.clone(), people::members(conn, Some(&task.project_id))?);
        }
        let members = &people[&task.project_id];
        let Some(me) = members.iter().find(|member| member.is_me).map(|member| member.id.as_str()) else { continue };
        let is_mine = task.assignee_id.as_deref() == Some(me);
        let name = members.iter().find(|member| member.id == one.member_id).map_or("Someone", |member| &member.name);
        let (reason, actor, text) = if one.comment_id.is_empty() {
            if !is_mine {
                continue;
            }
            (InboxReason::Assigned, one.actor, String::new())
        } else {
            let Ok(comment) = row(conn, &one.comment_id) else { continue };
            let wrote_before: bool = conn
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM comment WHERE task_id = ?1 AND member_id = ?2 AND created_at <= ?3)",
                )?
                .query_row(params![task.id, me, comment.created_at], |row| row.get(0))?;
            let reason = match () {
                () if mentioned(&comment.text).contains(&me) => InboxReason::Mention,
                () if is_mine => InboxReason::Comment,
                () if wrote_before => InboxReason::Answer,
                () => continue,
            };
            (reason, comment.actor, to_shown(&comment.text, members).0)
        };
        let what = match reason {
            InboxReason::Mention => "mentioned you",
            InboxReason::Comment => "commented on your task",
            InboxReason::Answer => "answered",
            InboxReason::Assigned => "assigned this to you",
        };
        entries.push(InboxEntry {
            id: one.seq,
            reason,
            what: what.into(),
            who: people::who(name, &actor),
            name: format!("{key}-{}", task.number),
            title: task.title,
            project_id: task.project_id,
            task_id: task.id,
            member_id: one.member_id,
            short: short(&text),
            text,
            comment_id: one.comment_id,
            at: one.at,
            unread,
        });
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.id));
    entries.truncate(MAX_ENTRIES);
    let unread = entries.iter().filter(|entry| entry.unread).count() as u32;
    Ok(Inbox { entries, unread, through })
}

fn see(conn: &Connection, id: i64) -> Result<(), CoreError> {
    conn.prepare_cached("INSERT OR IGNORE INTO inbox_read (seq) VALUES (?1)")?.execute([id])?;
    Ok(())
}

/// Whoever opened the task has read what the Inbox says about it. Writes nothing when it says nothing.
pub(crate) fn see_task(conn: &Connection, task_id: &str) -> Result<(), CoreError> {
    for entry in inbox(conn)?.entries.iter().filter(|entry| entry.unread && entry.task_id == task_id) {
        see(conn, entry.id)?;
    }
    Ok(())
}

#[uniffi::export]
impl ProjectStore {
    /// What people wrote below a task, oldest first.
    pub fn comments(&self, task_id: String) -> Result<Vec<Comment>, CoreError> {
        let connection = self.connection();
        // A comment can be from a project the task was in before.
        let members = people::members(&connection, None)?;
        rows(&connection, Some(&task_id))?.into_iter().map(|row| shown(&connection, row, &members)).collect()
    }

    /// Writes a comment as the person here. `@Ben` in it mentions Ben.
    pub fn add_comment(&self, task_id: String, text: String) -> Result<Comment, CoreError> {
        let actor = self.current_actor();
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let task = db::task(&transaction, &task_id)?;
        let member_id = people::author(&transaction, &task.project_id, &actor)?.unwrap_or_default();
        if member_id.is_empty() && is_shared(&transaction, &task.project_id)? {
            return Err(people::no_profile());
        }
        let members = people::members(&transaction, Some(&task.project_id))?;
        let new = CommentRow {
            id: db::new_id(),
            text: to_stored(&checked_text(&text)?, &members, "")?,
            created_at: after_the_last(&transaction, &task_id)?,
            edited_at: None,
            project_id: task.project_id,
            task_id,
            member_id,
            actor,
        };
        upsert(&transaction, &new)?;
        let saved = shown(&transaction, new, &members)?;
        transaction.commit()?;
        Ok(saved)
    }

    /// Who to suggest for the comment up to the caret, nobody when no `@` is being typed there.
    pub fn mention_choices(&self, project_id: String, before: String) -> Result<MentionChoices, CoreError> {
        Ok(choices(&before, people::members(&self.connection(), Some(&project_id))?))
    }

    /// Changes a comment of the person here.
    pub fn edit_comment(&self, id: String, text: String) -> Result<Comment, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let saved = row(&transaction, &id)?;
        check_mine(&transaction, &saved)?;
        let members = people::members(&transaction, Some(&saved.project_id))?;
        let text = to_stored(&checked_text(&text)?, &members, &saved.text)?;
        let edited = if text == saved.text {
            saved
        } else {
            let edited = CommentRow { text, edited_at: Some(db::now_millis()), ..saved };
            upsert(&transaction, &edited)?;
            edited
        };
        let edited = shown(&transaction, edited, &members)?;
        transaction.commit()?;
        Ok(edited)
    }

    /// Deletes a comment of the person here, for everyone.
    pub fn delete_comment(&self, id: String) -> Result<(), CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        check_mine(&transaction, &row(&transaction, &id)?)?;
        db::delete_row(&transaction, "comment", &id)?;
        transaction.commit()?;
        Ok(())
    }

    /// What others did that is for the person here: mentions, comments on their tasks and after their
    /// own, and tasks assigned to them.
    pub fn inbox(&self) -> Result<Inbox, CoreError> {
        inbox(&self.connection())
    }

    /// The person here has read the Inbox up to `through`.
    pub fn see_inbox(&self, through: i64) -> Result<(), CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let through = through.min(feed::latest(&transaction)?);
        transaction.execute("UPDATE inbox SET read = MAX(read, ?1)", [through])?;
        transaction.execute("DELETE FROM inbox_read WHERE seq <= (SELECT read FROM inbox)", [])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn see_inbox_entry(&self, id: i64) -> Result<(), CoreError> {
        see(&self.connection(), id)
    }

    /// What a notification should tell now: unread, and not told before by any window.
    pub fn inbox_to_tell(&self) -> Result<Vec<InboxEntry>, CoreError> {
        let mut connection = self.connection();
        let (newest, told) = (
            feed::latest(&connection)?,
            connection.query_row("SELECT told FROM inbox", [], |row| row.get::<_, i64>(0))?,
        );
        if newest <= told {
            return Ok(Vec::new());
        }
        let transaction = db::write(&mut connection)?;
        let told: i64 = transaction.query_row("SELECT told FROM inbox", [], |row| row.get(0))?;
        let mut entries = inbox(&transaction)?.entries;
        entries.retain(|entry| entry.unread && entry.id > told);
        // Nothing to tell writes nothing: another window would load everything again for it.
        if !entries.is_empty() {
            transaction.execute("UPDATE inbox SET told = MAX(told, ?1)", [feed::latest(&transaction)?])?;
            transaction.commit()?;
        }
        Ok(entries)
    }
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod tests;
