//! `mugen github …`: connect GitHub, link a project to a repository, and import its issues.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Account, GitHub, Poll, import, sync};
use crate::agent::{project_by_key, task_by_key};
use crate::error::CoreError;
use crate::store::ProjectStore;

const USAGE: &str = "mugen github login [--gh] | status | logout | repos | link KEY [owner/name] | unlink KEY | \
                     import KEY [--label NAME]… [--yes] | \
                     sync [KEY] [--follow] | create ID";

/// Runs `mugen github …` and returns what to print.
pub fn run(store: &Arc<ProjectStore>, store_path: &str, args: &[String]) -> Result<Value, CoreError> {
    let github = GitHub::for_store(store_path);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["login"] => Ok(connected(&login(&github)?)),
        ["login", "--gh"] => Ok(connected(&github.sign_in_with_gh()?)),
        ["status"] => match github.account()? {
            Some(account) => {
                github.check()?;
                Ok(connected(&account))
            }
            None => Ok(json!({ "connected": false })),
        },
        ["logout"] => {
            github.sign_out()?;
            Ok(json!({ "connected": false }))
        }
        ["repos"] => Ok(json!(github.repositories()?)),
        ["link", key] => {
            let project = project_by_key(store, key)?;
            Ok(json!({
                "project": project.key,
                "repository": store.github_repository(&project.id)?,
                "problem": sync::problem(store, &project.id)?,
            }))
        }
        ["link", key, name] => {
            let project = project_by_key(store, key)?;
            let linked = github.link(store, &project, name)?;
            Ok(json!({ "project": project.key, "repository": linked.name, "private": linked.private }))
        }
        ["unlink", key] => {
            let project = project_by_key(store, key)?;
            store.set_github_repository(&project.id, None)?;
            Ok(json!({ "project": project.key, "repository": null }))
        }
        ["import", key, ref options @ ..] => import_issues(store, &github, key, options),
        ["sync", "--follow"] => follow(store, store_path),
        ["sync"] => {
            let projects = sync::linked_projects(store)?;
            Ok(json!(projects.iter().map(|project| github.sync(store, project, true)).collect::<Result<Vec<_>, _>>()?))
        }
        ["sync", key] => Ok(json!(github.sync(store, &project_by_key(store, key)?, true)?)),
        ["create", id] => {
            let (project, task) = task_by_key(store, id)?;
            let issue = github.create_issue(store, &project, &task)?;
            let link = store.outside_link(import::CONNECTOR.into(), issue.clone())?;
            Ok(json!({ "id": id.to_uppercase(), "issue": issue, "url": link.map(|link| link.url) }))
        }
        _ => Err(usage()),
    }
}

/// Syncs once a minute and prints each round that did something, until it's stopped.
fn follow(store: &Arc<ProjectStore>, store_path: &str) -> Result<Value, CoreError> {
    let _watcher = sync::Watcher::start(Arc::clone(store), store_path.to_string(), |news| match news {
        Ok(report) => println!("{}", json!(report)),
        Err(error) => eprintln!("mugen: {error}"),
    });
    eprintln!("Syncing with GitHub every minute. Stop with Ctrl-C.");
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn usage() -> CoreError {
    CoreError::invalid(format!("Usage: {USAGE}"))
}

/// Shows what would come in; with `--yes`, brings it in.
fn import_issues(store: &ProjectStore, github: &GitHub, key: &str, options: &[&str]) -> Result<Value, CoreError> {
    let (mut labels, mut confirmed) = (Vec::new(), false);
    let mut rest = options.iter();
    while let Some(option) = rest.next() {
        match *option {
            "--yes" => confirmed = true,
            "--label" => labels.push(rest.next().ok_or_else(usage)?.to_string()),
            _ => return Err(usage()),
        }
    }
    let project = project_by_key(store, key)?;
    let preview = github.preview(store, &project, &labels)?;
    let mut answer = json!({
        "project": project.key,
        "repository": preview.repository,
        "already_linked": preview.already_linked,
    });
    if confirmed {
        let tasks = import::import(store, &project, &preview.repository, &preview.issues)?;
        answer["imported"] = json!(tasks.len());
        answer["tasks"] = tasks
            .iter()
            .map(|task| json!({ "id": format!("{}-{}", project.key, task.number), "title": task.title }))
            .collect();
    } else {
        answer["would_import"] = json!(preview.issues.len());
        answer["issues"] = preview
            .issues
            .iter()
            .map(|issue| {
                let labels: Vec<&str> = issue.labels.iter().map(|label| label.name.as_str()).collect();
                json!({ "issue": issue.number, "title": issue.title, "type": issue.kind().as_str(), "labels": labels })
            })
            .collect();
        answer["next"] = json!("Nothing was changed. Run it again with --yes to import these.");
    }
    Ok(answer)
}

fn connected(account: &Account) -> Value {
    json!({ "connected": true, "login": account.login, "sign_in": account.sign_in })
}

/// Shows the code on stderr, so stdout stays JSON, and waits until it is confirmed or expires.
fn login(github: &GitHub) -> Result<Account, CoreError> {
    let code = github.begin()?;
    eprintln!("Open {} and enter this code: {}", code.url, code.code);
    let end = Instant::now() + Duration::from_secs(code.expires_in);
    let mut wait = code.interval;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_secs(wait));
        match github.poll(&code)? {
            Poll::Waiting(seconds) => wait = seconds,
            Poll::SignedIn(account) => return Ok(account),
        }
    }
    Err(CoreError::invalid("The code expired. Run `mugen github login` again to get a new one."))
}
