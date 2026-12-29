//! Calendar recurrences. Only a local completion creates an occurrence. Peers receive
//! the actual row, including the date chosen in the finisher's time zone.
use crate::{
    CoreError, Lane, TaskItem, TaskStatus, db, feed,
    model::validate_date,
    people,
    reminders::{date_of, day_of},
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
/// One menu entry. Day entries toggle membership while keeping the other days.
#[derive(uniffi::Record, serde::Serialize)]
pub struct RepeatChoice {
    pub title: String,
    pub rule: Option<String>,
}

#[uniffi::export]
pub fn repeat_choices(current: Option<String>) -> Vec<RepeatChoice> {
    let mut items = Vec::new();
    let mut add = |title: String, rule: Option<String>| items.push(RepeatChoice { title, rule });
    add("Never".into(), None);
    for (title, rule) in [("Daily", "daily"), ("Weekdays", "weekdays"), ("Weekly", "weekly"), ("Monthly", "monthly")] {
        add(title.into(), Some(rule.into()));
    }
    let selected = current.as_deref().and_then(|r| r.strip_prefix("weekly:")).unwrap_or_default();
    let days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    for day in days {
        let has = |d: &str| selected.split(',').any(|s| s == d);
        let next = days.into_iter().filter(|d| has(d) != (*d == day)).collect::<Vec<_>>();
        let action = if has(day) { "Remove" } else { "Add" };
        add(format!("{action} {day} · weekly"), (!next.is_empty()).then(|| format!("weekly:{}", next.join(","))));
    }
    let n = current.as_deref().and_then(|r| r.strip_prefix("after:")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let mut intervals = vec![1, 2, 3, 7, 14, 30];
    if n > 1 && n <= 3650000 {
        intervals.push(n - 1);
    }
    if n > 0 && n < 3650000 {
        intervals.push(n + 1);
    }
    intervals.sort();
    intervals.dedup();
    for n in intervals {
        add(format!("{n} day{} after Done", if n == 1 { "" } else { "s" }), Some(format!("after:{n}")));
    }
    items
}

pub(crate) fn create_table(c: &Connection) -> Result<(), CoreError> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_repeat (
        task_id TEXT PRIMARY KEY REFERENCES task(id) ON DELETE CASCADE,
        rule TEXT, anchor INTEGER, source TEXT);
        CREATE INDEX IF NOT EXISTS repeat_source ON task_repeat(source);",
    )?;
    Ok(())
}

const DAYS: [&str; 7] = ["thu", "fri", "sat", "sun", "mon", "tue", "wed"];

pub(crate) fn validate(rule: Option<&str>) -> Result<(), CoreError> {
    match rule {
        None | Some("daily" | "weekdays" | "weekly" | "monthly") => Ok(()),
        Some(r) if r.strip_prefix("weekly:").is_some_and(|s| s.split(',').all(|d| DAYS.contains(&d))) => Ok(()),
        Some(r)
            if r.strip_prefix("after:").is_some_and(|s| {
                s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|n| (1..=3650000).contains(&n))
            }) =>
        {
            Ok(())
        }
        _ => Err(CoreError::invalid(
            "Choose daily, weekdays, weekly, weekly:mon,thu, monthly or after:N (positive days).",
        )),
    }
}

fn next(rule: &str, due: Option<&str>, anchor: Option<u8>, today: &str) -> Result<(String, Option<u8>), CoreError> {
    validate(Some(rule))?;
    let due = due.unwrap_or(today);
    validate_date(due)?;
    validate_date(today)?;
    let start = day_of(due).unwrap();
    let now = day_of(today).unwrap();
    let base = start.max(now);
    let mut keep = None;
    let day = match rule {
        "daily" => base + 1,
        "monthly" => {
            let wanted = anchor.unwrap_or_else(|| due[8..].parse().unwrap());
            keep = Some(wanted);
            // Skip missed months, clamping only this occurrence, never the anchor.
            (base + 1..=base + 32)
                .find(|&n| {
                    let date = date_of(n);
                    let d = date.rsplit('-').next().unwrap().parse::<u8>().unwrap();
                    (d == wanted || (d < wanted && date_of(n + 1).ends_with("-01"))) && date.get(..7) != due.get(..7)
                })
                .ok_or_else(|| CoreError::invalid("No next month."))?
        }
        r if r.starts_with("after:") => now + r[6..].parse::<i64>().unwrap(),
        _ => (base + 1..=base + 7)
            .find(|&n| {
                let day = DAYS[n.rem_euclid(7) as usize];
                match rule {
                    "weekdays" => !matches!(day, "sat" | "sun"),
                    "weekly" => (n - start) % 7 == 0,
                    _ => rule[7..].split(',').any(|d| d == day),
                }
            })
            .unwrap(),
    };
    let result = date_of(day);
    validate_date(&result)?;
    Ok((result, keep))
}

pub(crate) fn future(task: &TaskItem, today: &str) -> bool {
    task.repeat_rule.is_some() && task.due_date.as_deref().is_some_and(|d| d > today)
}

fn token(id: &str, date: &str) -> String {
    let digest = Sha256::digest(format!("Mugen repeat/{id}/{date}"));
    uuid::Uuid::from_bytes(digest[..16].try_into().unwrap()).to_string()
}

fn todo(c: &Connection, task: &TaskItem, excluding: Option<&str>) -> Result<Lane, CoreError> {
    let lanes = db::lanes(c, &task.project_id)?;
    if let Some(lane) = lanes.iter().find(|l| l.status == TaskStatus::Todo && Some(l.id.as_str()) != excluding) {
        return Ok(lane.clone());
    }
    // Retyping or deleting the last To Do lane must still leave somewhere for the copy.
    let lane = Lane {
        id: token(&task.project_id, "todo"),
        project_id: task.project_id.clone(),
        name: "To Do".into(),
        status: TaskStatus::Todo,
        sort_order: lanes.len() as i64,
    };
    let lane = if lanes.iter().any(|l| l.id == lane.id) { Lane { id: db::new_id(), ..lane } } else { lane };
    db::upsert_lane(c, &lane)?;
    Ok(lane)
}

fn uncheck(notes: &str) -> String {
    let mut code = false;
    let mut result = String::with_capacity(notes.len());
    for line in notes.split_inclusive('\n') {
        let content = line.trim_start();
        if code {
            code = !content.starts_with("```");
        } else if crate::picture::opens_fence(content.trim_end()).is_some() {
            code = true;
        } else if let Some(rest) = content.strip_prefix(['-', '*', '+']) {
            let box_text = rest.trim_start();
            if (box_text.starts_with("[x]") || box_text.starts_with("[X]")) && box_text[3..].starts_with([' ', '\t']) {
                result.push_str(&line[..line.len() - box_text.len()]);
                result.push_str("[ ]");
                result.push_str(&box_text[3..]);
                continue;
            }
        }
        result.push_str(line);
    }
    result
}

pub(crate) fn finish(
    c: &Connection,
    task: &TaskItem,
    actor: &str,
    today: &str,
    excluding: Option<&str>,
) -> Result<(), CoreError> {
    if task.archived_at.is_some() {
        return Ok(());
    }
    let source = token(&task.id, "source");
    if task.status != TaskStatus::Done {
        let repeated: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_repeat r JOIN task t ON t.id=r.task_id
             WHERE source=?1 AND t.project_id=?2 AND t.archived_at IS NULL)",
            [&source, &task.project_id],
            |r| r.get(0),
        )?;
        if repeated {
            return Err(CoreError::invalid("This task has already repeated. Work on its next occurrence instead."));
        }
        return Ok(());
    }
    let Some(rule) = task.repeat_rule.as_deref() else { return Ok(()) };
    let (due, anchor) = next(rule, task.due_date.as_deref(), task.repeat_anchor, today)?;
    let id = token(&task.id, &due);
    let done = TaskItem { repeat_rule: None, repeat_anchor: None, ..task.clone() };
    db::upsert_task(c, &done)?;
    crate::store::record(c, &done.id, "repeat", rule, "", actor)?;
    if c.query_row("SELECT EXISTS(SELECT 1 FROM task WHERE id=?1)", [&id], |r| r.get::<_, bool>(0))? {
        return Ok(());
    }
    let lane = todo(c, task, excluding)?;
    let copy = TaskItem {
        id,
        number: db::take_task_number(c, &task.project_id)?,
        lane_id: lane.id.clone(),
        sort_order: db::task_ids_in_lane(c, &lane.id)?.len() as i64 + 1,
        notes: uncheck(&task.notes),
        due_date: Some(due),
        repeat_anchor: anchor,
        repeat_source: Some(source),
        map_position: None,
        status: TaskStatus::Todo,
        completed_at: None,
        created_at: db::now_millis(),
        commit_id: None,
        commit_date: None,
        cycle_id: None,
        parent_id: None,
        agent: String::new(),
        agent_session: crate::AgentSession::None,
        agent_claim: String::new(),
        ..task.clone()
    };
    db::write_task(c, &copy)?;
    db::write_task_labels(c, &copy.id, &copy.label_ids)?;
    if let Some(person) = copy.assignee_id.as_deref() {
        people::write_assignee(c, &copy.id, Some(person))?;
    }
    feed::record_occurrence(c, &copy)?;
    crate::store::record(c, &copy.id, "created", "", &lane.name, actor)
}

// Offline completions can straddle midnight and calculate different dates.
// Keep the first occurrence and put its competing copies in the archive,
// preserving edits and attachments. The query never crosses projects.
pub(crate) fn settle_dates(c: &Connection, task: &TaskItem) -> Result<(), CoreError> {
    let Some(source) = &task.repeat_source else { return Ok(()) };
    let copies = c
        .prepare_cached(
            "SELECT t.id FROM task_repeat r JOIN task t ON t.id=r.task_id
         WHERE r.source=?1 AND t.project_id=?2 AND t.archived_at IS NULL
         ORDER BY t.status='done' DESC, t.created_at,t.id LIMIT -1 OFFSET 1",
        )?
        .query_map([source, &task.project_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in copies {
        let mut duplicate = db::task(c, &id)?;
        if duplicate.status != TaskStatus::Done {
            duplicate.archived_at = Some(duplicate.created_at);
            db::write_task(c, &duplicate)?;
            crate::store::end_claim_if_finished(c, &duplicate, "repeat")?;
            crate::store::record(c, &id, "archived", "", "", "repeat")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImportMode, Priority, ProjectStore, SwimlaneMove, agent};
    use serde_json::json;
    #[test]
    fn commands_and_failed_moves() {
        let s = ProjectStore::open(":memory:".into()).unwrap();
        s.create_project("Web".into()).unwrap();
        let run = |line: &str| {
            let args = line.split_whitespace().map(String::from).collect::<Vec<_>>();
            let agent::Command::Tool(name, args) = agent::parse_command(&args).unwrap() else { panic!() };
            agent::call(&s, name, &args)
        };
        assert_eq!(run("add WEB Water --repeat daily").unwrap()["repeat"], "daily");
        assert!(run("edit WEB-1 --no-repeat").unwrap()["repeat"].is_null());
        run("edit WEB-1 --repeat daily --status done").unwrap();
        assert!(run("edit WEB-1 --title Wrong --status todo").is_err());
        assert_eq!(run("show WEB-1").unwrap()["title"], "Water");
        run("edit WEB-2 --due 9999-12-31").unwrap();
        assert!(run("done WEB-2").is_err());
        assert_eq!(run("show WEB-2").unwrap()["status"], "todo");
        assert_eq!(uncheck("- [x] hi\n```\n- [x] code\n```"), "- [ ] hi\n```\n- [x] code\n```");
    }

    #[test]
    fn restore_and_older_import_can_complete() {
        for import in [true, false] {
            let s = ProjectStore::open(":memory:".into()).unwrap();
            let p = s.create_project("Web".into()).unwrap();
            let lanes = s.lanes(p.id.clone()).unwrap();
            let mut t = s.create_task(lanes[1].id.clone(), "Water".into(), false).unwrap();
            t.repeat_rule = Some("monthly".into());
            s.update_task(t.clone()).unwrap();
            if import {
                let mut file: serde_json::Value = serde_json::from_str(&s.export_json().unwrap()).unwrap();
                file["version"] = json!(18);
                file["tasks"][0]["lane_id"] = json!(lanes[3].id);
                file["tasks"][0]["status"] = json!("done");
                file["tasks"][0].as_object_mut().unwrap().remove("repeat_rule");
                s.import_json(file.to_string(), ImportMode::Merge).unwrap();
            } else {
                s.archive_task(t.id.clone()).unwrap();
                s.set_lane_status(t.lane_id, TaskStatus::Done).unwrap();
                assert!(s.tasks(p.id.clone()).unwrap().is_empty());
                s.restore_task(t.id).unwrap();
            }
            assert_eq!(s.tasks(p.id).unwrap().len(), 2);
        }
    }

    #[test]
    fn calendar_rules() {
        for (rule, due, today, want) in [
            ("daily", None, "2026-03-08", "2026-03-09"),
            ("daily", Some("2025-01-01"), "2026-11-01", "2026-11-02"),
            ("weekdays", None, "2026-12-25", "2026-12-28"),
            ("weekly", Some("2026-12-25"), "2026-12-29", "2027-01-01"),
            ("weekly:mon,thu", None, "2026-12-31", "2027-01-04"),
            ("monthly", None, "2024-01-31", "2024-02-29"),
            ("monthly", None, "2025-01-31", "2025-02-28"),
            ("monthly", Some("2024-01-31"), "2026-12-29", "2026-12-31"),
            ("after:7", Some("2027-03-09"), "2026-12-29", "2027-01-05"),
        ] {
            assert_eq!(next(rule, due, None, today).unwrap().0, want);
        }
        assert_eq!(next("monthly", None, Some(31), "2024-02-29").unwrap().0, "2024-03-31");
        for bad in ["after:0", "after:-1", "weekly:", "weekly:mon,", "weekly:saturn", "monthly:31", ""] {
            assert!(validate(Some(bad)).is_err());
        }
    }

    #[test]
    fn completion_copies_only_work_and_moves_the_rule() {
        let s = ProjectStore::open(":memory:".into()).unwrap();
        let p = s.create_project("Web".into()).unwrap();
        let l = s.create_label(p.id.clone(), "Red".into(), "red".into()).unwrap();
        let m = s.create_module(p.id.clone(), "Launch".into(), "".into()).unwrap();
        let person = s.add_member(p.id.clone(), "Ben".into()).unwrap();
        agent::call(&s,"create_task",&json!({"project":"WEB","title":"Check","repeat":"weekly:mon,thu","labels":["Red"],"module":"Launch","assignee":"Ben","notes":"- [x] one\n  * [X] two\n[x]"})).unwrap();
        let first = s.tasks(p.id.clone()).unwrap().remove(0);
        let done = s.lanes(p.id.clone()).unwrap().into_iter().find(|l| l.status == TaskStatus::Done).unwrap();
        s.claim_task(first.id.clone(), "codex".into(), None, false).unwrap();
        let old = s
            .move_task_to_swimlane(
                first.id.clone(),
                done.id,
                0,
                Some(SwimlaneMove::Priority { priority: Priority::High }),
            )
            .unwrap();
        assert_eq!(old.repeat_rule, None);
        assert!(s.set_task_status(first.id, TaskStatus::Todo).is_err());
        let copy = s.tasks(p.id.clone()).unwrap().into_iter().find(|t| t.status == TaskStatus::Todo).unwrap();
        assert_eq!(copy.notes, "- [ ] one\n  * [ ] two\n[x]");
        assert_eq!(copy.title, "Check");
        assert_eq!(copy.priority, Priority::High);
        assert_eq!(copy.module_id, Some(m.id));
        assert_eq!(copy.assignee_id, Some(person.id));
        assert_eq!(copy.label_ids, [l.id]);
        assert!(copy.agent.is_empty() && copy.completed_at.is_none());
        assert!(agent::call(&s, "next_task", &json!({})).unwrap().is_null());
        let b = ProjectStore::open(":memory:".into()).unwrap();
        b.import_json(s.export_json().unwrap(), ImportMode::Merge).unwrap();
        assert_eq!(b.task(copy.id.clone()).unwrap().unwrap().repeat_rule, copy.repeat_rule);
        agent::call(&s, "update_task", &json!({"id":"WEB-2","no_repeat":true})).unwrap();
        assert_eq!(agent::call(&s, "next_task", &json!({})).unwrap()["id"], "WEB-2");
    }

    #[test]
    fn lane_changes_and_status_create_exactly_once() {
        for how in 0..4 {
            let s = ProjectStore::open(":memory:".into()).unwrap();
            let p = s.create_project("Web".into()).unwrap();
            let add = |r: &str| agent::call(&s, "create_task", &json!({"project":"WEB","title":"Water","repeat":r}));
            assert!(add("after:0").is_err());
            add("monthly").unwrap();
            let t = s.tasks(p.id.clone()).unwrap().remove(0);
            let done = s.lanes(p.id.clone()).unwrap().into_iter().find(|l| l.status == TaskStatus::Done).unwrap();
            match how {
                0 => {
                    s.set_lane_status(t.lane_id, TaskStatus::Done).unwrap();
                }
                1 => s.delete_lane(t.lane_id, done.id).unwrap(),
                2 => {
                    s.set_task_status(t.id.clone(), TaskStatus::Done).unwrap();
                }
                _ => {
                    s.move_task(t.id.clone(), done.id, 0).unwrap();
                }
            }
            s.set_task_status(t.id, TaskStatus::Done).unwrap();
            let tasks = s.tasks(p.id).unwrap();
            assert_eq!(tasks.len(), 2);
            assert!(tasks.iter().any(|t| t.status == TaskStatus::Todo && t.repeat_rule.as_deref() == Some("monthly")));
        }
    }
}
