//! What others changed in a project since the person here last looked, and its activity by day.
//!
//! Both are read from the change feed. How far someone has looked is personal: it's kept in tables
//! that are never in the feed or an export, so nobody sees who read what.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::db;
use crate::error::CoreError;
use crate::feed::{self, TaskChanges, TaskRow};
use crate::model::{Lane, Module, TaskItem, TaskStatus};
use crate::people::{self, Member};
use crate::store::ProjectStore;

/// Changes to one task by one person this close together are one entry in the activity.
const TOGETHER: i64 = 60 * 60 * 1000;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- The newest change of the project that was looked at here.
         CREATE TABLE news_seen (
            project_id TEXT PRIMARY KEY REFERENCES project(id) ON DELETE CASCADE,
            seq        INTEGER NOT NULL
         );
         -- The same for a task that was opened since.
         CREATE TABLE news_seen_task (
            task_id TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
            seq     INTEGER NOT NULL
         );",
    )?;
    Ok(())
}

/// What one person did to one task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct NewsEntry {
    pub task_id: String,
    /// `WEB-12`, or empty for a deleted task nobody remembers the number of.
    pub name: String,
    pub title: String,
    /// "Ben", or "Claude for Ben".
    pub who: String,
    /// Empty when it isn't known who it was.
    pub member_id: String,
    /// Goes on after the name: "finished it and changed the notes".
    pub what: String,
    /// When the newest of it was done.
    pub at: i64,
    /// Whether the task is on the board, to open it.
    pub is_here: bool,
}

/// What changed since the person here last looked.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct News {
    /// "Ben finished 4 tasks and added 2. Ama changed 1." Empty when there is nothing new.
    pub summary: String,
    /// Newest first.
    pub entries: Vec<NewsEntry>,
    /// For `see_news`: what arrives after this was read stays news.
    pub through: i64,
}

/// Part of a project's activity, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Activity {
    pub entries: Vec<NewsEntry>,
    /// For the next, older part. Nothing at the beginning of the project.
    pub before: Option<i64>,
}

/// What a change was, in the order it's told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Did {
    Added,
    Finished,
    Changed,
    Archived,
    Deleted,
}

/// What ids mean in one project.
struct Names {
    key: String,
    lanes: Vec<Lane>,
    modules: Vec<Module>,
    members: Vec<Member>,
}

impl Names {
    fn load(store: &ProjectStore, project_id: &str) -> Result<Self, CoreError> {
        // On its own line: the connection must be free again for the calls below.
        let key = db::project(&store.connection(), project_id)?.key;
        Ok(Self {
            key,
            lanes: store.lanes(project_id.into())?,
            modules: store.modules(project_id.into())?,
            members: store.members(Some(project_id.into()))?,
        })
    }

    /// What a change did, in words that go on after a name.
    fn tell(&self, row: &TaskRow) -> (Did, String) {
        let new = row.new.as_str().unwrap_or_default();
        let words = match (row.op.as_str(), row.field.as_str()) {
            ("create", _) => return (Did::Added, "added it".into()),
            ("archive", _) => return (Did::Archived, "archived it".into()),
            ("delete", _) => return (Did::Deleted, "deleted it".into()),
            ("restore", _) => "brought it back".into(),
            (_, "lane_id") => match self.lanes.iter().find(|lane| lane.id == new) {
                Some(lane) if lane.status == TaskStatus::Done => return (Did::Finished, "finished it".into()),
                Some(lane) => format!("moved it to {}", lane.name),
                None => "moved it".into(),
            },
            (_, "comment") => "commented".into(),
            (_, "title") => "renamed it".into(),
            (_, "notes") => "changed the notes".into(),
            (_, "label_ids") => "changed the labels".into(),
            (_, "priority") if new == "none" => "cleared the priority".into(),
            (_, "priority") => format!("set the priority to {new}"),
            (_, "kind") => format!("changed the type to {new}"),
            (_, "due_date") if new.is_empty() => "removed the due date".into(),
            (_, "due_date") => format!("set the due date to {}", day(new)),
            (_, "module_id") => match self.modules.iter().find(|module| module.id == new) {
                Some(module) => format!("put it in {}", module.name),
                None if new.is_empty() => "took it out of its module".into(),
                None => "changed the module".into(),
            },
            (_, "member_id") => match self.members.iter().find(|member| member.id == new) {
                Some(member) if member.is_me => "assigned it to you".into(),
                Some(member) if member.id == row.member_id => "took it".into(),
                Some(member) => format!("assigned it to {}", member.name),
                None => "unassigned it".into(),
            },
            _ => "changed it".into(),
        };
        (Did::Changed, words)
    }
}

/// "Mar 3, 2027" for `2027-03-03`.
pub(crate) fn day(date: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts: Vec<usize> = date.split('-').filter_map(|part| part.parse().ok()).collect();
    match parts[..] {
        [year, month @ 1..=12, day] => format!("{} {day}, {year}", MONTHS[month - 1]),
        _ => date.into(),
    }
}

/// "a", "a and b", "a, b, and c".
fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [one, other] => format!("{one} and {other}"),
        [most @ .., last] => format!("{}, and {last}", most.join(", ")),
    }
}

/// One person's changes to one task, while they are put together.
struct Group {
    task_id: String,
    who: String,
    member_id: String,
    at: i64,
    /// By field, so that an edit made in ten steps is told once, as it ended.
    did: Vec<(String, Did, String)>,
}

impl Group {
    fn new(row: &TaskRow, who: String) -> Self {
        let (task_id, member_id) = (row.task_id.clone(), row.member_id.clone());
        Self { task_id, who, member_id, at: row.at, did: Vec::new() }
    }

    fn add(&mut self, row: &TaskRow, (did, words): (Did, String)) {
        let field = if row.op == "set" { row.field.clone() } else { "whole".into() };
        // Added and then archived: both count.
        self.did.retain(|(before, kind, _)| *before != field || (*kind == Did::Added && did != Did::Added));
        self.did.push((field, did, words));
        self.at = self.at.max(row.at);
    }

    fn has(&self, did: Did) -> bool {
        self.did.iter().any(|(_, kind, _)| *kind == did)
    }

    /// What it comes down to for the summary: the one thing that says most.
    fn most(&self) -> Did {
        [Did::Deleted, Did::Finished, Did::Archived, Did::Added]
            .into_iter()
            .find(|did| self.has(*did))
            .unwrap_or(Did::Changed)
    }

    fn what(&self) -> String {
        let mut did: Vec<_> = self.did.iter().collect();
        did.sort_by_key(|(_, kind, _)| *kind);
        // How a new task was filled in, and what was done to one that is gone, says nothing more.
        let (added, deleted) = (self.has(Did::Added), self.has(Did::Deleted));
        did.retain(|(_, kind, _)| !(added && *kind == Did::Changed) && (!deleted || *kind == Did::Deleted));
        listed(&did.into_iter().map(|(_, _, words)| words.clone()).collect::<Vec<_>>())
    }
}

fn entry(store: &ProjectStore, names: &Names, group: &Group) -> Result<NewsEntry, CoreError> {
    let (number, title, is_here) = match store.task(group.task_id.clone())? {
        Some(task) => (Some(task.number), task.title, task.archived_at.is_none()),
        None => {
            let (number, title) = feed::remembered_task(&store.connection(), &group.task_id)?;
            (number, title.unwrap_or_default(), false)
        }
    };
    Ok(NewsEntry {
        name: number.map(|number| format!("{}-{number}", names.key)).unwrap_or_default(),
        title,
        what: group.what(),
        who: group.who.clone(),
        member_id: group.member_id.clone(),
        at: group.at,
        is_here,
        task_id: group.task_id.clone(),
    })
}

/// Whether a change is still how things are: not undone, and not lost to a newer one.
fn still_so(conn: &Connection, row: &TaskRow, task: Option<&TaskItem>) -> Result<bool, CoreError> {
    let Some(task) = task else { return Ok(row.op == "delete") };
    Ok(match row.op.as_str() {
        "create" => true,
        // Someone else's delete keeps the task here, archived.
        "archive" | "delete" => task.archived_at.is_some(),
        "restore" => task.archived_at.is_none(),
        // A deleted one isn't among the changes.
        _ if row.field == "comment" => true,
        _ => {
            let entity = if row.field == "member_id" { "assignee" } else { "task" };
            row.clock >= feed::current_clock(conn, entity, &row.task_id, &row.field)?
        }
    })
}

/// "Ben finished 4 tasks and added 2. Ama changed 1.", in the order of who did most.
fn summary(groups: &[Group], names: &Names) -> String {
    let mut people: Vec<(&str, Vec<&Group>)> = Vec::new();
    for group in groups {
        match people.iter_mut().find(|(id, _)| *id == group.member_id) {
            Some((_, all)) => all.push(group),
            None => people.push((&group.member_id, vec![group])),
        }
    }
    people.sort_by_key(|(_, all)| std::cmp::Reverse(all.len()));
    let mut noun = false;
    let told = people.into_iter().map(|(id, all)| {
        let name = names.members.iter().find(|member| member.id == id).map_or("Someone", |member| &member.name);
        let verbs = [
            (Did::Finished, "finished"),
            (Did::Added, "added"),
            (Did::Changed, "changed"),
            (Did::Archived, "archived"),
            (Did::Deleted, "deleted"),
        ];
        let did: Vec<String> = verbs
            .into_iter()
            .filter_map(|(did, verb)| {
                let count = all.iter().filter(|group| group.most() == did).count();
                if count == 0 {
                    return None;
                }
                let what = match (count, std::mem::replace(&mut noun, true)) {
                    (count, true) => count.to_string(),
                    (1, false) => "1 task".into(),
                    (count, false) => format!("{count} tasks"),
                };
                Some(format!("{verb} {what}"))
            })
            .collect();
        format!("{name} {}.", listed(&did))
    });
    told.collect::<Vec<_>>().join(" ")
}

/// How far the project was looked at. What is there before the first look isn't news.
fn seen(conn: &Connection, project_id: &str) -> Result<i64, CoreError> {
    let sql = "SELECT seq FROM news_seen WHERE project_id = ?1";
    let known = conn.prepare_cached(sql)?.query_row([project_id], |row| row.get(0)).optional()?;
    match known {
        Some(seq) => Ok(seq),
        None => {
            let newest = feed::latest(conn)?;
            mark(conn, project_id, newest)?;
            Ok(newest)
        }
    }
}

/// Never goes back, when two windows say so one after the other.
fn mark(conn: &Connection, project_id: &str, through: i64) -> Result<(), CoreError> {
    conn.prepare_cached(
        "INSERT INTO news_seen (project_id, seq) VALUES (?1, ?2)
         ON CONFLICT (project_id) DO UPDATE SET seq = MAX(seq, excluded.seq)",
    )?
    .execute(params![project_id, through])?;
    Ok(())
}

fn seen_tasks(conn: &Connection) -> Result<HashMap<String, i64>, CoreError> {
    let mut statement = conn.prepare_cached("SELECT task_id, seq FROM news_seen_task")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[uniffi::export]
impl ProjectStore {
    /// What other people changed in the project since the person here last looked, by task and
    /// person. Edits made in many steps count once, and what was undone since doesn't.
    pub fn news(&self, project_id: String) -> Result<News, CoreError> {
        let names = Names::load(self, &project_id)?;
        let (groups, through) = {
            let connection = self.connection();
            // First, so what is written meanwhile stays news.
            let through = feed::latest(&connection)?;
            let since = seen(&connection, &project_id)?;
            let opened = seen_tasks(&connection)?;
            let wanted =
                TaskChanges { since: Some(since), limit: u32::MAX, project_id: &project_id, ..TaskChanges::default() };
            let mut tasks: HashMap<String, Option<TaskItem>> = HashMap::new();
            let mut groups: Vec<Group> = Vec::new();
            let rows = feed::task_changes(&connection, &wanted)?;
            let added: HashSet<&str> =
                rows.iter().filter(|row| row.op == "create").map(|row| row.task_id.as_str()).collect();
            for row in &rows {
                // Without a member it's a connector's, or from before anyone had a name.
                let theirs = names.members.iter().any(|member| member.id == row.member_id && !member.is_me);
                if !theirs || opened.get(&row.task_id).is_some_and(|seq| row.seq <= *seq) {
                    continue;
                }
                if !tasks.contains_key(&row.task_id) {
                    tasks.insert(row.task_id.clone(), db::task(&connection, &row.task_id).ok());
                }
                let task = tasks[&row.task_id].as_ref();
                // It's in another project of theirs by now.
                if task.is_some_and(|task| task.project_id != project_id) || !still_so(&connection, row, task)? {
                    continue;
                }
                let told = names.tell(row);
                match groups.iter_mut().find(|one| one.task_id == row.task_id && one.member_id == row.member_id) {
                    Some(group) => group.add(row, told),
                    None => {
                        let mut group = Group::new(row, row.person.clone());
                        group.add(row, told);
                        groups.push(group);
                    }
                }
            }
            // Added and deleted since: the person here never knew of it.
            let deleted: HashSet<String> =
                groups.iter().filter(|one| one.has(Did::Deleted)).map(|one| one.task_id.clone()).collect();
            groups.retain(|one| !deleted.contains(&one.task_id) || !added.contains(one.task_id.as_str()));
            (groups, through)
        };
        let mut entries = groups.iter().map(|group| entry(self, &names, group)).collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.at));
        Ok(News { summary: summary(&groups, &names), entries, through })
    }

    /// The person here has read the news up to `through`.
    pub fn see_news(&self, project_id: String, through: i64) -> Result<(), CoreError> {
        let connection = self.connection();
        db::project(&connection, &project_id)?;
        mark(&connection, &project_id, through.min(feed::latest(&connection)?))
    }

    /// The person here opened the task, so what changed on it isn't news anymore, and the Inbox has
    /// nothing unread about it. Writes nothing when there was nothing.
    pub fn see_task(&self, task_id: String) -> Result<(), CoreError> {
        let connection = self.connection();
        let task = db::task(&connection, &task_id)?;
        crate::comments::see_task(&connection, &task_id)?;
        let newest: i64 = connection.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM change_feed
             WHERE (entity IN ('task', 'assignee') AND entity_id = ?1)
                OR (entity = 'comment' AND entity_id IN (SELECT id FROM comment WHERE task_id = ?1))",
            [&task_id],
            |row| row.get(0),
        )?;
        let opened = seen_tasks(&connection)?.get(&task_id).copied().unwrap_or_default();
        if newest <= seen(&connection, &task.project_id)?.max(opened) {
            return Ok(());
        }
        connection.execute(
            "INSERT OR REPLACE INTO news_seen_task (task_id, seq) VALUES (?1, ?2)",
            params![task_id, newest],
        )?;
        Ok(())
    }

    /// What everyone did in the project, newest first: all of it, or one person's. `before` is where
    /// the last part ended. Reads `limit` changes, so there can be fewer entries.
    pub fn activity(
        &self,
        project_id: String,
        member_id: Option<String>,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Activity, CoreError> {
        let names = Names::load(self, &project_id)?;
        let limit = limit.clamp(1, 1000);
        let mut rows = feed::task_changes(
            &self.connection(),
            &TaskChanges {
                before,
                limit: limit + 1,
                project_id: &project_id,
                member_id: member_id.as_deref().unwrap_or_default(),
                ..TaskChanges::default()
            },
        )?;
        let more = rows.len() > limit as usize;
        if more {
            rows.remove(0);
        }
        let before = rows.first().map(|row| row.seq).filter(|_| more);
        let mut groups: Vec<Group> = Vec::new();
        for row in &rows {
            let who = people::who(&row.person, &row.actor);
            let told = names.tell(row);
            let open = groups.iter_mut().rev().find(|one| one.task_id == row.task_id);
            match open.filter(|one| one.who == who && (row.at - one.at).abs() <= TOGETHER) {
                Some(group) => group.add(row, told),
                None => {
                    let mut group = Group::new(row, who);
                    group.add(row, told);
                    groups.push(group);
                }
            }
        }
        let mut entries = groups.iter().map(|group| entry(self, &names, group)).collect::<Result<Vec<_>, _>>()?;
        // By when it was done: what a computer that was offline did arrives late.
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.at));
        Ok(Activity { entries, before })
    }
}

/// For the command: raw ids mean nothing there.
pub(crate) fn as_json(entry: &NewsEntry) -> Value {
    serde_json::json!({
        "id": entry.name, "title": entry.title, "who": entry.who, "what": entry.what, "at": entry.at,
    })
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
