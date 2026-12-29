//! Reminders for due dates: one notification each morning with what is due and late, and a time of its
//! own for a single task.
//!
//! A due date is a day, so everything here counts in local days and minutes: a clock that was set
//! forward tells what it skipped at once, and one that goes back tells nothing twice. The apps ask
//! `reminders_to_tell` now and then, and right after the computer woke up. It answers everything
//! once, whatever window asks, and only what is still worth telling: a morning that was missed is
//! told later that day, never on the next.
//!
//! When to be reminded is personal, like the Inbox: nothing here is in the change feed or an export.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::connector::schedule::{civil_from_days, days_from_civil, local_minutes};
use crate::db;
use crate::error::CoreError;
use crate::model::{TaskItem, TaskStatus};
use crate::news;
use crate::people;
use crate::share;
use crate::store::ProjectStore;

const DAY: i64 = 24 * 60;
/// Nine in the morning.
const USUAL: u32 = 9 * 60;
/// More than this many at once are told as one.
const MOST: usize = 3;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(&format!(
        "CREATE TABLE reminder (
            one    INTEGER PRIMARY KEY CHECK (one = 1),
            is_on  INTEGER NOT NULL,
            minute INTEGER NOT NULL,
            -- The last local day, counted from 1970, that was told or needs no telling.
            day    INTEGER NOT NULL
         );
         INSERT INTO reminder (one, is_on, minute, day) VALUES (1, 0, {USUAL}, 0);
         CREATE TABLE task_reminder (
            task_id     TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
            days_before INTEGER NOT NULL,
            minute      INTEGER NOT NULL,
            set_at      INTEGER NOT NULL,
            -- The local minute, counted from 1970, it was last told for.
            told        INTEGER NOT NULL DEFAULT 0
         );"
    ))?;
    Ok(())
}

/// The notification each morning. Off until the person here turns it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReminderSettings {
    pub is_on: bool,
    /// The local time, in minutes after midnight.
    pub minute: u32,
}

/// When to remind of one task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct TaskReminder {
    pub task_id: String,
    /// 0 for the day it is due, 1 for the day before.
    pub days_before: u32,
    /// The local time, in minutes after midnight.
    pub minute: u32,
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Reminder {
    pub title: String,
    pub body: String,
    /// Empty when it is about several: a click then opens Home, and there is nothing to finish.
    pub task_id: String,
    /// Whether Tomorrow makes sense: not for something that is due later anyway.
    pub can_postpone: bool,
}

/// "2026-12-24" as days since 1970.
pub(crate) fn day_of(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
    Some(days_from_civil(parts.next()??, parts.next()?? as u32, parts.next()?? as u32))
}

pub(crate) fn date_of(day: i64) -> String {
    let (year, month, day) = civil_from_days(day);
    format!("{year:04}-{month:02}-{day:02}")
}

fn checked_minute(minute: u32) -> Result<u32, CoreError> {
    if i64::from(minute) < DAY { Ok(minute) } else { Err(CoreError::invalid("A time is between 00:00 and 23:59.")) }
}

/// "08:30" as minutes after midnight.
pub fn parse_time(text: &str) -> Result<u32, CoreError> {
    let read = |text: &str, most: u32| {
        let is_short = (1..=2).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        text.parse::<u32>().ok().filter(|number| is_short && *number <= most)
    };
    text.trim()
        .split_once(':')
        .and_then(|(hour, minute)| Some(read(hour, 23)? * 60 + read(minute, 59)?))
        .ok_or_else(|| CoreError::invalid(format!("'{text}' isn't a time. Write it like 08:30.")))
}

/// The way back.
pub fn time_text(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn settings(conn: &Connection) -> Result<ReminderSettings, CoreError> {
    Ok(conn.query_row("SELECT is_on, minute FROM reminder", [], |row| {
        Ok(ReminderSettings { is_on: row.get(0)?, minute: row.get(1)? })
    })?)
}

fn set_settings(conn: &Connection, wanted: &ReminderSettings, now: i64) -> Result<(), CoreError> {
    let minute = checked_minute(wanted.minute)?;
    if settings(conn)? == *wanted {
        return Ok(());
    }
    // A time that has passed starts tomorrow, and one still to come counts today.
    let day = if now.rem_euclid(DAY) >= i64::from(minute) { now.div_euclid(DAY) } else { 0 };
    conn.execute("UPDATE reminder SET is_on = ?1, minute = ?2, day = ?3", params![wanted.is_on, minute, day])?;
    Ok(())
}

fn task_reminder(conn: &Connection, task_id: &str) -> Result<Option<TaskReminder>, CoreError> {
    Ok(conn
        .prepare_cached("SELECT task_id, days_before, minute FROM task_reminder WHERE task_id = ?1")?
        .query_row([task_id], |row| {
            Ok(TaskReminder { task_id: row.get(0)?, days_before: row.get(1)?, minute: row.get(2)? })
        })
        .optional()?)
}

fn is_open(conn: &Connection, task: &TaskItem) -> Result<bool, CoreError> {
    Ok(task.status != TaskStatus::Done && task.archived_at.is_none() && !db::project(conn, &task.project_id)?.archived)
}

/// Whether the morning is about this task. In a shared project it's about those assigned to the person
/// here, and those nobody has that they made themselves.
fn is_for_me(conn: &Connection, task: &TaskItem) -> Result<bool, CoreError> {
    if !share::is_shared(conn, &task.project_id)? {
        return Ok(true);
    }
    let members = people::members(conn, Some(&task.project_id))?;
    let Some(me) = members.into_iter().find(|member| member.is_me) else { return Ok(false) };
    if let Some(assignee) = &task.assignee_id {
        return Ok(*assignee == me.id);
    }
    let maker: Option<Option<String>> = conn
        .prepare_cached(
            "SELECT (SELECT c.member_id FROM change_member c WHERE c.kind = 'feed' AND c.seq = change_feed.seq)
             FROM change_feed WHERE entity = 'task' AND entity_id = ?1 AND op = 'create' ORDER BY seq LIMIT 1",
        )?
        .query_row([&task.id], |row| row.get(0))
        .optional()?;
    Ok(maker.flatten().is_some_and(|maker| maker == me.id))
}

/// When the task got its due date, in milliseconds.
fn due_since(conn: &Connection, task: &TaskItem) -> Result<i64, CoreError> {
    let changed: Option<i64> = conn
        .prepare_cached(
            "SELECT MAX(at) FROM change_feed
             WHERE entity = 'task' AND entity_id = ?1 AND op = 'set' AND field = 'due_date'",
        )?
        .query_row([&task.id], |row| row.get(0))?;
    Ok(changed.unwrap_or(task.created_at))
}

/// The tasks with a time of their own that has come. Marks what it answers, and what came too late to
/// be of use: a time that had passed when it or the due date was set, or a day that is over.
fn single(conn: &Connection, now: i64, local: impl Fn(i64) -> i64) -> Result<Vec<(TaskItem, i64)>, CoreError> {
    let rows: Vec<(String, i64, i64, i64, i64)> = conn
        .prepare_cached("SELECT task_id, days_before, minute, set_at, told FROM task_reminder")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
        .collect::<Result<_, _>>()?;
    let mut found = Vec::new();
    for (task_id, days_before, minute, set_at, told) in rows {
        let task = db::task(conn, &task_id)?;
        let Some(due) = task.due_date.as_deref().and_then(day_of) else { continue };
        let at = (due - days_before) * DAY + minute;
        if at > now || at == told || !is_open(conn, &task)? {
            continue;
        }
        conn.execute("UPDATE task_reminder SET told = ?2 WHERE task_id = ?1", params![task_id, at])?;
        let known = local(set_at.max(due_since(conn, &task)?));
        if at > known && due >= now.div_euclid(DAY) {
            found.push((task, due));
        }
    }
    Ok(found)
}

/// What is due today or late, once the time of the morning has come. `None` when it hasn't, or was told.
fn morning(conn: &Connection, now: i64) -> Result<Option<Vec<(TaskItem, i64)>>, CoreError> {
    let today = now.div_euclid(DAY);
    let (is_on, minute, told): (bool, i64, i64) =
        conn.query_row("SELECT is_on, minute, day FROM reminder", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    // Yesterday again, as after a flight west, was told. Much further ahead, the clock was wrong then.
    let was_told = told == today || told == today + 1;
    if !is_on || was_told || now.rem_euclid(DAY) < minute {
        return Ok(None);
    }
    // A day with nothing counts as told too: what gets this date later today is no news to who set it.
    conn.execute("UPDATE reminder SET day = ?1", [today])?;
    let ids: Vec<String> = conn
        .prepare_cached(
            "SELECT id FROM task WHERE due_date <= ?1 AND status != 'done' AND archived_at IS NULL
             ORDER BY due_date DESC, sort_order, id",
        )?
        .query_map([date_of(today)], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut found = Vec::new();
    for id in ids {
        let task = db::task(conn, &id)?;
        if let Some(due) = task.due_date.as_deref().and_then(day_of)
            && is_open(conn, &task)?
            && is_for_me(conn, &task)?
        {
            found.push((task, due));
        }
    }
    Ok(Some(found))
}

fn name(conn: &Connection, task: &TaskItem) -> Result<String, CoreError> {
    Ok(format!("{}-{} {}", db::project(conn, &task.project_id)?.key, task.number, task.title))
}

fn about_one(conn: &Connection, task: &TaskItem, due: i64, today: i64) -> Result<Reminder, CoreError> {
    let body = match due - today {
        0 => "Due today".into(),
        1 => "Due tomorrow".into(),
        2.. => format!("Due {}", news::day(&date_of(due))),
        _ => format!("Late, it was due {}", news::day(&date_of(due))),
    };
    Ok(Reminder { title: name(conn, task)?, body, task_id: task.id.clone(), can_postpone: due <= today })
}

/// One notification for all of them.
fn about_all(conn: &Connection, tasks: &[(TaskItem, i64)], today: i64) -> Result<Vec<Reminder>, CoreError> {
    if let [] | [_] = tasks {
        return tasks.iter().map(|(task, due)| about_one(conn, task, *due, today)).collect();
    }
    let count = |matches: fn(i64) -> bool| tasks.iter().filter(|(_, due)| matches(due - today)).count();
    let parts = [
        (count(|days| days == 0), "due today"),
        (count(|days| days < 0), "late"),
        (count(|days| days > 0), "due soon"),
    ];
    let said: Vec<String> =
        parts.iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}")).collect();
    let mut lines = tasks.iter().take(MOST).map(|(task, _)| name(conn, task)).collect::<Result<Vec<_>, _>>()?;
    if tasks.len() > MOST {
        lines.push(format!("and {} more", tasks.len() - MOST));
    }
    Ok(vec![Reminder { title: said.join(", "), body: lines.join("\n"), task_id: String::new(), can_postpone: false }])
}

/// What to tell at the local minute `now`. `local` turns a time in milliseconds into one of those.
fn to_tell(conn: &Connection, now: i64, local: impl Fn(i64) -> i64) -> Result<Vec<Reminder>, CoreError> {
    let today = now.div_euclid(DAY);
    let own = single(conn, now, local)?;
    let mut rest = morning(conn, now)?.unwrap_or_default();
    // Said once is enough.
    rest.retain(|(task, _)| own.iter().all(|(told, _)| told.id != task.id));
    let mut all = if own.len() > MOST {
        about_all(conn, &own, today)?
    } else {
        own.iter().map(|(task, due)| about_one(conn, task, *due, today)).collect::<Result<_, _>>()?
    };
    all.extend(about_all(conn, &rest, today)?);
    Ok(all)
}

pub(crate) fn local_now() -> i64 {
    local_minutes(db::now_millis())
}

#[uniffi::export]
impl ProjectStore {
    pub fn reminder_settings(&self) -> Result<ReminderSettings, CoreError> {
        settings(&self.connection())
    }

    pub fn set_reminder_settings(&self, settings: ReminderSettings) -> Result<(), CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        set_settings(&transaction, &settings, local_now())?;
        transaction.commit()?;
        Ok(())
    }

    /// When the person here is reminded of this task, if they asked for it.
    pub fn task_reminder(&self, task_id: String) -> Result<Option<TaskReminder>, CoreError> {
        task_reminder(&self.connection(), &task_id)
    }

    /// Reminds of the task on the day it is due, or the day before, at this local time. It follows the
    /// due date when that moves.
    pub fn set_task_reminder(&self, reminder: TaskReminder) -> Result<(), CoreError> {
        let minute = checked_minute(reminder.minute)?;
        if reminder.days_before > 1 {
            return Err(CoreError::invalid("A reminder comes on the day a task is due, or the day before."));
        }
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        if db::task(&transaction, &reminder.task_id)?.due_date.is_none() {
            return Err(CoreError::invalid("Give the task a due date first: the reminder follows it."));
        }
        if task_reminder(&transaction, &reminder.task_id)?.as_ref() != Some(&reminder) {
            transaction.execute(
                "INSERT INTO task_reminder (task_id, days_before, minute, set_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (task_id) DO UPDATE SET days_before = ?2, minute = ?3, set_at = ?4, told = 0",
                params![reminder.task_id, reminder.days_before, minute, db::now_millis()],
            )?;
            transaction.commit()?;
        }
        Ok(())
    }

    pub fn remove_task_reminder(&self, task_id: String) -> Result<(), CoreError> {
        self.connection().execute("DELETE FROM task_reminder WHERE task_id = ?1", [task_id])?;
        Ok(())
    }

    /// The notifications that are due now. Each is answered once, whichever window asks.
    pub fn reminders_to_tell(&self) -> Result<Vec<Reminder>, CoreError> {
        let mut connection = self.connection();
        let asked: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM reminder WHERE is_on) OR EXISTS (SELECT 1 FROM task_reminder)",
            [],
            |row| row.get(0),
        )?;
        if !asked {
            return Ok(Vec::new());
        }
        let transaction = db::write(&mut connection)?;
        let reminders = to_tell(&transaction, local_now(), local_minutes)?;
        transaction.commit()?;
        Ok(reminders)
    }

    /// Makes the task due tomorrow, as the button on its notification says. One that was finished or
    /// moved to a later day since then stays as it is.
    pub fn postpone_task(&self, id: String) -> Result<TaskItem, CoreError> {
        // On its own line: the connection must be free again for the call below.
        let task = db::task(&self.connection(), &id)?;
        let today = local_now().div_euclid(DAY);
        if task.status == TaskStatus::Done || task.due_date.as_deref().and_then(day_of).is_some_and(|due| due > today) {
            return Ok(task);
        }
        let tomorrow = Some(date_of(today + 1));
        self.update_task_from(task.clone(), TaskItem { due_date: tomorrow, ..task })
    }
}

#[cfg(test)]
#[path = "reminders_tests.rs"]
mod tests;
