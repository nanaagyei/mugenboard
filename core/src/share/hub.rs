//! What a person does with a shared project: share it, invite, join, sync, leave. It finds the way
//! each project travels and runs the engine on it. The command uses it, and the apps will.
//!
//! Everything here talks to the network, so an app calls it on another thread with a store of its own.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};

use super::git::{self, GitRoute};
use super::invite::Link;
use super::relay::{self, RelayRoute};
use super::sync::{Engine, Report, Route};
use super::{Asking, StorageKey};
use crate::connector::{Connectors, Secrets};
use crate::error::CoreError;
use crate::github::http::Http;
use crate::store::ProjectStore;

/// Said wherever people share, until a specialist has reviewed it (`proposals/0001-sharing-keys.md`).
pub const NOT_REVIEWED: &str = "The encryption hasn't been reviewed by a specialist yet. Don't share anything that \
                                would do harm if someone who can open the repository or relay could read it.";

/// Says which way an address is for.
const GIT: &str = "git:";
const RELAY: &str = "relay:";

/// Where a project is to be stored.
#[derive(Clone, Copy)]
pub enum Place<'a> {
    /// The address of a repository.
    Git(&'a str),
    /// The address of a relay, and its password for new projects, which isn't kept.
    Relay(&'a str, &'a str),
}

/// The way a project travels.
enum Way {
    Git(GitRoute),
    Relay(Box<RelayRoute>),
}

impl Way {
    fn route(&self) -> &dyn Route {
        match self {
            Self::Git(route) => route,
            Self::Relay(route) => &**route,
        }
    }

    /// The address with the way in front, as it's kept here.
    fn address(&self) -> String {
        match self {
            Self::Git(route) => format!("{GIT}{}", route.address()),
            Self::Relay(route) => format!("{RELAY}{}", route.address()),
        }
    }

    /// The same for an invitation. A relay has many projects, so it says which.
    fn address_for(&self, number: &str) -> String {
        match self {
            Self::Git(_) => self.address(),
            Self::Relay(_) => relay::with_number(&self.address(), number),
        }
    }
}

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

    fn way(&self, store: &ProjectStore, number: &str, storage: &StorageKey) -> Result<Way, CoreError> {
        let saved = store.share_address_of(number)?;
        let saved = saved.ok_or_else(|| CoreError::invalid("Mugen doesn't know where this project is stored."))?;
        if let Some(address) = saved.strip_prefix(RELAY) {
            let request = store.share_request(number)?;
            let route = RelayRoute::open(address, store.share_keys(number, storage)?, request)?;
            return Ok(Way::Relay(Box::new(route)));
        }
        Ok(Way::Git(GitRoute::open(&self.folder, git_address(&saved)?)?))
    }

    /// Something that waits for news of a project, when it's on a relay.
    pub(super) fn listener(
        &self,
        store: &ProjectStore,
        number: &str,
        storage: &StorageKey,
    ) -> Result<Option<RelayRoute>, CoreError> {
        let is_relay = store.share_address_of(number)?.is_some_and(|address| address.starts_with(RELAY));
        if !is_relay {
            return Ok(None);
        }
        Ok(match self.way(store, number, storage)? {
            Way::Relay(route) => Some(*route),
            Way::Git(_) => None,
        })
    }

    /// Removes what the way keeps here. What's stored for the others stays.
    fn forget(&self, address: Option<String>) -> Result<(), CoreError> {
        match address.as_deref().and_then(|address| address.strip_prefix(GIT)) {
            Some(address) => GitRoute::open(&self.folder, address)?.forget(),
            None => Ok(()),
        }
    }

    fn engine<T>(
        &self,
        store: &ProjectStore,
        project_id: &str,
        work: impl FnOnce(&Engine, &Way) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let shared = store.sharing(project_id)?.ok_or_else(|| CoreError::invalid("This project isn't shared."))?;
        let storage = self.storage()?;
        let way = self.way(store, &shared.number, &storage)?;
        work(&Engine { store, storage: &storage, route: way.route(), number: shared.number }, &way)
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

    /// Shares a project through an empty repository, or a relay.
    pub fn start(&self, store: &ProjectStore, project_id: &str, place: Place) -> Result<Report, CoreError> {
        // Whatever can be known to fail does before there are any keys.
        enum Checked<'a> {
            Git(GitRoute),
            Relay(&'a str, &'a str),
        }
        let checked = match place {
            Place::Git(address) => {
                let address = git::checked_address(address)?;
                self.refuse_public(&address)?;
                Checked::Git(GitRoute::open_empty(&self.folder, &address)?)
            }
            Place::Relay(address, password) => {
                relay::try_out(&relay::checked_address(address)?, password)?;
                Checked::Relay(address, password)
            }
        };
        let storage = self.storage()?;
        let number = store.share_start(project_id, &storage)?.number;
        let way = match checked {
            Checked::Git(route) => Ok(Way::Git(route)),
            Checked::Relay(address, password) => {
                let keys = store.share_keys(&number, &storage);
                keys.and_then(|keys| RelayRoute::create(address, keys, password))
                    .map(|route| Way::Relay(Box::new(route)))
            }
        };
        let way = way.or_else(|error| store.share_stop(project_id).and(Err(error)))?;
        remember(store, &number, &way.address())?;
        let done = Engine { store, storage: &storage, route: way.route(), number: number.clone() }.round();
        if done.is_err() {
            // Nobody else is in yet, so it can start again from nothing.
            store.share_stop(project_id)?;
            match way {
                Way::Git(route) => route.forget()?,
                // It may never have been made, or can't be reached right now.
                Way::Relay(route) => drop(route.remove(&number)),
            }
        }
        done
    }

    /// Whether a project can be shared there. Nothing is written.
    pub fn check(&self, store: &ProjectStore, place: Place) -> Result<(), CoreError> {
        let address = match place {
            Place::Git(address) => git::checked_address(address)?,
            Place::Relay(address, password) => return relay::try_out(&relay::checked_address(address)?, password),
        };
        // Its copy here is the one that project uses.
        let sql = "SELECT EXISTS (SELECT 1 FROM share_route WHERE address = ?1)";
        if store.connection().query_row(sql, [format!("{GIT}{address}")], |row| row.get(0))? {
            return Err(CoreError::invalid("Another project is in this repository. Each one needs its own."));
        }
        self.refuse_public(&address)?;
        GitRoute::try_out(&self.folder, &address)
    }

    /// Makes a link that lets one person ask to join.
    pub fn invite(&self, store: &ProjectStore, project_id: &str, person: Option<String>) -> Result<String, CoreError> {
        self.engine(store, project_id, |engine, way| {
            if let Way::Git(route) = way {
                self.refuse_public(route.address())?;
            }
            engine.invite(&way.address_for(&engine.number), person)
        })
    }

    /// Asks to join with a link. The project arrives with a sync after someone let this computer in.
    pub fn join(&self, store: &ProjectStore, link: &str) -> Result<Asked, CoreError> {
        let about = Link::read(link)?;
        let (address, number) = match about.address.strip_prefix(RELAY) {
            Some(address) => relay::without_number(address),
            None => (git_address(&about.address)?, ""),
        };
        let way = if about.address.starts_with(RELAY) {
            Way::Relay(Box::new(RelayRoute::invited(address, about.signer())?))
        } else {
            Way::Git(GitRoute::open(&self.folder, &git::checked_address(address)?)?)
        };
        let storage = self.storage()?;
        // Remembered before anything is sent, so the project can still arrive if this stops halfway.
        let (engine, code) = Engine::join(store, &storage, way.route(), number, link, |number| {
            remember(store, number, &way.address())?;
            let sql = "INSERT OR REPLACE INTO share_asked (number, project, inviter) VALUES (?1, ?2, ?3)";
            store.connection().execute(sql, [number, &about.project, &about.from])?;
            if let Way::Relay(route) = &way {
                route.becomes(store.share_keys(number, &storage)?, store.share_request(number)?);
            }
            Ok(())
        })?;
        Ok(Asked { number: engine.number, code })
    }

    /// Closes an open invitation: its link is worth nothing from then on.
    pub fn cancel(&self, store: &ProjectStore, project_id: &str, invitation: &str) -> Result<(), CoreError> {
        self.engine(store, project_id, |engine, _| engine.cancel(invitation))
    }

    /// Who asks to join, right after a sync.
    pub(super) fn requests(
        &self,
        store: &ProjectStore,
        storage: &StorageKey,
        number: &str,
    ) -> Result<Vec<Asking>, CoreError> {
        let way = self.way(store, number, storage)?;
        Engine { store, storage, route: way.route(), number: number.into() }.asking()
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

    /// Makes someone an owner, or takes that back. There is always one.
    pub fn set_owner(
        &self,
        store: &ProjectStore,
        project_id: &str,
        person: &str,
        owner: bool,
    ) -> Result<(), CoreError> {
        self.engine(store, project_id, |engine, _| engine.set_owner(person, owner))
    }

    /// Leaves the project: the others hear of it, and the copy here is this person's own from now on.
    pub fn leave(&self, store: &ProjectStore, project_id: &str) -> Result<(), CoreError> {
        self.engine(store, project_id, |engine, way| {
            let shared = store.sharing(project_id)?;
            match (shared.and_then(|shared| shared.me.filter(|_| shared.people.len() > 1)), way) {
                (Some(me), _) => engine.remove_person(&me),
                // Nobody is left to read it. If it can't be reached, whoever runs it can remove it.
                (None, Way::Relay(route)) => {
                    let _ = route.remove(&engine.number);
                    Ok(())
                }
                (None, Way::Git(_)) => Ok(()),
            }
        })?;
        self.stop_here(store, project_id)
    }

    /// Stops sharing on this computer only. For those who can't leave any more: the repository is
    /// gone, they were removed, or something doesn't add up.
    pub fn stop_here(&self, store: &ProjectStore, project_id: &str) -> Result<(), CoreError> {
        let shared = store.sharing(project_id)?.ok_or_else(|| CoreError::invalid("This project isn't shared."))?;
        let address = store.share_address_of(&shared.number)?;
        store.share_stop(project_id)?;
        self.forget(address)
    }

    /// Takes back a request to join.
    pub fn forget_request(&self, store: &ProjectStore, number: &str) -> Result<(), CoreError> {
        let address = store.share_address_of(number)?;
        store.share_forget_request(number)?;
        self.forget(address)
    }

    /// Sends and gets everything for one project, by its number.
    pub fn sync(&self, store: &ProjectStore, storage: &StorageKey, number: &str) -> Result<Report, CoreError> {
        let way = self.way(store, number, storage).inspect_err(|error| {
            // A round keeps what stopped it; this one never began.
            let _ = store.share_trouble(number, &error.to_string());
        })?;
        Engine { store, storage, route: way.route(), number: number.into() }.round()
    }
}

impl ProjectStore {
    /// Where a shared project is stored, with the way in front.
    fn share_address_of(&self, number: &str) -> Result<Option<String>, CoreError> {
        let conn = self.connection();
        let mut saved = conn.prepare_cached("SELECT address FROM share_route WHERE number = ?1")?;
        Ok(saved.query_row([number], |row| row.get(0)).optional()?)
    }

    /// The address for people, and whether it's a relay.
    pub(super) fn share_stored_at(&self, number: &str) -> Result<Option<(String, bool)>, CoreError> {
        Ok(self.share_address_of(number)?.map(|address| shown_address(&address)))
    }

    /// Every shared project here by its number, those that haven't arrived yet included.
    pub fn shared_numbers(&self) -> Result<Vec<String>, CoreError> {
        let conn = self.connection();
        let mut numbers = conn.prepare("SELECT number FROM share_route ORDER BY number")?;
        Ok(numbers.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }
}

/// Without the way in front, and whether that is a relay.
pub(super) fn shown_address(address: &str) -> (String, bool) {
    match address.strip_prefix(RELAY) {
        Some(address) => (relay::without_number(address).0.into(), true),
        None => (address.split_once(':').map_or(address, |(_, address)| address).into(), false),
    }
}

/// `address` with the way in front.
fn remember(store: &ProjectStore, number: &str, address: &str) -> Result<(), CoreError> {
    let sql = "INSERT OR REPLACE INTO share_route (number, address) VALUES (?1, ?2)";
    store.connection().execute(sql, [number, address])?;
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
