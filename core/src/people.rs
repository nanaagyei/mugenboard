//! The people of a project, who a task is assigned to, and who made a change.
//!
//! A person sets their name once (`Profile`, on this device only). In each project they are a
//! `Member` with a random id of its own, so two projects can't be compared to find who is in both.
//! They join a project by themselves with the first thing they do in it (`author`), or all at once
//! when they set their name. A name is only what someone calls themselves; it proves nothing.
//!
//! Members and assignees go through the change feed as kinds of their own (`member`, `assignee`),
//! never as fields of a task: a version that doesn't know them refuses those lines and nothing else.
//! Which member this device is (`member_device`) and the profile stay here.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::db;
use crate::error::CoreError;
use crate::feed::{self, Target};
use crate::model::{PROJECT_COLORS, TaskItem, TaskStatus, required_text};
use crate::share::check_typed_in;
use crate::store::ProjectStore;

thread_local! {
    /// While a file is brought in, its people come after its projects: nobody joins until they are here.
    static NOT_JOINING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Keeps this device's person from joining projects until it's dropped, error or not.
pub(crate) struct NotJoining;

impl NotJoining {
    pub(crate) fn start() -> Self {
        NOT_JOINING.with(|held| held.set(true));
        Self
    }
}

impl Drop for NotJoining {
    fn drop(&mut self) {
        NOT_JOINING.with(|held| held.set(false));
    }
}

/// The longest name, in characters.
const MAX_NAME: usize = 60;
/// The longest picture: one emoji can be a dozen characters joined together.
const MAX_ICON: usize = 16;

/// How this device's person shows up in every project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
pub struct Profile {
    /// Empty until they set it: changes then carry no name.
    pub name: String,
    /// One of the project colors.
    #[serde(default)]
    pub color: String,
    /// An emoji, or empty for their initials.
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum MemberState {
    #[default]
    Active,
    /// Out of the project. The row stays, so History still knows the name.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Member {
    pub id: String,
    pub project_id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub state: MemberState,
    pub created_at: i64,
    /// Whether this is the person at this device. Never leaves it.
    #[serde(default, skip_serializing)]
    pub is_me: bool,
}

impl Member {
    pub(crate) fn active(&self) -> bool {
        self.state == MemberState::Active
    }
}

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE member (
            id         TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
            name       TEXT NOT NULL,
            color      TEXT NOT NULL DEFAULT '',
            icon       TEXT NOT NULL DEFAULT '',
            state      TEXT NOT NULL DEFAULT 'active',
            created_at INTEGER NOT NULL
         );
         CREATE INDEX member_by_project ON member (project_id);
         CREATE TABLE member_device (
            project_id TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
            device_id  TEXT NOT NULL,
            member_id  TEXT NOT NULL REFERENCES member(id) ON DELETE CASCADE,
            public_key TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (project_id, device_id)
         );
         CREATE TABLE task_assignee (
            task_id   TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
            member_id TEXT NOT NULL REFERENCES member(id) ON DELETE CASCADE
         );
         CREATE INDEX task_assignee_by_member ON task_assignee (member_id);
         CREATE TABLE profile (
            one   INTEGER PRIMARY KEY CHECK (one = 1),
            name  TEXT NOT NULL,
            color TEXT NOT NULL,
            icon  TEXT NOT NULL
         );
         -- Who made a row of change_feed ('feed'), task_change ('task'), or entity_change ('item').
         -- Those tables are upstream's and number their rows once, so this points at them by number.
         CREATE TABLE change_member (
            kind      TEXT NOT NULL,
            seq       INTEGER NOT NULL,
            member_id TEXT NOT NULL,
            PRIMARY KEY (kind, seq)
         ) WITHOUT ROWID;
         -- Lines from a newer version, kept until this one is updated and knows what they are.
         CREATE TABLE waiting_line (
            id   TEXT PRIMARY KEY,
            line TEXT NOT NULL
         );",
    )?;
    Ok(())
}

// MARK: Rows

const COLUMNS: &str = "m.id, m.project_id, m.name, m.color, m.icon, m.state, m.created_at, \
     EXISTS (SELECT 1 FROM member_device d WHERE d.member_id = m.id AND d.device_id = (SELECT id FROM device))";

fn from_row(row: &Row) -> rusqlite::Result<Member> {
    Ok(Member {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        color: row.get(3)?,
        icon: row.get(4)?,
        state: if row.get::<_, String>(5)? == "removed" { MemberState::Removed } else { MemberState::Active },
        created_at: row.get(6)?,
        is_me: row.get(7)?,
    })
}

/// Everyone who is or was in the project (every project without one), those still in it first.
pub(crate) fn members(conn: &Connection, project_id: Option<&str>) -> Result<Vec<Member>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM member m WHERE ?1 IS NULL OR m.project_id = ?1
         ORDER BY m.project_id, m.state = 'removed', m.name COLLATE NOCASE, m.created_at, m.id"
    ))?;
    let rows = statement.query_map([project_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn member(conn: &Connection, id: &str) -> Result<Member, CoreError> {
    conn.prepare_cached(&format!("SELECT {COLUMNS} FROM member m WHERE m.id = ?1"))?
        .query_row([id], from_row)
        .optional()?
        .ok_or_else(|| CoreError::not_found(id))
}

pub(crate) fn write_member(conn: &Connection, member: &Member) -> Result<(), CoreError> {
    let state = if member.active() { "active" } else { "removed" };
    conn.prepare_cached(
        "INSERT INTO member (id, project_id, name, color, icon, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, color = excluded.color, icon = excluded.icon, state = excluded.state",
    )?
    .execute(params![
        member.id,
        member.project_id,
        member.name,
        member.color,
        member.icon,
        state,
        member.created_at
    ])?;
    Ok(())
}

/// Saves a member and records it in the change feed.
pub(crate) fn upsert_member(conn: &Connection, row: &Member) -> Result<(), CoreError> {
    db::in_write(conn, || {
        let before = member(conn, &row.id).ok();
        write_member(conn, row)?;
        let after = member(conn, &row.id)?;
        let target = Target { entity: "member", id: &row.id, project_id: &row.project_id };
        feed::record_row(conn, &target, before.as_ref(), &after, &[])
    })
}

pub(crate) fn write_assignee(conn: &Connection, task_id: &str, member_id: Option<&str>) -> Result<(), CoreError> {
    match member_id {
        Some(member_id) => conn
            .prepare_cached(
                "INSERT INTO task_assignee (task_id, member_id) VALUES (?1, ?2)
                 ON CONFLICT (task_id) DO UPDATE SET member_id = excluded.member_id",
            )?
            .execute(params![task_id, member_id])?,
        None => conn.prepare_cached("DELETE FROM task_assignee WHERE task_id = ?1")?.execute([task_id])?,
    };
    Ok(())
}

/// Saves who a task is assigned to and records it in the change feed.
pub(crate) fn save_assignee(conn: &Connection, task: &TaskItem, member_id: Option<&str>) -> Result<(), CoreError> {
    db::in_write(conn, || {
        write_assignee(conn, &task.id, member_id)?;
        let target = Target { entity: "assignee", id: &task.id, project_id: &task.project_id };
        feed::record_set(conn, &target, "member_id", &json!(task.assignee_id), &json!(member_id))
    })
}

/// A member's name for an id in a change, empty for none and for one that isn't here.
pub(crate) fn name_of(conn: &Connection, id: &Value) -> String {
    id.as_str().and_then(|id| member(conn, id).ok()).map(|member| member.name).unwrap_or_default()
}

/// Names are shown on one line everywhere.
pub(crate) fn checked_name(name: &str) -> Result<String, CoreError> {
    let name = required_text(name, "A name")?;
    if name.chars().count() > MAX_NAME {
        return Err(CoreError::invalid(format!("A name has at most {MAX_NAME} characters.")));
    }
    if name.chars().any(char::is_control) {
        return Err(CoreError::invalid("A name is one line of text."));
    }
    Ok(name)
}

pub(crate) fn checked_icon(icon: &str) -> Result<String, CoreError> {
    let icon = icon.trim();
    if icon.chars().count() > MAX_ICON || icon.chars().any(|c| c.is_control() || c.is_ascii_alphanumeric()) {
        return Err(CoreError::invalid("A picture is one emoji."));
    }
    Ok(icon.to_string())
}

/// The color asked for, or without one the color that goes with the name.
fn checked_color(color: &str, name: &str) -> Result<String, CoreError> {
    let color = color.trim().to_ascii_lowercase();
    if color.is_empty() {
        let sum: usize = name.to_lowercase().bytes().map(usize::from).sum();
        return Ok(PROJECT_COLORS[sum % PROJECT_COLORS.len()].to_string());
    }
    if !PROJECT_COLORS.contains(&color.as_str()) {
        return Err(CoreError::invalid(format!("No color '{color}'. Colors: {}.", PROJECT_COLORS.join(", "))));
    }
    Ok(color)
}

// MARK: This device's person

pub(crate) fn profile(conn: &Connection) -> Result<Option<Profile>, CoreError> {
    Ok(conn
        .prepare_cached("SELECT name, color, icon FROM profile")?
        .query_row([], |row| Ok(Profile { name: row.get(0)?, color: row.get(1)?, icon: row.get(2)? }))
        .optional()?)
}

pub(crate) fn known_me(conn: &Connection, project_id: &str) -> Result<Option<String>, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT member_id FROM member_device WHERE project_id = ?1 AND device_id = (SELECT id FROM device)",
        )?
        .query_row([project_id], |row| row.get(0))
        .optional()?)
}

pub(crate) fn remember_me(conn: &Connection, project_id: &str, member_id: &str) -> Result<(), CoreError> {
    conn.prepare_cached(
        "INSERT INTO member_device (project_id, device_id, member_id) VALUES (?1, (SELECT id FROM device), ?2)
         ON CONFLICT (project_id, device_id) DO UPDATE SET member_id = excluded.member_id",
    )?
    .execute([project_id, member_id])?;
    Ok(())
}

/// The member this device's person is in the project, if they set their name. Someone there with the
/// same name is taken to be them, from their other computer; otherwise they join when `join` is set.
pub(crate) fn me(conn: &Connection, project_id: &str, join: bool) -> Result<Option<String>, CoreError> {
    let Some(profile) = profile(conn)? else { return Ok(None) };
    if let Some(id) = known_me(conn, project_id)? {
        return Ok(Some(id));
    }
    let same_name = members(conn, Some(project_id))?
        .into_iter()
        .find(|member| member.active() && member.name.to_lowercase() == profile.name.to_lowercase());
    if let Some(member) = same_name {
        if join {
            remember_me(conn, project_id, &member.id)?;
        }
        return Ok(Some(member.id));
    }
    if !join || !db::project_exists(conn, project_id)? {
        return Ok(None);
    }
    let row = Member {
        id: db::new_id(),
        project_id: project_id.into(),
        name: profile.name,
        color: profile.color,
        icon: profile.icon,
        state: MemberState::Active,
        created_at: db::now_millis(),
        is_me: true,
    };
    write_member(conn, &row)?;
    // Before the feed hears of it: it asks who wrote the line.
    remember_me(conn, project_id, &row.id)?;
    let target = Target { entity: "member", id: &row.id, project_id };
    feed::record_row(conn, &target, None, &row, &[])?;
    Ok(Some(row.id))
}

/// Someone who just came in from another device may be this one's person.
pub(crate) fn recognize_me(conn: &Connection, member: &Member) -> Result<(), CoreError> {
    if known_me(conn, &member.project_id)?.is_none()
        && me(conn, &member.project_id, false)?.as_deref() == Some(member.id.as_str())
    {
        remember_me(conn, &member.project_id, &member.id)?;
    }
    Ok(())
}

/// Whose edit a change made here is. A connector carries over what someone did elsewhere, so its
/// changes are no person's.
pub(crate) fn author(conn: &Connection, project_id: &str, actor: &str) -> Result<Option<String>, CoreError> {
    if project_id.is_empty()
        || actor == crate::github::import::CONNECTOR
        || std::env::var_os("OPENBOARD_CONNECTOR").is_some_and(|id| !id.is_empty())
    {
        return Ok(None);
    }
    me(conn, project_id, !NOT_JOINING.with(std::cell::Cell::get))
}

/// Keeps who made the change just inserted into `kind`'s table.
pub(crate) fn sign_last(conn: &Connection, kind: &str, member_id: &str) -> Result<(), CoreError> {
    sign(conn, kind, conn.last_insert_rowid(), member_id)
}

pub(crate) fn sign(conn: &Connection, kind: &str, seq: i64, member_id: &str) -> Result<(), CoreError> {
    if !member_id.is_empty() {
        conn.prepare_cached("INSERT OR REPLACE INTO change_member (kind, seq, member_id) VALUES (?1, ?2, ?3)")?
            .execute(params![kind, seq, member_id])?;
    }
    Ok(())
}

/// Who made a change, for people: "Ama", "Claude for Ama", or the actor alone when no one is known.
pub(crate) fn who(name: &str, actor: &str) -> String {
    match (name, actor) {
        ("", actor) => actor.to_string(),
        (name, "") => name.to_string(),
        (name, "cli") => format!("{name} (mugen command)"),
        (name, actor) => {
            let mut letters = actor.chars();
            let first: String = letters.next().into_iter().flat_map(char::to_uppercase).collect();
            format!("{first}{} for {name}", letters.as_str())
        }
    }
}

/// The active member called `name` in the project. `me` is this device's person.
pub(crate) fn named(conn: &Connection, project_id: &str, name: &str) -> Result<Member, CoreError> {
    let wanted = name.trim().to_lowercase();
    if wanted == "me" {
        let id = db::in_write(conn, || me(conn, project_id, true))?.ok_or_else(no_profile)?;
        return member(conn, &id);
    }
    let everyone: Vec<Member> = members(conn, Some(project_id))?.into_iter().filter(Member::active).collect();
    let mut found = everyone.iter().filter(|member| member.name.to_lowercase() == wanted);
    match (found.next(), found.next()) {
        (Some(member), None) => Ok(member.clone()),
        (Some(_), Some(_)) => {
            Err(CoreError::invalid(format!("Two people here are called '{name}'. Rename one of them first.")))
        }
        _ => {
            let names: Vec<&str> = everyone.iter().map(|member| member.name.as_str()).collect();
            let known = if names.is_empty() { "none yet".to_string() } else { names.join(", ") };
            Err(CoreError::invalid(format!("No one called '{name}' in this project. People: {known}.")))
        }
    }
}

/// The id of this device's person in the project, for a list of what is theirs: empty, which
/// matches nothing, when they set their name but aren't in this project yet.
pub(crate) fn me_or_no_one(conn: &Connection, project_id: &str) -> Result<String, CoreError> {
    match me(conn, project_id, false)? {
        Some(id) => Ok(id),
        None if profile(conn)?.is_some() => Ok(String::new()),
        None => Err(no_profile()),
    }
}

pub(crate) fn no_profile() -> CoreError {
    CoreError::invalid("Set your name first: in Settings, or with `mugen me --name \"Your name\"`.")
}

pub(crate) fn assign(
    conn: &Connection,
    task_id: &str,
    member_id: Option<&str>,
    actor: &str,
) -> Result<TaskItem, CoreError> {
    let task = db::task(conn, task_id)?;
    if let Some(id) = member_id {
        let member = member(conn, id)?;
        if member.project_id != task.project_id {
            return Err(CoreError::invalid("A task can only be assigned to someone in its own project."));
        }
        if !member.active() {
            return Err(CoreError::invalid(format!("{} is no longer in this project.", member.name)));
        }
    }
    if task.assignee_id.as_deref() == member_id {
        return Ok(task);
    }
    save_assignee(conn, &task, member_id)?;
    let (old, new) = (json!(task.assignee_id), json!(member_id));
    let (from, to) = (name_of(conn, &old), name_of(conn, &new));
    crate::store::record_raw(conn, task_id, "assignee", (&from, old), (&to, new), actor)?;
    db::task(conn, task_id)
}

/// Someone new in a project, by name.
pub(crate) fn new_member(id: String, project_id: &str, name: &str) -> Result<Member, CoreError> {
    let name = checked_name(name)?;
    Ok(Member {
        id,
        color: checked_color("", &name)?,
        icon: String::new(),
        state: MemberState::Active,
        created_at: db::now_millis(),
        is_me: false,
        project_id: project_id.into(),
        name,
    })
}

/// Takes the open tasks from someone who is out of the project.
pub(crate) fn unassign(conn: &Connection, member_id: &str, actor: &str) -> Result<(), CoreError> {
    for task in db::all_tasks(conn)? {
        if task.assignee_id.as_deref() == Some(member_id) && task.status != TaskStatus::Done {
            assign(conn, &task.id, None, actor)?;
        }
    }
    Ok(())
}

/// What stands for someone without a picture: "AM" for Ama Mensah, "A" for Ama.
#[uniffi::export]
pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|word| word.chars().next());
    let last = words.next_back().and_then(|word| word.chars().next());
    [first, last].into_iter().flatten().flat_map(char::to_uppercase).collect()
}

#[uniffi::export]
impl ProjectStore {
    /// This device's person. An empty name when they haven't set one.
    pub fn profile(&self) -> Result<Profile, CoreError> {
        Ok(profile(&self.connection())?.unwrap_or_default())
    }

    /// Sets how this device's person shows up, in every project they are in, and adds them to the
    /// rest. An empty name goes back to changes without one; what's written stays.
    pub fn set_profile(&self, profile: Profile) -> Result<Profile, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        if profile.name.trim().is_empty() {
            transaction.execute("DELETE FROM profile", [])?;
            transaction.commit()?;
            return Ok(Profile::default());
        }
        let name = checked_name(&profile.name)?;
        let saved = Profile { color: checked_color(&profile.color, &name)?, icon: checked_icon(&profile.icon)?, name };
        transaction.execute(
            "INSERT OR REPLACE INTO profile (one, name, color, icon) VALUES (1, ?1, ?2, ?3)",
            [&saved.name, &saved.color, &saved.icon],
        )?;
        for project in db::projects(&transaction, false)? {
            me(&transaction, &project.id, true)?;
        }
        for member in members(&transaction, None)?.into_iter().filter(|member| member.is_me) {
            let Profile { name, color, icon } = saved.clone();
            upsert_member(&transaction, &Member { name, color, icon, ..member })?;
        }
        transaction.commit()?;
        Ok(saved)
    }

    /// Everyone who is or was in the project, or in any project without one. Those still in it come
    /// first, by name.
    pub fn members(&self, project_id: Option<String>) -> Result<Vec<Member>, CoreError> {
        members(&self.connection(), project_id.as_deref())
    }

    pub fn add_member(&self, project_id: String, name: String) -> Result<Member, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        db::project(&transaction, &project_id)?;
        let row = new_member(db::new_id(), &project_id, &name)?;
        upsert_member(&transaction, &row)?;
        transaction.commit()?;
        Ok(row)
    }

    /// Saves a member's name, color, and picture. This device's person changes theirs with
    /// `set_profile`, so they stay the same person everywhere.
    pub fn update_member(&self, member: Member) -> Result<Member, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let saved = self::member(&transaction, &member.id)?;
        if saved.is_me && profile(&transaction)?.is_some() {
            return Err(CoreError::invalid("This is you: change your name and picture in Settings."));
        }
        check_typed_in(&transaction, &saved)?;
        let name = checked_name(&member.name)?;
        let edited =
            Member { color: checked_color(&member.color, &name)?, icon: checked_icon(&member.icon)?, name, ..saved };
        upsert_member(&transaction, &edited)?;
        transaction.commit()?;
        Ok(edited)
    }

    /// Takes someone out of the project. Their name stays in History and on what they finished;
    /// their open tasks become unassigned.
    pub fn remove_member(&self, id: String) -> Result<Member, CoreError> {
        let actor = self.current_actor();
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let saved = member(&transaction, &id)?;
        if saved.is_me && profile(&transaction)?.is_some() {
            return Err(CoreError::invalid("This is you, so you stay in the project."));
        }
        check_typed_in(&transaction, &saved)?;
        unassign(&transaction, &id, &actor)?;
        let removed = Member { state: MemberState::Removed, ..saved };
        upsert_member(&transaction, &removed)?;
        transaction.commit()?;
        Ok(removed)
    }

    /// Brings back someone who was removed.
    pub fn return_member(&self, id: String) -> Result<Member, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let saved = member(&transaction, &id)?;
        check_typed_in(&transaction, &saved)?;
        let back = Member { state: MemberState::Active, ..saved };
        upsert_member(&transaction, &back)?;
        transaction.commit()?;
        Ok(back)
    }

    /// Says which member of their project this device's person is, when it was guessed wrong or they
    /// are in the list twice.
    pub fn set_me(&self, member_id: String) -> Result<Member, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let Profile { name, color, icon } = profile(&transaction)?.ok_or_else(no_profile)?;
        let saved = member(&transaction, &member_id)?;
        if !saved.active() {
            return Err(CoreError::invalid(format!("{} is no longer in this project.", saved.name)));
        }
        check_typed_in(&transaction, &saved)?;
        if let Some(me) = known_me(&transaction, &saved.project_id)? {
            check_typed_in(&transaction, &member(&transaction, &me)?)?;
        }
        remember_me(&transaction, &saved.project_id, &saved.id)?;
        let mine = Member { name, color, icon, is_me: true, ..saved };
        upsert_member(&transaction, &mine)?;
        transaction.commit()?;
        Ok(mine)
    }

    /// Assigns the task to a member of its project, or to no one.
    pub fn set_assignee(&self, task_id: String, member_id: Option<String>) -> Result<TaskItem, CoreError> {
        let actor = self.current_actor();
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let task = assign(&transaction, &task_id, member_id.as_deref(), &actor)?;
        transaction.commit()?;
        Ok(task)
    }

    /// `assign_to_me` inside a write that is open already.
    pub(crate) fn assign_in_write(&self, task_id: &str) -> Result<TaskItem, CoreError> {
        let actor = self.current_actor();
        let connection = self.connection();
        let project_id = db::task(&connection, task_id)?.project_id;
        let me = me(&connection, &project_id, true)?.ok_or_else(no_profile)?;
        assign(&connection, task_id, Some(&me), &actor)
    }

    /// Takes whoever it is off the task, inside a write that is open already.
    pub(crate) fn unassign_in_write(&self, task_id: &str) -> Result<TaskItem, CoreError> {
        let actor = self.current_actor();
        assign(&self.connection(), task_id, None, &actor)
    }

    /// Assigns the task to this device's person, who joins its project if they weren't in it.
    pub fn assign_to_me(&self, task_id: String) -> Result<TaskItem, CoreError> {
        let actor = self.current_actor();
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let project_id = db::task(&transaction, &task_id)?.project_id;
        let me = me(&transaction, &project_id, true)?.ok_or_else(no_profile)?;
        let task = assign(&transaction, &task_id, Some(&me), &actor)?;
        transaction.commit()?;
        Ok(task)
    }

    /// The open tasks assigned to this device's person in every active project: what's being worked
    /// on first, then by due date.
    pub fn my_tasks(&self) -> Result<Vec<TaskItem>, CoreError> {
        let connection = self.connection();
        let mine: std::collections::HashSet<String> =
            members(&connection, None)?.into_iter().filter(|member| member.is_me).map(|member| member.id).collect();
        if mine.is_empty() {
            return Ok(Vec::new());
        }
        let projects: Vec<String> = db::projects(&connection, false)?.into_iter().map(|project| project.id).collect();
        let mut tasks: Vec<TaskItem> = db::all_tasks(&connection)?
            .into_iter()
            .filter(|task| task.assignee_id.as_ref().is_some_and(|id| mine.contains(id)))
            .filter(|task| task.status != TaskStatus::Done && task.archived_at.is_none())
            .filter(|task| projects.contains(&task.project_id))
            .collect();
        let rank = |task: &TaskItem| match task.status {
            TaskStatus::Doing => 0,
            TaskStatus::Todo => 1,
            _ => 2,
        };
        tasks.sort_by_key(|task| {
            let place = projects.iter().position(|id| *id == task.project_id);
            (rank(task), task.due_date.is_none(), task.due_date.clone(), place, task.sort_order)
        });
        Ok(tasks)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::model::{Project, TaskChange, TaskStatus};
    use crate::store::IN_MEMORY;
    use crate::transfer::ImportMode;

    fn store() -> Arc<ProjectStore> {
        ProjectStore::open(IN_MEMORY.into()).unwrap()
    }

    fn named(name: &str) -> Profile {
        Profile { name: name.into(), ..Profile::default() }
    }

    fn task(store: &ProjectStore, project: &Project, title: &str) -> TaskItem {
        let lane = store.lanes(project.id.clone()).unwrap().remove(1);
        store.create_task(lane.id, title.into(), false).unwrap()
    }

    fn now(store: &ProjectStore, task: &TaskItem) -> TaskItem {
        store.task(task.id.clone()).unwrap().unwrap()
    }

    fn lines(store: &ProjectStore) -> Vec<Value> {
        store.changes_for(0, 10_000, "", "").unwrap()
    }

    fn sync(from: &ProjectStore, to: &ProjectStore) -> crate::apply::Summary {
        let device = to.device().unwrap();
        to.apply_changes(&from.changes_for(0, 10_000, &device, "").unwrap()).unwrap()
    }

    fn entry(store: &ProjectStore, task: &TaskItem, field: &str) -> TaskChange {
        store.task_history(task.id.clone()).unwrap().into_iter().find(|change| change.field == field).unwrap()
    }

    #[test]
    fn without_a_name_nothing_is_different() {
        let store = store();
        let web = store.create_project("Website".into()).unwrap();
        let item = task(&store, &web, "Fix header");
        assert!(store.members(None).unwrap().is_empty());
        assert!(lines(&store).iter().all(|line| line.get("member").is_none() && line["entity"] != "member"));
        let created = entry(&store, &item, "created");
        assert_eq!((created.who.as_str(), created.member_id.as_str()), ("", ""));
        assert!(store.my_tasks().unwrap().is_empty());
        let error = store.assign_to_me(item.id).unwrap_err().to_string();
        assert!(error.contains("Set your name first"), "{error}");
    }

    #[test]
    fn setting_a_name_joins_every_project_with_an_id_of_its_own() {
        let store = store();
        let web = store.create_project("Website".into()).unwrap();
        let saved = store.set_profile(Profile { icon: "🌍".into(), ..named(" Ama ") }).unwrap();
        assert_eq!((saved.name.as_str(), saved.icon.as_str()), ("Ama", "🌍"));
        assert!(PROJECT_COLORS.contains(&saved.color.as_str()));
        let app = store.create_project("App".into()).unwrap();

        let everyone = store.members(None).unwrap();
        assert_eq!(everyone.len(), 2);
        assert!(everyone.iter().all(|member| member.is_me && member.name == "Ama"));
        assert_ne!(everyone[0].id, everyone[1].id);

        store.set_profile(Profile { color: "teal".into(), ..named("Ama Mensah") }).unwrap();
        for project in [&web, &app] {
            let members = store.members(Some(project.id.clone())).unwrap();
            assert_eq!(members.len(), 1);
            assert_eq!((members[0].name.as_str(), members[0].color.as_str()), ("Ama Mensah", "teal"));
        }
        for bad in ["a\nb", &"x".repeat(61)] {
            assert!(store.set_profile(named(bad)).is_err());
        }
        assert!(store.set_profile(Profile { color: "beige".into(), ..named("Ama") }).is_err());
        assert!(store.set_profile(Profile { icon: "nope".into(), ..named("Ama") }).is_err());
        assert_eq!(store.set_profile(named("")).unwrap(), Profile::default());
        assert_eq!(store.members(Some(web.id)).unwrap().len(), 1);
    }

    #[test]
    fn history_says_who_did_it_and_with_which_agent() {
        let store = store();
        let web = store.create_project("Website".into()).unwrap();
        store.set_profile(named("Ama")).unwrap();
        let item = task(&store, &web, "Fix header");
        assert_eq!(entry(&store, &item, "created").who, "Ama");
        store.set_actor("claude");
        store.update_task(TaskItem { priority: crate::model::Priority::High, ..item.clone() }).unwrap();
        let change = entry(&store, &item, "priority");
        assert_eq!((change.actor.as_str(), change.who.as_str()), ("claude", "Claude for Ama"));
        store.set_actor(crate::github::import::CONNECTOR);
        store.update_task(TaskItem { title: "Header".into(), ..now(&store, &item) }).unwrap();
        assert_eq!(entry(&store, &item, "title").who, "github");
        assert_eq!(who("Ama", "cli"), "Ama (mugen command)");
        assert_eq!(["Ama", " kofi  van der berg ", "", "élan"].map(initials), ["A", "KB", "", "É"]);

        // A rename shows on what they did before.
        store.set_actor("");
        store.set_profile(named("Ama Mensah")).unwrap();
        assert_eq!(entry(&store, &item, "created").who, "Ama Mensah");
    }

    #[test]
    fn a_task_is_assigned_to_someone_in_its_own_project() {
        let store = store();
        let (web, app) = (store.create_project("Web".into()).unwrap(), store.create_project("App".into()).unwrap());
        store.set_profile(named("Ama")).unwrap();
        let ben = store.add_member(web.id.clone(), "Ben".into()).unwrap();
        let elsewhere = store.add_member(app.id.clone(), "Efua".into()).unwrap();
        let item = task(&store, &web, "Fix header");

        let assigned = store.set_assignee(item.id.clone(), Some(ben.id.clone())).unwrap();
        assert_eq!(assigned.assignee_id, Some(ben.id.clone()));
        let change = entry(&store, &item, "assignee");
        assert_eq!((change.old_value.as_str(), change.new_value.as_str(), change.who.as_str()), ("", "Ben", "Ama"));
        assert!(store.set_assignee(item.id.clone(), Some(elsewhere.id)).is_err());
        assert!(store.set_assignee(item.id.clone(), Some("nobody".into())).is_err());

        // Saving the task from an older copy leaves its assignee alone.
        store.update_task(TaskItem { title: "Header".into(), ..item.clone() }).unwrap();
        assert_eq!(now(&store, &item).assignee_id, Some(ben.id));

        store.assign_to_me(item.id.clone()).unwrap();
        assert_eq!(store.my_tasks().unwrap().len(), 1);
        store.set_task_status(item.id.clone(), TaskStatus::Done).unwrap();
        assert!(store.my_tasks().unwrap().is_empty());

        let ben_again = store.task_history(item.id.clone()).unwrap();
        let change = ben_again.iter().find(|change| change.new_value == "Ben").unwrap();
        store.restore_change(format!("t{}", change.seq)).unwrap();
        assert_eq!(entry(&store, &item, "assignee").new_value, "Ben");
        store.set_assignee(item.id.clone(), None).unwrap();
        assert_eq!(now(&store, &item).assignee_id, None);
    }

    #[test]
    fn someone_removed_keeps_their_name_and_loses_open_tasks() {
        let store = store();
        let web = store.create_project("Web".into()).unwrap();
        store.set_profile(named("Ama")).unwrap();
        let ben = store.add_member(web.id.clone(), "Ben".into()).unwrap();
        let (open, done) = (task(&store, &web, "Open"), task(&store, &web, "Done"));
        for item in [&open, &done] {
            store.set_assignee(item.id.clone(), Some(ben.id.clone())).unwrap();
        }
        store.set_task_status(done.id.clone(), TaskStatus::Done).unwrap();
        store.remove_member(ben.id.clone()).unwrap();
        assert_eq!(now(&store, &open).assignee_id, None);
        assert_eq!(now(&store, &done).assignee_id, Some(ben.id.clone()));
        assert_eq!(entry(&store, &open, "assignee").old_value, "Ben");
        assert!(store.set_assignee(open.id.clone(), Some(ben.id.clone())).is_err());
        let me = store.members(Some(web.id.clone())).unwrap().into_iter().find(|member| member.is_me).unwrap();
        assert!(store.remove_member(me.id).is_err());
        store.return_member(ben.id.clone()).unwrap();
        store.set_assignee(open.id, Some(ben.id)).unwrap();
    }

    #[test]
    fn people_and_assignees_reach_other_devices_and_the_newest_wins() {
        let (a, b) = (store(), store());
        let web = a.create_project("Web".into()).unwrap();
        a.set_profile(named("Ama")).unwrap();
        b.set_profile(named("Ben")).unwrap();
        let item = task(&a, &web, "Fix header");
        a.assign_to_me(item.id.clone()).unwrap();
        assert_eq!(sync(&a, &b).refused, 0);
        let ama = now(&b, &item).assignee_id.unwrap();
        assert!(b.members(None).unwrap().iter().all(|member| !member.is_me));
        assert_eq!(entry(&b, &item, "assignee").who, "Ama");
        assert!(b.my_tasks().unwrap().is_empty());

        // Ben joins with the first thing he does there.
        std::thread::sleep(std::time::Duration::from_millis(3));
        b.assign_to_me(item.id.clone()).unwrap();
        sync(&b, &a);
        let ben = now(&a, &item).assignee_id.unwrap();
        assert_ne!(ama, ben);
        assert_eq!(entry(&a, &item, "assignee").who, "Ben");
        let names = |store: &ProjectStore| {
            store.members(None).unwrap().into_iter().map(|member| member.name).collect::<Vec<_>>()
        };
        assert_eq!(names(&a), ["Ama", "Ben"]);
        assert_eq!(names(&b), ["Ama", "Ben"]);

        // Removed there while assigned here: no device shows an open task as theirs.
        std::thread::sleep(std::time::Duration::from_millis(3));
        a.remove_member(ben.clone()).unwrap();
        b.set_assignee(item.id.clone(), Some(ama)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        b.set_assignee(item.id.clone(), Some(ben)).unwrap();
        sync(&a, &b);
        sync(&b, &a);
        assert_eq!((now(&a, &item).assignee_id, now(&b, &item).assignee_id), (None, None));
    }

    #[test]
    fn the_same_person_on_two_computers_is_one_member() {
        let (a, b) = (store(), store());
        a.create_project("Web".into()).unwrap();
        a.set_profile(named("Ama")).unwrap();
        b.set_profile(named("ama")).unwrap();
        sync(&a, &b);
        let web = b.projects(false).unwrap().remove(0);
        task(&b, &web, "From the laptop");
        let members = b.members(None).unwrap();
        assert_eq!(members.len(), 1);
        assert!(members[0].is_me);

        // Guessed wrong: they say who they are.
        let other = b.add_member(web.id.clone(), "Ama M.".into()).unwrap();
        b.set_me(other.id.clone()).unwrap();
        let mine: Vec<Member> = b.members(None).unwrap().into_iter().filter(|member| member.is_me).collect();
        assert_eq!((mine.len(), mine[0].id.as_str()), (1, other.id.as_str()));
    }

    /// The line that says who is in it can't come before the project: it would be refused.
    #[test]
    fn whoever_makes_a_project_is_in_it_on_other_devices_too() {
        let (a, b) = (store(), store());
        a.set_profile(named("Ama")).unwrap();
        let web = a.create_project("Web".into()).unwrap();
        assert_eq!(sync(&a, &b).refused, 0);
        assert_eq!(b.members(Some(web.id.clone())).unwrap()[0].name, "Ama");
        let made = lines(&a).into_iter().find(|line| line["entity"] == "project").unwrap();
        assert_eq!(made["member"], json!(a.members(Some(web.id)).unwrap()[0].id), "and is known to have made it");
    }

    #[test]
    fn lines_a_device_may_not_send_are_refused() {
        let (a, b) = (store(), store());
        let web = a.create_project("Web".into()).unwrap();
        a.set_profile(named("Ama")).unwrap();
        let item = task(&a, &web, "Fix header");
        a.assign_to_me(item.id.clone()).unwrap();
        sync(&a, &b);
        let private = b.create_project("Private".into()).unwrap();
        let secret = b.add_member(private.id.clone(), "Efua".into()).unwrap();
        let line = |entity: &str, op: &str, field: &str, id: &str, new: Value| {
            let mut line = lines(&a).pop().unwrap();
            let clock = line["clock"].as_str().unwrap().to_string();
            // A later clock of the same device.
            let (time, rest) = clock.split_once('-').unwrap();
            line["clock"] = json!(format!("{}-{rest}", time.parse::<i64>().unwrap() + 60_000));
            line["id"] = json!(format!("{}{entity}{op}{field}{id}", line["id"].as_str().unwrap()));
            for (key, value) in [("entity", entity), ("op", op), ("field", field), ("entity_id", id)] {
                line[key] = json!(value);
            }
            line["new"] = new;
            line
        };
        for bad in [
            line("assignee", "set", "member_id", &item.id, json!(secret.id)),
            line("assignee", "create", "", &item.id, json!({})),
            line("assignee", "delete", "", &item.id, Value::Null),
            line("member", "set", "project_id", &secret.id, json!(web.id)),
            line("member", "set", "name", &secret.id, json!("  ")),
            line("task", "set", "assignee_id", &item.id, json!(secret.id)),
        ] {
            let summary = b.apply_changes(std::slice::from_ref(&bad)).unwrap();
            assert_eq!(summary.refused, 1, "{bad}");
        }
        assert_eq!(now(&b, &item).assignee_id, now(&a, &item).assignee_id);
        assert_eq!(member(&b.tests_connection(), &secret.id).unwrap(), secret);
    }

    #[test]
    fn a_line_from_a_newer_version_waits_for_the_update() {
        let (a, b) = (store(), store());
        let web = a.create_project("Web".into()).unwrap();
        sync(&a, &b);
        let mut line = lines(&a).pop().unwrap();
        line["entity"] = json!("reaction");
        line["id"] = json!(format!("{}x", line["id"].as_str().unwrap()));
        for _ in 0..2 {
            let summary = b.apply_changes(std::slice::from_ref(&line)).unwrap();
            assert_eq!((summary.refused, summary.applied), (1, 0));
            assert!(summary.refusals[0].reason.contains("kept until Mugen is updated"));
        }
        let waiting = |store: &ProjectStore| -> i64 {
            store.tests_connection().query_row("SELECT COUNT(*) FROM waiting_line", [], |row| row.get(0)).unwrap()
        };
        assert_eq!(waiting(&b), 1);

        // As if an earlier version had put away a line this one knows.
        a.set_profile(named("Ama")).unwrap();
        let known = lines(&a).into_iter().find(|line| line["entity"] == "member").unwrap();
        b.tests_connection()
            .execute("INSERT INTO waiting_line (id, line) VALUES ('k', ?1)", [known.to_string()])
            .unwrap();
        assert_eq!(b.apply_changes(&[]).unwrap().applied, 1);
        assert_eq!(b.members(Some(web.id)).unwrap()[0].name, "Ama");
        assert_eq!(waiting(&b), 1);
    }

    #[test]
    fn an_export_brings_people_and_who_did_what() {
        let store = store();
        let web = store.create_project("Web".into()).unwrap();
        store.set_profile(named("Ama")).unwrap();
        let ben = store.add_member(web.id.clone(), "Ben".into()).unwrap();
        let item = task(&store, &web, "Fix header");
        store.set_assignee(item.id.clone(), Some(ben.id.clone())).unwrap();
        let file = store.export_json().unwrap();
        assert!(!file.contains("is_me"));

        let other = self::store();
        other.import_json(file.clone(), ImportMode::Replace).unwrap();
        assert_eq!(now(&other, &item).assignee_id, Some(ben.id.clone()));
        assert_eq!(entry(&other, &item, "assignee").who, "Ama");
        assert!(other.members(None).unwrap().iter().all(|member| !member.is_me));

        // Back into the first one, they are still themselves; a file from before people leaves the assignee.
        store.import_json(file.clone(), ImportMode::Replace).unwrap();
        assert_eq!(store.members(None).unwrap().iter().filter(|member| member.is_me).count(), 1);
        assert_eq!(store.members(None).unwrap().len(), 2);
        let mut old: Value = serde_json::from_str(&file).unwrap();
        old["version"] = json!(15);
        old.as_object_mut().unwrap().remove("members");
        old["tasks"][0].as_object_mut().unwrap().remove("assignee_id");
        store.import_json(old.to_string(), ImportMode::Merge).unwrap();
        assert_eq!(now(&store, &item).assignee_id, Some(ben.id));
    }

    #[test]
    fn discarding_puts_people_and_assignees_back() {
        let store = store();
        let web = store.create_project("Web".into()).unwrap();
        let ben = store.add_member(web.id.clone(), "Ben".into()).unwrap();
        let item = task(&store, &web, "Fix header");
        store.set_assignee(item.id.clone(), Some(ben.id.clone())).unwrap();
        let sent = lines(&store).last().unwrap()["seq"].as_i64().unwrap();
        store.add_member(web.id.clone(), "Efua".into()).unwrap();
        store.set_assignee(item.id.clone(), None).unwrap();
        store.delete_task(item.id.clone()).unwrap();
        let result = store.discard_changes(sent).unwrap();
        assert_eq!((result.restored, result.not_restored), (1, 0));
        assert_eq!(now(&store, &item).assignee_id, Some(ben.id));
        assert_eq!(store.members(Some(web.id)).unwrap().len(), 1);
    }
}
