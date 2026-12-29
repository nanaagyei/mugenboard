//! Sharing as an app shows it: one object for the screens of the three apps, and the words they share.
//! Calls that reach the network take their time and open a store of their own; an app makes them off
//! its main thread.

use std::sync::{Arc, Mutex};

use super::hub::{NOT_REVIEWED, Place, ShareHub, shown_address};
use super::invite;
use super::sync::{Status, is_offline};
use super::watch::{Requests, ShareWatcher};
use super::{Asking, Sharing};
use crate::db;
use crate::error::CoreError;
use crate::store::ProjectStore;

const DAY: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SharingState {
    UpToDate,
    /// Changes wait to be sent, or it wasn't checked yet.
    Waiting,
    Offline,
    /// Something only a person can put right; the line says what.
    Attention,
    /// Asked to join, or let in and the project is on its way.
    Joining,
}

/// A project that is shared from this computer, or that it asked to join.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharedProject {
    pub number: String,
    /// Nothing until it has arrived.
    pub project_id: Option<String>,
    /// What the invitation said, while the project isn't here. Can be empty.
    pub name: String,
    pub from: String,
    /// To tell whoever invited, while they haven't let this computer in.
    pub code: String,
    pub state: SharingState,
    /// How it is doing, in one line, with what to do when there is something.
    pub line: String,
    /// Changes made here that the others don't have.
    pub waiting: u32,
    /// Everyone who is in with a computer of their own, by member id.
    pub people: Vec<String>,
    /// This computer is no longer in: it left, or was removed.
    pub is_out: bool,
    /// The person here can invite and remove others.
    pub is_owner: bool,
    /// How many ask to join.
    pub asking: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingPerson {
    /// Their member id in the project.
    pub id: String,
    pub is_me: bool,
    pub is_owner: bool,
    pub computers: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingInvitation {
    pub id: String,
    /// Whose computer it is for, by member id; nothing for someone new.
    pub person: Option<String>,
    /// "Ends in 6 days."
    pub ends: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingPeople {
    pub people: Vec<SharingPerson>,
    pub invitations: Vec<SharingInvitation>,
}

/// Someone who asks to join.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingRequest {
    /// Can be empty when this computer can't read it.
    pub name: String,
    /// The same on their screen, unless someone is in between.
    pub code: String,
    /// Another computer of this member.
    pub person: Option<String>,
    /// Two computers ask with one invitation: someone else has the link.
    pub contested: bool,
    pub expired: bool,
}

/// What an invitation says it is, before anything is asked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingLink {
    /// Both can be empty.
    pub project: String,
    pub from: String,
    /// The repository or relay.
    pub address: String,
}

/// Where a shared project is stored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingPlace {
    pub address: String,
    /// A relay asks nobody for access of their own; a repository does.
    pub is_relay: bool,
}

/// Something two people changed at the same time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingClash {
    /// As in History.
    pub field: String,
    pub who: String,
    pub mine: String,
    pub theirs: String,
    /// Mine is on the board. Otherwise theirs is.
    pub mine_counts: bool,
}

/// Has to show wherever people share.
#[uniffi::export]
pub fn sharing_warning() -> String {
    NOT_REVIEWED.into()
}

/// What an invitation link is for. Nothing is asked of the network, and nobody joins.
#[uniffi::export]
pub fn read_sharing_link(link: &str) -> Result<SharingLink, CoreError> {
    let link = invite::Link::read(link)?;
    let (address, _) = shown_address(&link.address);
    Ok(SharingLink { address, project: link.project, from: link.from })
}

#[derive(uniffi::Object)]
pub struct SharingHub {
    hub: ShareHub,
    /// Only for what is quick.
    store: Arc<ProjectStore>,
    path: String,
    requests: Arc<Requests>,
    watcher: Mutex<Option<ShareWatcher>>,
}

impl SharingHub {
    fn with(hub: ShareHub, store: Arc<ProjectStore>, path: String) -> Arc<Self> {
        Arc::new(Self { hub, store, path, requests: Arc::default(), watcher: Mutex::default() })
    }

    /// Keeps everything in this folder, keys included, and asks nothing of GitHub.
    #[cfg(test)]
    pub(crate) fn in_folder(folder: &std::path::Path, store: Arc<ProjectStore>, path: String) -> Arc<Self> {
        let http = crate::github::http::Http::new("http://127.0.0.1:9", "http://127.0.0.1:9", false);
        Self::with(ShareHub::at(folder, http), store, path)
    }

    fn own_store(&self) -> Result<Arc<ProjectStore>, CoreError> {
        let store = ProjectStore::open(self.path.clone())?;
        store.set_actor("");
        Ok(store)
    }

    /// Who asks to join, less those only someone else can let in: an owner answers everyone, others
    /// just their own other computers.
    fn to_answer(&self, shared: Option<&Sharing>, project_id: &str) -> Vec<SharingRequest> {
        let Some(shared) = shared else { return Vec::new() };
        let asking = self.requests.of(project_id).into_iter();
        asking.filter(|one| is_for(shared, one.person.as_ref())).map(shown).collect()
    }

    fn name_of(&self, project_id: &str) -> Result<String, CoreError> {
        Ok(db::project(&self.store.connection(), project_id)?.name)
    }
}

#[uniffi::export]
impl SharingHub {
    #[uniffi::constructor]
    pub fn new(store: Arc<ProjectStore>, store_path: String) -> Arc<Self> {
        Self::with(ShareHub::for_store(&store_path), store, store_path)
    }

    /// Syncs shared projects by itself from now on, until this object is gone.
    pub fn start_syncing(&self) {
        let mut watcher = self.watcher.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if watcher.is_none() {
            *watcher = Some(ShareWatcher::start(self.store.clone(), self.path.clone(), self.requests.clone()));
        }
    }

    // Quick: these only read the store, or write a row of it.

    /// Moves when someone asks to join or no longer does, which the store doesn't know.
    pub fn generation(&self) -> u64 {
        self.requests.generation()
    }

    /// Every project that is shared or being joined.
    pub fn projects(&self) -> Result<Vec<SharedProject>, CoreError> {
        let now = db::now_millis();
        let mut all = Vec::new();
        for number in self.store.shared_numbers()? {
            let Some((project_id, status)) = self.store.share_status_of(&number)? else { continue };
            let shared = project_id.as_deref().map(|id| self.store.sharing(id)).transpose()?.flatten();
            let asked = if project_id.is_none() { self.store.share_waiting(&number)? } else { Default::default() };
            all.push(SharedProject {
                state: state(&status, project_id.is_some(), shared.as_ref()),
                line: status.line(now),
                waiting: status.waiting,
                people: shared.iter().flat_map(|shared| &shared.people).map(|person| person.id.clone()).collect(),
                is_out: shared.as_ref().is_some_and(|shared| shared.me.is_none()),
                is_owner: shared.as_ref().is_some_and(is_owner),
                asking: project_id.as_deref().map_or(0, |id| self.to_answer(shared.as_ref(), id).len() as u32),
                name: asked.project,
                from: asked.inviter,
                code: asked.code,
                number,
                project_id,
            });
        }
        Ok(all)
    }

    /// Who is in, and which open invitations the person here can take back. Nothing when the project
    /// isn't shared.
    pub fn people(&self, project_id: String) -> Result<Option<SharingPeople>, CoreError> {
        let now = db::now_millis();
        Ok(self.store.sharing(&project_id)?.map(|shared| SharingPeople {
            people: shared
                .people
                .iter()
                .map(|person| SharingPerson {
                    id: person.id.clone(),
                    is_me: shared.me.as_ref() == Some(&person.id),
                    is_owner: person.owner,
                    computers: person.computers.len() as u32,
                })
                .collect(),
            invitations: shared
                .invitations
                .iter()
                .filter(|open| is_for(&shared, open.person.as_ref()))
                .map(|open| SharingInvitation {
                    id: open.id.clone(),
                    person: open.person.clone(),
                    ends: ends(open.ends - now),
                })
                .collect(),
        }))
    }

    /// Who asks to join and can be let in by the person here, as last seen.
    pub fn requests(&self, project_id: String) -> Result<Vec<SharingRequest>, CoreError> {
        Ok(self.to_answer(self.store.sharing(&project_id)?.as_ref(), &project_id))
    }

    /// Said before a project is shared: what everyone who is invited gets to see.
    pub fn what_is_shared(&self, project_id: String) -> Result<String, CoreError> {
        let tasks: i64 = self.store.connection().query_row(
            "SELECT COUNT(*) FROM task WHERE project_id = ?1",
            [&project_id],
            |row| row.get(0),
        )?;
        let what = match tasks {
            0 => "its tasks, their notes, and their history from now on".into(),
            1 => "1 task, its notes, and its history from now on".into(),
            many => format!("{many} tasks, their notes, and their history from now on"),
        };
        Ok(format!(
            "Everyone you invite sees this whole project: {what}. They see none of your other projects. Attached files \
             go along, up to 10 MB each, and stay where the project is stored even after someone removes \
             them."
        ))
    }

    /// Where a project is stored. Nothing when it isn't shared.
    pub fn place(&self, project_id: String) -> Result<Option<SharingPlace>, CoreError> {
        let Some(shared) = self.store.sharing(&project_id)? else { return Ok(None) };
        let place = self.store.share_stored_at(&shared.number)?;
        Ok(place.map(|(address, is_relay)| SharingPlace { address, is_relay }))
    }

    pub fn clashes(&self, task_id: String) -> Result<Vec<SharingClash>, CoreError> {
        let open = self.store.share_clashes(&task_id)?.into_iter();
        Ok(open
            .map(|one| SharingClash {
                field: one.field,
                who: one.who,
                mine: one.mine,
                theirs: one.theirs,
                mine_counts: one.mine_counts,
            })
            .collect())
    }

    /// The person looked at both. `swap` puts the one that isn't on the board there, as a new edit.
    pub fn settle_clash(&self, task_id: String, field: String, swap: bool) -> Result<(), CoreError> {
        self.store.share_settle(&task_id, &field, swap)
    }

    // Off the main thread from here: these run Git or ask a relay, and read the password store.

    /// Whether a project can be shared through this repository: it's there, private, empty, and this
    /// computer may write to it.
    pub fn check(&self, address: String) -> Result<(), CoreError> {
        self.hub.check(&*self.own_store()?, Place::Git(&address))
    }

    /// The same for a relay: it's there, the password is right, and there is room.
    pub fn check_relay(&self, address: String, password: String) -> Result<(), CoreError> {
        self.hub.check(&*self.own_store()?, Place::Relay(&address, &password))
    }

    pub fn share(&self, project_id: String, address: String) -> Result<(), CoreError> {
        self.hub.start(&*self.own_store()?, &project_id, Place::Git(&address)).map(|_| ())
    }

    /// Through a relay. The password is only for making the project there, and isn't kept.
    pub fn share_relay(&self, project_id: String, address: String, password: String) -> Result<(), CoreError> {
        self.hub.start(&*self.own_store()?, &project_id, Place::Relay(&address, &password)).map(|_| ())
    }

    /// A link for one person, or for another computer of the person here.
    pub fn invite(&self, project_id: String, for_me: bool) -> Result<String, CoreError> {
        let store = self.own_store()?;
        let me = store.sharing(&project_id)?.and_then(|shared| shared.me);
        self.hub.invite(&store, &project_id, me.filter(|_| for_me))
    }

    pub fn cancel_invitation(&self, project_id: String, invitation: String) -> Result<(), CoreError> {
        self.hub.cancel(&*self.own_store()?, &project_id, &invitation)?;
        self.look(project_id).map(|_| ())
    }

    /// Asks to join. Returns the code to tell whoever invited.
    pub fn join(&self, link: String) -> Result<String, CoreError> {
        self.hub.join(&*self.own_store()?, &link).map(|asked| asked.code)
    }

    /// Syncs, and looks who asks to join.
    pub fn look(&self, project_id: String) -> Result<Vec<SharingRequest>, CoreError> {
        let asking = self.hub.asking(&*self.own_store()?, &project_id)?;
        self.requests.set(&project_id, asking);
        self.requests(project_id)
    }

    /// Lets in who shows this code. `member` says who they are, when they were on the board by name.
    pub fn let_in(&self, project_id: String, code: String, member: Option<String>) -> Result<(), CoreError> {
        self.hub.let_in(&*self.own_store()?, &project_id, &code, member)?;
        let left = self.requests.of(&project_id).into_iter().filter(|one| one.code != code).collect();
        self.requests.set(&project_id, left);
        Ok(())
    }

    pub fn remove(&self, project_id: String, person: String) -> Result<(), CoreError> {
        self.hub.remove(&*self.own_store()?, &project_id, &person)
    }

    pub fn set_owner(&self, project_id: String, person: String, owner: bool) -> Result<(), CoreError> {
        self.hub.set_owner(&*self.own_store()?, &project_id, &person, owner)
    }

    /// Syncs one project now. What is in the way is in its line afterwards.
    pub fn sync(&self, number: String) -> Result<(), CoreError> {
        let store = self.own_store()?;
        self.hub.sync(&store, &self.hub.storage()?, &number).map(|_| ())
    }

    /// Leaves: the others hear of it. The project stays as this person's own, or goes with it.
    pub fn leave(&self, project_id: String, delete: bool) -> Result<(), CoreError> {
        let store = self.own_store()?;
        self.hub.leave(&store, &project_id)?;
        self.requests.set(&project_id, Vec::new());
        if delete { store.delete_project(project_id) } else { Ok(()) }
    }

    /// The same without telling the others, for when that can't be done.
    pub fn stop_here(&self, project_id: String, delete: bool) -> Result<(), CoreError> {
        let store = self.own_store()?;
        self.hub.stop_here(&store, &project_id)?;
        self.requests.set(&project_id, Vec::new());
        if delete { store.delete_project(project_id) } else { Ok(()) }
    }

    /// Takes back a request to join.
    pub fn forget_request(&self, number: String) -> Result<(), CoreError> {
        self.hub.forget_request(&*self.own_store()?, &number)
    }

    /// The project's name, for a title while it's being left.
    pub fn project_name(&self, project_id: String) -> Result<String, CoreError> {
        self.name_of(&project_id)
    }
}

fn is_owner(shared: &Sharing) -> bool {
    shared.people.iter().any(|person| person.owner && shared.me.as_ref() == Some(&person.id))
}

/// Whether an invitation is this person's to answer or take back: an owner's always, and one for a
/// computer of their own.
fn is_for(shared: &Sharing, person: Option<&String>) -> bool {
    is_owner(shared) || (person.is_some() && person == shared.me.as_ref())
}

fn state(status: &Status, arrived: bool, shared: Option<&Sharing>) -> SharingState {
    let trouble = status.trouble.as_str();
    let is_stuck = shared.is_some_and(|shared| shared.me.is_none() || !shared.problem.is_empty());
    if is_stuck {
        SharingState::Attention
    } else if is_offline(trouble) {
        SharingState::Offline
    } else if trouble.is_empty() && arrived {
        if status.up_to_date() { SharingState::UpToDate } else { SharingState::Waiting }
    } else if trouble.is_empty() || super::sync::PASSING.contains(&trouble) {
        if arrived { SharingState::Waiting } else { SharingState::Joining }
    } else {
        SharingState::Attention
    }
}

fn ends(left: i64) -> String {
    match left {
        ..=0 => "Has ended.".into(),
        left if left < DAY => "Ends today.".into(),
        left if left < 2 * DAY => "Ends tomorrow.".into(),
        left => format!("Ends in {} days.", left / DAY),
    }
}

fn shown(asking: Asking) -> SharingRequest {
    SharingRequest {
        name: asking.name,
        code: asking.code,
        person: asking.person,
        contested: asking.contested,
        expired: asking.expired,
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
