//! The change feed: every write to synced data, one row per change, in the order it happened.
//!
//! Connectors and device sync read it with `openboard changes`. The store's write helpers in `db`
//! record into it, so no write path can leave it out. Each row carries this device, a clock (see
//! `clock`), the actor, and raw values (ids, enum names), in the export file's field names. Claims
//! (`agent`, `agent_session`, `agent_claim`), repository paths, and History are never in it.
//! Attachments are in it for sharing only (`share::files`): `since` leaves them out, as no connector
//! carries the files.

use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::db;
use crate::error::CoreError;
use crate::people;

/// Fields that never go out with their row: who holds a task right now belongs to one device, and
/// the assignee is a change of its own (`assignee`), so older versions can refuse just that.
const LOCAL_FIELDS: [&str; 4] = ["agent", "agent_session", "agent_claim", "assignee_id"];

pub(crate) fn create_table(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        r"
        CREATE TABLE IF NOT EXISTS change_feed (
            seq        INTEGER PRIMARY KEY AUTOINCREMENT,
            origin     TEXT NOT NULL DEFAULT '',
            clock      TEXT NOT NULL,
            at         INTEGER NOT NULL,
            device     TEXT NOT NULL,
            actor      TEXT NOT NULL DEFAULT '',
            entity     TEXT NOT NULL,
            entity_id  TEXT NOT NULL,
            project_id TEXT NOT NULL DEFAULT '',
            op         TEXT NOT NULL,
            field      TEXT NOT NULL DEFAULT '',
            old        TEXT NOT NULL DEFAULT 'null',
            new        TEXT NOT NULL DEFAULT 'null'
        );
        ",
    )?;
    Ok(())
}

/// Who the connection writes for (the app, `cli`, an MCP client's name). Kept in a table of the
/// connection's own, so the write helpers can read it without passing it down every call.
pub(crate) fn prepare_session(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS session (actor TEXT NOT NULL);
         INSERT INTO temp.session (actor) SELECT '' WHERE NOT EXISTS (SELECT 1 FROM temp.session);",
    )?;
    Ok(())
}

pub(crate) fn set_actor(conn: &Connection, actor: &str) -> Result<(), CoreError> {
    conn.execute("UPDATE temp.session SET actor = ?1", [actor])?;
    Ok(())
}

/// The connection's actor, or `None` while the store is still being set up: migrations write
/// through the same helpers before the feed and the device exist, and that isn't a change to sync.
pub(crate) fn actor(conn: &Connection) -> Option<String> {
    conn.prepare_cached("SELECT actor FROM temp.session").ok()?.query_row([], |row| row.get(0)).ok()
}

/// One row: what it is, where it belongs, what changed.
pub(crate) struct Target<'a> {
    pub entity: &'a str,
    pub id: &'a str,
    pub project_id: &'a str,
}

fn insert(
    conn: &Connection,
    target: &Target,
    op: &str,
    field: &str,
    old: &Value,
    new: &Value,
) -> Result<(), CoreError> {
    insert_with_clock(conn, target, op, field, old, new, false)
}

// An occurrence can be created independently by two devices. Its initial values
// are defaults, below every ordinary edit, even one made before the other
// device finished. Shift only these field clocks back 50 years. This keeps
// their order and uniqueness without exposing the feed's sequence numbers.
// The feed's real timestamp, author and the device's edit clock are unchanged.
pub(crate) fn record_occurrence(conn: &Connection, task: &crate::TaskItem) -> Result<(), CoreError> {
    let target = Target { entity: "task", id: &task.id, project_id: &task.project_id };
    let mut row = fields(task)?;
    row.remove("label_ids");
    insert_with_clock(conn, &target, "create", "", &Value::Null, &Value::Object(row), true)?;
    if !task.label_ids.is_empty() {
        insert_with_clock(conn, &target, "set", "label_ids", &json!([]), &json!(task.label_ids), true)?;
    }
    if let Some(id) = &task.assignee_id {
        insert_with_clock(
            conn,
            &Target { entity: "assignee", ..target },
            "set",
            "member_id",
            &Value::Null,
            &json!(id),
            true,
        )?;
    }
    Ok(())
}

fn insert_with_clock(
    conn: &Connection,
    target: &Target,
    op: &str,
    field: &str,
    old: &Value,
    new: &Value,
    initial: bool,
) -> Result<(), CoreError> {
    let Some(actor) = actor(conn) else { return Ok(()) };
    // A person can join the project with this change, which comes first then. A new project is the
    // exception: elsewhere nobody can be in it before it's there.
    let is_new_project = target.entity == "project" && op == "create";
    let author = if is_new_project { None } else { people::author(conn, target.project_id, &actor)? };
    let device = db::device_id(conn)?;
    let mut clock = db::next_clock(conn)?;
    if initial {
        let mut seed = crate::clock::Clock::parse(&clock).ok_or_else(|| CoreError::invalid("Invalid edit clock."))?;
        seed.wall = (seed.wall - 50 * 365 * 86_400_000).max(0);
        clock = seed.to_string();
    }
    conn.prepare_cached(
        "INSERT INTO change_feed (clock, at, device, actor, entity, entity_id, project_id, op, field, old, new)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?
    .execute(params![
        clock,
        db::now_millis(),
        device,
        actor,
        target.entity,
        target.id,
        target.project_id,
        op,
        field,
        old.to_string(),
        new.to_string()
    ])?;
    let seq = conn.last_insert_rowid();
    let author = if is_new_project { people::author(conn, target.project_id, &actor)? } else { author };
    if let Some(author) = author {
        people::sign(conn, "feed", seq, &author)?;
    }
    bump_clock(conn, target.entity, target.id, &clock_key(op, field), &clock)
}

/// The field whose clock a row moves: the field itself, `archived` for archive and restore, and the
/// whole row (`""`) for create and delete.
pub(crate) fn clock_key(op: &str, field: &str) -> String {
    match op {
        "set" | "order" => field.to_string(),
        "archive" | "restore" => "archived".into(),
        _ => String::new(),
    }
}

pub(crate) fn bump_clock(conn: &Connection, entity: &str, id: &str, key: &str, clock: &str) -> Result<(), CoreError> {
    conn.prepare_cached(
        "INSERT INTO field_clock (entity, entity_id, field, clock) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (entity, entity_id, field) DO UPDATE SET clock = MAX(clock, excluded.clock)",
    )?
    .execute(params![entity, id, key, clock])?;
    Ok(())
}

/// The newest clock that set `key` on the row, counting its create; `""` when none did.
pub(crate) fn current_clock(conn: &Connection, entity: &str, id: &str, key: &str) -> Result<String, CoreError> {
    let sql = if key.is_empty() {
        "SELECT COALESCE(MAX(clock), '') FROM field_clock WHERE entity = ?1 AND entity_id = ?2 AND ?3 = ?3"
    } else {
        "SELECT COALESCE(MAX(clock), '') FROM field_clock WHERE entity = ?1 AND entity_id = ?2 AND field IN (?3, '')"
    };
    Ok(conn.prepare_cached(sql)?.query_row(params![entity, id, key], |row| row.get(0))?)
}

/// The clock of the row's create or delete, `""` when neither is known.
pub(crate) fn whole_clock(conn: &Connection, entity: &str, id: &str) -> Result<String, CoreError> {
    let sql = "SELECT COALESCE(MAX(clock), '') FROM field_clock WHERE entity = ?1 AND entity_id = ?2 AND field = ''";
    Ok(conn.prepare_cached(sql)?.query_row(params![entity, id], |row| row.get(0))?)
}

/// For a deleted row that comes back with the clocks of its own.
pub(crate) fn forget_clocks(conn: &Connection, entity: &str, id: &str) -> Result<(), CoreError> {
    let entities = if entity == "task" { ["task", "assignee"] } else { [entity, entity] };
    for entity in entities {
        conn.prepare_cached("DELETE FROM field_clock WHERE entity = ?1 AND entity_id = ?2")?.execute([entity, id])?;
    }
    Ok(())
}

/// A change line from another device, kept as it came (its id as `origin`, its device, clock, and
/// actor), so it goes on to the next device unchanged. Moves the field's clock if it's newer.
pub(crate) fn insert_line(conn: &Connection, line: &crate::apply::Line) -> Result<(), CoreError> {
    conn.prepare_cached(
        "INSERT INTO change_feed (origin, clock, at, device, actor, entity, entity_id, project_id, op, field, old, new)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        line.id,
        line.clock,
        line.at,
        line.device,
        line.actor,
        line.entity,
        line.entity_id,
        line.project_id,
        line.op,
        line.field,
        line.old.to_string(),
        line.new.to_string()
    ])?;
    people::sign_last(conn, "feed", &line.member)?;
    if !line.clocks.is_empty() {
        for (key, clock) in line.clocks.iter().filter(|(_, clock)| !clock.is_empty()) {
            bump_clock(conn, &line.entity, &line.entity_id, key, clock)?;
        }
        return Ok(());
    }
    bump_clock(conn, &line.entity, &line.entity_id, &clock_key(&line.op, &line.field), &line.clock)
}

/// Whether a change with this id is in the feed already, made here or brought in before.
pub(crate) fn has_line(conn: &Connection, id: &str, device: &str) -> Result<bool, CoreError> {
    let local_seq = id.strip_prefix(&format!("{device}:")).and_then(|seq| seq.parse::<i64>().ok());
    let found: i64 = conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM change_feed WHERE origin = ?1)
             OR EXISTS (SELECT 1 FROM change_feed WHERE seq = ?2 AND origin = '' AND device = ?3)",
        )?
        .query_row(params![id, local_seq, device], |row| row.get(0))?;
    Ok(found != 0)
}

fn fields<T: Serialize>(row: &T) -> Result<Map<String, Value>, CoreError> {
    match serde_json::to_value(row).map_err(|error| CoreError::invalid(error.to_string()))? {
        Value::Object(mut map) => {
            for field in LOCAL_FIELDS {
                map.remove(field);
            }
            Ok(map)
        }
        _ => Ok(Map::new()),
    }
}

/// Records a row as written: `create` with the whole row when there was none `before`, otherwise
/// one `set` per field that changed. Fields in `apart` are recorded another way (order, labels).
/// Archiving and restoring are their own ops (`archived_at` on tasks, `archived` on projects and modules).
pub(crate) fn record_row<T: Serialize>(
    conn: &Connection,
    target: &Target,
    before: Option<&T>,
    after: &T,
    apart: &[&str],
) -> Result<(), CoreError> {
    let mut after = fields(after)?;
    let Some(before) = before else {
        // Labels come as their own change right after a task is created.
        after.remove("label_ids");
        return insert(conn, target, "create", "", &Value::Null, &Value::Object(after));
    };
    let before = fields(before)?;
    for (field, new) in &after {
        if apart.contains(&field.as_str()) {
            continue;
        }
        let old = before.get(field).unwrap_or(&Value::Null);
        if old == new {
            continue;
        }
        match field.as_str() {
            "archived_at" | "archived" => {
                let archived = !new.is_null() && *new != Value::Bool(false);
                insert(conn, target, if archived { "archive" } else { "restore" }, "", &Value::Null, &Value::Null)?;
            }
            _ => insert(conn, target, "set", field, old, new)?,
        }
    }
    Ok(())
}

/// One field of a row that has no struct of its own.
pub(crate) fn record_set(
    conn: &Connection,
    target: &Target,
    field: &str,
    old: &Value,
    new: &Value,
) -> Result<(), CoreError> {
    if old == new { Ok(()) } else { insert(conn, target, "set", field, old, new) }
}

pub(crate) fn record_delete(conn: &Connection, target: &Target) -> Result<(), CoreError> {
    insert(conn, target, "delete", "", &Value::Null, &Value::Null)
}

/// Records a new order of `field` (`projects`, `lanes`, `tasks`, `pins`) on `target`. Unchanged
/// orders are left out unless `always`: a task that moved into a lane already counts in its `before`,
/// at a place its old lane gave it, so only the new order says where it went.
pub(crate) fn record_order(
    conn: &Connection,
    target: &Target,
    field: &str,
    before: &[String],
    after: &[String],
    always: bool,
) -> Result<(), CoreError> {
    if before == after && !always {
        return Ok(());
    }
    insert(conn, target, "order", field, &json!(before), &json!(after))
}

/// Which task changes `task_changes` reads.
#[derive(Default)]
pub(crate) struct TaskChanges<'a> {
    /// Rows after this one, oldest first. Without it, the newest rows.
    pub since: Option<i64>,
    /// Only rows before this one.
    pub before: Option<i64>,
    pub limit: u32,
    /// Empty for every project, and every actor.
    pub project_id: &'a str,
    pub actor: &'a str,
    pub not_actor: &'a str,
    /// Only what this person did. Empty for everyone.
    pub member_id: &'a str,
}

/// One change to a task, with raw values.
pub(crate) struct TaskRow {
    pub seq: i64,
    pub at: i64,
    pub actor: String,
    pub task_id: String,
    pub project_id: String,
    pub op: String,
    pub field: String,
    pub old: Value,
    pub new: Value,
    /// The name of the person who made it, empty when that isn't known.
    pub person: String,
    /// Their member id, empty too.
    pub member_id: String,
    pub clock: String,
}

/// Changes to the task fields people see, and comments that are still there (`comment`), oldest first: not their order, nor what follows from
/// another field (`status` from the lane, `completed_at`).
pub(crate) fn task_changes(conn: &Connection, wanted: &TaskChanges) -> Result<Vec<TaskRow>, CoreError> {
    let order = if wanted.since.is_some() { "ASC" } else { "DESC" };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT seq, at, actor, COALESCE((SELECT c.task_id FROM comment c WHERE c.id = entity_id), entity_id), project_id,
                CASE entity WHEN 'comment' THEN 'set' ELSE op END, CASE entity WHEN 'comment' THEN 'comment' ELSE field END, old,
                CASE entity WHEN 'comment' THEN json_quote(json_extract(new, '$.text')) ELSE new END,
                COALESCE((SELECT m.name FROM change_member c JOIN member m ON m.id = c.member_id
                          WHERE c.kind = 'feed' AND c.seq = change_feed.seq), ''),
                COALESCE((SELECT c.member_id FROM change_member c
                          WHERE c.kind = 'feed' AND c.seq = change_feed.seq), '') AS member,
                clock
         FROM change_feed
         WHERE seq > ?1
           AND (entity = 'assignee'
                OR (entity = 'comment' AND op = 'create' AND EXISTS (SELECT 1 FROM comment c WHERE c.id = entity_id))
                OR (entity = 'task'
           AND (op IN ('create', 'archive', 'restore', 'delete') OR (op = 'set' AND field IN
               ('title', 'notes', 'priority', 'kind', 'due_date', 'lane_id', 'module_id', 'label_ids')))))
           AND (?2 = '' OR project_id = ?2)
           AND (?3 = '' OR lower(actor) = lower(?3))
           AND (?4 = '' OR lower(actor) != lower(?4))
           AND (?6 = '' OR member = ?6)
           AND (?7 IS NULL OR seq < ?7)
         ORDER BY seq {order} LIMIT ?5",
    ))?;
    let values = params![
        wanted.since.unwrap_or(0),
        wanted.project_id,
        wanted.actor,
        wanted.not_actor,
        wanted.limit,
        wanted.member_id,
        wanted.before
    ];
    let value = |text: String| serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    let mut rows = statement
        .query_map(values, |row| {
            Ok(TaskRow {
                seq: row.get(0)?,
                at: row.get(1)?,
                actor: row.get(2)?,
                task_id: row.get(3)?,
                project_id: row.get(4)?,
                op: row.get(5)?,
                field: row.get(6)?,
                old: value(row.get(7)?),
                new: value(row.get(8)?),
                person: row.get(9)?,
                member_id: row.get(10)?,
                clock: row.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.sort_by_key(|row| row.seq);
    Ok(rows)
}

/// The newest change number, 0 in an empty feed.
pub(crate) fn latest(conn: &Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM change_feed", [], |row| row.get(0))?)
}

/// A deleted task's number and last title, from the feed. A task from before the feed has neither.
pub(crate) fn remembered_task(conn: &Connection, id: &str) -> Result<(Option<i64>, Option<String>), CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT op, new FROM change_feed WHERE entity = 'task' AND entity_id = ?1
           AND (op = 'create' OR (op = 'set' AND field = 'title')) ORDER BY seq",
    )?;
    let rows = statement.query_map([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let (mut number, mut title) = (None, None);
    for row in rows {
        let (op, new) = row?;
        let new: Value = serde_json::from_str(&new).unwrap_or(Value::Null);
        if op == "create" {
            number = new["number"].as_i64();
            title = new["title"].as_str().map(str::to_string);
        } else {
            title = new.as_str().map(str::to_string);
        }
    }
    Ok((number, title))
}

/// A task's labels, as one set of ids.
pub(crate) fn record_labels(
    conn: &Connection,
    target: &Target,
    mut before: Vec<String>,
    mut after: Vec<String>,
) -> Result<(), CoreError> {
    before.sort();
    before.dedup();
    after.sort();
    after.dedup();
    if before == after {
        return Ok(());
    }
    insert(conn, target, "set", "label_ids", &json!(before), &json!(after))
}

/// Feed rows after `since`, oldest first, as change lines (see `CONNECTORS.md` section 17).
/// Rows made on `skip_device` are left out, so a device's own changes aren't sent back to it.
pub(crate) fn since(
    conn: &Connection,
    since: i64,
    limit: u32,
    skip_device: &str,
    skip_actor: &str,
) -> Result<Vec<Value>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT seq, origin, clock, at, device, actor, entity, entity_id, project_id, op, field, old, new,
                COALESCE((SELECT member_id FROM change_member WHERE kind = 'feed' AND change_member.seq = change_feed.seq), '')
         FROM change_feed WHERE seq > ?1 AND device != ?3 AND (?4 = '' OR lower(actor) != ?4)
           AND entity != 'attachment' ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map(params![since, limit, skip_device, skip_actor], |row| {
        let seq: i64 = row.get(0)?;
        let origin: String = row.get(1)?;
        let device: String = row.get(4)?;
        let value = |text: String| serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        let mut line = json!({
            "id": if origin.is_empty() { format!("{device}:{seq}") } else { origin.clone() },
            "seq": seq,
            "clock": row.get::<_, String>(2)?,
            "at": row.get::<_, i64>(3)?,
            "device": device,
            "actor": row.get::<_, String>(5)?,
            "origin": origin,
            "entity": row.get::<_, String>(6)?,
            "entity_id": row.get::<_, String>(7)?,
            "project_id": row.get::<_, String>(8)?,
            "op": row.get::<_, String>(9)?,
        });
        let field: String = row.get(10)?;
        if !field.is_empty() {
            line["field"] = json!(field);
        }
        let member: String = row.get(13)?;
        if !member.is_empty() {
            line["member"] = json!(member);
        }
        let (old, new) = (value(row.get(11)?), value(row.get(12)?));
        let op = line["op"].as_str().unwrap_or_default().to_string();
        if op == "set" || op == "order" {
            line["old"] = old;
        }
        if op == "set" || op == "order" || op == "create" {
            line["new"] = new;
        }
        Ok(line)
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
