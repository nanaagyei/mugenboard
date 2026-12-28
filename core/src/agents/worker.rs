//! Works through the queue on this computer: the real side of `queue.rs`, and the thread that takes
//! its steps. One process at a time does this for a store, held by a lock the system lets go of when
//! the process ends, however it ends.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::queue::{self, AgentQueueState, Base, Desk};
use super::runs::{self, AgentRun, AgentRunState, Alive};
use super::{AgentHub, AgentStart, checks, computer, review};
use crate::agent::task_key_by_id;
use crate::db;
use crate::error::CoreError;
use crate::model::TaskItem;
use crate::store::ProjectStore;
use crate::worktree;

/// The name the one that works on the queue holds its lock under.
pub(super) const LOCK: &str = "queue";
const TICK: Duration = Duration::from_secs(1);
/// What asks Git or the system is looked at again after this long.
const NOW_AND_THEN: Duration = Duration::from_secs(30);

/// How the checks of a run went that this process started: nothing yet, or why they couldn't run.
type Checking = Arc<Mutex<HashMap<String, Option<String>>>>;
/// When it was looked at, and what was found.
type Seen<T> = RefCell<HashMap<String, (Instant, T)>>;

pub(super) struct Here {
    hub: Arc<AgentHub>,
    checking: Checking,
    trouble: Seen<Option<String>>,
    bases: Seen<Base>,
}

impl Here {
    pub fn new(store: Arc<ProjectStore>) -> Here {
        Here {
            hub: AgentHub::new(store),
            checking: Checking::default(),
            trouble: Seen::default(),
            bases: Seen::default(),
        }
    }

    fn store(&self) -> &ProjectStore {
        &self.hub.store
    }

    fn find_base(&self, task: &TaskItem, built_on: &[TaskItem]) -> Result<Base, CoreError> {
        let Some(repository) = self.store().project_repository(task.project_id.clone())? else {
            return Ok(Base::Default); // The start says what is missing.
        };
        let mut open: Vec<String> = Vec::new();
        // Another project has another repository, so there is no branch to share.
        for other in built_on.iter().filter(|other| other.project_id == task.project_id) {
            let Some(work) = worktree::work(self.store(), &other.id)? else { continue };
            if work.branch.is_empty() || self.was_merged(other)? {
                continue;
            }
            // Before the look at its commits: accepted without one, it seems to have nothing in it.
            if self.has_uncommitted(&work.folder)? {
                let key = task_key_by_id(self.store(), &other.id)?;
                return Ok(Base::Wait(format!("{key} has changes that aren't committed yet.")));
            }
            if worktree::is_merged(&repository, &work.branch)? {
                continue;
            }
            open.push(work.branch);
        }
        // Of a stack, the top one has the others in it.
        let mut tops: Vec<&String> = Vec::new();
        for (at, branch) in open.iter().enumerate() {
            let mut is_below = false;
            for (other_at, other) in open.iter().enumerate().filter(|(other_at, _)| *other_at != at) {
                let refs = [other, branch].map(|name| format!("refs/heads/{name}"));
                if worktree::contains(&repository, &refs[0], &refs[1])? {
                    // Two at the same commit: the first one counts.
                    is_below |= other_at < at || !worktree::contains(&repository, &refs[1], &refs[0])?;
                }
            }
            if !is_below {
                tops.push(branch);
            }
        }
        Ok(match tops[..] {
            [] => Base::Default,
            [one] => Base::Branch(one.clone()),
            _ => {
                let names = tops.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ");
                Base::Wait(format!("It builds on several branches. Merge them first: {names}."))
            }
        })
    }

    /// Its pull request was merged, in whatever way: squashed, the branch itself never shows it.
    fn was_merged(&self, task: &TaskItem) -> Result<bool, CoreError> {
        let connection = self.store().connection();
        let mut statement =
            connection.prepare_cached("SELECT 1 FROM task_pull WHERE task_id = ?1 AND state = 'merged'")?;
        Ok(statement.exists([&task.id])?)
    }

    fn has_uncommitted(&self, folder: &str) -> Result<bool, CoreError> {
        Ok(!folder.is_empty() && Path::new(folder).is_dir() && review::uncommitted(folder)? > 0)
    }

    /// Says on each item when its branch went out of step. It asks Git a few things for each.
    fn warn(&self) -> Result<(), CoreError> {
        let newest: HashMap<String, AgentRun> =
            self.hub.runs(None)?.into_iter().rev().map(|run| (run.task_id.clone(), run)).collect();
        let mut open = Vec::new();
        for item in queue::items(self.store())? {
            let run = newest.get(&item.task_id).filter(|run| Path::new(&run.folder).is_dir());
            if matches!(item.state, AgentQueueState::Waiting | AgentQueueState::Starting) {
                continue;
            }
            let Some(run) = run else { continue };
            // One folder Git can't read doesn't keep the others from being looked at.
            let Ok(files) = runs::files(&runs::get(self.store(), &run.id)?) else { continue };
            let on = worktree::built_on(self.store(), &item.task_id)?;
            open.push(Open {
                key: task_key_by_id(self.store(), &item.task_id)?,
                missing: match &on {
                    Some(on) if !worktree::is_merged(&run.folder, on)? => worktree::missing_from(&run.folder, on)?,
                    _ => 0,
                },
                on: on.unwrap_or_default(),
                branch: run.branch.clone(),
                files: files.into_iter().map(|file| file.path).collect(),
                item,
            });
        }
        for one in &open {
            queue::warn(self.store(), &one.item, &one.warning(&open))?;
        }
        Ok(())
    }
}

/// An item of the queue with work in its folder.
struct Open {
    item: queue::AgentQueueItem,
    key: String,
    branch: String,
    /// The branch it builds on, and how many of its commits this one doesn't have.
    on: String,
    missing: usize,
    files: Vec<String>,
}

impl Open {
    fn warning(&self, all: &[Open]) -> String {
        let mut said = Vec::new();
        if self.missing > 0 {
            let commits = if self.missing == 1 { "a newer commit" } else { "newer commits" };
            said.push(format!("{} has {commits}. Merge it into this branch.", self.on));
        }
        // A branch and the one it builds on may well change the same file.
        let others = all.iter().filter(|other| {
            other.key != self.key && other.on != self.branch && (self.on.is_empty() || self.on != other.branch)
        });
        for other in others {
            let mut same = self.files.iter().filter(|file| other.files.contains(file));
            if let Some(first) = same.next() {
                let more = match same.count() {
                    0 => String::new(),
                    1 => " and one more file".into(),
                    more => format!(" and {more} more files"),
                };
                said.push(format!("{} changes {first}{more} too.", other.key));
            }
        }
        said.join(" ")
    }
}

/// The answer from before, or a new one when that is old.
fn now_and_then<T: Clone>(
    seen: &Seen<T>,
    key: &str,
    look: impl FnOnce() -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    if let Some((at, found)) = seen.borrow().get(key)
        && at.elapsed() < NOW_AND_THEN
    {
        return Ok(found.clone());
    }
    let found = look()?;
    seen.borrow_mut().insert(key.into(), (Instant::now(), found.clone()));
    Ok(found)
}

impl Desk for Here {
    fn now(&self) -> i64 {
        db::now_millis()
    }

    fn runs(&self) -> Result<Vec<AgentRun>, CoreError> {
        self.hub.runs(None)
    }

    fn trouble(&self) -> Option<String> {
        let look = || {
            let store = self.store().connection().path().map(str::to_string);
            let mut folders: Vec<String> =
                store.iter().filter_map(|path| Some(Path::new(path).parent()?.to_str()?.to_string())).collect();
            for project in self.store().projects(false)? {
                folders.extend(self.store().project_repository(project.id)?);
            }
            Ok(computer::trouble(&folders))
        };
        now_and_then(&self.trouble, "", look).unwrap_or_default()
    }

    fn base(&self, task: &TaskItem, built_on: &[TaskItem]) -> Result<Base, CoreError> {
        if built_on.is_empty() {
            return Ok(Base::Default);
        }
        // Only a wait is kept: a start goes by what is so now.
        let found = now_and_then(&self.bases, &task.id, || self.find_base(task, built_on))?;
        if !matches!(found, Base::Wait(_)) {
            self.bases.borrow_mut().remove(&task.id);
        }
        Ok(found)
    }

    fn start(&self, task: &TaskItem, agent: &str, base: &Base) -> Result<(), CoreError> {
        let on = if let Base::Branch(on) = base { Some(on.as_str()) } else { None };
        let project = db::project(&self.store().connection(), &task.project_id)?;
        let branch = worktree::branch_for(self.store(), &project, task)?;
        let brief = self.hub.brief_on(task.id.clone(), agent.into(), branch.clone(), on)?;
        let start = AgentStart { task_id: task.id.clone(), agent: agent.into(), branch, offline: false, brief };
        self.hub.start_on(&start, on)
    }

    fn send_back(&self, run_id: &str) -> Result<(), CoreError> {
        self.hub.send_back(run_id)
    }

    fn check(&self, run_id: &str) -> Result<(), CoreError> {
        let mut checking = self.checking.lock().unwrap_or_else(PoisonError::into_inner);
        match checking.get(run_id) {
            Some(None) => return Ok(()),
            Some(Some(problem)) => {
                let problem = CoreError::invalid(format!("The checks couldn't run: {problem}"));
                checking.remove(run_id);
                return Err(problem);
            }
            None => checking.insert(run_id.into(), None),
        };
        drop(checking);
        let (hub, all, id) = (self.hub.clone(), self.checking.clone(), run_id.to_string());
        std::thread::spawn(move || {
            let result = hub.run_checks(id.clone(), false);
            let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
            match result {
                Ok(()) => all.remove(&id),
                Err(error) => all.insert(id, Some(error.to_string())),
            };
        });
        Ok(())
    }

    fn close(&self, run_id: &str) -> Result<(), CoreError> {
        runs::ask_to_stop(self.store(), run_id).map(|_| ())
    }

    fn stop(&self, run: &AgentRun) -> Result<(), CoreError> {
        if run.state != AgentRunState::Review {
            return self.hub.stop(run.id.clone());
        }
        runs::ask_to_stop(self.store(), &checks::lock_name(&run.id))?;
        self.close(&run.id)
    }
}

/// Works on the queue until it's dropped, or its process ends.
pub(super) struct Worker {
    quit: Arc<(Mutex<bool>, Condvar)>,
}

impl Worker {
    /// Nothing when another process does already.
    pub fn begin(path: String) -> Result<Option<Worker>, CoreError> {
        let store = ProjectStore::open(path)?;
        let Some(alive) = Alive::try_hold(&store, LOCK)? else { return Ok(None) };
        let desk = Here::new(store.clone());
        queue::take_over(&store, &desk)?;
        let quit = Arc::new((Mutex::new(false), Condvar::new()));
        let told = quit.clone();
        std::thread::spawn(move || {
            // Held as long as this thread takes steps, a last long one included.
            let _alive = alive;
            let mut warned: Option<Instant> = None;
            loop {
                // What fails for the whole queue, such as a store that is busy, is tried again.
                let _ = queue::step(&store, &desk);
                if warned.is_none_or(|at| at.elapsed() > NOW_AND_THEN) {
                    let _ = desk.warn();
                    warned = Some(Instant::now());
                }
                let (is_over, wake) = &*told;
                let is_over = is_over.lock().unwrap_or_else(PoisonError::into_inner);
                let (is_over, _) =
                    wake.wait_timeout_while(is_over, TICK, |is_over| !*is_over).unwrap_or_else(PoisonError::into_inner);
                if *is_over {
                    return;
                }
            }
        });
        Ok(Some(Worker { quit }))
    }
}

impl Drop for Worker {
    /// Doesn't wait: a step may be getting commits from far away.
    fn drop(&mut self) {
        let (is_over, wake) = &*self.quit;
        *is_over.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::git::{succeed, test_repository};

    struct Site {
        root: PathBuf,
        repository: String,
        store: Arc<ProjectStore>,
        lane: String,
        here: Here,
    }

    impl Drop for Site {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn git(folder: &str, args: &[&str]) -> String {
        let mut all =
            vec!["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];
        all.extend(args);
        succeed(folder, &all).unwrap()
    }

    fn commit(folder: &str, name: &str) {
        std::fs::write(Path::new(folder).join(name), name).unwrap();
        git(folder, &["add", "."]);
        git(folder, &["commit", "--quiet", "-m", name]);
    }

    impl Site {
        fn new() -> Site {
            let root = std::env::temp_dir().join(format!("openboard-worker-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            let site = root.join("site");
            std::fs::rename(test_repository().0, &site).unwrap();
            let site = site.to_string_lossy().into_owned();
            git(&site, &["branch", "-M", "main"]);
            let store = ProjectStore::open(root.join("b.sqlite").to_string_lossy().into()).unwrap();
            let project = store.create_project("Website".into()).unwrap().id;
            store.set_project_repository(project.clone(), Some(site.clone())).unwrap();
            let lane = store.lanes(project).unwrap()[1].id.clone();
            Site { here: Here::new(store.clone()), root, repository: site, store, lane }
        }

        fn task(&self, title: &str) -> TaskItem {
            self.store.create_task(self.lane.clone(), title.into(), false).unwrap()
        }

        /// A finished run on the task: its folder, and the row as an agent would leave it.
        fn run(&self, task: &TaskItem, on: Option<&str>) -> worktree::Started {
            let project = db::project(&self.store.connection(), &task.project_id).unwrap();
            let work = worktree::start_on(&self.store, &project, task, None, on, true).unwrap();
            let run = runs::Kept {
                id: format!("run-{}", task.number),
                task_id: task.id.clone(),
                agent: "claude".into(),
                base: worktree::base_of(&self.store, &task.id, &work.folder).unwrap(),
                branch: work.branch.clone(),
                folder: work.folder.clone(),
                ..runs::Kept::default()
            };
            runs::add(&self.store, &run).unwrap();
            work
        }

        fn base(&self, task: &TaskItem, on: &[&TaskItem]) -> Base {
            let on: Vec<_> = on.iter().map(|task| (*task).clone()).collect();
            self.here.find_base(task, &on).unwrap()
        }
    }

    #[test]
    fn a_new_branch_starts_on_the_one_it_builds_on() {
        let site = Site::new();
        let [floor, wall, roof, garden] = ["Floor", "Wall", "Roof", "Garden"].map(|title| site.task(title));
        assert_eq!(site.base(&roof, &[&wall]), Base::Default, "never worked on here");
        let floor_work = site.run(&floor, None);
        std::fs::write(Path::new(&floor_work.folder).join("boards"), "x").unwrap();
        assert_eq!(site.base(&wall, &[&floor]), Base::Wait("WEB-1 has changes that aren't committed yet.".into()));
        commit(&floor_work.folder, "boards");
        assert_eq!(site.base(&wall, &[&floor]), Base::Branch(floor_work.branch.clone()));
        let wall_work = site.run(&wall, Some(&floor_work.branch));
        commit(&wall_work.folder, "bricks");
        // Both stand in its way, and the wall's branch has the floor in it.
        assert_eq!(site.base(&roof, &[&floor, &wall]), Base::Branch(wall_work.branch.clone()));
        let garden_work = site.run(&garden, None);
        commit(&garden_work.folder, "tree");
        let Base::Wait(why) = site.base(&roof, &[&wall, &garden]) else { panic!("two that don't meet") };
        assert!(why.contains(&wall_work.branch) && why.contains(&garden_work.branch), "{why}");
        git(&site.repository, &["merge", "--quiet", "--no-edit", &garden_work.branch]);
        assert_eq!(site.base(&roof, &[&wall, &garden]), Base::Branch(wall_work.branch));
    }

    #[test]
    fn it_says_when_branches_get_in_each_others_way() {
        let site = Site::new();
        let [wall, roof, door] = ["Wall", "Roof", "Door"].map(|title| site.task(title));
        let wall_work = site.run(&wall, None);
        commit(&wall_work.folder, "plan.txt");
        let roof_work = site.run(&roof, Some(&wall_work.branch));
        let door_work = site.run(&door, None);
        let all = [&wall, &roof, &door].map(|task| (task.id.clone(), "claude".to_string()));
        queue::add(&site.store, &all).unwrap();
        site.store.connection().execute("UPDATE agent_queue SET state = 'review'", []).unwrap();
        let warnings = || {
            site.here.warn().unwrap();
            queue::items(&site.store).unwrap().into_iter().map(|item| item.warning).collect::<Vec<_>>()
        };
        assert_eq!(warnings(), ["", "", ""]);
        std::fs::write(Path::new(&roof_work.folder).join("plan.txt"), "steeper").unwrap();
        assert_eq!(warnings(), ["", "", ""], "a stack may change the same file");
        std::fs::write(Path::new(&door_work.folder).join("plan.txt"), "wider").unwrap();
        commit(&wall_work.folder, "window.txt");
        let found = warnings();
        assert_eq!(found[0], "WEB-3 changes plan.txt too.");
        assert_eq!(
            found[1],
            format!("{} has a newer commit. Merge it into this branch. WEB-3 changes plan.txt too.", wall_work.branch)
        );
        assert_eq!(found[2], "WEB-1 changes plan.txt too. WEB-2 changes plan.txt too.");
    }

    #[test]
    fn one_process_at_a_time_works_on_it_and_a_new_one_starts_nothing() {
        let site = Site::new();
        let task = site.task("Wall");
        queue::add(&site.store, &[(task.id.clone(), "claude".into())]).unwrap();
        let hub = AgentHub::new(site.store.clone());
        hub.queue_go().unwrap();
        assert!(!hub.queue().unwrap().is_served);
        assert!(hub.serve_queue().unwrap() && hub.serve_queue().unwrap(), "asked twice, it's the same one");
        let queue = hub.queue().unwrap();
        assert!(queue.is_served && !queue.is_going, "{queue:?}");
        assert!(queue.paused.contains("Mugen was closed"));
        let other = AgentHub::new(site.store.clone());
        assert!(!other.serve_queue().unwrap());
        drop(hub);
        let until = Instant::now() + Duration::from_secs(5);
        while !other.serve_queue().unwrap() {
            assert!(Instant::now() < until, "it never lets go");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(other.runs(None).unwrap().is_empty());
    }

    #[test]
    fn a_module_gives_its_open_items_to_do_first() {
        let site = Site::new();
        let hub = AgentHub::new(site.store.clone());
        let [later, now, held, other] = ["Later", "Now", "Held", "Other"].map(|title| site.task(title));
        let project = now.project_id.clone();
        let module = site.store.create_module(project.clone(), "Launch".into(), String::new()).unwrap().id;
        for task in [&later, &now, &held] {
            site.store.update_task(TaskItem { module_id: Some(module.clone()), ..task.clone() }).unwrap();
        }
        let backlog = site.store.lanes(project).unwrap()[0].id.clone();
        site.store.move_task(later.id.clone(), backlog, 0).unwrap();
        site.store.claim_task(held.id, "codex".into(), None, false).unwrap();
        assert_eq!(hub.queue_candidates(module.clone()).unwrap(), [now.id.clone(), later.id.clone()]);
        // One that is lined up already doesn't come twice, or keep the others out.
        queue::add(&site.store, &[(now.id, "claude".into())]).unwrap();
        assert_eq!(hub.queue_candidates(module).unwrap(), [later.id]);
        assert!(hub.queue_candidates(other.id).is_err());
    }

    #[test]
    fn adding_says_what_is_missing_before_anything_starts() {
        let site = Site::new();
        let hub = AgentHub::new(site.store.clone());
        let task = site.task("Wall");
        let add = |agent: Option<&str>| hub.queue_add(vec![task.id.clone()], agent.map(str::to_string));
        assert!(add(None).unwrap_err().to_string().contains("Choose an agent"));
        assert!(add(Some("nobody")).is_err());
        add(Some("claude")).unwrap();
        hub.queue_remove(task.id.clone()).unwrap();
        // An agent finished it already, and nobody has looked.
        site.run(&task, None);
        site.store.connection().execute("UPDATE agent_run SET said = 'review'", []).unwrap();
        assert!(add(Some("claude")).unwrap_err().to_string().contains("waits for your review"));
        site.store.set_project_repository(task.project_id.clone(), None).unwrap();
        assert!(add(Some("claude")).unwrap_err().to_string().contains("folder"));
    }
}
