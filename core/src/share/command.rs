//! `mugen share …`: how shared projects are doing.

use serde_json::{Value, json};

use crate::agent::project_by_key;
use crate::error::CoreError;
use crate::store::ProjectStore;

const USAGE: &str = "mugen share status [KEY]";

pub fn run(store: &ProjectStore, args: &[String]) -> Result<Value, CoreError> {
    let projects = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => store.projects(true)?,
        ["status", key] => vec![project_by_key(store, key)?],
        _ => return Err(CoreError::invalid(format!("Use it like this: {USAGE}"))),
    };
    let mut shared = Vec::new();
    for project in &projects {
        if let Some(status) = store.share_status(&project.id)? {
            shared.push(json!({
                "project": project.key,
                "status": status.line(crate::db::now_millis()),
                "waiting": status.waiting,
                "up_to_date": status.up_to_date(),
            }));
        }
    }
    if shared.is_empty() && args.len() > 1 {
        return Err(CoreError::invalid("This project isn't shared."));
    }
    Ok(json!(shared))
}
