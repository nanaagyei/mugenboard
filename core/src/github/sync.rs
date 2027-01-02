//! Keeping tasks and their issues the same. Each link keeps the last state both sides agreed on, and
//! comparing with it says which side changed a field. When both did, the newest edit wins and the
//! other value goes to the task's History. Labels are merged one by one.
//!
//! GitHub is always written first and the store after it: a crash in between leaves both sides
//! equal, which the next round simply agrees on.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::auth::{GitHub, signed_out};
use super::import::{self, CONNECTOR, INSTALL, Issue, Label, nearest_color, outside_id};
use super::people::{self, Choices};
use super::pulls;
use crate::connector::is_in_memory;
use crate::connector::runner::format_time;
use crate::db;
use crate::error::CoreError;
use crate::model::{OutsideLink, Project, TaskItem, TaskStatus};
use crate::store::ProjectStore;

/// Read again from this long before the newest change seen, in case GitHub lists one late.
pub(super) const OVERLAP_MS: i64 = 2 * 60 * 1000;
/// How often the apps look, and the longest they wait while it keeps failing.
const EVERY: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);

/// What sync carries, written the same way for both sides: line ends, outer blanks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Fields {
    title: String,
    body: String,
    labels: Vec<String>,
    closed: bool,
}

/// What a link keeps (`OutsideLink::agreed`). A field that's missing was never agreed on.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Agreed {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    labels: Option<Vec<String>>,
    /// `open` or `closed`.
    #[serde(default)]
    state: Option<String>,
    /// The issue's own time of its last change.
    #[serde(default)]
    updated_at: String,
    /// The issue was deleted, moved, or is out of reach. The task stays, and nothing is sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disconnected: bool,
    /// The task as it was when GitHub refused some of it. Not offered again until it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<Fields>,
    /// Whether the account `login` has the issue. Said of one account, so signing in with another
    /// doesn't look like being taken off everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mine: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    login: String,
    /// The person wants it together with whoever else has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    join: bool,
    /// The person took it here (or gave it back) and GitHub didn't follow: someone else was first, or
    /// they may not. They were told, and it isn't tried again until the issue changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held: Option<bool>,
}

/// The person here, as the sync needs them.
struct Me {
    /// The signed-in account.
    login: String,
    /// Who they are on the board; `None` before they did anything there.
    member: Option<String>,
    /// Without a name in Mugen nothing can be assigned to them.
    has_name: bool,
}

impl Me {
    fn has(&self, task: &TaskItem) -> bool {
        self.member.is_some() && task.assignee_id == self.member
    }
}

/// What to do about the person here and an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Nothing,
    /// On GitHub.
    Add,
    Remove,
    /// On the board.
    TakeOn,
    TakeOff,
    /// Someone else has it, and the person didn't say they want to join them.
    Hold,
}

/// What a sync did, by task id (`WEB-12`).
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    pub project: String,
    pub repository: String,
    /// Tasks that took something from GitHub, and those that sent something to it.
    pub received: Vec<String>,
    pub sent: Vec<String>,
    /// Tasks moved to Done because their pull request was merged.
    pub finished: Vec<String>,
    /// Tasks whose issue is gone or out of reach.
    pub disconnected: Vec<String>,
    /// Tasks sent with a picture that only exists on this computer.
    pub local_pictures: Vec<String>,
    /// What GitHub refused, and why.
    pub problems: Vec<String>,
    /// Tasks made of new issues.
    pub added: Vec<String>,
}

/// Where a field goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Nothing,
    Take,
    Send,
    /// Sent, though GitHub's side changed too: its value goes to History.
    SendOver,
    /// Ours differs and stays here, and GitHub's stays there.
    Keep,
}

impl Agreed {
    /// What was agreed about `me`, if it was about the same account.
    fn mine(&self, me: &Me) -> Option<bool> {
        self.mine.filter(|_| self.login.eq_ignore_ascii_case(&me.login))
    }

    /// Whether the person took the task or gave it back since, so GitHub has to hear of it.
    fn misses(&self, me: &Me, task: &TaskItem, again: bool) -> bool {
        let here = me.has(task);
        if me.login.is_empty() || !me.has_name || (self.held == Some(here) && !again) {
            return false;
        }
        match self.mine(me) {
            Some(mine) => mine != here,
            None => here && is_open(task),
        }
    }

    fn turn(&self, me: &Me, task: &TaskItem, issue: &Issue) -> Turn {
        let same = |login: &String| login.eq_ignore_ascii_case(&me.login);
        if me.login.is_empty() || !me.has_name {
            return Turn::Nothing;
        }
        match (me.has(task), issue.people.iter().any(same), self.mine(me)) {
            (true, false, Some(true)) => Turn::TakeOff,
            // Finished before Mugen knew about people: not worth telling everyone now.
            (true, false, None) if issue.closed || !is_open(task) => Turn::Nothing,
            (true, false, _) if !issue.people.is_empty() && !self.join => Turn::Hold,
            (true, false, _) => Turn::Add,
            (false, true, Some(true)) => Turn::Remove,
            (false, true, None) if task.assignee_id.is_some() => Turn::Nothing,
            (false, true, _) => Turn::TakeOn,
            _ => Turn::Nothing,
        }
    }

    /// `is`, leaving out title and notes when those stay here.
    fn has_all(&self, local: &Fields, choices: Choices) -> bool {
        if choices.sends_all {
            return self.is(local);
        }
        let words = |ours: &str, agreed: &Option<String>| agreed.clone().unwrap_or_else(|| ours.to_string());
        self.is(&Fields {
            title: tidy_title(&words(&local.title, &self.title)),
            body: tidy_body(&words(&local.body, &self.body)),
            ..local.clone()
        })
    }

    /// Everything as the issue has it.
    pub(super) fn with(issue: &Issue) -> Agreed {
        let fields = Fields::of_issue(issue);
        Agreed {
            title: Some(fields.title),
            body: Some(fields.body),
            labels: Some(fields.labels),
            state: Some(state(fields.closed).into()),
            updated_at: issue.updated_at.clone(),
            ..Agreed::default()
        }
    }

    fn read(link: &OutsideLink) -> Agreed {
        serde_json::from_str(&link.agreed).unwrap_or_default()
    }

    pub(super) fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn is(&self, fields: &Fields) -> bool {
        self.title.as_deref().map(tidy_title).as_deref() == Some(&fields.title)
            && self.body.as_deref().map(tidy_body).as_deref() == Some(&fields.body)
            && self.state.as_deref() == Some(state(fields.closed))
            && self.labels.as_ref().is_some_and(|labels| same_names(labels, &fields.labels))
    }
}

impl Fields {
    fn of_issue(issue: &Issue) -> Fields {
        Fields {
            title: tidy_title(&issue.title),
            body: tidy_body(&issue.body),
            labels: issue.labels.iter().map(|label| label.name.clone()).collect(),
            closed: issue.closed,
        }
    }

    fn of_task(task: &TaskItem, label_names: &HashMap<String, String>) -> Fields {
        Fields {
            title: tidy_title(&task.title),
            body: tidy_body(&task.notes),
            labels: task.label_ids.iter().filter_map(|id| label_names.get(id).cloned()).collect(),
            closed: task.status == TaskStatus::Done,
        }
    }
}

fn is_open(task: &TaskItem) -> bool {
    task.status != TaskStatus::Done && task.archived_at.is_none()
}

/// What a link keeps once the person took its task again, and whether they `join` who has it.
pub(super) fn asking_again(link: &OutsideLink, join: bool) -> String {
    let agreed = Agreed::read(link);
    Agreed { held: None, join: agreed.join || join, ..agreed }.to_text()
}

/// The person took the task here, and GitHub doesn't have them on its issue.
pub fn is_held(link: &OutsideLink) -> bool {
    Agreed::read(link).held == Some(true)
}

/// Whether the task's title or notes differ from what its issue had last.
pub fn has_own_words(link: &OutsideLink, task: &TaskItem) -> bool {
    let agreed = Agreed::read(link);
    let differs = |agreed: Option<String>, ours: String| agreed.is_some_and(|agreed| agreed != ours);
    !agreed.disconnected
        && (differs(agreed.title.as_deref().map(tidy_title), tidy_title(&task.title))
            || differs(agreed.body.as_deref().map(tidy_body), tidy_body(&task.notes)))
}

/// Reads everything again from the oldest linked issue on.
pub(super) fn start_over(connection: &Connection, project_id: &str) -> Result<(), CoreError> {
    connection.execute("UPDATE project_github SET read_until = '', etag = '' WHERE project_id = ?1", [project_id])?;
    pulls::look_again(connection, project_id)
}

/// Whether the link's issue was deleted, moved, or went out of reach.
pub fn is_disconnected(link: &OutsideLink) -> bool {
    Agreed::read(link).disconnected
}

/// Why the last sync of the project failed; empty when it didn't.
pub fn problem(store: &ProjectStore, project_id: &str) -> Result<String, CoreError> {
    let connection = store.connection();
    let problem = connection
        .query_row("SELECT problem FROM project_github WHERE project_id = ?1", [project_id], |row| row.get(0))
        .optional()?;
    Ok(problem.unwrap_or_default())
}

/// Active projects linked to a repository.
pub fn linked_projects(store: &ProjectStore) -> Result<Vec<Project>, CoreError> {
    let ids: HashSet<String> = {
        let connection = store.connection();
        let mut statement = connection.prepare("SELECT project_id FROM project_github")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    Ok(store.projects(false)?.into_iter().filter(|project| ids.contains(&project.id)).collect())
}

impl GitHub {
    /// Makes the project's linked tasks and their issues the same. `again` offers what GitHub
    /// refused before once more. Writes through `store`'s one connection in its own transactions,
    /// under the name `github`, so an app gives it a store of its own.
    pub fn sync(&self, store: &ProjectStore, project: &Project, again: bool) -> Result<Report, CoreError> {
        let _lock = self.sync_lock()?;
        let actor = store.current_actor();
        store.set_actor(CONNECTOR);
        let done = self.sync_project(store, project, again);
        store.set_actor(actor);
        let problem = done.as_ref().err().map(ToString::to_string).unwrap_or_default();
        // Only when it's news: the apps reload on every write.
        store.connection().execute(
            "UPDATE project_github SET problem = ?2 WHERE project_id = ?1 AND problem <> ?2",
            [&project.id, &problem],
        )?;
        done
    }

    fn sync_project(&self, store: &ProjectStore, project: &Project, again: bool) -> Result<Report, CoreError> {
        let repository = linked_repository(store, project)?;
        let mut report = Report { project: project.key.clone(), repository: repository.clone(), ..Report::default() };
        // With nothing tied yet no request is made, so this wouldn't show by itself.
        if again && self.account()?.is_none() {
            return Err(signed_out());
        }
        if again {
            pulls::look_again(&store.connection(), &project.id)?;
        }
        // Before the issues, so a task that a merge finishes closes its issue in the same round.
        let issues = pulls::by_issue(&links(store, project, &repository)?);
        if let Err(error) = self.sync_pulls(store, project, &repository, issues, &mut report) {
            if self.waiting().is_some() {
                return Err(error);
            }
            // Their own permission may be missing, which is no reason to leave the issues.
            if again {
                report.problems.push(format!("Pull requests: {error}"));
            }
        }
        let choices = people::choices(store, &project.id)?;
        let login = self.account()?.map(|account| account.login).unwrap_or_default();
        let is_first = {
            let connection = store.connection();
            connection.query_row(
                "SELECT read_until = '' FROM project_github WHERE project_id = ?1",
                [&project.id],
                |row| row.get::<_, bool>(0),
            )?
        };
        let links = links(store, project, &repository)?;
        let oldest = links
            .values()
            .map(|(_, link)| Agreed::read(link))
            .filter(|agreed| !agreed.disconnected && !agreed.updated_at.is_empty())
            .map(|agreed| agreed.updated_at)
            .min();
        let changed = self.changed_issues(store, project, &repository, oldest)?;

        let label_names = label_names(store, project)?;
        let mut numbers: Vec<i64> = links.keys().copied().collect();
        numbers.sort_unstable();
        let mut held_up = false;
        let me = me(store, project, &login)?;
        for number in numbers {
            let (task, link) = &links[&number];
            let agreed = Agreed::read(link);
            let listed = changed.issues.get(&number);
            let local = Fields::of_task(task, &label_names);
            let refused = !again && agreed.refused.as_ref() == Some(&local);
            let to_send = !agreed.disconnected
                && (!refused && !agreed.has_all(&local, choices) || agreed.misses(&me, task, again));
            if listed.is_none() && !to_send && !(again && agreed.disconnected) {
                continue;
            }
            let name = format!("{}-{}", project.key, task.number);
            // Before sending, the newest version: the list is a moment old, and may not have it.
            let issue = match listed.filter(|_| !to_send) {
                Some(issue) => issue.clone(),
                None => match self.issue(&repository, number)? {
                    Some(issue) => issue,
                    None => {
                        if !agreed.disconnected {
                            let agreed = Agreed { disconnected: true, ..agreed };
                            store.set_outside_state(task.id.clone(), CONNECTOR.into(), agreed.to_text())?;
                        }
                        report.disconnected.push(name);
                        continue;
                    }
                },
            };
            let round = Round { store, project, repository: &repository, login: &login, choices, again };
            if let Err(error) = self.sync_task(&round, &task.id, &issue, &name, &mut report) {
                if self.waiting().is_some() {
                    return Err(error);
                }
                held_up = true;
                report.problems.push(format!("{name}: {error}"));
            }
        }
        if choices.adds_new && !project.archived {
            let round = Round { store, project, repository: &repository, login: &login, choices, again };
            self.add_new(&round, is_first, &changed, &mut report)?;
        }
        if held_up {
            // Not read past what didn't work out: the next round gets the same issues again.
            return Ok(report);
        }
        store.connection().execute(
            "UPDATE project_github SET read_until = ?2, etag = ?3
             WHERE project_id = ?1 AND (read_until <> ?2 OR etag <> ?3)",
            [&project.id, &changed.read_until, &changed.etag],
        )?;
        Ok(report)
    }

    /// Issues changed since the last round, by number. `oldest` is where to begin the first time.
    fn changed_issues(
        &self,
        store: &ProjectStore,
        project: &Project,
        repository: &str,
        oldest: Option<String>,
    ) -> Result<Changed, CoreError> {
        let (read_until, etag): (String, String) = store.connection().query_row(
            "SELECT read_until, etag FROM project_github WHERE project_id = ?1",
            [&project.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let from = if read_until.is_empty() { oldest.unwrap_or_default() } else { read_until.clone() };
        let mut changed = Changed { issues: HashMap::new(), read_until: from.clone(), etag };
        let Some(since) = millis(&from) else { return Ok(changed) };
        // By creation, because that order can't move while the pages are read.
        let path = format!(
            "/repos/{repository}/issues?state=all&sort=created&direction=asc&since={}&",
            github_time(since - OVERLAP_MS)
        );
        let Some((items, etag)) = self.pages_if_changed(&path, "", &changed.etag)? else { return Ok(changed) };
        for item in &items {
            let updated = item["updated_at"].as_str().unwrap_or_default();
            if updated > changed.read_until.as_str() {
                changed.read_until = updated.to_string();
            }
        }
        // The etag belongs to the address asked for, which holds the time.
        changed.etag = if changed.read_until == read_until { etag } else { String::new() };
        changed.issues = items.iter().filter_map(Issue::read).map(|issue| (issue.number, issue)).collect();
        Ok(changed)
    }

    /// One issue, or `None` when it was deleted, moved, or is out of reach.
    fn issue(&self, repository: &str, number: i64) -> Result<Option<Issue>, CoreError> {
        let answer = self.get(&format!("/repos/{repository}/issues/{number}"))?;
        match answer.status {
            200 => Issue::read(&answer.body).map(Some).ok_or_else(|| answer.refused()),
            301 | 307 | 308 | 404 | 410 => Ok(None),
            _ => Err(answer.refused()),
        }
    }

    /// Makes tasks of open issues that have none: all of them the first time, then what changed.
    fn add_new(&self, round: &Round, is_first: bool, changed: &Changed, report: &mut Report) -> Result<(), CoreError> {
        let Round { store, project, repository, login, .. } = *round;
        let mut issues: Vec<Issue> = if is_first {
            let path = format!("/repos/{repository}/issues?state=open&sort=created&direction=asc&");
            self.pages(&path, "")?.iter().filter_map(Issue::read).collect()
        } else {
            changed.issues.values().filter(|issue| !issue.closed).cloned().collect()
        };
        issues.sort_by_key(|issue| issue.number);
        issues.dedup_by_key(|issue| issue.number);
        let linked: HashSet<String> = import::linked(store)?.iter().map(|id| id.to_lowercase()).collect();
        let skipped = people::skipped(store)?;
        let making = being_made(store, repository)?;
        issues.retain(|issue| {
            let id = outside_id(repository, issue.number).to_lowercase();
            let fields = Fields::of_issue(issue);
            !linked.contains(&id)
                && !skipped.contains(&id)
                && !making
                    .iter()
                    .any(|(after, title, body)| issue.number > *after && *title == fields.title && *body == fields.body)
        });
        if issues.is_empty() {
            return Ok(());
        }
        let tasks = import::add(store, project, repository, &issues, login)?;
        for (task, issue) in tasks.iter().zip(&issues) {
            let name = format!("{}-{}", project.key, task.number);
            // One that is the person's already becomes theirs here too.
            if issue.people.iter().any(|person| person.eq_ignore_ascii_case(login)) {
                self.sync_task(round, &task.id, issue, &name, &mut Report::default())?;
            }
            report.added.push(name);
        }
        Ok(())
    }

    fn sync_task(
        &self,
        round: &Round,
        task_id: &str,
        issue: &Issue,
        name: &str,
        report: &mut Report,
    ) -> Result<(), CoreError> {
        let Round { store, project, repository, login, choices, again } = *round;
        // As it is now: earlier tasks took their time.
        let Some(task) = store.task(task_id.to_string())? else { return Ok(()) };
        let Some(link) = store.outside_link(CONNECTOR.into(), outside_id(repository, issue.number))? else {
            return Ok(());
        };
        let agreed = Agreed::read(&link);
        let local = Fields::of_task(&task, &label_names(store, project)?);
        let remote = Fields::of_issue(issue);
        let hold = !again && agreed.refused.as_ref() == Some(&local);

        let changed_at = millis(&issue.updated_at).unwrap_or_default();
        let way = |field: &str, base: Option<bool>, same: bool, unchanged: bool| -> Result<Way, CoreError> {
            // `base`: is GitHub's value still the agreed one; `unchanged`: is ours.
            Ok(match (same, base, unchanged) {
                (true, ..) => Way::Nothing,
                (_, Some(true), _) => Way::Send,
                (_, Some(false), true) => Way::Take,
                _ if edited_at(store, task_id, field)? >= changed_at => Way::SendOver,
                _ => Way::Take,
            })
        };
        let base_title = agreed.title.as_deref().map(tidy_title);
        let base_body = agreed.body.as_deref().map(tidy_body);
        let base_state = agreed.state.as_deref().map(|state| state == "closed");
        let mut title = way(
            "title",
            base_title.as_ref().map(|base| *base == remote.title),
            local.title == remote.title,
            base_title.as_ref() == Some(&local.title),
        )?;
        let mut body = way(
            "notes",
            base_body.as_ref().map(|base| *base == remote.body),
            local.body == remote.body,
            base_body.as_ref() == Some(&local.body),
        )?;
        let mut closed = way(
            "status",
            base_state.map(|base| base == remote.closed),
            local.closed == remote.closed,
            base_state == Some(local.closed),
        )?;
        if !choices.sends_all {
            // Once edited here, title and notes are the person's own and follow nobody.
            let keep = |way: Way, base: &Option<String>, ours: &str| {
                let is_edited = base.as_deref() != Some(ours);
                if way != Way::Nothing && is_edited { Way::Keep } else { way }
            };
            title = keep(title, &base_title, &local.title);
            body = keep(body, &base_body, &local.body);
        }
        let labels = merged_labels(agreed.labels.as_deref().unwrap_or_default(), &local.labels, &remote.labels);
        let mut send_labels = !same_names(&labels, &remote.labels);

        let mut fields = Vec::new();
        let sends = |way: Way| matches!(way, Way::Send | Way::SendOver);
        if sends(title) {
            fields.push(("title", json!(local.title)));
        }
        if sends(body) {
            fields.push(("body", json!(local.body)));
        }
        if sends(closed) {
            fields.push(("state", json!(state(local.closed))));
        }
        if send_labels {
            fields.push(("labels", json!(labels)));
        }
        let mut updated_at = issue.updated_at.clone();
        let mut refused = Vec::new();
        if hold {
            refused = fields.iter().map(|(name, _)| *name).collect();
        } else if !fields.is_empty() {
            let answer = self.send(repository, issue.number, &fields)?;
            if answer.gone {
                let agreed = Agreed { disconnected: true, ..agreed };
                store.set_outside_state(task.id, CONNECTOR.into(), agreed.to_text())?;
                report.disconnected.push(name.into());
                return Ok(());
            }
            if !answer.updated_at.is_empty() {
                updated_at = answer.updated_at;
            }
            if answer.refused.len() < fields.len() {
                report.sent.push(name.into());
                if sends(body) && !answer.refused.contains(&"body") && has_local_picture(&local.body) {
                    report.local_pictures.push(name.into());
                }
            }
            if !answer.refused.is_empty() {
                let what = answer.refused.iter().map(|name| if *name == "body" { "notes" } else { name });
                let what = what.collect::<Vec<_>>().join(", ");
                report.problems.push(format!("{name}: GitHub didn't take the {what}. {}", answer.reason));
            }
            refused = answer.refused;
        }
        for (name, way) in [("title", &mut title), ("body", &mut body), ("state", &mut closed)] {
            if refused.contains(&name) {
                *way = Way::Nothing;
            }
        }
        send_labels &= !refused.contains(&"labels");

        let me = me(store, project, login)?;
        let mut turn = agreed.turn(&me, &task, issue);
        let mut have = issue.people.clone();
        let here = me.has(&task);
        let mut held = None;
        match turn {
            Turn::Add | Turn::Remove => {
                let (people, at) = self.tell_mine(repository, issue.number, login, turn == Turn::Add)?;
                let has_me = people.iter().any(|person| person.eq_ignore_ascii_case(login));
                if has_me == (turn == Turn::Add) {
                    have = people;
                    updated_at = at;
                    if !report.sent.iter().any(|sent| sent == name) {
                        report.sent.push(name.into());
                    }
                } else {
                    // Without the right to, GitHub leaves it out and says nothing.
                    held = Some(here);
                    if agreed.held != held || again {
                        report
                            .problems
                            .push(format!("{name}: Changing who has an issue needs write access to the repository."));
                    }
                    turn = Turn::Nothing;
                }
            }
            Turn::Hold => {
                held = Some(here);
                if agreed.held != held || again {
                    let who: Vec<String> = have.iter().map(|login| format!("@{login}")).collect();
                    let has = if who.len() == 1 { "has" } else { "have" };
                    report.problems.push(format!(
                        "{name}: {} {has} this issue already, so you weren't added on GitHub.",
                        who.join(", ")
                    ));
                }
            }
            _ => {}
        }

        // A refused field keeps its old base, so the difference is still seen as ours.
        let base = |field: &str, way: Way, kept: Option<String>, ours: &str, theirs: &str| match way {
            Way::Keep => kept,
            _ if refused.contains(&field) => kept,
            Way::Send | Way::SendOver => Some(ours.to_string()),
            _ => Some(theirs.to_string()),
        };
        let mut next = Agreed {
            title: base("title", title, agreed.title.clone(), &local.title, &remote.title),
            body: base("body", body, agreed.body.clone(), &local.body, &remote.body),
            state: base("state", closed, agreed.state.clone(), state(local.closed), state(remote.closed)),
            labels: Some(if send_labels { labels.clone() } else { remote.labels.clone() }),
            updated_at,
            login: login.to_string(),
            held,
            join: agreed.join && here,
            mine: match turn {
                Turn::Add => Some(true),
                Turn::Remove => Some(false),
                Turn::Hold => Some(false),
                // Still not agreed on, as before.
                Turn::Nothing if here != have.iter().any(|one| one.eq_ignore_ascii_case(login)) => agreed.mine(&me),
                _ => Some(have.iter().any(|one| one.eq_ignore_ascii_case(login))),
            },
            ..Agreed::default()
        };
        let took = in_one_write(store, || {
            let Some(mut now) = store.task(task_id.to_string())? else { return Ok(false) };
            people::keep(store, task_id, &have, login)?;
            let mut take_mine = matches!(turn, Turn::TakeOn | Turn::TakeOff);
            if take_mine && now.assignee_id != task.assignee_id {
                // Someone here was quicker; the next round settles it.
                take_mine = false;
                next.mine = agreed.mine(&me);
            }
            if take_mine {
                now = match turn {
                    Turn::TakeOn => store.assign_in_write(task_id)?,
                    _ => store.unassign_in_write(task_id)?,
                };
            }
            let before = Fields::of_task(&now, &label_names(store, project)?);
            // An edit made here in the meantime stays, and is settled in the next round.
            let take = |way: Way, unchanged: bool, base: &mut Option<String>, kept: &Option<String>| {
                let take = way == Way::Take && unchanged;
                if way == Way::Take && !unchanged {
                    base.clone_from(kept);
                }
                take
            };
            let take_title = take(title, before.title == local.title, &mut next.title, &agreed.title);
            let take_body = take(body, before.body == local.body, &mut next.body, &agreed.body);
            let take_state = take(closed, before.closed == local.closed, &mut next.state, &agreed.state);
            if take_title || take_body {
                if take_title {
                    now.title.clone_from(&remote.title);
                }
                if take_body {
                    now.notes.clone_from(&remote.body);
                }
                now = store.update_task_fields(now, false, false)?;
            }
            if title == Way::SendOver {
                store.keep_older(task_id, "title", &local.title, &remote.title)?;
            }
            if body == Way::SendOver {
                store.keep_older(task_id, "notes", &local.body, &remote.body)?;
            }
            // What GitHub's side added and removed, onto the labels as they are now.
            let wanted = merged_labels(&local.labels, &before.labels, &labels);
            let take_labels = !same_names(&wanted, &before.labels);
            if take_labels {
                let ids = label_ids(store, project, &wanted, &issue.labels)?;
                now = store.set_task_labels(now.id, ids)?;
            }
            if take_state {
                let lane = first_lane(store, project, remote.closed)?;
                now = store.move_task(now.id, lane, u32::MAX)?;
            }
            if !refused.is_empty() {
                next.refused = Some(Fields::of_task(&now, &label_names(store, project)?));
            }
            store.set_outside_state(task_id.to_string(), CONNECTOR.into(), next.to_text())?;
            Ok(take_title || take_body || take_labels || take_state || take_mine)
        })?;
        if took {
            report.received.push(name.into());
        }
        Ok(())
    }

    /// Puts the signed-in account on an issue, or takes it off, and nobody else. Returns who has the
    /// issue then, and its new time.
    fn tell_mine(
        &self,
        repository: &str,
        number: i64,
        login: &str,
        on: bool,
    ) -> Result<(Vec<String>, String), CoreError> {
        let path = format!("/repos/{repository}/issues/{number}/assignees");
        let body = json!({ "assignees": [login] });
        let answer =
            self.ask(|http, token| if on { http.post(&path, token, &body) } else { http.delete(&path, token, &body) })?;
        match (answer.status, Issue::read(&answer.body)) {
            (200 | 201, Some(issue)) => Ok((issue.people, issue.updated_at)),
            _ => Err(answer.refused()),
        }
    }

    /// Sends the task's title and notes to its issue, where the project keeps them here otherwise.
    pub fn send_words(&self, store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<(), CoreError> {
        let _lock = self.sync_lock()?;
        let (repository, number, agreed) = tied(store, project, task)?;
        let (title, body) = (tidy_title(&task.title), tidy_body(&task.notes));
        let sent = self.send(&repository, number, &[("title", json!(title)), ("body", json!(body))])?;
        if sent.gone {
            return Err(CoreError::invalid(
                "The issue was deleted or moved, or Mugen may no longer use its repository.",
            ));
        }
        if !sent.refused.is_empty() {
            return Err(CoreError::invalid(format!("GitHub didn't take them. {}", sent.reason)));
        }
        let agreed = Agreed { title: Some(title), body: Some(body), ..agreed };
        store.set_outside_state(task.id.clone(), CONNECTOR.into(), agreed.to_text()).map(drop)
    }

    /// Gives the task its issue's title and notes again. What it had stays in History.
    pub fn use_github_words(&self, store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<(), CoreError> {
        let _lock = self.sync_lock()?;
        let (repository, number, agreed) = tied(store, project, task)?;
        let issue = self.issue(&repository, number)?.ok_or_else(|| {
            CoreError::invalid("The issue was deleted or moved, or Mugen may no longer use its repository.")
        })?;
        let fields = Fields::of_issue(&issue);
        in_one_write(store, || {
            let mut now = store.task(task.id.clone())?.ok_or_else(|| CoreError::not_found(&task.id))?;
            (now.title, now.notes) = (fields.title.clone(), fields.body.clone());
            store.update_task_fields(now, false, false)?;
            let agreed = Agreed { title: Some(fields.title), body: Some(fields.body), ..agreed };
            store.set_outside_state(task.id.clone(), CONNECTOR.into(), agreed.to_text()).map(drop)
        })
    }

    /// Changes `fields` of an issue. When GitHub refuses them together, each on its own, so one bad
    /// field doesn't hold back the rest.
    fn send(&self, repository: &str, number: i64, fields: &[(&'static str, Value)]) -> Result<Sent, CoreError> {
        let path = format!("/repos/{repository}/issues/{number}");
        let body: Map<String, Value> = fields.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
        let answer = self.ask(|http, token| http.patch(&path, token, &Value::Object(body)))?;
        let mut sent = Sent::default();
        match answer.status {
            200 => {
                let issue = Issue::read(&answer.body).ok_or_else(|| answer.refused())?;
                // Without the right to label, GitHub leaves labels out and says nothing.
                let labels = fields.iter().find(|(name, _)| *name == "labels").map(|(_, value)| names(value));
                if labels.is_some_and(|labels| !same_names(&labels, &Fields::of_issue(&issue).labels)) {
                    sent.refused.push("labels");
                    sent.reason = "Changing labels needs write access to the repository.".into();
                }
                sent.updated_at = issue.updated_at;
            }
            301 | 307 | 308 | 404 | 410 => sent.gone = true,
            422 if fields.len() > 1 => {
                for field in fields {
                    let one = self.send(repository, number, std::slice::from_ref(field))?;
                    sent.gone |= one.gone;
                    sent.refused.extend(one.refused);
                    if !one.reason.is_empty() {
                        sent.reason = one.reason;
                    }
                    if !one.updated_at.is_empty() {
                        sent.updated_at = one.updated_at;
                    }
                }
            }
            403 | 422 => {
                sent.refused = fields.iter().map(|(name, _)| *name).collect();
                sent.reason = answer.refused().to_string();
            }
            _ => return Err(answer.refused()),
        }
        Ok(sent)
    }

    /// Creates an issue of a task, in the repository its project is linked to, and ties them. When
    /// an earlier try broke off without an answer, it first looks for the issue that try made.
    pub fn create_issue(&self, store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<String, CoreError> {
        let _lock = self.sync_lock()?;
        let repository = linked_repository(store, project)?;
        if let Some(link) = store.outside_links(Some(task.id.clone()), Some(CONNECTOR.into()))?.first() {
            return Err(CoreError::invalid(format!("This item is linked to {} already.", link.outside_id)));
        }
        if task.archived_at.is_some() {
            return Err(CoreError::invalid("This item is archived. Restore it first."));
        }
        let list = format!("/repos/{repository}/issues?state=all&sort=created&direction=desc");
        let newest = |size: usize| {
            let answer = self.get(&format!("{list}&per_page={size}&page=1"))?;
            match (answer.status, answer.body.as_array()) {
                (200, Some(items)) => Ok(items.clone()),
                (404, _) => Err(CoreError::invalid(format!("Mugen can't reach {repository} any more: {INSTALL}"))),
                _ => Err(answer.refused()),
            }
        };
        let local = Fields::of_task(task, &label_names(store, project)?);
        let unfinished: Option<(i64, String, String)> = store
            .connection()
            .query_row(
                "SELECT after, title, body FROM github_creating WHERE task_id = ?1 AND repository = ?2",
                [&task.id, &repository],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let mut made = None;
        if let Some((after, title, body)) = &unfinished {
            for issue in newest(100)?.iter().filter_map(Issue::read).filter(|issue| issue.number > *after) {
                let fields = Fields::of_issue(&issue);
                let id = outside_id(&repository, issue.number);
                if fields.title == *title && fields.body == *body && store.outside_link(CONNECTOR.into(), id)?.is_none()
                {
                    made = Some(issue);
                }
            }
        }
        let issue = match made {
            Some(issue) => issue,
            None => {
                let after = newest(1)?.first().and_then(|item| item["number"].as_i64()).unwrap_or_default();
                store.connection().execute(
                    "INSERT OR REPLACE INTO github_creating (task_id, repository, after, title, body)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![task.id, repository, after, local.title, local.body],
                )?;
                let body = json!({ "title": local.title, "body": local.body, "labels": local.labels });
                let answer = self.ask(|http, token| http.post(&format!("/repos/{repository}/issues"), token, &body))?;
                match (answer.status, Issue::read(&answer.body)) {
                    (201, Some(issue)) => issue,
                    (400..500, _) => {
                        forget_creating(store, &task.id)?;
                        return Err(answer.refused());
                    }
                    _ => return Err(answer.refused()),
                }
            }
        };
        let id = outside_id(&repository, issue.number);
        in_one_write(store, || {
            store.connect_task(task.id.clone(), CONNECTOR.into(), id.clone(), issue.url.clone())?;
            // What the issue has now; anything that differs here goes out with the next sync.
            store.set_outside_state(task.id.clone(), CONNECTOR.into(), Agreed::with(&issue).to_text())?;
            pulls::look_again(&store.connection(), &project.id)?;
            forget_creating(store, &task.id)
        })?;
        Ok(id)
    }
}

/// What one sync of a project goes by.
#[derive(Clone, Copy)]
struct Round<'a> {
    store: &'a ProjectStore,
    project: &'a Project,
    repository: &'a str,
    /// The signed-in account.
    login: &'a str,
    choices: Choices,
    again: bool,
}

fn me(store: &ProjectStore, project: &Project, login: &str) -> Result<Me, CoreError> {
    let connection = store.connection();
    Ok(Me {
        login: login.to_string(),
        member: crate::people::me(&connection, &project.id, false)?,
        has_name: crate::people::profile(&connection)?.is_some(),
    })
}

/// Issues that were being made of tasks when it broke off: number before them, title, and body.
fn being_made(store: &ProjectStore, repository: &str) -> Result<Vec<(i64, String, String)>, CoreError> {
    let connection = store.connection();
    let mut statement = connection.prepare("SELECT after, title, body FROM github_creating WHERE repository = ?1")?;
    let rows = statement.query_map([repository], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The issue a task is tied to, in the repository its project is linked to.
fn tied(store: &ProjectStore, project: &Project, task: &TaskItem) -> Result<(String, i64, Agreed), CoreError> {
    let repository = linked_repository(store, project)?;
    let links = links(store, project, &repository)?;
    let found = links.into_iter().find(|(_, (other, _))| other.id == task.id);
    let (number, (_, link)) = found.ok_or_else(|| CoreError::invalid("This item has no issue on GitHub."))?;
    Ok((repository, number, Agreed::read(&link)))
}

struct Changed {
    issues: HashMap<i64, Issue>,
    read_until: String,
    etag: String,
}

#[derive(Default)]
struct Sent {
    gone: bool,
    refused: Vec<&'static str>,
    reason: String,
    updated_at: String,
}

fn linked_repository(store: &ProjectStore, project: &Project) -> Result<String, CoreError> {
    store.github_repository(&project.id)?.ok_or_else(|| {
        CoreError::invalid(format!(
            "{key} isn't linked to a repository. Run `mugen github link {key} owner/name` first.",
            key = project.key
        ))
    })
}

/// The project's tasks tied to issues of `repository`, archived ones included, by issue number.
fn links(
    store: &ProjectStore,
    project: &Project,
    repository: &str,
) -> Result<HashMap<i64, (TaskItem, OutsideLink)>, CoreError> {
    let mut tasks: HashMap<String, TaskItem> = store
        .tasks(project.id.clone())?
        .into_iter()
        .chain(store.archived_tasks(project.id.clone())?)
        .map(|task| (task.id.clone(), task))
        .collect();
    let mut found = HashMap::new();
    for link in store.outside_links(None, Some(CONNECTOR.into()))? {
        let Some((name, number)) = link.outside_id.rsplit_once('#') else { continue };
        let Ok(number) = number.parse() else { continue };
        if name.eq_ignore_ascii_case(repository)
            && let Some(task) = tasks.remove(&link.task_id)
        {
            found.insert(number, (task, link));
        }
    }
    Ok(found)
}

fn label_names(store: &ProjectStore, project: &Project) -> Result<HashMap<String, String>, CoreError> {
    Ok(store.labels(project.id.clone())?.into_iter().map(|label| (label.id, label.name.trim().to_string())).collect())
}

/// The ids of the labels called `names`, made when missing in the color GitHub has for them.
pub(super) fn label_ids(
    store: &ProjectStore,
    project: &Project,
    names: &[String],
    known: &[Label],
) -> Result<Vec<String>, CoreError> {
    let mut labels = store.labels(project.id.clone())?;
    let mut ids = Vec::new();
    for name in names {
        let id = match labels.iter().find(|label| same_name(&label.name, name)) {
            Some(label) => label.id.clone(),
            None => {
                let color = known.iter().find(|label| same_name(&label.name, name)).map(|label| label.color.as_str());
                let color = nearest_color(color.unwrap_or_default()).to_string();
                let made = store.create_label(project.id.clone(), name.clone(), color)?;
                labels.push(made.clone());
                made.id
            }
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// `ours` with what changed between `base` and `theirs`. Someone's added label is never dropped
/// because the other side changed a different one.
fn merged_labels(base: &[String], ours: &[String], theirs: &[String]) -> Vec<String> {
    let has = |list: &[String], name: &str| list.iter().any(|other| same_name(other, name));
    let mut merged: Vec<String> = ours.iter().filter(|name| has(theirs, name) || !has(base, name)).cloned().collect();
    for name in theirs {
        if !has(&merged, name) && !has(base, name) {
            merged.push(name.clone());
        }
    }
    merged
}

pub(super) fn first_lane(store: &ProjectStore, project: &Project, closed: bool) -> Result<String, CoreError> {
    let wanted = if closed { [TaskStatus::Done, TaskStatus::Done] } else { [TaskStatus::Todo, TaskStatus::Backlog] };
    let lanes = store.lanes(project.id.clone())?;
    let lane = wanted.iter().find_map(|status| lanes.iter().find(|lane| lane.status == *status));
    lane.map(|lane| lane.id.clone()).ok_or_else(|| {
        CoreError::invalid(format!("{} has no {} lane.", project.key, if closed { "Done" } else { "To Do" }))
    })
}

/// When the task's field was last changed, on any device.
fn edited_at(store: &ProjectStore, task_id: &str, field: &str) -> Result<i64, CoreError> {
    Ok(store.connection().query_row(
        "SELECT COALESCE(MAX(at), 0) FROM change_feed WHERE entity = 'task' AND entity_id = ?1
           AND (op = 'create' OR (op = 'set' AND field = ?2))",
        [task_id, field],
        |row| row.get(0),
    )?)
}

fn forget_creating(store: &ProjectStore, task_id: &str) -> Result<(), CoreError> {
    store.connection().execute("DELETE FROM github_creating WHERE task_id = ?1", [task_id])?;
    Ok(())
}

/// Runs several store calls as one transaction.
pub(super) fn in_one_write<T>(
    store: &ProjectStore,
    write: impl FnOnce() -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    store.connection().execute_batch("BEGIN IMMEDIATE")?;
    let done =
        write().and_then(|value| store.connection().execute_batch("COMMIT").map(|()| value).map_err(CoreError::from));
    if done.is_err() {
        let _ = store.connection().execute_batch("ROLLBACK");
    }
    done
}

/// Whether the text shows a picture that isn't on the web, so GitHub can't show it.
fn has_local_picture(text: &str) -> bool {
    text.match_indices("![").any(|(at, _)| {
        let target = text[at..].split_once("](").map(|(_, rest)| rest.trim_start()).unwrap_or("http");
        !target.starts_with("http")
    })
}

fn state(closed: bool) -> &'static str {
    if closed { "closed" } else { "open" }
}

fn tidy_title(text: &str) -> String {
    text.trim().to_string()
}

fn tidy_body(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_string()
}

fn names(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_string)).collect()
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn same_names(a: &[String], b: &[String]) -> bool {
    let set = |list: &[String]| list.iter().map(|name| name.trim().to_lowercase()).collect::<HashSet<_>>();
    set(a) == set(b)
}

/// `2026-12-01T10:00:00Z`, as GitHub writes times.
pub(super) fn github_time(millis: i64) -> String {
    format_time(millis).replacen(' ', "T", 1).replace(" UTC", "Z")
}

/// Milliseconds since 1970 of a time as GitHub writes it.
pub(super) fn millis(time: &str) -> Option<i64> {
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // A civil date to days since 1970 (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?) * 1000)
}

/// Syncs every linked project about once a minute while an app, `mugen connector serve`, or
/// `mugen github sync --follow` runs. Two at once take turns (see `GitHub::sync_lock`).
pub struct Watcher {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    checked: Arc<AtomicI64>,
}

impl Watcher {
    /// `store` is only read, to see whether anything is linked: until then no other connection is
    /// opened and the password store isn't touched. `news` gets each round that did something.
    pub fn start(
        store: Arc<ProjectStore>,
        path: String,
        news: impl Fn(Result<Report, String>) + Send + 'static,
    ) -> Self {
        let (stop, stopped) = channel();
        let checked = Arc::new(AtomicI64::new(0));
        let last = Arc::clone(&checked);
        let thread = std::thread::spawn(move || {
            if is_in_memory(&path) {
                return;
            }
            let mut own: Option<(Arc<ProjectStore>, GitHub)> = None;
            let mut wait = Duration::ZERO;
            let mut last_error = String::new();
            loop {
                match stopped.recv_timeout(wait) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
                let round = round(&store, &path, &mut own, &news);
                let resting = own.as_ref().and_then(|(_, github)| github.waiting()).unwrap_or_default();
                wait = next_wait(wait, round.is_ok(), resting);
                let error = round.err().map(|error| error.to_string()).unwrap_or_default();
                if !error.is_empty() && error != last_error {
                    news(Err(error.clone()));
                }
                if error.is_empty() && own.is_some() {
                    last.store(db::now_millis(), Ordering::Relaxed);
                }
                last_error = error;
            }
        });
        Watcher { stop: Some(stop), thread: Some(thread), checked }
    }

    /// When every linked project was last found or made the same, in milliseconds since 1970.
    pub fn checked(&self) -> Option<i64> {
        Some(self.checked.load(Ordering::Relaxed)).filter(|at| *at > 0)
    }
}

impl Drop for Watcher {
    /// Lets a round that is on its way finish on its own, so quitting an app doesn't wait for GitHub.
    fn drop(&mut self) {
        self.stop.take();
        self.thread.take();
    }
}

fn round(
    store: &ProjectStore,
    path: &str,
    own: &mut Option<(Arc<ProjectStore>, GitHub)>,
    news: &impl Fn(Result<Report, String>),
) -> Result<(), CoreError> {
    let projects = linked_projects(store)?;
    if projects.is_empty() {
        *own = None;
        return Ok(());
    }
    if own.is_none() {
        *own = Some((ProjectStore::open(path.to_string())?, GitHub::for_store(path)));
    }
    let Some((store, github)) = own else { return Ok(()) };
    let mut failed = None;
    for project in projects {
        match github.sync(store, &project, false) {
            Ok(report) if report.did_something() => news(Ok(report)),
            Ok(_) => {}
            // The other projects may be fine: access is given per repository.
            Err(error) => failed = Some(error),
        }
    }
    failed.map_or(Ok(()), Err)
}

/// A minute after a good round; twice as long after each bad one; and never before GitHub said.
fn next_wait(last: Duration, good: bool, resting: i64) -> Duration {
    let wait = if good { EVERY } else { (last * 2).clamp(EVERY, LONGEST_WAIT) };
    wait.max(Duration::from_secs(resting.max(0) as u64))
}

impl Report {
    pub fn did_something(&self) -> bool {
        [&self.received, &self.sent, &self.finished, &self.disconnected, &self.problems, &self.added]
            .iter()
            .any(|list| !list.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{FakeGitHub, signed_in};
    use super::*;
    use crate::model::TaskChange;

    struct Pair {
        store: Arc<ProjectStore>,
        project: Project,
        fake: FakeGitHub,
        github: GitHub,
    }

    /// Before any edit made here, in the stand-in's clock: GitHub's changes are then the older ones.
    const LONG_AGO: i64 = -300_000_000;

    impl Pair {
        /// A board and a repository with one issue each side already has.
        fn new() -> Pair {
            let store = ProjectStore::open(":memory:".into()).unwrap();
            let project = store.create_project("Web".into()).unwrap();
            store.set_github_repository(&project.id, Some("ama/site")).unwrap();
            let fake = FakeGitHub::new();
            let github = signed_in(&fake.url);
            let pair = Pair { store, project, fake, github };
            pair.fake.repo().add("Fix header", "It jumps.", &["bug"]);
            pair.import();
            pair.fake.repo().writes();
            pair
        }

        fn import(&self) {
            let found = self.github.preview(&self.store, &self.project, &[]).unwrap();
            super::super::import::import(&self.store, &self.project, "ama/site", &found.issues).unwrap();
        }

        fn sync(&self) -> Report {
            self.github.sync(&self.store, &self.project, false).unwrap()
        }

        fn task(&self) -> TaskItem {
            self.store
                .tasks(self.project.id.clone())
                .unwrap()
                .into_iter()
                .min_by_key(|task| task.number)
                .expect("the imported task")
        }

        fn edit(&self, change: impl FnOnce(&mut TaskItem)) {
            let mut task = self.task();
            change(&mut task);
            self.store.update_task(task).unwrap();
        }

        fn set_labels(&self, names: &[&str]) {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            let ids = label_ids(&self.store, &self.project, &names, &[]).unwrap();
            self.store.set_task_labels(self.task().id, ids).unwrap();
        }

        fn labels(&self) -> Vec<String> {
            let mut names = Fields::of_task(&self.task(), &label_names(&self.store, &self.project).unwrap()).labels;
            names.sort();
            names
        }

        fn move_to(&self, status: TaskStatus) {
            let lanes = self.store.lanes(self.project.id.clone()).unwrap();
            let lane = lanes.into_iter().find(|lane| lane.status == status).unwrap();
            self.store.move_task(self.task().id, lane.id, 0).unwrap();
        }

        fn history(&self, field: &str) -> Vec<TaskChange> {
            let all = self.store.task_history(self.task().id).unwrap();
            all.into_iter().filter(|change| change.field == field).collect()
        }

        fn agreed(&self) -> Agreed {
            Agreed::read(&self.store.outside_link("github".into(), "ama/site#1".into()).unwrap().unwrap())
        }

        /// Nothing left to do on either side.
        fn assert_settled(&self) {
            self.fake.repo().writes();
            let report = self.sync();
            assert!(!report.did_something(), "{report:?}");
            assert_eq!(self.fake.repo().writes(), 0);
        }
    }

    #[test]
    fn nothing_changed_sends_nothing_and_costs_nothing() {
        let pair = Pair::new();
        for _ in 0..3 {
            assert!(!pair.sync().did_something());
        }
        let before = crate::feed::latest(&pair.store.connection()).unwrap();
        pair.fake.repo().asked.clear();
        pair.sync();
        assert_eq!(pair.fake.repo().asked, ["GET /repos/ama/site/pulls", "GET /repos/ama/site/issues"]);
        assert_eq!(crate::feed::latest(&pair.store.connection()).unwrap(), before);
        // They were answered with "not changed".
        let (read_until, etag): (String, String) = pair
            .store
            .connection()
            .query_row("SELECT read_until, etag FROM project_github", [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        let path = format!(
            "/repos/ama/site/issues?state=all&sort=created&direction=asc&since={}&",
            github_time(millis(&read_until).unwrap() - OVERLAP_MS)
        );
        assert!(pair.github.pages_if_changed(&path, "", &etag).unwrap().is_none());
    }

    #[test]
    fn a_change_on_github_comes_in() {
        let pair = Pair::new();
        pair.fake.repo().edit(1, json!({ "title": "Fix the header", "body": "It jumps.\r\nOn phones." }));
        assert_eq!(pair.sync().received, ["WEB-1"]);
        let task = pair.task();
        assert_eq!((task.title.as_str(), task.notes.as_str()), ("Fix the header", "It jumps.\nOn phones."));
        assert_eq!(pair.history("title")[0].actor, "github");
        assert_eq!(pair.history("title")[0].old_value, "Fix header");
        pair.assert_settled();
    }

    #[test]
    fn a_change_here_goes_out_and_only_that() {
        let pair = Pair::new();
        pair.edit(|task| task.notes = "It jumps on phones.".into());
        assert_eq!(pair.sync().sent, ["WEB-1"]);
        assert_eq!(pair.fake.repo().issue(1)["body"], "It jumps on phones.");
        assert_eq!(pair.fake.repo().issue(1)["title"], "Fix header");
        pair.assert_settled();
        // Priority, due date, and lane belong to Mugen.
        pair.edit(|task| task.priority = crate::model::Priority::High);
        pair.move_to(TaskStatus::Doing);
        pair.assert_settled();
    }

    #[test]
    fn different_fields_changed_on_each_side_both_survive() {
        let pair = Pair::new();
        pair.edit(|task| task.title = "Header jumps".into());
        pair.fake.repo().edit(1, json!({ "body": "New text" }));
        let report = pair.sync();
        assert_eq!((report.sent.len(), report.received.len()), (1, 1));
        assert_eq!((pair.task().title.as_str(), pair.task().notes.as_str()), ("Header jumps", "New text"));
        assert_eq!(pair.fake.repo().issue(1)["title"], "Header jumps");
        assert_eq!(pair.fake.repo().issue(1)["body"], "New text");
        pair.assert_settled();
    }

    #[test]
    fn the_same_field_goes_to_the_newest_and_the_other_stays_in_history() {
        // GitHub's edit is newer (the stand-in's clock starts in 2030).
        let pair = Pair::new();
        pair.edit(|task| task.notes = "Mine".into());
        pair.fake.repo().edit(1, json!({ "body": "Theirs" }));
        pair.sync();
        assert_eq!((pair.task().notes.as_str(), &pair.fake.repo().issue(1)["body"]), ("Theirs", &json!("Theirs")));
        assert!(pair.history("notes").iter().any(|change| change.old_value == "Mine"));
        pair.assert_settled();

        // Ours is newer.
        let pair = Pair::new();
        pair.edit(|task| {
            task.title = "Mine".into();
            task.notes = "Mine".into();
        });
        pair.sync();
        pair.fake.repo().clock = LONG_AGO;
        pair.fake.repo().edit(1, json!({ "title": "Theirs", "body": "Theirs" }));
        pair.edit(|task| {
            task.title = "Mine again".into();
            task.notes = "Mine again".into();
        });
        pair.sync();
        assert_eq!(pair.task().notes, "Mine again");
        assert_eq!(pair.fake.repo().issue(1)["title"], "Mine again");
        for field in ["title", "notes"] {
            let lost = pair.history(field).into_iter().find(|change| change.new_value == "Theirs").unwrap();
            assert_eq!((lost.outcome.as_str(), lost.actor.as_str()), ("older", "github"));
        }
    }

    #[test]
    fn closing_and_reopening_move_the_task_and_back() {
        let pair = Pair::new();
        pair.move_to(TaskStatus::Doing);
        pair.fake.repo().edit(1, json!({ "state": "closed" }));
        pair.sync();
        assert_eq!(pair.task().status, TaskStatus::Done);
        pair.fake.repo().edit(1, json!({ "state": "open" }));
        pair.sync();
        assert_eq!(pair.task().status, TaskStatus::Todo);
        pair.move_to(TaskStatus::Done);
        pair.sync();
        assert_eq!(pair.fake.repo().issue(1)["state"], "closed");
        pair.move_to(TaskStatus::Doing);
        pair.sync();
        assert_eq!(pair.fake.repo().issue(1)["state"], "open");
        assert_eq!(pair.task().status, TaskStatus::Doing);
        pair.assert_settled();
    }

    #[test]
    fn labels_added_and_removed_on_both_sides_are_merged() {
        let pair = Pair::new();
        pair.fake.repo().edit(1, json!({ "labels": ["bug", "docs"] }));
        pair.sync();
        pair.set_labels(&["docs", "phone"]);
        pair.fake.repo().edit(1, json!({ "labels": ["bug", "docs", "À faire"] }));
        pair.sync();
        assert_eq!(pair.labels(), ["docs", "phone", "À faire"]);
        let mut theirs = pair.fake.repo().labels(1);
        theirs.sort();
        assert_eq!(theirs, ["docs", "phone", "À faire"]);
        pair.assert_settled();
    }

    #[test]
    fn a_label_renamed_on_github_follows_and_isnt_made_again() {
        let pair = Pair::new();
        // GitHub changes the label on every issue, without touching the issue's own time.
        pair.fake.repo().issue(1)["labels"] = json!([{ "name": "defect", "color": "d73a4a" }]);
        pair.edit(|task| task.title = "Header".into());
        pair.sync();
        assert_eq!(pair.labels(), ["defect"]);
        assert_eq!(pair.fake.repo().labels(1), ["defect"]);
        pair.assert_settled();
    }

    #[test]
    fn a_crash_after_github_took_a_change_is_settled_next_time() {
        let pair = Pair::new();
        pair.edit(|task| task.title = "Header jumps".into());
        pair.fake.repo().hang_up = true;
        let report = pair.sync();
        assert_eq!((report.problems.len(), report.sent.len()), (1, 0));
        assert_eq!(pair.fake.repo().issue(1)["title"], "Header jumps");
        pair.sync();
        assert_eq!(pair.agreed().title.as_deref(), Some("Header jumps"));
        assert_eq!(pair.task().title, "Header jumps");
        pair.assert_settled();
    }

    #[test]
    fn an_edit_made_while_github_answers_isnt_lost() {
        let pair = Pair::new();
        pair.edit(|task| task.title = "Mine".into());
        pair.fake.repo().edit(1, json!({ "body": "Theirs", "labels": ["bug", "docs"] }));
        let (store, id) = (pair.store.clone(), pair.task().id);
        pair.fake.repo().meanwhile = Some(Box::new(move || {
            let task = store.task(id).unwrap().unwrap();
            store
                .update_task(TaskItem { title: "Mine, later".into(), notes: "Typed just now".into(), ..task })
                .unwrap();
        }));
        pair.sync();
        assert_eq!((pair.task().title.as_str(), pair.task().notes.as_str()), ("Mine, later", "Typed just now"));
        assert_eq!(pair.labels(), ["bug", "docs"]);
        // Next round: the title goes out. The notes changed on both sides, so the newer (GitHub's,
        // by the stand-in's clock) wins and what was typed stays in History.
        pair.sync();
        assert_eq!(pair.fake.repo().issue(1)["title"], "Mine, later");
        assert_eq!(pair.task().notes, "Theirs");
        assert!(pair.history("notes").iter().any(|change| change.old_value == "Typed just now"));
        pair.assert_settled();
    }

    #[test]
    fn an_issue_that_is_gone_leaves_the_task_and_a_lost_repository_leaves_everything() {
        let pair = Pair::new();
        pair.sync();
        pair.fake.repo().issues.clear();
        pair.edit(|task| task.title = "Still here".into());
        assert_eq!(pair.sync().disconnected, ["WEB-1"]);
        assert!(pair.agreed().disconnected);
        assert_eq!(pair.task().title, "Still here");
        pair.edit(|task| task.title = "And quiet".into());
        pair.assert_settled();

        let pair = Pair::new();
        pair.fake.repo().refuse = Some((404, String::new(), json!({ "message": "Not Found" })));
        pair.edit(|task| task.title = "Kept".into());
        assert!(pair.github.sync(&pair.store, &pair.project, false).is_err());
        assert!(problem(&pair.store, &pair.project.id).unwrap().contains("no longer use it"));
        assert!(!pair.agreed().disconnected);
        pair.fake.repo().refuse = None;
        assert_eq!(pair.sync().sent, ["WEB-1"]);
        assert_eq!(problem(&pair.store, &pair.project.id).unwrap(), "");
    }

    #[test]
    fn what_github_refuses_is_said_once_and_holds_nothing_else_back() {
        let pair = Pair::new();
        let long = "x".repeat(300);
        pair.edit(|task| {
            task.title = long.clone();
            task.notes = "Fine".into();
        });
        let report = pair.sync();
        assert!(report.problems[0].contains("title"), "{report:?}");
        assert_eq!(pair.fake.repo().issue(1)["body"], "Fine");
        assert_eq!(pair.task().title, long);
        pair.assert_settled();
        // Asked for by hand, it is tried again; shortened, it goes out.
        assert_eq!(pair.github.sync(&pair.store, &pair.project, true).unwrap().problems.len(), 1);
        pair.edit(|task| task.title = "Short".into());
        assert_eq!(pair.sync().sent, ["WEB-1"]);
        assert_eq!(pair.fake.repo().issue(1)["title"], "Short");
        pair.assert_settled();
    }

    #[test]
    fn without_the_right_to_label_labels_stay_here() {
        let pair = Pair::new();
        pair.fake.repo().drops_labels = true;
        pair.set_labels(&["bug", "phone"]);
        assert!(pair.sync().problems[0].contains("write access"));
        assert_eq!(pair.labels(), ["bug", "phone"]);
        pair.assert_settled();
        // A label added over there still arrives.
        pair.fake.repo().edit(1, json!({ "labels": ["bug", "docs"] }));
        pair.sync();
        assert_eq!(pair.labels(), ["bug", "docs", "phone"]);
        pair.assert_settled();
    }

    #[test]
    fn a_limit_stops_the_round_and_is_kept_to() {
        let pair = Pair::new();
        pair.edit(|task| task.title = "Later".into());
        pair.fake.repo().refuse =
            Some((403, "retry-after: 90\r\n".into(), json!({ "message": "secondary rate limit" })));
        assert!(pair.github.sync(&pair.store, &pair.project, false).is_err());
        assert!((80..=90).contains(&pair.github.waiting().unwrap()));
        pair.fake.repo().asked.clear();
        let error = pair.github.sync(&pair.store, &pair.project, false).unwrap_err().to_string();
        assert!(error.contains("2 minutes"), "{error}");
        assert!(pair.fake.repo().asked.is_empty());
    }

    #[test]
    fn signed_out_says_so_even_with_nothing_linked() {
        let pair = Pair::new();
        pair.store.disconnect_task(pair.task().id, "github".into()).unwrap();
        pair.github.sync(&pair.store, &pair.project, true).unwrap();
        pair.github.sign_out().unwrap();
        let error = pair.github.sync(&pair.store, &pair.project, true).unwrap_err().to_string();
        assert!(error.contains("isn't connected"), "{error}");
    }

    #[test]
    fn waits_grow_while_it_fails() {
        let minutes = |wait: Duration| wait.as_secs() / 60;
        assert_eq!(minutes(next_wait(Duration::ZERO, true, 0)), 1);
        assert_eq!(minutes(next_wait(Duration::ZERO, false, 0)), 1);
        assert_eq!(minutes(next_wait(EVERY, false, 0)), 2);
        assert_eq!(minutes(next_wait(LONGEST_WAIT, false, 0)), 15);
        assert_eq!(minutes(next_wait(EVERY, false, 1800)), 30);
        assert_eq!(minutes(next_wait(LONGEST_WAIT, true, 0)), 1);
    }

    #[test]
    fn a_task_becomes_an_issue_only_once() {
        let pair = Pair::new();
        let lane = pair.task().lane_id;
        let mut task = pair.store.create_task(lane, "New idea".into(), false).unwrap();
        task.notes = "Why not".into();
        let task = pair.store.update_task(task).unwrap();
        assert!(!pair.sync().did_something());
        assert_eq!(pair.fake.repo().issues.len(), 1);

        // GitHub makes it, and the answer never arrives. An issue with the same words that was
        // there before isn't taken for it.
        pair.fake.repo().add("New idea", "Why not", &[]);
        pair.fake.repo().hang_up = true;
        assert!(pair.github.create_issue(&pair.store, &pair.project, &task).is_err());
        assert_eq!(pair.fake.repo().issues.len(), 3);
        assert_eq!(pair.github.create_issue(&pair.store, &pair.project, &task).unwrap(), "ama/site#3");
        assert_eq!(pair.fake.repo().issues.len(), 3);
        let error = pair.github.create_issue(&pair.store, &pair.project, &task).unwrap_err().to_string();
        assert!(error.contains("ama/site#3"));
        pair.assert_settled();
        // Import knows it, and offers only the look-alike.
        let offered = pair.github.preview(&pair.store, &pair.project, &[]).unwrap().issues;
        assert_eq!(offered.iter().map(|issue| issue.number).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_link_made_by_hand_keeps_both_texts() {
        let pair = Pair::new();
        let number = pair.fake.repo().add("Theirs", "Their text", &["docs"]);
        let task = pair.store.create_task(pair.task().lane_id, "Ours".into(), false).unwrap();
        pair.store.connect_task(task.id.clone(), "github".into(), format!("ama/site#{number}"), String::new()).unwrap();
        pair.sync();
        let now = pair.store.task(task.id.clone()).unwrap().unwrap();
        assert_eq!((now.title.as_str(), now.notes.as_str()), ("Theirs", "Their text"));
        assert!(pair.store.task_history(task.id).unwrap().iter().any(|change| change.old_value == "Ours"));
        pair.assert_settled();
    }

    #[test]
    fn an_archived_task_follows_quietly_and_two_projects_stay_apart() {
        let pair = Pair::new();
        let id = pair.task().id;
        pair.store.archive_task(id.clone()).unwrap();
        pair.fake.repo().edit(1, json!({ "title": "Changed" }));
        pair.sync();
        let task = pair.store.task(id).unwrap().unwrap();
        assert!(task.title == "Changed" && task.archived_at.is_some());
        assert_eq!(pair.fake.repo().issue(1)["state"], "open");

        // Linked elsewhere now: the old issue is left alone.
        pair.store.set_github_repository(&pair.project.id, Some("ama/other")).unwrap();
        assert!(links(&pair.store, &pair.project, "ama/other").unwrap().is_empty());
    }

    #[test]
    fn local_pictures_and_times_are_recognized() {
        assert!(has_local_picture("See ![shot](attachments/a.png)"));
        assert!(!has_local_picture("![shot](https://x.org/a.png) and [text](attachments/a.txt)"));
        for time in ["1970-01-01T00:00:00Z", "2024-02-29T23:59:59Z", "2026-12-31T10:20:30Z", "2030-03-01T00:00:01Z"] {
            assert_eq!(github_time(millis(time).unwrap()), time);
        }
        assert_eq!(millis(""), None);
        assert_eq!(millis("2026-12-31"), None);
    }
}
