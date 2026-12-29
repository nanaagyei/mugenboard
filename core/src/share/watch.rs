//! Syncs shared projects by itself while an app is open: soon after an edit, else about once a
//! minute, and seldom when nothing happens. A relay tells at once when something is new. It also
//! notices who asks to join.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::hub::{Pace, ShareHub};
use super::{Asking, StorageKey};
use crate::error::CoreError;
use crate::store::ProjectStore;

const LOOK: Duration = Duration::from_secs(1);
/// How often to see whether anything is shared by now, while nothing is.
const IDLE: Duration = Duration::from_secs(5);

/// Who asks to join, by project, as last seen. It isn't in the store: only who is asked needs it.
#[derive(Default)]
pub struct Requests {
    by_project: Mutex<BTreeMap<String, Vec<Asking>>>,
    generation: AtomicU64,
}

impl Requests {
    fn all(&self) -> MutexGuard<'_, BTreeMap<String, Vec<Asking>>> {
        self.by_project.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn of(&self, project_id: &str) -> Vec<Asking> {
        self.all().get(project_id).cloned().unwrap_or_default()
    }

    pub fn set(&self, project_id: &str, asking: Vec<Asking>) {
        let before = match asking.is_empty() {
            true => self.all().remove(project_id).unwrap_or_default(),
            false => self.all().insert(project_id.into(), asking.clone()).unwrap_or_default(),
        };
        if before != asking {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Moves when someone asks or no longer does.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

/// Waits for news from relays, a thread for each project on one, since each is an open connection.
#[derive(Default)]
pub(super) struct Listeners {
    threads: BTreeMap<String, Arc<AtomicBool>>,
    news: Arc<AtomicBool>,
}

impl Listeners {
    /// After a relay couldn't be reached.
    const AFTER_TROUBLE: Duration = Duration::from_secs(30);

    /// Listens for exactly these projects from now on. Those that travel by Git have no one to tell.
    pub(super) fn keep(&mut self, store: &ProjectStore, storage: &StorageKey, hub: &ShareHub, numbers: &[String]) {
        self.threads.retain(|number, open| {
            let stays = numbers.contains(number);
            if !stays {
                open.store(false, Ordering::Relaxed);
            }
            // One that ended by itself starts anew, with the keys as they are now.
            stays && open.load(Ordering::Relaxed)
        });
        for number in numbers {
            if self.threads.contains_key(number) {
                continue;
            }
            let Ok(Some(route)) = hub.listener(store, number, storage) else { continue };
            let (open, news, number) = (Arc::new(AtomicBool::new(true)), self.news.clone(), number.clone());
            self.threads.insert(number.clone(), open.clone());
            std::thread::spawn(move || {
                while open.load(Ordering::Relaxed) {
                    match route.news(&number) {
                        Ok(is_news) => {
                            if is_news && open.load(Ordering::Relaxed) {
                                news.store(true, Ordering::Relaxed);
                            }
                            std::thread::sleep(LOOK);
                        }
                        Err(_) => {
                            std::thread::sleep(Self::AFTER_TROUBLE);
                            open.store(false, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    }

    /// Whether something is new since the last time this was asked.
    pub(super) fn heard(&self) -> bool {
        self.news.swap(false, Ordering::Relaxed)
    }
}

/// The threads end with their next answer, which nobody waits for.
impl Drop for Listeners {
    fn drop(&mut self) {
        self.threads.values().for_each(|open| open.store(false, Ordering::Relaxed));
    }
}

pub struct ShareWatcher {
    _stop: Sender<()>,
}

impl ShareWatcher {
    /// `store` is only read, to see whether anything is shared: until then no other connection is
    /// opened and the password store isn't touched. It ends when this is dropped; a round that is on
    /// its way finishes by itself, so quitting doesn't wait for the network.
    pub fn start(store: Arc<ProjectStore>, path: String, requests: Arc<Requests>) -> Self {
        let (stop, stopped) = channel();
        std::thread::spawn(move || {
            if crate::connector::is_in_memory(&path) {
                return;
            }
            let hub = ShareHub::for_store(&path);
            let (mut own, mut storage, mut pace) = (None, None, Pace::new());
            let mut listeners = Listeners::default();
            let mut wait = Duration::ZERO;
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(wait) {
                // What fails here, such as a locked data file, may work the next time.
                let shares = look(&store, &path, &hub, &requests, (&mut own, &mut storage, &mut pace, &mut listeners));
                wait = if shares.unwrap_or(true) { LOOK } else { IDLE };
            }
        });
        Self { _stop: stop }
    }
}

/// One look, and a round when it's due. False while nothing is shared.
fn look(
    shown: &ProjectStore,
    path: &str,
    hub: &ShareHub,
    requests: &Requests,
    (own, storage, pace, listeners): (
        &mut Option<Arc<ProjectStore>>,
        &mut Option<StorageKey>,
        &mut Pace,
        &mut Listeners,
    ),
) -> Result<bool, CoreError> {
    let store = match own {
        Some(store) => store,
        None if shown.shared_numbers()?.is_empty() => return Ok(false),
        None => own.insert(ProjectStore::open(path.into())?),
    };
    let is_due = pace.is_due(store.latest_change()?, Instant::now());
    if !listeners.heard() && !is_due {
        return Ok(true);
    }
    let numbers = store.shared_numbers()?;
    if numbers.is_empty() {
        *listeners = Listeners::default();
        (*own, *storage, *pace) = (None, None, Pace::new());
        return Ok(false);
    }
    if storage.is_none() {
        match hub.storage() {
            Ok(key) => *storage = Some(key),
            Err(error) => {
                for number in &numbers {
                    store.share_trouble(number, &error.to_string())?;
                }
                pace.synced(store.latest_change()?, false, Instant::now());
                return Ok(true);
            }
        }
    }
    let Some(key) = storage else { return Ok(true) };
    listeners.keep(store, key, hub, &numbers);
    let news = round(store, key, hub, requests, &numbers)?;
    pace.synced(store.latest_change()?, news, Instant::now());
    Ok(true)
}

/// Syncs every project once. One that can't be reached doesn't hold up the others; why is kept with
/// it. True when something happened, or someone waits for an answer.
pub(super) fn round(
    store: &ProjectStore,
    storage: &StorageKey,
    hub: &ShareHub,
    requests: &Requests,
    numbers: &[String],
) -> Result<bool, CoreError> {
    let mut news = false;
    for number in numbers {
        let report = hub.sync(store, storage, number);
        news |= report.as_ref().is_ok_and(|report| report.received + report.sent > 0);
        let Some(project) = store.shared_project(number).unwrap_or_default() else {
            // Whoever waits to be let in wants to see it happen.
            news |= report.is_ok();
            continue;
        };
        let open = store.sharing(&project)?.is_some_and(|shared| !shared.invitations.is_empty());
        news |= open;
        if !open {
            requests.set(&project, Vec::new());
        } else if report.is_ok()
            && let Ok(asking) = hub.requests(store, storage, number)
        {
            requests.set(&project, asking);
        }
    }
    Ok(news)
}
