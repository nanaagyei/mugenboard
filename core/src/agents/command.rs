//! `mugen agents …`: the AI tools on this computer and which one a project uses.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::{AgentHub, AgentProfile};
use crate::agent::project_by_key;
use crate::error::CoreError;
use crate::store::ProjectStore;

const USAGE: &str = "mugen agents [--again] | default NAME|none [--project WEB] | \
                     add NAME PROGRAM [--title TEXT] [--open WORD]… [--headless WORD]… [--resume WORD]… \
                     [--version-flag WORD]… | remove NAME";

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
        _ => Err(CoreError::invalid(format!("Use: {USAGE}"))),
    }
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
        let added = run(&["add", "aider", "/opt/my tools/aider", "--open", "--message", "--open", "{brief}"]).unwrap();
        assert_eq!(added["open"], json!(["--message", "{brief}"]));
        assert_eq!(run(&["default", "aider", "--project", &project.key]).unwrap()["agent"], "aider");
        assert_eq!(run(&["default", "none", "--project", &project.key]).unwrap()["agent"], Value::Null);
        assert_eq!(run(&["default", "codex"]).unwrap()["default"], "codex");
        assert!(run(&["add", "x", "x", "--open"]).unwrap_err().to_string().contains("needs a word"));
        assert!(run(&["what"]).unwrap_err().to_string().starts_with("Use: mugen agents"));
        assert_eq!(run(&["remove", "aider"]).unwrap()["removed"], "aider");
    }
}
