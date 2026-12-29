//! Quick Add shares one interpretation between the preview and task creation.
use crate::{CoreError, Priority, ProjectStore, agent, model::validate_date, reminders};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Serialize, Debug)]
pub struct Piece {
    /// Half-open UTF-8 byte range in the original line.
    pub start: usize,
    pub end: usize,
    pub kind: &'static str,
    pub value: String,
}

#[derive(Serialize, Debug, Default)]
pub struct Draft {
    pub title: String,
    pub project: Option<String>,
    pub priority: Option<String>,
    pub labels: Vec<String>,
    pub due: Option<String>,
    pub pieces: Vec<Piece>,
    pub keys: Vec<String>,
}

pub fn today() -> String {
    reminders::date_of(reminders::local_now().div_euclid(1440))
}

fn date(word: &str, day: i64) -> Option<String> {
    let offset = match word {
        "today" => 0,
        "tomorrow" => 1,
        _ if validate_date(word).is_ok() => return Some(word.into()),
        _ => {
            // Day zero was Thursday. Search strictly after today.
            let names = ["thursday", "friday", "saturday", "sunday", "monday", "tuesday", "wednesday"];
            (1..=7).find(|n| {
                let name = names[(day + n).rem_euclid(7) as usize];
                word == name || word == &name[..3]
            })?
        }
    };
    let result = reminders::date_of(day + offset);
    validate_date(&result).ok().map(|()| result)
}

/// Literal offsets identify chips the person turned back into title words.
pub fn parse(store: &ProjectStore, line: &str, today: &str, literal: &[usize]) -> Result<Draft, CoreError> {
    validate_date(today)?;
    let day = reminders::day_of(today).ok_or_else(|| CoreError::invalid("Invalid day"))?;
    let projects = store.projects(false)?;
    let mut draft = Draft { keys: projects.iter().map(|p| p.key.clone()).collect(), ..Draft::default() };
    let mut cursor = 0;
    let words: Vec<_> = line
        .split_whitespace()
        .map(|word| {
            let start = cursor + line[cursor..].find(word).unwrap_or_default();
            cursor = start + word.len();
            (start, word)
        })
        .collect();
    // Resolve the last known project first, including for labels before its key.
    let selected = words.iter().rev().find_map(|&(start, word)| {
        let key = word.strip_prefix('#')?;
        projects.iter().find(|p| p.key.eq_ignore_ascii_case(key) && !literal.contains(&start)).map(|p| (start, p))
    });
    let project = selected.map(|(_, p)| p).or(match projects.as_slice() {
        [p] => Some(p),
        _ => None,
    });
    let labels = if let Some(p) = project {
        draft.project = Some(p.key.clone());
        store.labels(p.id.clone())?
    } else {
        vec![]
    };
    let mut title = vec![];
    for (start, word) in words.into_iter().rev() {
        let lower = word.to_lowercase();
        let (kind, value) = if literal.contains(&start) {
            ("title", word.into())
        } else if let Some(key) = word.strip_prefix('#') {
            match selected {
                Some((i, p)) if start == i => ("project", p.key.clone()),
                _ if projects.iter().any(|p| p.key.eq_ignore_ascii_case(key)) => ("title", word.into()),
                _ => ("unknown_project", word.into()),
            }
        } else if let Some(name) = lower.strip_prefix('!') {
            if Priority::parse(name).is_none() {
                ("unknown_priority", word.into())
            } else if draft.priority.is_some() {
                ("title", word.into())
            } else {
                draft.priority = Some(name.into());
                ("priority", name.into())
            }
        } else if let Some(name) = lower.strip_prefix('*') {
            if let Some(label) = labels.iter().find(|l| l.name.to_lowercase() == name) {
                if !draft.labels.contains(&label.name) {
                    draft.labels.push(label.name.clone());
                }
                ("label", label.name.clone())
            } else {
                ("unknown_label", word.into())
            }
        } else if draft.due.is_none()
            && let Some(due) = date(&lower, day)
        {
            draft.due = Some(due.clone());
            ("due", due)
        } else {
            ("title", word.into())
        };
        if kind == "title" || kind.starts_with("unknown") {
            title.push(word);
        }
        draft.pieces.push(Piece { start, end: start + word.len(), kind, value });
    }
    title.reverse();
    draft.title = title.join(" ");
    draft.pieces.reverse();
    draft.labels.reverse();
    Ok(draft)
}

pub fn create(store: &Arc<ProjectStore>, draft: Draft) -> Result<Value, CoreError> {
    create_at(store, draft, false)
}

/// Like [`create`], at the top of the lane when `top` says so.
pub fn create_at(store: &Arc<ProjectStore>, draft: Draft, top: bool) -> Result<Value, CoreError> {
    let Some(key) = &draft.project else {
        return Err(CoreError::invalid(if draft.keys.is_empty() {
            "Create a project first.".to_string()
        } else {
            format!("Choose a project with #KEY. Available keys: {}", draft.keys.join(", "))
        }));
    };
    let mut args = json!({"project":key,"title":draft.title,"labels":draft.labels,"status":"todo","top":top});
    if let Some(p) = &draft.priority {
        args["priority"] = json!(p);
    }
    if let Some(d) = &draft.due {
        args["due"] = json!(d);
    }
    let task = agent::call(store, "create_task", &args)?;
    Ok(json!({"task":task,"read":draft}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, store::IN_MEMORY};

    fn board() -> Arc<ProjectStore> {
        let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
        let p = store.create_project("Website".into()).unwrap();
        let p = store.update_project(Project { key: "WEB".into(), ..p }).unwrap();
        for label in ["Bug", "Design"] {
            store.create_label(p.id.clone(), label.into(), "red".into()).unwrap();
        }
        store
    }

    #[test]
    fn dates_are_exact_and_weekdays_are_strictly_future() {
        let store = board();
        for (word, expected) in [
            ("today", "2024-02-28"),
            ("tomorrow", "2024-02-29"),
            ("Wed", "2024-03-06"),
            ("friday", "2024-03-01"),
            ("fri", "2024-03-01"),
            ("2027-03-01", "2027-03-01"),
        ] {
            assert_eq!(parse(&store, word, "2024-02-28", &[]).unwrap().due.as_deref(), Some(expected));
        }
        let line = "2023-02-29 2024-2-9 next today! someday fridayish";
        assert_eq!(parse(&store, line, "2024-02-28", &[]).unwrap().title, line);
        assert!(parse(&store, "tomorrow", "💥", &[]).is_err());
    }

    #[test]
    fn unknown_and_literal_words_retain_their_spans() {
        let store = board();
        let line = "🧑‍💻  #NO\t!bad *other tomorrow !high # ! *";
        let d = parse(&store, line, "2024-12-31", &[line.find("tomorrow").unwrap()]).unwrap();
        assert_eq!(d.title, "🧑‍💻 #NO !bad *other tomorrow # ! *");
        assert!(d.due.is_none());
        assert_eq!(d.pieces[1].kind, "unknown_project");
        assert_eq!(d.pieces[2].kind, "unknown_priority");
        assert_eq!(d.pieces[3].kind, "unknown_label");
        assert_eq!(
            d.pieces.iter().map(|p| &line[p.start..p.end]).collect::<Vec<_>>(),
            line.split_whitespace().collect::<Vec<_>>()
        );
        for line in ["", "  ", "#WEB tomorrow"] {
            assert!(create(&store, parse(&store, line, "2024-12-31", &[]).unwrap()).is_err());
        }
    }

    #[test]
    fn last_known_values_win_and_labels_use_the_final_project() {
        let store = board();
        let other = store.create_project("Mobile".into()).unwrap();
        store.update_project(Project { key: "APP".into(), ..other }).unwrap();
        let missing = create(&store, parse(&store, "Fix #BAD", "2024-12-31", &[]).unwrap()).unwrap_err().to_string();
        assert!(missing.contains("WEB") && missing.contains("APP"));
        let line = "Fix *bug #APP !low today *design #web tomorrow !urgent #BAD !oops";
        let d = parse(&store, line, "2024-12-31", &[]).unwrap();
        assert_eq!(d.title, "Fix #APP !low today #BAD !oops");
        assert_eq!(d.labels, ["Bug", "Design"]);
        let result = create(&store, d).unwrap();
        assert_eq!(result["task"]["id"], "WEB-1");
        assert_eq!(result["task"]["due"], "2025-01-01");
        assert_eq!(result["task"]["priority"], "urgent");
        assert_eq!(result["task"]["labels"].as_array().unwrap().len(), 2);
        assert_eq!(result["task"]["status"], "todo");
    }

    #[test]
    fn command_uses_the_only_project_and_returns_the_reading() {
        for words in [vec!["quick"], vec!["quick", "--help"], vec!["quick", "-h"]] {
            let words: Vec<String> = words.into_iter().map(String::from).collect();
            assert!(agent::parse_command(&words).is_err());
        }
        let store = board();
        let agent::Command::Tool(tool, args) =
            agent::parse_command(&["quick".into(), "--draft *Bug !high".into()]).unwrap()
        else {
            panic!()
        };
        let result = agent::call(&store, tool, &args).unwrap();
        assert_eq!(result["task"]["title"], "--draft");
        assert_eq!(result["read"]["project"], "WEB");
        assert_eq!(result["read"]["priority"], "high");
    }
}
