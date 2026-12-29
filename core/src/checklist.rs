//! Checklist lines in an item's notes, and turning one into a subtask.
use crate::error::CoreError;
use crate::model::{TaskItem, TaskStatus};
use crate::store::{ProjectStore, insert_task, write_task_edit};
use crate::{db, picture};

/// A `- [ ]` line that isn't ticked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ChecklistStep {
    /// The line it's on, from 0.
    pub line: u32,
    pub text: String,
}

/// The open checklist lines of Markdown notes, from the top. Those in a code block are only text.
#[uniffi::export]
pub fn open_steps(notes: String) -> Vec<ChecklistStep> {
    let mut steps = Vec::new();
    let mut is_code = false;
    for (at, line) in notes.lines().enumerate() {
        let trimmed = line.trim();
        if is_code {
            is_code = !trimmed.starts_with("```");
        } else if picture::opens_fence(trimmed).is_some() {
            is_code = true;
        } else if let Some(text) = open_step(trimmed) {
            steps.push(ChecklistStep { line: at as u32, text: text.to_string() });
        }
    }
    steps
}

fn open_step(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(['-', '*', '+'])?.trim_start().strip_prefix("[ ]")?;
    Some(rest.trim()).filter(|text| rest.starts_with([' ', '\t']) && !text.is_empty())
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The notes without the step on `at` and what is indented below it, and that part by itself.
fn take_step(notes: &str, at: usize) -> (String, String) {
    let lines: Vec<&str> = notes.lines().collect();
    let edge = indent(lines[at]);
    let below = lines[at + 1..].iter().take_while(|line| !line.trim().is_empty() && indent(line) > edge).count();
    let end = at + 1 + below;
    let part = &lines[at + 1..end];
    let shared = part.iter().map(|line| indent(line)).min().unwrap_or(0);
    // Tabs and spaces can be mixed, so a cut may not land between two characters.
    let part: Vec<&str> = part.iter().map(|line| line.get(shared..).unwrap_or(line.trim_start())).collect();
    let rest: Vec<&str> = lines[..at].iter().chain(&lines[end..]).copied().collect();
    (rest.join("\n"), part.join("\n"))
}

#[uniffi::export]
impl ProjectStore {
    /// Makes a subtask of an open checklist line: its text is the title, what is indented below it the notes,
    /// and both leave the parent's notes. Refused when that line says something else by now.
    pub fn subtask_from_step(&self, task_id: String, step: ChecklistStep) -> Result<TaskItem, CoreError> {
        let mut connection = self.connection();
        let transaction = db::write(&mut connection)?;
        let mut parent = db::task(&transaction, &task_id)?;
        if !open_steps(parent.notes.clone()).contains(&step) {
            return Err(CoreError::invalid("That checklist line changed. Look at the notes and try again."));
        }
        let lanes = db::lanes(&transaction, &parent.project_id)?;
        let lane = lanes
            .iter()
            .find(|lane| lane.status == TaskStatus::Todo)
            .or(lanes.first())
            .ok_or_else(|| CoreError::invalid("The project has no lane for the subtask."))?;
        let actor = self.current_actor();
        let (rest, notes) = take_step(&parent.notes, step.line as usize);
        let subtask = insert_task(&transaction, lane, &step.text, notes, false, Some(task_id), &actor)?;
        let saved = parent.clone();
        parent.notes = rest;
        write_task_edit(&transaction, &saved, parent, false, &actor)?;
        transaction.commit()?;
        Ok(subtask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_open_steps_outside_code() {
        let notes =
            "Intro\n- [ ] One\n- [x] Done\n  * [ ]  Two \n- [ ]\n- [ ]no\n- plain\n```\n- [ ] code\n```\n+ [ ] Üç";
        let found: Vec<_> = open_steps(notes.into()).into_iter().map(|step| (step.line, step.text)).collect();
        assert_eq!(found, [(1, "One".to_string()), (3, "Two".to_string()), (10, "Üç".to_string())]);
    }

    #[test]
    fn a_step_leaves_with_what_is_below_it() {
        let notes = "Intro\n- [ ] One\n  - [ ] Sketch\n    more\n- [ ] Two\n\nEnd";
        assert_eq!(take_step(notes, 1), ("Intro\n- [ ] Two\n\nEnd".into(), "- [ ] Sketch\n  more".into()));
        assert_eq!(take_step(notes, 4).0, "Intro\n- [ ] One\n  - [ ] Sketch\n    more\n\nEnd");
        // Odd indents never panic.
        take_step("- [ ] a\n\u{3000}b\n c", 0);
    }

    #[test]
    fn a_step_becomes_a_subtask() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Website".into()).unwrap();
        let lanes = store.lanes(project.id.clone()).unwrap();
        let doing = lanes.iter().find(|lane| lane.status == TaskStatus::Doing).unwrap();
        let mut task = store.create_task(doing.id.clone(), "Checkout".into(), false).unwrap();
        task.notes = "- [ ] Form\n  With a card\n- [ ] Tests".into();
        let task = store.update_task(task).unwrap();
        let steps = open_steps(task.notes.clone());

        let made = store.subtask_from_step(task.id.clone(), steps[0].clone()).unwrap();
        assert_eq!((made.title.as_str(), made.notes.as_str(), made.status), ("Form", "With a card", TaskStatus::Todo));
        assert_eq!(made.parent_id.as_ref(), Some(&task.id));
        let left = store.task(task.id.clone()).unwrap().unwrap();
        assert_eq!((left.notes.as_str(), left.status), ("- [ ] Tests", TaskStatus::Doing));

        // The line moved up, so the old answer about it no longer holds, and nothing is made twice.
        assert!(store.subtask_from_step(task.id.clone(), steps[1].clone()).is_err());
        assert!(store.subtask_from_step(task.id.clone(), steps[0].clone()).is_err());
        assert_eq!(store.tasks(project.id).unwrap().len(), 2);
    }
}
