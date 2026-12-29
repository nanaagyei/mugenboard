//! `mugen share …`: share a project, invite people, sync, and see how it is doing.

use std::io::IsTerminal;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::hub::{NOT_REVIEWED, Pace, Place, ShareHub};
use super::sync::Report;
use super::watch::Listeners;
use crate::agent::project_by_key;
use crate::error::CoreError;
use crate::model::Project;
use crate::people::Member;
use crate::store::ProjectStore;

const USAGE: &str = "mugen share status [KEY] | start KEY ADDRESS | start KEY --relay ADDRESS | invite KEY [--person NAME] | join LINK | \
                     requests KEY | let-in KEY CODE [--as NAME] | people KEY | remove KEY NAME | leave KEY | \
                     sync [KEY] [--follow]";

pub fn run(store: &ProjectStore, store_path: &str, args: &[String]) -> Result<Value, CoreError> {
    let hub = ShareHub::for_store(store_path);
    let words = args.iter().map(String::as_str).collect::<Vec<_>>();
    if let ["start" | "invite" | "join" | "let-in" | "remove" | "leave", ..] = words[..] {
        // Who gets to see a project is for a person to say, never for an agent.
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            return Err(CoreError::invalid("Run this yourself, in a terminal: it changes who can see a project."));
        }
    }
    match words[..] {
        ["status"] => status(store, None),
        ["status", key] => status(store, Some(key)),
        ["start", key, ref place @ ..] if matches!(place, [_] | ["--relay", _]) => {
            let project = project_by_key(store, key)?;
            let password = if place.len() == 2 { password()? } else { String::new() };
            let place = match place {
                [_, address] => Place::Relay(address, &password),
                _ => Place::Git(place[0]),
            };
            hub.start(store, &project.id, place)?;
            Ok(json!({
                "project": project.key,
                "shared": true,
                "next": format!("Invite people with: mugen share invite {}", project.key),
                "note": NOT_REVIEWED,
            }))
        }
        ["invite", key, ref rest @ ..] => {
            let project = project_by_key(store, key)?;
            let person = named(store, &project, rest, "--person")?;
            let link = hub.invite(store, &project.id, person.map(|person| person.id))?;
            let access = if on_relay(store, &project)? { "" } else { " They also need access to the repository." };
            Ok(json!({
                "link": link,
                "next": format!(
                    "Send it to one person.{access} When they have asked to join, `mugen share requests` shows them."
                ),
                "good_for_days": super::invite::DAYS,
                "note": NOT_REVIEWED,
            }))
        }
        ["join", link] => {
            let asked = hub.join(store, link)?;
            Ok(json!({
                "code": asked.code,
                "next": "Tell this code to whoever invited you. Once they let you in, `mugen share sync` brings the project.",
                "note": NOT_REVIEWED,
            }))
        }
        ["requests", key] => {
            let asking = hub.asking(store, &project_by_key(store, key)?.id)?;
            Ok(asking
                .iter()
                .map(|one| {
                    json!({
                        "name": one.name,
                        "code": one.code,
                        "expired": one.expired,
                        "same_link_used_twice": one.contested,
                    })
                })
                .collect())
        }
        ["let-in", key, code, ref rest @ ..] => {
            let project = project_by_key(store, key)?;
            let member = named(store, &project, rest, "--as")?;
            hub.let_in(store, &project.id, code, member.map(|member| member.id))?;
            Ok(json!({ "project": project.key, "let_in": true }))
        }
        ["people", key] => {
            let project = project_by_key(store, key)?;
            let shared = store.sharing(&project.id)?.ok_or_else(not_shared)?;
            let names = store.members(Some(project.id))?;
            let name = |id: &str| names.iter().find(|member| member.id == id).map(|member| member.name.clone());
            Ok(shared
                .people
                .iter()
                .map(|person| {
                    json!({
                        "name": name(&person.id),
                        "owner": person.owner,
                        "computers": person.computers.len(),
                        "me": shared.me.as_deref() == Some(person.id.as_str()),
                    })
                })
                .collect())
        }
        ["remove", key, name] => {
            let project = project_by_key(store, key)?;
            let person = by_name(store, &project, name)?;
            hub.remove(store, &project.id, &person.id)?;
            let access = " Take away their access to the repository too.";
            let access = if on_relay(store, &project)? { "" } else { access };
            Ok(json!({
                "removed": person.name,
                "note": format!("They keep what's on their computer already, and get nothing new.{access}"),
            }))
        }
        ["leave", key] => {
            let project = project_by_key(store, key)?;
            hub.leave(store, &project.id)?;
            Ok(json!({ "project": project.key, "shared": false }))
        }
        ["sync", "--follow"] => follow(store, &hub),
        ["sync"] => {
            let storage = hub.storage()?;
            let numbers = store.shared_numbers()?;
            Ok(numbers
                .iter()
                .map(|number| match hub.sync(store, &storage, number) {
                    Ok(report) => shown(store, number, &report),
                    // One that can't be reached doesn't hold up the others.
                    Err(error) => Ok(json!({ "project": key_of(store, number)?, "problem": error.to_string() })),
                })
                .collect::<Result<_, _>>()?)
        }
        ["sync", key] => {
            let project = project_by_key(store, key)?;
            let number = store.sharing(&project.id)?.ok_or_else(not_shared)?.number;
            shown(store, &number, &hub.sync(store, &hub.storage()?, &number)?)
        }
        _ => Err(CoreError::invalid(format!("Use it like this: {USAGE}"))),
    }
}

fn on_relay(store: &ProjectStore, project: &Project) -> Result<bool, CoreError> {
    let number = store.sharing(&project.id)?.ok_or_else(not_shared)?.number;
    Ok(store.share_stored_at(&number)?.is_some_and(|(_, is_relay)| is_relay))
}

/// Asked for, so it isn't in the shell's history or the process list.
fn password() -> Result<String, CoreError> {
    eprint!("The relay's password for new projects: ");
    // Not shown while it's typed, where there is a way to say so. `stty` acts on the terminal it reads from.
    let show =
        |how: &str| cfg!(unix) && std::process::Command::new("stty").arg(how).status().is_ok_and(|it| it.success());
    let is_hidden = show("-echo");
    let mut typed = String::new();
    let read = std::io::stdin().read_line(&mut typed);
    if is_hidden {
        show("echo");
        eprintln!();
    }
    read?;
    Ok(typed.trim().into())
}

fn not_shared() -> CoreError {
    CoreError::invalid("This project isn't shared.")
}

fn status(store: &ProjectStore, of: Option<&str>) -> Result<Value, CoreError> {
    let wanted = of.map(|key| project_by_key(store, key)).transpose()?;
    let mut shared = Vec::new();
    for (project, status) in store.share_statuses()? {
        if wanted.as_ref().is_some_and(|wanted| Some(&wanted.id) != project.as_ref()) {
            continue;
        }
        let key = project.map(|id| key(store, &id)).transpose()?.flatten();
        shared.push(json!({
            "project": key,
            "status": status.line(crate::db::now_millis()),
            "waiting": status.waiting,
            "up_to_date": status.up_to_date(),
        }));
    }
    if shared.is_empty() && wanted.is_some() {
        return Err(not_shared());
    }
    Ok(json!(shared))
}

/// Nothing for a project that hasn't arrived yet.
fn key_of(store: &ProjectStore, number: &str) -> Result<Option<String>, CoreError> {
    Ok(store.shared_project(number)?.map(|id| key(store, &id)).transpose()?.flatten())
}

fn key(store: &ProjectStore, project_id: &str) -> Result<Option<String>, CoreError> {
    Ok(store.projects(true)?.into_iter().find(|project| project.id == project_id).map(|project| project.key))
}

fn shown(store: &ProjectStore, number: &str, report: &Report) -> Result<Value, CoreError> {
    Ok(json!({
        "project": key_of(store, number)?,
        "received": report.received,
        "sent": report.sent,
        "changed_by_others_too": report.older,
        "refused": report.refused,
        "problem": report.trouble,
    }))
}

fn by_name(store: &ProjectStore, project: &Project, name: &str) -> Result<Member, CoreError> {
    let members = store.members(Some(project.id.clone()))?;
    let names: Vec<_> = members.iter().map(|member| member.name.as_str()).collect::<Vec<_>>();
    let none = CoreError::invalid(format!("Nobody here is called {name}. There are: {}.", names.join(", ")));
    let mut found = members.iter().filter(|member| member.name.to_lowercase() == name.to_lowercase());
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one.clone()),
        (Some(_), Some(_)) => Err(CoreError::invalid(format!("Two people are called {name}. Rename one first."))),
        _ => Err(none),
    }
}

fn named(store: &ProjectStore, project: &Project, rest: &[&str], option: &str) -> Result<Option<Member>, CoreError> {
    match rest {
        [] => Ok(None),
        [word, name] if *word == option => by_name(store, project, name).map(Some),
        _ => Err(CoreError::invalid(format!("Use it like this: {USAGE}"))),
    }
}

/// Syncs soon after every edit and about once a minute, until it's stopped.
fn follow(store: &ProjectStore, hub: &ShareHub) -> Result<Value, CoreError> {
    let storage = hub.storage()?;
    let (mut pace, mut said, mut listeners) = (Pace::new(), String::new(), Listeners::default());
    eprintln!("Syncing shared projects. Stop with Ctrl-C.");
    loop {
        let is_due = pace.is_due(store.latest_change()?, Instant::now());
        if listeners.heard() || is_due {
            let mut something = false;
            let numbers = store.shared_numbers()?;
            listeners.keep(store, &storage, hub, &numbers);
            for number in &numbers {
                let line = match hub.sync(store, &storage, number) {
                    Ok(report) => {
                        something |= report.received + report.sent > 0;
                        let quiet = report == Report::default();
                        if quiet { String::new() } else { shown(store, number, &report)?.to_string() }
                    }
                    Err(error) => error.to_string(),
                };
                // The same trouble every minute is said once.
                if !line.is_empty() && line != said {
                    println!("{line}");
                    said = line;
                }
            }
            pace.synced(store.latest_change()?, something, Instant::now());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
