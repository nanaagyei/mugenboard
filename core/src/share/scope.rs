//! The privacy boundary of a shared project. `going_out` is the only way out, `coming_in` the only
//! way in, and nothing else may read the change feed for sharing.
//!
//! What leaves contains nothing from any other project; what comes in changes nothing outside it.
//! Three rules hold that up:
//!
//! - **The project named on a line proves nothing.** The row itself is looked up here (`home`).
//! - **Only what's listed travels** (`KINDS`). A new kind of data or a new field stays home until
//!   someone adds it there, and a test fails until they decided.
//! - **What others have is written down** (`share_row`). A row they don't have, such as a task from a
//!   private project, goes out as it is now, without its past. One that left goes out as a delete that
//!   doesn't say where it went.
//!
//! Old values never go out (nobody needs them), and neither do feed numbers: they count every change
//! on this device, so gaps between them would show how much happens in other projects. A line's id is
//! its clock instead. A computer has another id in each project, on lines and in clocks, so someone
//! who is in two of them can't tell that both are on one computer.
//!
//! Who made a change is who signed it, never what a line says. Someone who joined with a computer of
//! their own is changed only by themselves, and whether they are in comes from the member list. A
//! comment is made, edited, and deleted only by its author, so nobody passes on someone else's, except
//! in the copy for people who join.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use super::circle::Circle;
use super::{clash, files, shared};
use crate::apply::{self, Line, Refusal, Shown, Summary, Unreadable};
use crate::comments;
use crate::db;
use crate::discard;
use crate::error::CoreError;
use crate::feed;
use crate::model::normalized_key;

/// A kind of item that travels, with its fields.
struct Kind {
    entity: &'static str,
    /// Set once, with the row.
    fixed: &'static [&'static str],
    /// Can be changed later.
    open: &'static [&'static str],
    /// Known, and never sent or taken in.
    home: &'static [&'static str],
}

static KINDS: [Kind; 11] = [
    Kind {
        entity: "project",
        fixed: &["id", "created_at"],
        open: &["name", "notes", "key", "icon", "color"],
        // Putting a project away or giving it a theme is each person's own choice.
        home: &["archived", "sort_order", "theme_colors", "theme_mode", "theme_intensity", "theme_grain"],
    },
    Kind { entity: "lane", fixed: &["id", "project_id"], open: &["name", "status", "sort_order"], home: &[] },
    Kind { entity: "label", fixed: &["id", "project_id"], open: &["name", "color", "sort_order"], home: &[] },
    Kind {
        entity: "cycle",
        fixed: &["id", "project_id"],
        open: &["name", "start_date", "end_date", "sort_order"],
        home: &[],
    },
    Kind {
        entity: "module",
        fixed: &["id", "project_id"],
        open: &["name", "description", "sort_order", "archived"],
        home: &[],
    },
    Kind {
        entity: "member",
        fixed: &["id", "project_id", "created_at"],
        open: &["name", "color", "icon", "state"],
        home: &["is_me"],
    },
    Kind {
        entity: "task",
        fixed: &["id", "project_id", "created_at", "sort_order"],
        open: &[
            "lane_id",
            "number",
            "title",
            "notes",
            "status",
            "priority",
            "due_date",
            "repeat_rule",
            "repeat_source",
            "map_position",
            "repeat_anchor",
            "completed_at",
            "commit_id",
            "commit_date",
            "label_ids",
            "kind",
            "cycle_id",
            "module_id",
            "archived_at",
        ],
        // The assignee is a kind of its own. The parent stays here until it is decided how one travels when
        // two people set it at once, or when only one of the two tasks is in the project.
        home: &["agent", "agent_session", "agent_claim", "assignee_id", "parent_id"],
    },
    Kind { entity: "assignee", fixed: &[], open: &["member_id"], home: &[] },
    Kind {
        entity: "comment",
        fixed: &["id", "project_id", "task_id", "member_id", "actor", "created_at"],
        open: &["text", "edited_at"],
        home: &[],
    },
    // Made and removed, never changed, like links. The file itself travels apart (`files`).
    Kind {
        entity: "attachment",
        fixed: &["id", "task_id", "filename", "storage_key", "size_bytes", "created_at", "file", "key", "hash"],
        open: &[],
        home: &[],
    },
    Kind {
        entity: "link",
        fixed: &["id", "source_item", "kind", "target_item", "target_ref", "created_at"],
        open: &[],
        home: &[],
    },
];

/// Kinds that never travel: pins are personal, and an outside link carries a connector's own notes
/// about someone's account. How long someone worked is theirs to tell.
#[cfg(test)]
const HOME_KINDS: [&str; 3] = ["pin", "outside", "time"];

/// Orders that travel. The order of projects and of pins is personal.
const ORDERS: [(&str, &str); 2] = [("project", "lanes"), ("lane", "tasks")];

const MAX_WAITING: i64 = 20_000;
const MAX_WAITING_LENGTH: usize = 256 * 1024;
const MAX_ACTOR: usize = 64;
const MAX_ID: usize = 200;

fn kind(entity: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.entity == entity)
}

impl Kind {
    fn travels(&self, field: &str) -> bool {
        self.fixed.contains(&field) || self.open.contains(&field)
    }

    fn can_archive(&self) -> bool {
        self.open.contains(&"archived") || self.open.contains(&"archived_at")
    }
}

// MARK: Where a row really is

/// The project a row is in, by the row itself. `None` when it isn't here, and for a link that can't
/// travel: one to an item of another project, or to a file on this device.
fn home(conn: &Connection, entity: &str, id: &str) -> Result<Option<String>, CoreError> {
    let sql = match entity {
        "project" => "SELECT id FROM project WHERE id = ?1",
        "lane" => "SELECT project_id FROM lane WHERE id = ?1",
        "label" => "SELECT project_id FROM label WHERE id = ?1",
        "cycle" => "SELECT project_id FROM cycle WHERE id = ?1",
        "module" => "SELECT project_id FROM module WHERE id = ?1",
        "member" => "SELECT project_id FROM member WHERE id = ?1",
        "task" | "assignee" => "SELECT project_id FROM task WHERE id = ?1",
        // One that was written before its task came here stays home.
        "comment" => {
            "SELECT comment.project_id FROM comment JOIN task ON task.id = comment.task_id
             WHERE comment.id = ?1 AND task.project_id = comment.project_id"
        }
        "attachment" => {
            "SELECT task.project_id FROM attachment JOIN task ON task.id = attachment.task_id WHERE attachment.id = ?1"
        }
        "link" => {
            "SELECT source.project_id FROM item_link link
             JOIN task source ON source.id = link.source_item
             LEFT JOIN task target ON target.id = link.target_item
             WHERE link.id = ?1 AND (target.project_id = source.project_id
                OR (link.target_item IS NULL AND (link.target_ref LIKE 'https://%' OR link.target_ref LIKE 'http://%')))"
        }
        _ => return Ok(None),
    };
    Ok(conn.prepare_cached(sql)?.query_row([id], |row| row.get(0)).optional()?)
}

fn is_in(conn: &Connection, project_id: &str, entity: &str, id: &str) -> Result<bool, CoreError> {
    Ok(home(conn, entity, id)?.as_deref() == Some(project_id))
}

/// What a field points at.
fn points_at(field: &str) -> Option<&'static str> {
    Some(match field {
        "lane_id" => "lane",
        "module_id" => "module",
        "cycle_id" => "cycle",
        "member_id" => "member",
        "label_ids" => "label",
        "source_item" | "target_item" | "task_id" => "task",
        _ => return None,
    })
}

/// Whether the value names something that is here, in another project.
fn is_foreign(conn: &Connection, project_id: &str, field: &str, value: &Value) -> Result<bool, CoreError> {
    let Some(entity) = points_at(field) else { return Ok(false) };
    let ids = match value {
        Value::Array(ids) => ids.iter().filter_map(Value::as_str).collect(),
        other => other.as_str().into_iter().collect::<Vec<_>>(),
    };
    for id in ids {
        if home(conn, entity, id)?.is_some_and(|home| home != project_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

// MARK: Out

/// Change lines ready to encrypt and send, and what to remember once they are stored.
#[derive(Debug, Default)]
pub struct Batch {
    pub lines: Vec<Value>,
    /// The place in the feed it reaches.
    through: i64,
    /// Rows the others have after this: up to which feed row, or `None` when it's gone for them.
    rows: HashMap<(String, String), Option<i64>>,
    /// Rows that came from another project, with the clock of that move.
    moved: Vec<(String, String, String)>,
}

impl Batch {
    /// What to remember, without the lines, to keep until the batch is stored.
    pub(super) fn told(&self) -> Value {
        let rows: Vec<_> = self.rows.iter().map(|((entity, id), seq)| (entity, id, seq)).collect();
        json!({"through": self.through, "rows": rows, "moved": self.moved})
    }

    pub(super) fn from_told(told: Value) -> Result<Self, CoreError> {
        type Told = (i64, Vec<(String, String, Option<i64>)>, Vec<(String, String, String)>);
        let parts = json!([told["through"], told["rows"], told["moved"]]);
        let (through, rows, moved): Told = apply::from_value(parts, "batch")?;
        Ok(Self {
            lines: Vec::new(),
            through,
            rows: rows.into_iter().map(|(entity, id, seq)| ((entity, id), seq)).collect(),
            moved,
        })
    }
}

impl Circle {
    /// A clock as the project knows it. Edits by anyone who isn't in it with a computer were made
    /// here, or on another device of the same person before the project was shared.
    fn clock(&self, clock: &str) -> String {
        match clock.rsplit_once('-') {
            Some((time, device)) if !self.computers.contains_key(device) => format!("{time}-{}", self.me),
            _ => clock.to_string(),
        }
    }

    /// This device's person in the project.
    fn person(&self) -> &str {
        self.computers.get(&self.me).map(String::as_str).unwrap_or_default()
    }
}

/// The row a line is about. An assignee is part of its task.
fn row_key(entity: &str, id: &str) -> (String, String) {
    (if entity == "assignee" { "task" } else { entity }.to_string(), id.to_string())
}

struct Outgoing<'a> {
    conn: &'a Connection,
    circle: &'a Circle,
    project_id: &'a str,
    /// This device's newest clock, for lines that aren't one edit.
    clock: String,
    latest: i64,
    /// For people who join: also what others wrote.
    whole: bool,
    batch: Batch,
}

impl<'a> Outgoing<'a> {
    fn new(conn: &'a Connection, circle: &'a Circle) -> Result<Self, CoreError> {
        let clock: String = conn.query_row("SELECT clock FROM device", [], |row| row.get(0))?;
        let clock = if clock.is_empty() { format!("{:013}-0000-{}", 0, circle.me) } else { circle.clock(&clock) };
        let latest = feed::latest(conn)?;
        let batch = Batch { through: latest, ..Batch::default() };
        Ok(Self { conn, circle, project_id: &circle.project_id, clock, latest, whole: false, batch })
    }

    fn known(&self, key: &(String, String)) -> Result<Option<i64>, CoreError> {
        if let Some(known) = self.batch.rows.get(key) {
            return Ok(*known);
        }
        Ok(self
            .conn
            .prepare_cached("SELECT seq FROM share_row WHERE project_id = ?1 AND entity = ?2 AND entity_id = ?3")?
            .query_row(params![self.project_id, key.0, key.1], |row| row.get(0))
            .optional()?)
    }

    fn change(&mut self, seq: i64, line: &Line) -> Result<(), CoreError> {
        let Some(kind) = kind(&line.entity) else { return Ok(()) };
        let key = row_key(&line.entity, &line.entity_id);
        let known = self.known(&key)?;
        if line.entity == "comment" {
            if comments::author(self.conn, &key.1)?.as_deref() != Some(self.circle.person()) {
                return Ok(());
            }
            // Its task was deleted here, not the comment: the others have both, unless they never heard
            // of the task.
            if !apply::exists(self.conn, "comment", &key.1)? && !comments::was_deleted(self.conn, &key.1)? {
                let task = row_key("task", line.new["task_id"].as_str().unwrap_or_default());
                let may = match known {
                    Some(known) => seq > known,
                    None => line.op == "create" && self.known(&task)?.is_some(),
                };
                if may
                    && line.project_id == self.project_id
                    && let Some(new) = self.allowed(kind, line)?
                {
                    self.batch.rows.insert(key, Some(seq));
                    self.push(line, new);
                }
                return Ok(());
            }
        }
        if !is_in(self.conn, self.project_id, &line.entity, &line.entity_id)? {
            let Some(known) = known else { return Ok(()) };
            // Edits to a task that was deleted since still count, should someone bring it back.
            if key.0 == "task" && line.op != "delete" && !apply::exists(self.conn, "task", &key.1)? {
                if seq > known
                    && line.project_id == self.project_id
                    && let Some(new) = self.allowed(kind, line)?
                {
                    self.push(line, new);
                }
                return Ok(());
            }
            return self.gone(&key, line.at);
        }
        if known.is_some_and(|known| seq <= known) {
            return Ok(());
        }
        // Both ends go first; the link then goes with the second of them.
        if line.entity == "link" && !self.ends_known(&line.entity_id)? {
            return Ok(());
        }
        let moved = line.op == "set" && line.field == "project_id";
        let made_here = line.op == "create" && line.project_id == self.project_id;
        if moved || (known.is_none() && !made_here) {
            return self.copy(&key.0, &key.1);
        }
        if line.project_id != self.project_id {
            return Ok(());
        }
        let Some(new) = self.allowed(kind, line)? else {
            // A new row that names something of another project by now: the row itself doesn't.
            return if known.is_none() { self.copy(&key.0, &key.1) } else { Ok(()) };
        };
        if known.is_none() {
            self.batch.rows.insert(key, Some(seq));
        }
        self.push(line, new);
        // Whoever deleted the task doesn't have it any more, so all of it comes with this.
        if line.op == "restore" && line.entity == "task" {
            for link in db::item_links(self.conn, Some(&line.entity_id))? {
                self.batch.rows.insert(row_key("link", &link.id), None);
            }
            for file in files::offered(self.conn, &line.entity_id)? {
                self.batch.rows.insert(row_key("attachment", &file), None);
            }
            self.copy("task", &line.entity_id)?;
        }
        Ok(())
    }

    fn push(&mut self, line: &Line, new: Value) {
        let mut out = self.line(&self.circle.clock(&line.clock), "", line.at, &line.entity, &line.entity_id, &line.op);
        out["actor"] = json!(line.actor);
        if !line.field.is_empty() {
            out["field"] = json!(line.field);
        }
        if !new.is_null() || line.op == "set" {
            out["new"] = new;
        }
        self.batch.lines.push(out);
    }

    /// What of a line's new value may go out, or `None` when nothing of the line may.
    fn allowed(&self, kind: &Kind, line: &Line) -> Result<Option<Value>, CoreError> {
        // Someone who joined speaks for themselves, and the member list says whether they are in.
        if kind.entity == "member"
            && line.op != "create"
            && self.circle.people.contains_key(&line.entity_id)
            && (line.field == "state" || line.entity_id != self.circle.person())
        {
            return Ok(None);
        }
        Ok(match line.op.as_str() {
            "create" => {
                let mut row = line.new.as_object().cloned().unwrap_or_default();
                row.retain(|field, _| kind.travels(field));
                for (field, value) in &row {
                    if is_foreign(self.conn, self.project_id, field, value)? {
                        return Ok(None);
                    }
                }
                if kind.entity == "project" {
                    row.insert("sort_order".into(), json!(0));
                }
                Some(Value::Object(row))
            }
            "set" if kind.open.contains(&line.field.as_str()) => {
                (!is_foreign(self.conn, self.project_id, &line.field, &line.new)?).then(|| line.new.clone())
            }
            "archive" | "restore" if kind.can_archive() => Some(Value::Null),
            "delete" if kind.entity != "project" => Some(Value::Null),
            "order" => match ORDERS.iter().find(|order| **order == (kind.entity, line.field.as_str())) {
                Some((_, field)) => {
                    let entity = if *field == "lanes" { "lane" } else { "task" };
                    let mut ids = Vec::new();
                    for id in line.new.as_array().into_iter().flatten().filter_map(Value::as_str) {
                        // One that was deleted since keeps its place, should it come back.
                        if is_in(self.conn, self.project_id, entity, id)? || self.known(&row_key(entity, id))?.is_some()
                        {
                            ids.push(id);
                        }
                    }
                    Some(json!(ids))
                }
                None => None,
            },
            _ => None,
        })
    }

    fn line(&self, clock: &str, part: &str, at: i64, entity: &str, id: &str, op: &str) -> Value {
        json!({
            "id": format!("{clock}{part}"),
            "clock": clock,
            "at": at,
            "device": self.circle.me,
            "actor": "",
            "entity": entity,
            "entity_id": id,
            "project_id": self.project_id,
            "op": op,
        })
    }

    /// The row left the project or was deleted; which of the two stays here.
    fn gone(&mut self, key: &(String, String), at: i64) -> Result<(), CoreError> {
        let last = self.circle.clock(&feed::current_clock(self.conn, &key.0, &key.1, "")?);
        let clock = if last.ends_with(&self.circle.me) { last } else { self.clock.clone() };
        let line = self.line(&clock, "/gone", at, &key.0, &key.1, "delete");
        self.batch.lines.push(line);
        self.batch.rows.insert(key.clone(), None);
        // Should it come back, its files come with it.
        if key.0 == "task" {
            for file in db::attachments(self.conn, Some(&key.1))? {
                self.batch.rows.insert(row_key("attachment", &file.id), None);
            }
        }
        Ok(())
    }

    fn ends_known(&self, link_id: &str) -> Result<bool, CoreError> {
        let link = db::item_link(self.conn, link_id)?;
        for end in [Some(link.source_item), link.target_item].into_iter().flatten() {
            if self.known(&row_key("task", &end))?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The row as it is now, with when each of its fields was set and nothing about its past.
    fn copy(&mut self, entity: &str, id: &str) -> Result<(), CoreError> {
        let Some(kind) = kind(entity) else { return Ok(()) };
        let mut row = apply::row_map(self.conn, entity, id)?;
        row.retain(|field, _| kind.travels(field));
        let mut labels = Vec::new();
        for label in row.remove("label_ids").iter().filter_map(Value::as_array).flatten().filter_map(Value::as_str) {
            if is_in(self.conn, self.project_id, "label", label)? {
                labels.push(label.to_string());
            }
        }
        labels.sort();
        for field in ["module_id", "cycle_id"] {
            if let Some(value) = row.get_mut(field)
                && is_foreign(self.conn, self.project_id, field, value)?
            {
                *value = Value::Null;
            }
        }
        if is_foreign(self.conn, self.project_id, "lane_id", row.get("lane_id").unwrap_or(&Value::Null))? {
            return Ok(());
        }
        // The row is copied as it is now, so what it names can be newer than what the others have.
        if entity == "task" {
            let named = ["lane_id", "module_id", "cycle_id"].map(|field| (points_at(field), row.get(field)));
            let mut named: Vec<(String, String)> = named
                .into_iter()
                .filter_map(|(entity, id)| Some((entity?.to_string(), id?.as_str()?.to_string())))
                .collect();
            named.extend(labels.iter().map(|label| ("label".to_string(), label.clone())));
            let member = apply::row_map(self.conn, "assignee", id)?.remove("member_id");
            named.extend(member.iter().filter_map(|id| Some(("member".to_string(), id.as_str()?.to_string()))));
            for key in named {
                if self.known(&key)?.is_none() && is_in(self.conn, self.project_id, &key.0, &key.1)? {
                    self.copy(&key.0, &key.1)?;
                }
            }
        }
        let mut clocks = self.clocks(entity, id)?;
        if let Some(moved) = clocks.remove("project_id") {
            self.batch.moved.push((entity.into(), id.into(), moved.clone()));
            let whole = clocks.entry(String::new()).or_default();
            *whole = moved.max(whole.clone());
        }
        if entity == "project" {
            row.insert("sort_order".into(), json!(0));
            row.insert("key".into(), self.project_key(&row)?);
        }
        let label_clock = clocks.remove("label_ids").unwrap_or_default();
        clocks.retain(|key, _| key.is_empty() || kind.travels(key) || (key == "archived" && kind.can_archive()));
        // Its labels are at least as new as the row itself, like every field of it.
        let whole = clocks.entry(String::new()).or_default().clone();
        let at = row.get("created_at").and_then(Value::as_i64).unwrap_or_default();
        let part = format!("/{entity}/{id}");
        let clock = self.clock.clone();
        let mut line = self.line(&clock, &part, at, entity, id, "create");
        line["new"] = Value::Object(row);
        line["clocks"] = json!(clocks);
        self.batch.lines.push(line);
        self.batch.rows.insert(row_key(entity, id), Some(self.latest));
        if entity != "task" {
            return Ok(());
        }

        if !labels.is_empty() || !label_clock.is_empty() {
            self.copy_part(
                at,
                ("task", id),
                "set",
                "label_ids",
                json!(labels),
                &[("", &whole), ("label_ids", &label_clock)],
            );
        }
        let assigned = self.clocks("assignee", id)?.remove("member_id").unwrap_or_default();
        let member = apply::row_map(self.conn, "assignee", id)?.remove("member_id").unwrap_or(Value::Null);
        let foreign = is_foreign(self.conn, self.project_id, "member_id", &member)?;
        if !foreign && (!member.is_null() || !assigned.is_empty()) {
            self.copy_part(at, ("assignee", id), "set", "member_id", member, &[("member_id", &assigned)]);
        }
        for link in db::item_links(self.conn, Some(id))? {
            let key = row_key("link", &link.id);
            if self.known(&key)?.is_none()
                && is_in(self.conn, self.project_id, "link", &link.id)?
                && self.ends_known(&link.id)?
            {
                self.copy("link", &link.id)?;
            }
        }
        for file in files::offered(self.conn, id)? {
            if self.known(&row_key("attachment", &file))?.is_none() {
                self.copy("attachment", &file)?;
            }
        }
        for comment in comments::rows(self.conn, Some(id))? {
            let may = self.whole || comment.member_id == self.circle.person();
            if may
                && self.known(&row_key("comment", &comment.id))?.is_none()
                && is_in(self.conn, self.project_id, "comment", &comment.id)?
            {
                self.copy("comment", &comment.id)?;
            }
        }
        Ok(())
    }

    fn copy_part(&mut self, at: i64, row: (&str, &str), op: &str, field: &str, new: Value, clocks: &[(&str, &String)]) {
        let part = format!("/{}/{}/{field}", row.0, row.1);
        let mut line = self.line(&self.clock, &part, at, row.0, row.1, op);
        line["field"] = json!(field);
        line["new"] = new;
        line["clocks"] = json!(clocks.iter().copied().collect::<BTreeMap<_, _>>());
        self.batch.lines.push(line);
    }

    fn clocks(&self, entity: &str, id: &str) -> Result<BTreeMap<String, String>, CoreError> {
        let mut statement =
            self.conn.prepare_cached("SELECT field, clock FROM field_clock WHERE entity = ?1 AND entity_id = ?2")?;
        let rows = statement.query_map([entity, id], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
        Ok(rows.map(|row| row.map(|(field, clock)| (field, self.circle.clock(&clock)))).collect::<Result<_, _>>()?)
    }

    /// The key people chose. The one here can end in a number because another project on this device
    /// has the same key, which is nobody's business.
    fn project_key(&self, row: &Map<String, Value>) -> Result<Value, CoreError> {
        let chosen: Option<String> = self
            .conn
            .query_row(
                "SELECT CASE op WHEN 'create' THEN json_extract(new, '$.key') ELSE json_extract(new, '$') END
                 FROM change_feed WHERE entity = 'project' AND entity_id = ?1
                   AND (op = 'create' OR (op = 'set' AND field = 'key')) ORDER BY clock DESC LIMIT 1",
                [self.project_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(chosen.map(Value::from).or_else(|| row.get("key").cloned()).unwrap_or(json!("")))
    }

    /// An order as it was made. What it doesn't name has its place by age, on every computer.
    fn chosen_order(&self, entity: &str, id: &str, field: &str, of: &str) -> Result<Vec<String>, CoreError> {
        let mut ids = newest_order(self.conn, self.circle, entity, id, field)?;
        let mut here = Vec::new();
        for id in ids.drain(..) {
            if is_in(self.conn, self.project_id, of, &id)? {
                here.push(id);
            }
        }
        Ok(here)
    }

    fn rows(&self, sql: &str) -> Result<Vec<String>, CoreError> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map([self.project_id], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// The whole project as it is now, for people who weren't there. Projects can be older than the
/// feed, so it's read from the rows themselves.
pub(super) fn starting_copy(conn: &Connection, circle: &Circle) -> Result<Batch, CoreError> {
    let project_id = circle.project_id.as_str();
    let mut out = Outgoing { whole: true, ..Outgoing::new(conn, circle)? };
    // Every row again, whatever the others have: whoever gets this may have nothing.
    let known: Vec<(String, String)> = conn
        .prepare("SELECT entity, entity_id FROM share_row WHERE project_id = ?1")?
        .query_map([project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    out.batch.rows.extend(known.into_iter().map(|key| (key, None)));
    for (entity, sql) in [
        ("project", "SELECT id FROM project WHERE id = ?1"),
        ("lane", "SELECT id FROM lane WHERE project_id = ?1 ORDER BY sort_order, id"),
        ("label", "SELECT id FROM label WHERE project_id = ?1 ORDER BY sort_order, id"),
        ("cycle", "SELECT id FROM cycle WHERE project_id = ?1 ORDER BY sort_order, id"),
        ("module", "SELECT id FROM module WHERE project_id = ?1 ORDER BY sort_order, id"),
        ("member", "SELECT id FROM member WHERE project_id = ?1 ORDER BY created_at, id"),
        ("task", "SELECT id FROM task WHERE project_id = ?1 ORDER BY number, id"),
    ] {
        for id in out.rows(sql)? {
            out.copy(entity, &id)?;
        }
    }
    // The rows carry their places; this says when they were put there.
    if let Some(clock) = out.clocks("project", project_id)?.remove("lanes") {
        let ids = out.chosen_order("project", project_id, "lanes", "lane")?;
        out.copy_part(0, ("project", project_id), "order", "lanes", json!(ids), &[("lanes", &clock)]);
    }
    for lane in out.rows("SELECT id FROM lane WHERE project_id = ?1 ORDER BY sort_order, id")? {
        if let Some(clock) = out.clocks("lane", &lane)?.remove("tasks") {
            let ids = out.chosen_order("lane", &lane, "tasks", "task")?;
            out.copy_part(0, ("lane", &lane), "order", "tasks", json!(ids), &[("tasks", &clock)]);
        }
    }
    Ok(out.batch)
}

/// What changed here since the last batch that was `sent`.
pub(super) fn going_out(conn: &Connection, circle: &Circle, limit: u32) -> Result<Batch, CoreError> {
    let project_id = circle.project_id.as_str();
    let share = shared(conn, project_id)?;
    let mut out = Outgoing::new(conn, circle)?;
    // Deleting the project here is leaving it, not deleting it for everyone.
    if !db::project_exists(conn, project_id)? {
        return Ok(Batch { through: share.place, ..Batch::default() });
    }
    let ours = discard::lines(
        conn,
        "seq > ?1 AND origin = '' AND device = ?2 ORDER BY seq LIMIT ?3",
        params![share.place, db::device_id(conn)?, limit],
    )?;
    if ours.len() as u64 == u64::from(limit) {
        out.batch.through = ours.last().map_or(share.place, |(seq, _)| *seq);
    }
    for (seq, line) in &ours {
        out.change(*seq, line)?;
    }
    Ok(out.batch)
}

/// Remembers what a stored batch told the others.
pub(super) fn sent(conn: &Connection, project_id: &str, batch: &Batch) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE share_project SET place = MAX(place, ?2) WHERE project_id = ?1",
        params![project_id, batch.through],
    )?;
    for ((entity, id), seq) in &batch.rows {
        match seq {
            Some(seq) => conn
                .prepare_cached(
                    "INSERT OR REPLACE INTO share_row (project_id, entity, entity_id, seq) VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![project_id, entity, id, seq])?,
            None => conn
                .prepare_cached("DELETE FROM share_row WHERE project_id = ?1 AND entity = ?2 AND entity_id = ?3")?
                .execute(params![project_id, entity, id])?,
        };
    }
    // The others count a row that moved in from that moment, so this device does too.
    for (entity, id, clock) in &batch.moved {
        feed::bump_clock(conn, entity, id, "", clock)?;
    }
    Ok(())
}

// MARK: In

/// Why a line was turned away. No reason says anything about what is on this device beyond the
/// shared project: a row of another project and one that doesn't exist read the same.
enum Turned {
    Refused(String),
    /// Kept until Mugen is updated here.
    Waiting(String),
    /// Kept in silence until its task is here again: someone deleted it on this computer.
    Later,
    /// Nothing to say about it: it's right, and not this sender's to decide.
    Skipped,
}

fn refused<T>(reason: &str) -> Result<T, Turned> {
    Err(Turned::Refused(reason.into()))
}

const OUTSIDE: &str = "This change is about something outside the shared project.";
const HOME: &str = "This kind of change isn't shared.";

/// Lines from one computer, whose signature was checked, for one shared project. Every line is
/// applied or turned away on its own. In a `copy` the sender passes on what others made.
pub(super) fn coming_in(
    conn: &Connection,
    circle: &Circle,
    from: &str,
    lines: &[Value],
    copy: bool,
) -> Result<Summary, CoreError> {
    let project_id = circle.project_id.as_str();
    let share = shared(conn, project_id)?;
    if share.arrived && !db::project_exists(conn, project_id)? {
        return Err(CoreError::invalid("This project isn't on this device any more."));
    }
    let device = db::device_id(conn)?;
    let mut summary = Summary::default();
    for value in lines {
        one(conn, circle, &device, from, value, copy, &mut summary)?;
    }
    // Those of a starting copy are about rows that come with it. An edit of a comment waits for the
    // comment, which can wait for its task.
    for _ in 0..3 {
        let ready = take_waiting(conn, circle)?;
        if ready.is_empty() {
            break;
        }
        for value in ready {
            let from = value["device"].as_str().unwrap_or_default().to_string();
            one(conn, circle, &device, &from, &value, false, &mut summary)?;
        }
    }
    settle_numbers(conn, circle, &mut summary)?;
    if !share.arrived && db::project_exists(conn, project_id)? {
        conn.execute("UPDATE share_project SET arrived = 1 WHERE project_id = ?1", [project_id])?;
    }
    Ok(summary)
}

fn one(
    conn: &Connection,
    circle: &Circle,
    device: &str,
    from: &str,
    value: &Value,
    copy: bool,
    summary: &mut Summary,
) -> Result<(), CoreError> {
    let project_id = circle.project_id.as_str();
    let judged = match judge(conn, circle, from, value, copy)? {
        Ok(line) if copy => Ok(Line { member: String::new(), ..line }),
        Ok(line) => meet_deletes(conn, circle, line)?,
        Err(turned) => Err(turned),
    };
    let line = match judged {
        Ok(line) => line,
        Err(Turned::Later) => {
            let id: String = value["id"].as_str().unwrap_or_default().chars().take(MAX_ID).collect();
            summary.skipped += 1;
            return keep_waiting(conn, project_id, &id, value);
        }
        Err(Turned::Skipped) => {
            summary.skipped += 1;
            return Ok(());
        }
        Err(turned) => {
            let id: String = value["id"].as_str().unwrap_or_default().chars().take(MAX_ID).collect();
            let reason = match turned {
                Turned::Skipped | Turned::Later => String::new(),
                Turned::Refused(reason) => reason,
                Turned::Waiting(reason) => {
                    keep_waiting(conn, project_id, &id, value)?;
                    format!("{reason} It's kept until Mugen is updated here.")
                }
            };
            keep_reason(conn, project_id, from, &id, &reason)?;
            summary.refused += 1;
            summary.refusals.push(Refusal { id, reason });
            return Ok(());
        }
    };
    let is_new = line.op == "create" && !apply::exists(conn, &line.entity, &line.entity_id)?;
    settle_ties(conn, circle, &line)?;
    // A new number it may get here is news to the others.
    let before = feed::latest(conn)?;
    let (applied, older) = (summary.applied, summary.older);
    let meets = if copy { None } else { clash::before(conn, circle, &line, shared(conn, project_id)?.place)? };
    let comes_back = is_new && line.entity == "task" && !feed::whole_clock(conn, "task", &line.entity_id)?.is_empty();
    apply::take(conn, device, &line, summary)?;
    if let Some(meets) = meets.filter(|_| summary.applied > applied || summary.older > older) {
        clash::after(conn, &line, &meets, summary.older > older)?;
    }
    if value["op"] == "delete" && line.op == "archive" && summary.applied > applied {
        apply::record(conn, &line, "applied", Shown::text("deleted", "", ""), "Kept here as archived.")?;
    }
    if comes_back && apply::exists(conn, "task", &line.entity_id)? {
        catch_up(conn, circle, &line.entity_id, summary)?;
    }
    if is_new && is_in(conn, project_id, &line.entity, &line.entity_id)? {
        // The others have it: from here on, changes to it are enough.
        conn.prepare_cached(
            "INSERT OR IGNORE INTO share_row (project_id, entity, entity_id, seq) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![project_id, line.entity, line.entity_id, before])?;
    }
    Ok(())
}

/// Changes meet deletes in another order on every computer, and the board has to end the same. So a
/// deleted task is an archived one with whatever else was changed, a deleted label or module is on no
/// task, and a deleted lane's tasks are in the backlog.
fn meet_deletes(conn: &Connection, circle: &Circle, mut line: Line) -> Result<Result<Line, Turned>, CoreError> {
    line.shared = true;
    if line.entity == "comment" {
        return Ok(Ok(line));
    }
    let is_task = ["task", "assignee"].contains(&line.entity.as_str());
    if !apply::exists(conn, &line.entity, &line.entity_id)? && !["create", "delete"].contains(&line.op.as_str()) {
        if is_task {
            return Ok(Err(Turned::Later));
        }
        if !feed::whole_clock(conn, &line.entity, &line.entity_id)?.is_empty() {
            return Ok(Err(Turned::Skipped));
        }
    }
    if line.entity != "task" {
        return Ok(Ok(line));
    }
    if line.op == "delete" && apply::exists(conn, "task", &line.entity_id)? {
        line.op = "archive".into();
    }
    let is_set = line.op == "set";
    if is_set && line.field == "status" {
        // It follows the lane the task is in here, which can be another one by now.
        line.new = json!(db::task(conn, &line.entity_id)?.status);
    }
    for field in ["lane_id", "module_id", "cycle_id", "label_ids"] {
        let value = if is_set && line.field == field { Some(&mut line.new) } else { None };
        let value = if line.op == "create" { line.new.get_mut(field) } else { value };
        let (Some(value), Some(entity)) = (value, points_at(field)) else { continue };
        if let Value::Array(ids) = value {
            let mut left = Vec::new();
            for id in ids.drain(..) {
                if apply::exists(conn, entity, id.as_str().unwrap_or_default())? {
                    left.push(id);
                }
            }
            *ids = left;
        } else if let Some(id) = value.as_str()
            && !apply::exists(conn, entity, id)?
        {
            *value = if entity == "lane" { json!(db::backlog(conn, &circle.project_id)?.id) } else { Value::Null };
        }
    }
    Ok(Ok(line))
}

/// A task that was deleted here is back, as whoever restored it had it. Edits this computer has and
/// they didn't went with the task; the feed still knows them.
fn catch_up(conn: &Connection, circle: &Circle, task: &str, summary: &mut Summary) -> Result<(), CoreError> {
    let edits = discard::lines(
        conn,
        "entity IN ('task', 'assignee') AND entity_id = ?1 AND op = 'set' ORDER BY clock",
        params![task],
    )?;
    for (_, line) in edits {
        let clock = circle.clock(&line.clock);
        let travels = kind(&line.entity).is_some_and(|kind| kind.open.contains(&line.field.as_str()));
        if !travels || clock <= feed::current_clock(conn, &line.entity, task, &line.field)? {
            continue;
        }
        let line = Line { project_id: circle.project_id.clone(), clock, ..line };
        if let Ok(line) = meet_deletes(conn, circle, line)? {
            match apply::set(conn, &line, summary) {
                // It no longer fits, like any change that comes too late.
                Err(CoreError::InvalidInput { .. } | CoreError::NotFound { .. }) => continue,
                done => done?,
            }
            feed::bump_clock(conn, &line.entity, task, &line.field, &line.clock)?;
        }
    }
    // Files someone attached, and whoever restored it hadn't heard of. One of this computer that never
    // went out was deleted with the task before anyone knew of it.
    let attached = discard::lines(
        conn,
        "entity = 'attachment' AND op = 'create' AND json_extract(new, '$.task_id') = ?1 ORDER BY clock DESC",
        params![task],
    )?;
    for (_, line) in attached {
        let removed: bool = conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM change_feed WHERE entity = 'attachment' AND entity_id = ?1 AND op = 'delete')",
            )?
            .query_row([&line.entity_id], |row| row.get(0))?;
        let told: bool = conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM share_row WHERE project_id = ?1 AND entity = 'attachment' AND entity_id = ?2)",
            )?
            .query_row([&circle.project_id, &line.entity_id], |row| row.get(0))?;
        if told
            && line.project_id == circle.project_id
            && !removed
            && !apply::exists(conn, "attachment", &line.entity_id)?
        {
            apply::create(conn, &line, summary)?;
        }
    }
    // Its comments went with it here, and nobody else sends them again but their authors.
    let written = discard::lines(
        conn,
        "entity = 'comment' AND op = 'create' AND json_extract(new, '$.task_id') = ?1 ORDER BY clock DESC",
        params![task],
    )?;
    for (_, line) in written {
        let id = line.entity_id.clone();
        if line.project_id != circle.project_id
            || apply::exists(conn, "comment", &id)?
            || comments::was_deleted(conn, &id)?
        {
            continue;
        }
        apply::create(conn, &line, summary)?;
        // As it was: the edits that won, or what the row itself says.
        let edits = discard::lines(conn, "entity = 'comment' AND entity_id = ?1 AND op = 'set'", params![id])?;
        for (_, edit) in edits {
            let won = feed::current_clock(conn, "comment", &id, &edit.field)?;
            if circle.clock(&edit.clock) == circle.clock(&won) {
                apply::set(conn, &edit, summary)?;
            }
        }
    }
    Ok(())
}

/// Two people who made a task at the same moment gave it the same number. The older task keeps it.
/// The computer that gave the other its number gives it a new one, and nobody else does; for one
/// that has left the project, the first of those that are in.
fn settle_numbers(conn: &Connection, circle: &Circle, summary: &mut Summary) -> Result<(), CoreError> {
    let shared: Vec<(String, i64)> = conn
        .prepare_cached(
            "SELECT id, number FROM task WHERE project_id = ?1 AND number IN
                 (SELECT number FROM task WHERE project_id = ?1 GROUP BY number HAVING COUNT(*) > 1)
             ORDER BY number, created_at, id",
        )?
        .query_map([&circle.project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for pair in shared.windows(2).filter(|pair| pair[0].1 == pair[1].1) {
        let id = &pair[1].0;
        let given = circle.clock(&feed::current_clock(conn, "task", id, "number")?);
        let giver = given.rsplit_once('-').map(|(_, computer)| computer.to_string());
        let giver = giver.filter(|computer| circle.current.contains(computer)).or(circle.current.first().cloned());
        if giver.as_ref() == Some(&circle.me) {
            apply::renumber(conn, id, summary)?;
        }
    }
    Ok(())
}

/// What everyone's computer works out by itself after changes came in.
pub(super) fn settle(conn: &Connection, circle: &Circle) -> Result<(), CoreError> {
    settle_numbers(conn, circle, &mut Summary::default())?;
    settle_orders(conn, circle)
}

/// Puts lanes and tasks in the order everyone sees: the newest one someone made, then what it doesn't
/// name by age. `apply` leaves those where they were, which is another place on every computer.
fn settle_orders(conn: &Connection, circle: &Circle) -> Result<(), CoreError> {
    let project_id = circle.project_id.as_str();
    let ids = |sql: &str, id: &str| -> Result<Vec<String>, CoreError> {
        Ok(conn.prepare_cached(sql)?.query_map([id], |row| row.get(0))?.collect::<Result<_, _>>()?)
    };
    let in_order = |entity: &str, id: &str, field: &str, rest: Vec<String>| -> Result<Vec<String>, CoreError> {
        let wanted = newest_order(conn, circle, entity, id, field)?;
        let mut all: Vec<String> = wanted.into_iter().filter(|id| rest.contains(id)).collect();
        all.extend(rest.into_iter().filter(|id| !all.contains(id)).collect::<Vec<_>>());
        Ok(all)
    };
    let here = ids("SELECT id FROM lane WHERE project_id = ?1 ORDER BY sort_order", project_id)?;
    // Without an order of their own yet, lanes stand as they were made.
    let lanes = match newest_order(conn, circle, "project", project_id, "lanes")?.is_empty() {
        true => here.clone(),
        false => {
            let rest = ids("SELECT id FROM lane WHERE project_id = ?1 ORDER BY id", project_id)?;
            in_order("project", project_id, "lanes", rest)?
        }
    };
    if lanes != here {
        db::write_lane_order(conn, &lanes)?;
    }
    for lane in lanes {
        let by_age = ids("SELECT id FROM task WHERE lane_id = ?1 ORDER BY created_at, id", &lane)?;
        let tasks = in_order("lane", &lane, "tasks", by_age)?;
        if tasks != ids("SELECT id FROM task WHERE lane_id = ?1 ORDER BY sort_order, rowid", &lane)? {
            db::write_task_order(conn, &tasks)?;
        }
    }
    Ok(())
}

/// The order that counts, as its line had it.
fn newest_order(
    conn: &Connection,
    circle: &Circle,
    entity: &str,
    id: &str,
    field: &str,
) -> Result<Vec<String>, CoreError> {
    let newest = circle.clock(&feed::current_clock(conn, entity, id, field)?);
    let time = newest.rsplit_once('-').map_or("", |(time, _)| time);
    let made: Vec<(String, String)> = conn
        .prepare_cached(
            "SELECT clock, new FROM change_feed
             WHERE entity = ?1 AND entity_id = ?2 AND op = 'order' AND field = ?3 AND clock LIKE ?4 || '-%'",
        )?
        .query_map(params![entity, id, field, time], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let found = made.into_iter().find(|(clock, _)| circle.clock(clock) == newest).map(|(_, new)| new);
    // One from a starting copy has the clock of the copy.
    let found = match found {
        Some(new) => Some(new),
        None => conn
            .prepare_cached(
                "SELECT new FROM change_feed
                 WHERE entity = ?1 AND entity_id = ?2 AND op = 'order' AND field = ?3 AND origin LIKE '%/' || ?3
                 ORDER BY seq DESC LIMIT 1",
            )?
            .query_row([entity, id, field], |row| row.get(0))
            .optional()?,
    };
    Ok(found.and_then(|new: String| serde_json::from_str(&new).ok()).unwrap_or_default())
}

/// Two edits made in the same moment are ordered by the computers' ids, and the others know this one
/// by its id in the project. So a clock of this device that ties with one of the line's is written
/// the way they see it, and the same edit wins everywhere.
fn settle_ties(conn: &Connection, circle: &Circle, line: &Line) -> Result<(), CoreError> {
    fn time(clock: &str) -> &str {
        clock.rsplit_once('-').map_or(clock, |(time, _)| time)
    }
    let times: Vec<&str> = line.clocks.values().chain([&line.clock]).map(|clock| time(clock)).collect();
    let here: Vec<(String, String)> = conn
        .prepare_cached("SELECT field, clock FROM field_clock WHERE entity = ?1 AND entity_id = ?2")?
        .query_map([&line.entity, &line.entity_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (field, clock) in here {
        let known = circle.clock(&clock);
        if known != clock && times.contains(&time(&clock)) {
            conn.prepare_cached(
                "UPDATE field_clock SET clock = ?4 WHERE entity = ?1 AND entity_id = ?2 AND field = ?3",
            )?
            .execute(params![line.entity, line.entity_id, field, known])?;
        }
    }
    Ok(())
}

/// Reads a line and holds it to the boundary. What `apply` gets from here can only touch the shared
/// project; whether it also makes sense there is up to `apply`.
fn judge(
    conn: &Connection,
    circle: &Circle,
    from: &str,
    value: &Value,
    copy: bool,
) -> Result<Result<Line, Turned>, CoreError> {
    let project_id = circle.project_id.as_str();
    let sender = circle.computers.get(from).map(String::as_str).unwrap_or_default();
    let mut line = match Line::parse(value) {
        Ok(line) => line,
        Err(Unreadable::Broken(reason)) => return Ok(Err(Turned::Refused(reason))),
        Err(Unreadable::Newer(reason)) if value["device"] == from && value["project_id"] == project_id => {
            return Ok(Err(Turned::Waiting(reason)));
        }
        Err(Unreadable::Newer(_)) => return Ok(refused(OUTSIDE)),
    };
    if line.device != from {
        return Ok(refused("This change says it was made on another device than the one that sent it."));
    }
    // Otherwise one device could use up the id of another's change, and that one would be skipped.
    if !line.id.starts_with(&line.clock) || line.id.len() > MAX_ID {
        return Ok(refused("The change's id isn't its own."));
    }
    if line.project_id != project_id {
        return Ok(refused(OUTSIDE));
    }
    let Some(kind) = kind(&line.entity) else { return Ok(refused(HOME)) };
    if let Some(Value::Object(clocks)) = value.get("clocks") {
        line.clocks = clocks
            .iter()
            .filter(|(key, _)| {
                let key = key.as_str();
                key.is_empty()
                    || kind.travels(key)
                    || (key == "archived" && kind.can_archive())
                    || ORDERS.contains(&(kind.entity, key))
            })
            .map(|(key, clock)| (key.clone(), clock.as_str().unwrap_or_default().to_string()))
            .collect();
        line.clocks.entry(String::new()).or_default();
    }

    // The row itself decides, whatever the line says about it.
    let here = apply::exists(conn, &line.entity, &line.entity_id)?;
    if line.entity == "project" && line.entity_id != project_id {
        return Ok(refused(OUTSIDE));
    }
    if here && !is_in(conn, project_id, &line.entity, &line.entity_id)? {
        return Ok(refused(OUTSIDE));
    }
    let key = if line.op == "create" { &line.new["key"] } else { &line.new };
    if line.entity == "project"
        && (line.op == "create" || line.field == "key")
        && !key.as_str().is_some_and(|key| normalized_key(key).is_ok_and(|normal| normal == key))
    {
        return Ok(refused("That isn't a project key."));
    }
    if line.entity == "comment"
        && let Some(turned) = judge_comment(conn, circle, &line, sender, copy)?
    {
        return Ok(Err(turned));
    }
    match line.op.as_str() {
        "create" => {
            let Value::Object(row) = &mut line.new else { return Ok(refused("The change has no item.")) };
            row.retain(|field, _| kind.travels(field));
            if kind.entity == "member"
                && let Some(still_in) = circle.people.get(&line.entity_id)
            {
                if here && sender != line.entity_id {
                    return Ok(Err(Turned::Skipped));
                }
                row.insert("state".into(), json!(if *still_in { "active" } else { "removed" }));
            }
            match kind.entity {
                "project" => {
                    if !here {
                        row.insert("sort_order".into(), json!(db::next_project_order(conn)?));
                    }
                }
                "link" => {
                    for end in ["source_item", "target_item"] {
                        if let Some(id) = row.get(end).and_then(Value::as_str)
                            && !is_in(conn, project_id, "task", id)?
                        {
                            // It comes again if its task does.
                            if !apply::exists(conn, "task", id)? && !feed::whole_clock(conn, "task", id)?.is_empty() {
                                return Ok(Err(Turned::Skipped));
                            }
                            return Ok(refused(OUTSIDE));
                        }
                    }
                    let reference = row.get("target_ref").and_then(Value::as_str);
                    if reference.is_some_and(|at| !at.starts_with("https://") && !at.starts_with("http://")) {
                        return Ok(refused("A link to a file on someone's computer isn't shared."));
                    }
                }
                "assignee" => return Ok(refused(HOME)),
                "attachment" => {
                    let task = row.get("task_id").and_then(Value::as_str).unwrap_or_default();
                    if !is_in(conn, project_id, "task", task)? {
                        let was_here =
                            !apply::exists(conn, "task", task)? && !feed::whole_clock(conn, "task", task)?.is_empty();
                        return Ok(if was_here { Err(Turned::Later) } else { refused(OUTSIDE) });
                    }
                }
                "comment" => {
                    if row.get("project_id").and_then(Value::as_str) != Some(project_id) {
                        return Ok(refused(OUTSIDE));
                    }
                    let actor = row.get("actor").and_then(Value::as_str).unwrap_or_default();
                    row.insert("actor".into(), json!(checked_actor(actor)));
                }
                _ if row.get("project_id").and_then(Value::as_str) != Some(project_id) => {
                    return Ok(refused(OUTSIDE));
                }
                _ => {}
            }
        }
        "set" | "delete"
            if kind.entity == "member"
                && circle.people.contains_key(&line.entity_id)
                && (line.op == "delete" || line.field == "state" || sender != line.entity_id) =>
        {
            return Ok(refused("Only they can change how they show up, and only an owner takes them out."));
        }
        "set" if kind.open.contains(&line.field.as_str()) => {}
        "set" if kind.fixed.contains(&line.field.as_str()) || kind.home.contains(&line.field.as_str()) => {
            return Ok(refused(HOME));
        }
        "set" => return Ok(Err(Turned::Waiting(format!("Unknown detail '{}'.", line.field)))),
        "archive" | "restore" if kind.can_archive() => {}
        "delete" if kind.entity != "project" => {}
        "order" if ORDERS.contains(&(kind.entity, line.field.as_str())) => {}
        _ => return Ok(refused(HOME)),
    }

    // Never the sender's word for what was here before, or for who made it.
    line.old = Value::Null;
    line.member = if is_in(conn, project_id, "member", sender)? { sender.into() } else { String::new() };
    line.actor = checked_actor(&line.actor);
    Ok(Ok(line))
}

fn checked_actor(actor: &str) -> String {
    actor.chars().filter(|c| !c.is_control()).take(MAX_ACTOR).collect()
}

/// A comment is its author's alone. Its task may have been deleted here: then it waits for it.
fn judge_comment(
    conn: &Connection,
    circle: &Circle,
    line: &Line,
    sender: &str,
    copy: bool,
) -> Result<Option<Turned>, CoreError> {
    const THEIRS: &str = "Only whoever wrote a comment can change it.";
    let project_id = circle.project_id.as_str();
    let author = comments::author(conn, &line.entity_id)?;
    if !copy && (sender.is_empty() || author.as_deref().is_some_and(|author| author != sender)) {
        return Ok(Some(Turned::Refused(THEIRS.into())));
    }
    if line.op == "create" {
        let named = |field: &str| line.new.get(field).and_then(Value::as_str).unwrap_or_default();
        let by = named("member_id");
        // Someone who joins gets everyone's, also those from before there was a name.
        if by != sender && !(copy && (by.is_empty() || is_in(conn, project_id, "member", by)?)) {
            return Ok(Some(Turned::Refused(THEIRS.into())));
        }
        let task = named("task_id");
        if is_in(conn, project_id, "task", task)? {
            return Ok(None);
        }
        let was_here = !apply::exists(conn, "task", task)? && !feed::whole_clock(conn, "task", task)?.is_empty();
        return Ok(Some(if was_here { Turned::Later } else { Turned::Refused(OUTSIDE.into()) }));
    }
    if apply::exists(conn, "comment", &line.entity_id)? {
        return Ok(None);
    }
    Ok(match author {
        // It waits itself, or comes with a batch that isn't here yet.
        None => Some(Turned::Later),
        Some(_) if line.op == "delete" => None,
        Some(_) if comments::was_deleted(conn, &line.entity_id)? => Some(Turned::Skipped),
        Some(_) => Some(Turned::Later),
    })
}

/// History of the project says what was turned away, once per line.
fn keep_reason(conn: &Connection, project_id: &str, from: &str, id: &str, reason: &str) -> Result<(), CoreError> {
    let told: bool = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM entity_change WHERE project_id = ?1 AND origin = ?2 AND outcome = 'refused')",
        )?
        .query_row([project_id, id], |row| row.get(0))?;
    if told || !db::project_exists(conn, project_id)? {
        return Ok(());
    }
    let line = Line {
        id: id.into(),
        clock: String::new(),
        at: db::now_millis(),
        device: from.into(),
        actor: String::new(),
        entity: "project".into(),
        entity_id: project_id.into(),
        project_id: project_id.into(),
        op: String::new(),
        field: String::new(),
        old: Value::Null,
        new: Value::Null,
        member: String::new(),
        clocks: BTreeMap::new(),
        shared: true,
    };
    apply::record(conn, &line, "refused", Shown::text("shared change", "", ""), reason)
}

fn keep_waiting(conn: &Connection, project_id: &str, id: &str, value: &Value) -> Result<(), CoreError> {
    let text = value.to_string();
    if text.len() <= MAX_WAITING_LENGTH {
        conn.prepare_cached(
            "INSERT OR IGNORE INTO share_waiting (project_id, id, line)
             SELECT ?1, ?2, ?3 WHERE (SELECT COUNT(*) FROM share_waiting WHERE project_id = ?1) < ?4",
        )?
        .execute(params![project_id, id, text, MAX_WAITING])?;
    }
    Ok(())
}

/// Every line that waits here, for the copy someone with a newer version may get.
pub(super) fn all_waiting(conn: &Connection, project_id: &str) -> Result<Vec<Value>, CoreError> {
    let kept: Vec<String> = conn
        .prepare_cached("SELECT line FROM share_waiting WHERE project_id = ?1 ORDER BY rowid")?
        .query_map([project_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(kept.iter().filter_map(|text| serde_json::from_str(text).ok()).collect())
}

/// They are judged once the project is here, like any that waited.
pub(super) fn keep_all_waiting(conn: &Connection, project_id: &str, lines: &[Value]) -> Result<(), CoreError> {
    for line in lines {
        let id: String = line["id"].as_str().unwrap_or_default().chars().take(MAX_ID).collect();
        keep_waiting(conn, project_id, &id, line)?;
    }
    Ok(())
}

/// Lines an earlier version couldn't read and this one can. They are judged like any other.
fn take_waiting(conn: &Connection, circle: &Circle) -> Result<Vec<Value>, CoreError> {
    let project_id = circle.project_id.as_str();
    let kept: Vec<(String, String)> = conn
        .prepare_cached("SELECT id, line FROM share_waiting WHERE project_id = ?1 ORDER BY rowid")?
        .query_map([project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut ready = Vec::new();
    for (id, text) in kept {
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let from = value["device"].as_str().unwrap_or_default().to_string();
        match judge(conn, circle, &from, &value, false)? {
            Err(Turned::Waiting(_) | Turned::Later) => continue,
            Ok(line) => {
                if let Err(Turned::Later) = meet_deletes(conn, circle, line)? {
                    continue;
                }
            }
            Err(_) => {}
        }
        conn.prepare_cached("DELETE FROM share_waiting WHERE project_id = ?1 AND id = ?2")?
            .execute([project_id, &id])?;
        ready.push(value);
    }
    Ok(ready)
}

#[cfg(test)]
#[path = "tests.rs"]
pub(in crate::share) mod tests;
