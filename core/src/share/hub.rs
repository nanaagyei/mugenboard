//! What a person does with a shared project: share it, invite, join, sync, leave. It finds the way
//! each project travels and runs the engine on it. The command uses it, and the apps will.
//!
//! Everything here talks to the network, so an app calls it on another thread with a store of its own.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};

use super::git::{self, GitRoute};
use super::sync::{Engine, Report};
use super::{Asking, StorageKey};
use crate::connector::{Connectors, Secrets};
use crate::error::CoreError;
use crate::github::http::Http;
use crate::store::ProjectStore;

/// Said wherever people share, until a specialist has reviewed it (`proposals/0001-sharing-keys.md`).
pub const NOT_REVIEWED: &str = "The encryption hasn't been reviewed by a specialist yet. Don't share anything that \
                                would do harm if someone who can open the repository could read it.";

/// Says which way an address is for: there will be others than Git.
const GIT: &str = "git:";

pub(crate) fn create_table(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "-- Where a shared project is stored. Its number, not its id: it isn't here before it arrives.
         CREATE TABLE share_route (
            number  TEXT PRIMARY KEY,
            address TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Shared projects on this computer.
pub struct ShareHub {
    folder: PathBuf,
    secrets: Secrets,
    http: Http,
}

/// A request to join that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub number: String,
    /// For whoever invited to compare, by phone or in a chat.
    pub code: String,
}

impl ShareHub {
    pub fn for_store(store_path: &str) -> Self {
        let connectors = Connectors::for_store(store_path);
        let name = if cfg!(any(target_os = "macos", windows)) { "Sharing" } else { "sharing" };
        let folder = connectors.root().with_file_name(name);
        Self { folder, secrets: Secrets::for_root(connectors.root()), http: Http::for_store() }
    }

    #[cfg(test)]
    pub(super) fn at(folder: &std::path::Path, http: Http) -> Self {
        Self { folder: folder.join("sharing"), secrets: Secrets::File(folder.join("secrets.json")), http }
    }

    /// The key that locks what's kept here. Reading it can bring up the system's prompt, so whoever
    /// syncs more than once keeps it.
    pub fn storage(&self) -> Result<StorageKey, CoreError> {
        StorageKey::load(&self.secrets)
    }

    fn route(&self, store: &ProjectStore, number: &str) -> Result<GitRoute, CoreError> {
        let saved: Option<String> = store
            .connection()
            .query_row("SELECT address FROM share_route WHERE number = ?1", [number], |row| row.get(0))
            .optional()?;
        let saved = saved.ok_or_else(|| CoreError::invalid("Mugen doesn't know where this project is stored."))?;
        GitRoute::open(&self.folder, git_address(&saved)?)
    }

    fn engine<T>(
        &self,
        store: &ProjectStore,
        project_id: &str,
        work: impl FnOnce(&Engine, &GitRoute) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let shared = store.sharing(project_id)?.ok_or_else(|| CoreError::invalid("This project isn't shared."))?;
        let (route, storage) = (self.route(store, &shared.number)?, self.storage()?);
        work(&Engine { store, storage: &storage, route: &route, number: shared.number }, &route)
    }

    /// Refuses a repository on GitHub that everyone can see. Not being able to tell is no reason to
    /// stop: what's in there is encrypted either way.
    fn refuse_public(&self, address: &str) -> Result<(), CoreError> {
        let Some(name) = git::on_github(address) else { return Ok(()) };
        if self.http.is_public(name) {
            return Err(CoreError::invalid(format!(
                "Everyone can see {name} on GitHub. Make it private first, or use another repository."
            )));
        }
        Ok(())
    }

    /// Shares a project through an empty repository.
    pub fn start(&self, store: &ProjectStore, project_id: &str, address: &str) -> Result<Report, CoreError> {
        let address = git::checked_address(address)?;
        self.refuse_public(&address)?;
        let route = GitRoute::open_empty(&self.folder, &address)?;
        let storage = self.storage()?;
        let number = store.share_start(project_id, &storage)?.number;
        remember(store, &number, &address)?;
        let done = Engine { store, storage: &storage, route: &route, number }.round();
        if done.is_err() {
            // Nobody else is in yet, so it can start again from nothing.
            store.share_stop(project_id)?;
            route.forget()?;
        }
        done
    }

    /// Makes a link that lets one person ask to join.
    pub fn invite(&self, store: &ProjectStore, project_id: &str, person: Option<String>) -> Result<String, CoreError> {
        self.engine(store, project_id, |engine, route| {
            self.refuse_public(route.address())?;
            engine.invite(&format!("{GIT}{}", route.address()), person)
        })
    }

    /// Asks to join with a link. The project arrives with a sync after someone let this computer in.
    pub fn join(&self, store: &ProjectStore, link: &str) -> Result<Asked, CoreError> {
        let address = ProjectStore::share_address(link)?;
        let address = git::checked_address(git_address(&address)?)?;
        let (route, storage) = (GitRoute::open(&self.folder, &address)?, self.storage()?);
        // Remembered before anything is sent, so the project can still arrive if this stops halfway.
        let (engine, code) =
            Engine::join(store, &storage, &route, "", link, |number| remember(store, number, &address))?;
        Ok(Asked { number: engine.number, code })
    }

    pub fn asking(&self, store: &ProjectStore, project_id: &str) -> Result<Vec<Asking>, CoreError> {
        self.engine(store, project_id, |engine, _| {
            engine.round()?;
            engine.asking()
        })
    }

    /// Lets in whoever shows this code. `member` says who of the project they are.
    pub fn let_in(
        &self,
        store: &ProjectStore,
        project_id: &str,
        code: &str,
        member: Option<String>,
    ) -> Result<(), CoreError> {
        let plain = |code: &str| code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
        self.engine(store, project_id, |engine, _| {
            engine.round()?;
            let asking = engine.asking()?;
            let one = asking.iter().find(|one| plain(&one.code) == plain(code));
            let one = one.ok_or_else(|| CoreError::invalid("Nobody with this code asks to join."))?;
            engine.let_in(&one.request, member)
        })
    }

    pub fn remove(&self, store: &ProjectStore, project_id: &str, person: &str) -> Result<(), CoreError> {
        self.engine(store, project_id, |engine, _| engine.remove_person(person))
    }

    /// Leaves the project: the others hear of it, and the copy here is this person's own from now on.
    pub fn leave(&self, store: &ProjectStore, project_id: &str) -> Result<(), CoreError> {
        self.engine(store, project_id, |engine, _| {
            let shared = store.sharing(project_id)?;
            match shared.and_then(|shared| shared.me.filter(|_| shared.people.len() > 1)) {
                Some(me) => engine.remove_person(&me),
                None => Ok(()),
            }
        })?;
        let shared = store.sharing(project_id)?;
        let route = shared.map(|shared| self.route(store, &shared.number)).transpose()?;
        store.share_stop(project_id)?;
        route.map_or(Ok(()), GitRoute::forget)
    }

    /// Sends and gets everything for one project, by its number.
    pub fn sync(&self, store: &ProjectStore, storage: &StorageKey, number: &str) -> Result<Report, CoreError> {
        let route = self.route(store, number)?;
        Engine { store, storage, route: &route, number: number.into() }.round()
    }
}

impl ProjectStore {
    /// Every shared project here by its number, those that haven't arrived yet included.
    pub fn shared_numbers(&self) -> Result<Vec<String>, CoreError> {
        let conn = self.connection();
        let mut numbers = conn.prepare("SELECT number FROM share_route ORDER BY number")?;
        Ok(numbers.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }
}

fn remember(store: &ProjectStore, number: &str, address: &str) -> Result<(), CoreError> {
    let sql = "INSERT OR REPLACE INTO share_route (number, address) VALUES (?1, ?2)";
    store.connection().execute(sql, [number, &format!("{GIT}{address}")])?;
    Ok(())
}

fn git_address(address: &str) -> Result<&str, CoreError> {
    address.strip_prefix(GIT).ok_or_else(|| {
        CoreError::invalid("This project is stored in a way this Mugen doesn't know. Update Mugen here.")
    })
}

/// When to sync next: soon after an edit, but not once per keystroke, and less often the longer
/// nothing happens.
#[derive(Debug, Clone)]
pub struct Pace {
    /// The newest change that was looked at.
    latest: i64,
    /// Since when edits wait, and when the last one was made.
    edited: Option<(Instant, Instant)>,
    synced: Option<Instant>,
    every: Duration,
}

impl Pace {
    /// How long the last edit has to be ago, and how long the first may wait.
    const QUIET: Duration = Duration::from_secs(5);
    const LONGEST: Duration = Duration::from_secs(30);
    const OFTEN: Duration = Duration::from_secs(60);
    const SELDOM: Duration = Duration::from_secs(300);

    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { latest: 0, edited: None, synced: None, every: Self::OFTEN }
    }

    /// Whether to sync now, given the newest change in the store. Ask about once a second.
    pub fn is_due(&mut self, latest: i64, now: Instant) -> bool {
        let Some(synced) = self.synced else { return true };
        if latest != self.latest {
            self.latest = latest;
            self.edited = Some((self.edited.map_or(now, |(first, _)| first), now));
        }
        let edits = self.edited.is_some_and(|(first, last)| now - last >= Self::QUIET || now - first >= Self::LONGEST);
        edits || now - synced >= self.every
    }

    /// After a sync. `latest` is the newest change now, so what came in doesn't count as an edit.
    pub fn synced(&mut self, latest: i64, something_happened: bool, now: Instant) {
        self.every = if something_happened || self.edited.is_some() {
            Self::OFTEN
        } else {
            (self.every * 5 / 4).min(Self::SELDOM)
        };
        (self.latest, self.edited, self.synced) = (latest, None, Some(now));
    }
}

#[cfg(test)]
#[path = "hub_tests.rs"]
mod tests;
