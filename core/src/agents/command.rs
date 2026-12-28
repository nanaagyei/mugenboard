//! `mugen agents …`: the AI tools on this computer and which one a project uses.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::launch::require_terminal;
use super::{AgentHub, AgentProfile, AgentRun, AgentStart};
use crate::agent::{project_by_key, task_by_key};
use crate::error::CoreError;
use crate::store::ProjectStore;
use crate::worktree;

const USAGE: &str = "mugen agents [--again] | default NAME|none [--project WEB] | \
                     add NAME PROGRAM [--title TEXT] [--open WORD]… [--headless WORD]… [--resume WORD]… \
                     [--version-flag WORD]… | remove NAME | \
                     start ID [--agent NAME] [--branch NAME] [--offline] | \
                     brief ID [--agent NAME] [--branch NAME] | brief-lines KEY [TEXT] | terminal [COMMAND] | \
                     runs [ID] | stop ID | resume ID | review ID | checks KEY [LINES] | check ID | \
                     accept ID [--commit MESSAGE] | ask ID COMMENT | discard ID --yes | \
                     finish ID --agent NAME --claim KEY [--summary TEXT]";

/// `mugen agents open FILE`, in the terminal the app opened. The file says which store it's for.
pub fn open(file: &str) -> Result<(), CoreError> {
    super::launch::open_file(file)
}

/// Runs `mugen agents …` and returns what to print.
pub fn run(store: &Arc<ProjectStore>, args: &[String]) -> Result<Value, CoreError> {
    let hub = AgentHub::new(store.clone());
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => list(store, &hub, false),
        ["--again"] => list(store, &hub, true),
        ["default", name] => {
            hub.set_default_agent(chosen(name))?;
            Ok(json!({ "default": hub.default_agent()? }))
        }
        ["default", name, "--project", key] | ["default", "--project", key, name] => {
            let project = project_by_key(store, key)?;
            hub.set_project_agent(project.id.clone(), chosen(name))?;
            Ok(json!({ "project": project.key, "agent": hub.project_agent(project.id)? }))
        }
        ["add", name, program, ref options @ ..] => {
            let saved = hub.save_profile(profile(name, program, options)?)?;
            Ok(json!({
                "id": saved.id, "name": saved.name, "program": saved.program, "open": saved.open,
                "headless": saved.headless, "resume": saved.resume, "version": saved.version,
            }))
        }
        ["remove", name] => {
            hub.remove_profile(name.into())?;
            Ok(json!({ "removed": name }))
        }
        ["brief", id, ref options @ ..] => Ok(Value::String(planned(store, &hub, id, options)?.brief)),
        ["start", id, ref options @ ..] => {
            require_terminal()?;
            hub.start_here(&planned(store, &hub, id, options)?)?;
            Ok(Value::Null)
        }
        ["runs"] => shown(store, hub.runs(None)?),
        ["runs", id] => shown(store, hub.runs(Some(task_by_key(store, id)?.1.id))?),
        ["stop", id] => {
            require_terminal()?;
            let run = newest(store, &hub, id)?;
            hub.stop(run.id)?;
            shown(store, hub.runs(Some(run.task_id))?)
        }
        ["resume", id] => {
            require_terminal()?;
            hub.resume_here(&newest(store, &hub, id)?.id)?;
            Ok(Value::Null)
        }
        ["review", id] => {
            let review = hub.review(newest(store, &hub, id)?.id)?;
            let mut value = serde_json::to_value(&review).unwrap_or_default();
            value["task"] = json!(id);
            if let Some(fields) = value.as_object_mut() {
                fields.remove("task_id");
                fields.remove("run_id");
            }
            Ok(value)
        }
        ["checks", key] => Ok(json!(hub.project_checks(project_by_key(store, key)?.id)?)),
        // They run by themselves later, so only the person may set them.
        ["checks", key, lines] => {
            require_terminal()?;
            let project = project_by_key(store, key)?;
            hub.set_project_checks(project.id.clone(), lines.into())?;
            Ok(json!({ "project": project.key, "checks": hub.project_checks(project.id)? }))
        }
        ["check", id] => {
            require_terminal()?;
            let run = newest(store, &hub, id)?;
            hub.run_checks(run.id.clone(), true)?;
            Ok(json!(hub.review(run.id)?.checks))
        }
        ["accept", id] => accept(store, &hub, id, None),
        ["accept", id, "--commit", message] => accept(store, &hub, id, Some(message.into())),
        ["ask", id, comment] => {
            require_terminal()?;
            hub.ask_here(&newest(store, &hub, id)?.id, comment)?;
            Ok(Value::Null)
        }
        ["discard", id, "--yes"] => {
            require_terminal()?;
            hub.discard(newest(store, &hub, id)?.id)?;
            Ok(json!({ "id": id, "discarded": true }))
        }
        ["discard", id] => Err(CoreError::invalid(format!(
            "This removes the folder of {id} with what isn't committed in it, and keeps the branch. Add --yes to do it."
        ))),
        // For the agent itself: its claim's key says it is the one at work.
        ["finish", id, "--agent", agent, "--claim", claim] => finish(store, &hub, id, agent, claim, ""),
        ["finish", id, "--agent", agent, "--claim", claim, "--summary", summary] => {
            finish(store, &hub, id, agent, claim, summary)
        }
        // What a terminal the app opened runs.
        ["open", file] => open(file).map(|()| Value::Null),
        ["brief-lines", key] => Ok(json!(hub.project_brief(project_by_key(store, key)?.id)?)),
        ["brief-lines", key, text] => {
            let project = project_by_key(store, key)?;
            hub.set_project_brief(project.id.clone(), text.into())?;
            Ok(json!({ "project": project.key, "lines": hub.project_brief(project.id)? }))
        }
        ["terminal"] => Ok(json!({ "terminal": hub.terminal()? })),
        ["terminal", command] => {
            hub.set_terminal(command.into())?;
            Ok(json!({ "terminal": hub.terminal()? }))
        }
        _ => Err(CoreError::invalid(format!("Use: {USAGE}"))),
    }
}

/// A start as the command's words describe it; what they leave out is what the app would suggest.
fn planned(store: &Arc<ProjectStore>, hub: &AgentHub, id: &str, options: &[&str]) -> Result<AgentStart, CoreError> {
    let (project, task) = task_by_key(store, id)?;
    let (mut agent, mut branch, mut offline) = (None, None, false);
    let mut words = options.iter();
    while let Some(option) = words.next() {
        let mut value = || {
            let word = words.next().map(|word| word.to_string());
            word.ok_or_else(|| CoreError::invalid(format!("{option} needs a word after it.")))
        };
        match *option {
            "--agent" => agent = Some(value()?),
            "--branch" => branch = Some(value()?),
            "--offline" => offline = true,
            other => return Err(CoreError::invalid(format!("There is no option {other}. Use: {USAGE}"))),
        }
    }
    let agent = match agent {
        Some(agent) => agent,
        None => hub
            .suggested_agent(project.id.clone())?
            .ok_or_else(|| CoreError::invalid("Choose an agent: --agent claude, or `mugen agents default claude`."))?,
    };
    let branch = match branch {
        Some(branch) => branch,
        None => worktree::branch_for(store, &project, &task)?,
    };
    let brief = hub.brief(task.id.clone(), agent.clone(), branch.clone())?;
    Ok(AgentStart { task_id: task.id, agent, branch, offline, brief })
}

fn newest(store: &ProjectStore, hub: &AgentHub, id: &str) -> Result<AgentRun, CoreError> {
    let task = task_by_key(store, id)?.1;
    let newest = hub.runs(Some(task.id))?.into_iter().next();
    newest.ok_or_else(|| CoreError::invalid(format!("No agent was started on {id} from here.")))
}

/// Runs with the ids people use for their tasks.
fn shown(store: &ProjectStore, runs: Vec<AgentRun>) -> Result<Value, CoreError> {
    let mut shown = Vec::with_capacity(runs.len());
    for run in runs {
        let mut value = serde_json::to_value(&run).unwrap_or_default();
        value["task"] = json!(crate::agent::task_key_by_id(store, &run.task_id)?);
        if let Some(fields) = value.as_object_mut() {
            fields.remove("task_id");
            fields.remove("id");
        }
        shown.push(value);
    }
    Ok(Value::Array(shown))
}

fn accept(store: &ProjectStore, hub: &AgentHub, id: &str, message: Option<String>) -> Result<Value, CoreError> {
    require_terminal()?;
    let run = newest(store, hub, id)?;
    let left = if message.is_none() { hub.review(run.id.clone())?.uncommitted } else { 0 };
    let done = hub.accept(run.id, message)?;
    Ok(json!({ "id": id, "status": done.status.as_str(), "uncommitted_files": left }))
}

fn finish(
    store: &ProjectStore,
    hub: &AgentHub,
    id: &str,
    agent: &str,
    claim: &str,
    summary: &str,
) -> Result<Value, CoreError> {
    let task = task_by_key(store, id)?.1;
    let waits = hub.finish(&task, agent, claim, summary)?;
    Ok(json!({ "id": id, "released": true, "waits_for_review": waits }))
}

fn chosen(name: &str) -> Option<String> {
    (name != "none").then(|| name.to_string())
}

fn list(store: &Arc<ProjectStore>, hub: &AgentHub, again: bool) -> Result<Value, CoreError> {
    let mut projects = Map::new();
    for project in store.projects(false)? {
        if let Some(agent) = hub.project_agent(project.id)? {
            projects.insert(project.key, json!(agent));
        }
    }
    Ok(json!({ "default": hub.default_agent()?, "projects": projects, "agents": hub.find(again)? }))
}

fn profile(name: &str, program: &str, options: &[&str]) -> Result<AgentProfile, CoreError> {
    let mut profile = AgentProfile {
        id: name.into(),
        name: name.into(),
        program: program.into(),
        version: vec![],
        open: vec![],
        headless: vec![],
        resume: vec![],
    };
    // Every option takes the next word as it is, so words that start with dashes work too.
    for pair in options.chunks(2) {
        let [option, word] = pair else {
            return Err(CoreError::invalid(format!("{} needs a word after it. Use: {USAGE}", pair[0])));
        };
        let word = word.to_string();
        match *option {
            "--title" => profile.name = word,
            "--open" => profile.open.push(word),
            "--headless" => profile.headless.push(word),
            "--resume" => profile.resume.push(word),
            "--version-flag" => profile.version.push(word),
            other => return Err(CoreError::invalid(format!("There is no option {other}. Use: {USAGE}"))),
        }
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_after_an_option_are_taken_as_they_are() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Website".into()).unwrap();
        let run = |words: &[&str]| run(&store, &words.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        let added = run(&["add", "aider", "aider", "--open", "--message", "--open", "{brief}"]).unwrap();
        assert_eq!(added["open"], json!(["--message", "{brief}"]));
        assert_eq!(run(&["default", "aider", "--project", &project.key]).unwrap()["agent"], "aider");
        assert_eq!(run(&["default", "none", "--project", &project.key]).unwrap()["agent"], Value::Null);
        assert_eq!(run(&["default", "codex"]).unwrap()["default"], "codex");
        assert!(run(&["add", "x", "x", "--open"]).unwrap_err().to_string().contains("needs a word"));
        assert!(run(&["what"]).unwrap_err().to_string().starts_with("Use: mugen agents"));
        assert_eq!(run(&["remove", "aider"]).unwrap()["removed"], "aider");
    }
}
