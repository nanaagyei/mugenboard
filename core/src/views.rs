//! Filters, and the views people save them as.
//!
//! What a filter lets through is decided here only, so a board, a saved view, and `mugen tasks --view`
//! show the same items in every app. Everything that is set must match, and any value within one kind
//! is enough: two labels and "High" are items with either label that are high.
//!
//! Views are personal, like reminders: nothing here is in the change feed or an export. They keep the
//! ids of labels and modules, so a renamed one still counts. A view whose project is gone is hidden
//! rather than deleted: a restored backup brings the project back under the same id.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::connector::schedule::local_minutes;
use crate::db;
use crate::error::CoreError;
use crate::model::{Priority, TaskItem, TaskKind, TaskStatus, required_text};
use crate::people;
use crate::reminders::date_of;
use crate::store::ProjectStore;

/// Stands for the person here in `TaskFilter::people`, whose id is another in every project.
const ME: &str = "me";
const LONGEST_NAME: usize = 60;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE saved_view (
            id         TEXT PRIMARY KEY,
            -- NULL for a view of all projects. No foreign key: see the top of views.rs.
            project_id TEXT,
            name       TEXT NOT NULL,
            filter     TEXT NOT NULL,
            is_list    INTEGER NOT NULL,
            sort_order INTEGER NOT NULL
         );",
    )?;
    Ok(())
}

/// When something is due, counted from today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum DueWindow {
    /// Before today, and not done.
    Late,
    Today,
    /// Today and the six days after it.
    Week,
    #[serde(rename = "none")]
    NoDate,
}

/// Whether two filters let the same through: which view a board shows now.
#[uniffi::export]
pub fn is_same_filter(one: &TaskFilter, other: &TaskFilter) -> bool {
    one.is_same(other)
}

impl DueWindow {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "late" | "overdue" => Some(Self::Late),
            "today" => Some(Self::Today),
            "week" => Some(Self::Week),
            "none" => Some(Self::NoDate),
            _ => None,
        }
    }
}

/// What a board shows. An empty one lets everything through.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct TaskFilter {
    pub label_ids: Vec<String>,
    pub module_ids: Vec<String>,
    pub priorities: Vec<Priority>,
    pub kinds: Vec<TaskKind>,
    pub statuses: Vec<TaskStatus>,
    pub due: Vec<DueWindow>,
    /// Member ids. An empty one stands for items nobody has, here or on GitHub, and "me" for the person here.
    pub people: Vec<String>,
    /// Only items that wait for another one.
    pub blocked: bool,
    /// Each must be in the title, the notes, or the id.
    pub words: String,
}

/// A filter with a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SavedView {
    /// Empty for one that isn't saved yet.
    #[serde(default)]
    pub id: String,
    /// `None` for a view of all projects.
    #[serde(default)]
    pub project_id: Option<String>,
    pub name: String,
    pub filter: TaskFilter,
    /// Opens as a list instead of a board.
    #[serde(default)]
    pub is_list: bool,
    /// A label, module, or person in it is gone, so it may show less than it did. Worked out when read.
    #[serde(default)]
    pub is_partial: bool,
}

/// What a filter needs to know besides the task.
struct Around {
    blocked: HashSet<String>,
    me: HashSet<String>,
    /// Tasks whose issue someone has on GitHub: nobody's here, and still not free.
    taken: HashSet<String>,
    today: String,
    in_a_week: String,
}

impl Around {
    fn load(conn: &Connection, today: i64) -> Result<Self, CoreError> {
        Ok(Self {
            blocked: db::blocked_task_ids(conn, None)?.into_iter().collect(),
            me: people::members(conn, None)?
                .into_iter()
                .filter(|member| member.is_me)
                .map(|member| member.id)
                .collect(),
            taken: crate::github::people::holders(conn)?.into_keys().collect(),
            today: date_of(today),
            in_a_week: date_of(today + 6),
        })
    }
}

fn any<T>(wanted: &[T], matches: impl Fn(&T) -> bool) -> bool {
    wanted.is_empty() || wanted.iter().any(matches)
}

impl TaskFilter {
    /// Whether it holds anything back.
    pub fn is_active(&self) -> bool {
        Self { words: self.words.trim().to_string(), ..self.clone() } != Self::default()
    }

    /// Whether both let the same through, whatever order things were picked in.
    pub fn is_same(&self, other: &Self) -> bool {
        fn same<T: PartialEq>(one: &[T], other: &[T]) -> bool {
            one.len() == other.len() && one.iter().all(|value| other.contains(value))
        }
        same(&self.label_ids, &other.label_ids)
            && same(&self.module_ids, &other.module_ids)
            && same(&self.priorities, &other.priorities)
            && same(&self.kinds, &other.kinds)
            && same(&self.statuses, &other.statuses)
            && same(&self.due, &other.due)
            && same(&self.people, &other.people)
            && self.blocked == other.blocked
            && self.words.trim() == other.words.trim()
    }

    fn matches(&self, task: &TaskItem, key: &str, around: &Around) -> bool {
        any(&self.label_ids, |id| task.label_ids.contains(id))
            && any(&self.module_ids, |id| task.module_id.as_ref() == Some(id))
            && any(&self.priorities, |priority| task.priority == *priority)
            && any(&self.kinds, |kind| task.kind == *kind)
            && any(&self.statuses, |status| task.status == *status)
            && any(&self.due, |window| is_due(task, *window, around))
            && any(&self.people, |person| match &task.assignee_id {
                Some(id) => person == id || person == ME && around.me.contains(id),
                None => person.is_empty() && !around.taken.contains(&task.id),
            })
            && (!self.blocked || around.blocked.contains(&task.id))
            && self.has_words(task, key)
    }

    fn has_words(&self, task: &TaskItem, key: &str) -> bool {
        if self.words.trim().is_empty() {
            return true;
        }
        let text = format!("{key}-{}\n{}\n{}", task.number, task.title, task.notes).to_lowercase();
        self.words.to_lowercase().split_whitespace().all(|word| text.contains(word))
    }
}

fn is_due(task: &TaskItem, window: DueWindow, around: &Around) -> bool {
    // Dates are written so that they sort like text.
    match (window, task.due_date.as_deref()) {
        (DueWindow::NoDate, due) => due.is_none(),
        (_, None) => false,
        (DueWindow::Late, Some(due)) => due < around.today.as_str() && task.status != TaskStatus::Done,
        (DueWindow::Today, Some(due)) => due == around.today,
        (DueWindow::Week, Some(due)) => (around.today.as_str()..=around.in_a_week.as_str()).contains(&due),
    }
}

/// The tasks that pass, in the order of their board: project by project, lane by lane.
fn passing(
    conn: &Connection,
    project_id: Option<&str>,
    filter: &TaskFilter,
    today: i64,
) -> Result<Vec<TaskItem>, CoreError> {
    let around = Around::load(conn, today)?;
    let projects = match project_id {
        Some(id) => vec![db::project(conn, id)?],
        None => db::projects(conn, false)?,
    };
    let mut found = Vec::new();
    for project in projects {
        let lanes = db::lanes(conn, &project.id)?;
        let place = |task: &TaskItem| lanes.iter().position(|lane| lane.id == task.lane_id).unwrap_or(usize::MAX);
        let mut tasks = db::tasks_in_project(conn, &project.id)?;
        tasks.retain(|task| task.archived_at.is_none() && filter.matches(task, &project.key, &around));
        tasks.sort_by_key(|task| (place(task), task.sort_order));
        found.extend(tasks);
    }
    Ok(found)
}

/// Whether a label, module, or person of the filter isn't there anymore.
fn has_gone(conn: &Connection, view: &SavedView) -> Result<bool, CoreError> {
    let Some(project_id) = &view.project_id else { return Ok(false) };
    let labels = db::labels(conn, project_id)?;
    let modules = db::modules(conn, Some(project_id))?;
    let members = people::members(conn, Some(project_id))?;
    let filter = &view.filter;
    Ok(!filter.label_ids.iter().all(|id| labels.iter().any(|label| label.id == *id))
        || !filter.module_ids.iter().all(|id| modules.iter().any(|module| module.id == *id))
        || !filter
            .people
            .iter()
            .all(|id| id.is_empty() || id == ME || members.iter().any(|member| member.id == *id && member.active())))
}

const COLUMNS: &str = "SELECT id, project_id, name, filter, is_list FROM saved_view";

fn read(row: &Row) -> rusqlite::Result<SavedView> {
    let filter: String = row.get(3)?;
    // One that a newer version wrote, with something this one doesn't know.
    let filter = serde_json::from_str(&filter);
    Ok(SavedView {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        is_partial: filter.is_err(),
        filter: filter.unwrap_or_default(),
        is_list: row.get(4)?,
    })
}

fn views(conn: &Connection, project_id: Option<&str>) -> Result<Vec<SavedView>, CoreError> {
    let mut found: Vec<SavedView> = conn
        .prepare_cached(&format!(
            "{COLUMNS} WHERE project_id IS NULL
                OR project_id IN (SELECT id FROM project) AND (?1 IS NULL OR project_id = ?1)
             ORDER BY project_id IS NULL, sort_order, id"
        ))?
        .query_map([project_id], read)?
        .collect::<Result<_, _>>()?;
    for view in &mut found {
        view.is_partial = view.is_partial || has_gone(conn, view)?;
    }
    Ok(found)
}

fn view(conn: &Connection, id: &str) -> Result<SavedView, CoreError> {
    let mut found = conn
        .prepare_cached(&format!("{COLUMNS} WHERE id = ?1"))?
        .query_row([id], read)
        .optional()?
        .ok_or_else(|| CoreError::not_found(id))?;
    found.is_partial = found.is_partial || has_gone(conn, &found)?;
    Ok(found)
}

/// How a name is compared, so `my-bugs` in a terminal finds "My bugs".
fn plain(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn check(conn: &Connection, view: &SavedView) -> Result<String, CoreError> {
    let name = required_text(&view.name, "A view's name")?;
    if name.chars().count() > LONGEST_NAME {
        return Err(CoreError::invalid(format!("A view's name has at most {LONGEST_NAME} characters.")));
    }
    if !view.filter.is_active() {
        return Err(CoreError::invalid("Set a filter first: a view without one shows everything."));
    }
    match &view.project_id {
        Some(id) => {
            db::project(conn, id)?;
        }
        None => {
            let filter = &view.filter;
            let is_somebody = |id: &String| !id.is_empty() && id != ME;
            if !filter.label_ids.is_empty() || !filter.module_ids.is_empty() || filter.people.iter().any(is_somebody) {
                return Err(CoreError::invalid(
                    "Labels, modules, and people belong to one project, so a view of all projects can't use them.",
                ));
            }
        }
    }
    let is_taken = views(conn, None)?
        .iter()
        .any(|other| other.id != view.id && other.project_id == view.project_id && plain(&other.name) == plain(&name));
    if is_taken {
        return Err(CoreError::invalid(format!("There is a view called '{name}' already.")));
    }
    Ok(name)
}

fn local_today() -> i64 {
    local_minutes(db::now_millis()).div_euclid(24 * 60)
}

/// The view called `name`: one of the project first, then one of all projects.
pub(crate) fn named(store: &ProjectStore, project_id: Option<&str>, name: &str) -> Result<SavedView, CoreError> {
    let all = store.views(project_id.map(str::to_string))?;
    let matching: Vec<&SavedView> = all.iter().filter(|view| plain(&view.name) == plain(name)).collect();
    match matching.as_slice() {
        // Asked for in a project, the first is its own.
        [first, ..] if project_id.is_some() || matching.len() == 1 => Ok((*first).clone()),
        [] => {
            let names: Vec<&str> = all.iter().map(|view| view.name.as_str()).collect();
            let known = if names.is_empty() { "none yet".to_string() } else { names.join(", ") };
            Err(CoreError::invalid(format!("No view called '{name}'. Views: {known}.")))
        }
        _ => Err(CoreError::invalid(format!("Several projects have a view called '{name}'. Name the project too."))),
    }
}

#[uniffi::export]
impl ProjectStore {
    /// The ids of a project's tasks that pass the filter, done ones included, or those of all projects.
    pub fn filter_tasks(&self, project_id: Option<String>, filter: TaskFilter) -> Result<Vec<String>, CoreError> {
        let found = passing(&self.connection(), project_id.as_deref(), &filter, local_today())?;
        Ok(found.into_iter().map(|task| task.id).collect())
    }

    /// A project's own views and those of all projects, or every view.
    pub fn views(&self, project_id: Option<String>) -> Result<Vec<SavedView>, CoreError> {
        views(&self.connection(), project_id.as_deref())
    }

    /// What a view shows now, in board order. Finished items only when it asks for them.
    pub fn view_tasks(&self, id: String) -> Result<Vec<TaskItem>, CoreError> {
        let connection = self.connection();
        let view = view(&connection, &id)?;
        let mut found = passing(&connection, view.project_id.as_deref(), &view.filter, local_today())?;
        if !view.filter.statuses.contains(&TaskStatus::Done) {
            found.retain(|task| task.status != TaskStatus::Done);
        }
        Ok(found)
    }

    /// Adds the view when its `id` is empty, and changes it otherwise. It stays in its project.
    pub fn save_view(&self, view: SavedView) -> Result<SavedView, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let mut view = view;
        if !view.id.is_empty() {
            view.project_id = self::view(&transaction, &view.id)?.project_id;
        }
        let name = check(&transaction, &view)?;
        let filter = serde_json::to_string(&view.filter).map_err(|error| CoreError::invalid(error.to_string()))?;
        if view.id.is_empty() {
            view.id = uuid::Uuid::new_v4().to_string();
            transaction.execute(
                "INSERT INTO saved_view (id, project_id, name, filter, is_list, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, (SELECT IFNULL(MAX(sort_order), 0) + 1 FROM saved_view))",
                params![view.id, view.project_id, name, filter, view.is_list],
            )?;
        } else {
            transaction.execute(
                "UPDATE saved_view SET name = ?2, filter = ?3, is_list = ?4 WHERE id = ?1",
                params![view.id, name, filter, view.is_list],
            )?;
        }
        let saved = self::view(&transaction, &view.id)?;
        transaction.commit()?;
        Ok(saved)
    }

    /// Removes the view, never what it shows.
    pub fn delete_view(&self, id: String) -> Result<(), CoreError> {
        self.connection().execute("DELETE FROM saved_view WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Moves the view to place `index` among those it is listed with.
    pub fn move_view(&self, id: String, index: u32) -> Result<(), CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let moved = view(&transaction, &id)?;
        let mut order: Vec<String> = views(&transaction, moved.project_id.as_deref())?
            .into_iter()
            .filter(|other| other.project_id == moved.project_id && other.id != id)
            .map(|other| other.id)
            .collect();
        order.insert((index as usize).min(order.len()), id);
        for (place, id) in (1i64..).zip(&order) {
            transaction.execute("UPDATE saved_view SET sort_order = ?2 WHERE id = ?1", params![id, place])?;
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;
