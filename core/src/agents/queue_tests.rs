//! The queue against a pretend desk: no agent, no terminal, and a clock that only the test moves.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;

use super::*;
use AgentQueueState::*;

/// What a pretend agent does each time it's started or sent back.
#[derive(Clone, Copy)]
enum Does {
    /// Finishes, and the checks say this.
    Finishes(AgentCheckSummary),
    /// Asks something and never gets an answer.
    Hangs,
    Dies,
}

const GOOD: Does = Does::Finishes(AgentCheckSummary::Passed);
const BAD: Does = Does::Finishes(AgentCheckSummary::Failed);

type Meanwhile = Box<dyn Fn(&Pretend)>;

struct Pretend {
    store: RefCell<Arc<ProjectStore>>,
    clock: Cell<i64>,
    /// Survives a crash of Mugen, as terminals do.
    runs: RefCell<Vec<(AgentRun, Does, i64)>>,
    plans: RefCell<HashMap<String, Vec<Does>>>,
    log: RefCell<Vec<String>>,
    trouble: RefCell<Option<String>>,
    /// Mugen dies at this call to the outside, before or after it took effect.
    dies_at: Cell<Option<(usize, bool)>>,
    calls: Cell<usize>,
    during_start: RefCell<Option<Meanwhile>>,
}

impl Pretend {
    fn title(&self, task_id: &str) -> String {
        self.store.borrow().task(task_id.into()).unwrap().unwrap().title
    }

    /// Runs `act`, and lets Mugen die around it when the test says so.
    fn outside(&self, act: impl FnOnce()) {
        let call = self.calls.replace(self.calls.get() + 1);
        let dies = self.dies_at.get().filter(|(at, _)| *at == call);
        if dies.is_some_and(|(_, after)| !after) {
            std::panic::resume_unwind(Box::new("crash"));
        }
        act();
        if dies.is_some() {
            std::panic::resume_unwind(Box::new("crash"));
        }
    }

    fn plan(&self, title: &str) -> Does {
        let mut plans = self.plans.borrow_mut();
        let plan = plans.entry(title.into()).or_default();
        if plan.is_empty() { GOOD } else { plan.remove(0) }
    }

    /// The agents work while the clock runs: 20 seconds each.
    fn pass(&self, millis: i64) {
        self.clock.set(self.clock.get() + millis);
        for (run, does, began) in self.runs.borrow_mut().iter_mut() {
            if !run.is_running || self.clock.get() - *began < 20_000 {
                continue;
            }
            match does {
                Does::Finishes(_) if run.state == AgentRunState::Working => {
                    (run.state, run.checks) = (AgentRunState::Review, AgentCheckSummary::Due);
                }
                Does::Dies => (run.state, run.is_running) = (AgentRunState::Lost, false),
                _ => {}
            }
        }
    }

    fn with_run(&self, id: &str, act: impl FnOnce(&mut (AgentRun, Does, i64))) {
        act(self.runs.borrow_mut().iter_mut().find(|(run, ..)| run.id == id).unwrap());
    }

    fn running(&self) -> usize {
        self.runs.borrow().iter().filter(|(run, ..)| run.is_running).count()
    }
}

impl Desk for Pretend {
    fn now(&self) -> i64 {
        self.clock.get()
    }

    fn runs(&self) -> Result<Vec<AgentRun>, CoreError> {
        Ok(self.runs.borrow().iter().map(|(run, ..)| run.clone()).collect())
    }

    fn trouble(&self) -> Option<String> {
        self.trouble.borrow().clone()
    }

    fn base(&self, _: &TaskItem, built_on: &[TaskItem]) -> Result<Base, CoreError> {
        Ok(match built_on {
            [] => Base::Default,
            [one] => Base::Branch(one.title.clone()),
            _ => Base::Wait("Several branches to build on.".into()),
        })
    }

    fn start(&self, task: &TaskItem, agent: &str, base: &Base) -> Result<(), CoreError> {
        if task.title == "broken" {
            return Err(CoreError::invalid("No terminal was found."));
        }
        // Getting the newest commits takes a while, and the person may do something meanwhile.
        let act = self.during_start.borrow_mut().take();
        if let Some(act) = act {
            act(self);
        }
        self.outside(|| {
            let from = if let Base::Branch(branch) = base { format!(" on {branch}") } else { String::new() };
            self.log.borrow_mut().push(format!("start {}{from}", task.title));
            let run = AgentRun {
                id: format!("run-{}", self.runs.borrow().len()),
                task_id: task.id.clone(),
                agent: agent.into(),
                state: AgentRunState::Working,
                branch: task.title.clone(),
                folder: String::new(),
                started_at: self.now(),
                ended_at: None,
                summary: String::new(),
                note: String::new(),
                is_running: true,
                needs_you: false,
                can_resume: true,
                checks: AgentCheckSummary::None,
                usage: String::new(),
            };
            let does = self.plan(&task.title);
            self.runs.borrow_mut().push((run, does, self.now()));
        });
        Ok(())
    }

    fn send_back(&self, run_id: &str) -> Result<(), CoreError> {
        self.outside(|| {
            let task = self.runs.borrow().iter().find(|(run, ..)| run.id == run_id).unwrap().0.task_id.clone();
            let title = self.title(&task);
            self.log.borrow_mut().push(format!("again {title}"));
            let does = self.plan(&title);
            self.with_run(run_id, |(run, plan, began)| {
                assert!(!run.is_running, "one session at a time");
                (run.state, run.is_running) = (AgentRunState::Working, true);
                (*plan, *began) = (does, self.clock.get());
            });
        });
        Ok(())
    }

    fn check(&self, run_id: &str) -> Result<(), CoreError> {
        self.outside(|| {
            self.with_run(run_id, |(run, does, _)| {
                assert!(!run.is_running, "checks run once the agent is gone");
                if let Does::Finishes(checks) = does {
                    run.checks = *checks;
                }
            });
        });
        Ok(())
    }

    fn close(&self, run_id: &str) -> Result<(), CoreError> {
        self.outside(|| self.with_run(run_id, |(run, ..)| run.is_running = false));
        Ok(())
    }

    fn stop(&self, run: &AgentRun) -> Result<(), CoreError> {
        self.outside(|| {
            self.with_run(&run.id, |(run, ..)| {
                run.is_running = false;
                if run.state != AgentRunState::Review {
                    run.state = AgentRunState::Stopped;
                }
            });
        });
        Ok(())
    }
}

struct Board {
    root: PathBuf,
    desk: Pretend,
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Board {
    fn new(titles: &[&str]) -> Board {
        let root = std::env::temp_dir().join(format!("openboard-queue-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = ProjectStore::open(root.join("b.sqlite").to_string_lossy().into()).unwrap();
        let project = store.create_project("Website".into()).unwrap().id;
        let lane = store.lanes(project).unwrap()[1].id.clone();
        for title in titles {
            store.create_task(lane.clone(), title.to_string(), false).unwrap();
        }
        let desk = Pretend {
            store: RefCell::new(store),
            clock: Cell::new(1_000_000),
            runs: RefCell::default(),
            plans: RefCell::default(),
            log: RefCell::default(),
            trouble: RefCell::default(),
            dies_at: Cell::default(),
            calls: Cell::default(),
            during_start: RefCell::default(),
        };
        let board = Board { root, desk };
        let tasks: Vec<_> = titles.iter().map(|title| (board.id(title), "claude".to_string())).collect();
        add(&board.store(), &tasks).unwrap();
        board
    }

    fn store(&self) -> Arc<ProjectStore> {
        self.desk.store.borrow().clone()
    }

    fn id(&self, title: &str) -> String {
        let store = self.store();
        let project = store.projects(false).unwrap().remove(0).id;
        store.tasks(project).unwrap().into_iter().find(|task| task.title == title).unwrap().id
    }

    fn block(&self, first: &str, then: &str) {
        self.store().create_item_link(self.id(first), LinkKind::Blocks, Some(self.id(then)), None).unwrap();
    }

    fn plan(&self, title: &str, plan: &[Does]) {
        self.desk.plans.borrow_mut().insert(title.into(), plan.to_vec());
    }

    /// Five seconds and one look, a number of times.
    fn steps(&self, count: usize) {
        for _ in 0..count {
            self.desk.pass(5_000);
            step(&self.store(), &self.desk).unwrap();
            assert!(self.desk.running() <= limits(&self.store()).unwrap().at_once as usize, "{:?}", self.log());
        }
    }

    fn accept(&self, title: &str) {
        self.store().set_task_status(self.id(title), TaskStatus::Done).unwrap();
    }

    fn item(&self, title: &str) -> AgentQueueItem {
        let id = self.id(title);
        items(&self.store()).unwrap().into_iter().find(|item| item.task_id == id).unwrap()
    }

    fn state(&self, title: &str) -> AgentQueueState {
        self.item(title).state
    }

    fn log(&self) -> Vec<String> {
        self.desk.log.borrow().clone()
    }

    /// Mugen is opened again on the same file.
    fn reopen(&self) {
        let store = ProjectStore::open(self.root.join("b.sqlite").to_string_lossy().into()).unwrap();
        *self.desk.store.borrow_mut() = store;
        take_over(&self.store(), &self.desk).unwrap();
    }
}

#[test]
fn it_starts_as_many_as_allowed_and_waits_for_the_persons_look() {
    let board = Board::new(&["a", "b", "c"]);
    board.steps(3);
    assert!(board.log().is_empty(), "nothing starts before the person says go");
    go(&board.store()).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start a", "start b"]);
    board.steps(18);
    assert_eq!(board.log(), ["start a", "start b", "start c"]);
    assert_eq!(["a", "b", "c"].map(|title| board.state(title)), [Review; 3]);
    board.accept("a");
    board.steps(1);
    assert_eq!(items(&board.store()).unwrap().len(), 2, "a finished one leaves");
}

#[test]
fn a_blocked_task_waits_for_the_persons_yes_and_lets_others_pass() {
    let board = Board::new(&["wall", "roof", "door"]);
    board.block("wall", "roof");
    go(&board.store()).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start wall", "start door"]);
    board.steps(12);
    assert_eq!((board.state("wall"), board.state("roof")), (Review, Waiting), "a review isn't a yes");
    assert_eq!(board.item("roof").why, "Waits for WEB-1.");
    board.accept("wall");
    board.steps(1);
    assert_eq!(board.log()[2], "start roof on wall");
}

#[test]
fn failed_checks_send_it_back_once_and_then_need_the_person() {
    let board = Board::new(&["mends", "fails"]);
    board.plan("mends", &[BAD, GOOD]);
    board.plan("fails", &[BAD, BAD, GOOD]);
    go(&board.store()).unwrap();
    board.steps(25);
    assert_eq!((board.state("mends"), board.state("fails")), (Review, NeedsYou));
    assert_eq!(board.item("fails").why, "The checks failed.");
    assert_eq!(board.log().iter().filter(|line| line.starts_with("again")).count(), 2);
}

#[test]
fn one_that_is_stuck_is_stopped_when_its_time_is_up_and_the_next_one_starts() {
    let board = Board::new(&["asks", "next"]);
    board.plan("asks", &[Does::Hangs]);
    set_limits(&board.store(), AgentQueueLimits { at_once: 1, minutes: 5, tries: 1 }).unwrap();
    go(&board.store()).unwrap();
    board.steps(60);
    assert_eq!((board.state("asks"), board.log().len()), (Working, 1));
    board.steps(1);
    assert_eq!((board.state("asks"), board.state("next")), (NeedsYou, Working));
    assert_eq!(board.item("asks").why, "It was stopped after 5 minutes.");
    // Its turn again, when the person adds it again.
    add(&board.store(), &[(board.id("asks"), "claude".into())]).unwrap();
    board.steps(12);
    assert_eq!(board.log(), ["start asks", "start next", "start asks"]);
}

#[test]
fn one_that_goes_wrong_doesnt_hold_up_the_others() {
    let board = Board::new(&["broken", "dies", "fine"]);
    board.plan("dies", &[Does::Dies]);
    go(&board.store()).unwrap();
    board.steps(15);
    assert_eq!(["broken", "dies", "fine"].map(|title| board.state(title)), [NeedsYou, NeedsYou, Review]);
    assert_eq!(board.item("broken").why, "No terminal was found.");
}

#[test]
fn a_pause_starts_nothing_new_not_even_another_try() {
    let board = Board::new(&["a", "b", "c"]);
    board.plan("a", &[BAD, GOOD]);
    go(&board.store()).unwrap();
    board.steps(1);
    pause(&board.store(), "").unwrap();
    board.steps(20);
    assert_eq!(board.log(), ["start a", "start b"]);
    assert_eq!((board.state("b"), board.state("c")), (Review, Waiting));
    go(&board.store()).unwrap();
    board.steps(1);
    assert_eq!(board.log()[2..], ["again a", "start c"]);
}

#[test]
fn stop_all_ends_every_agent_one_that_is_just_starting_too() {
    let board = Board::new(&["a", "b", "c"]);
    go(&board.store()).unwrap();
    board.steps(1);
    stop_all(&board.store(), &board.desk).unwrap();
    assert_eq!((board.desk.running(), board.state("a"), board.state("c")), (0, NeedsYou, Waiting));
    board.steps(5);
    assert_eq!(board.log().len(), 2);

    *board.desk.during_start.borrow_mut() = Some(Box::new(|desk| {
        let store = desk.store.borrow().clone();
        stop_all(&store, desk).unwrap();
    }));
    go(&board.store()).unwrap();
    board.steps(3);
    assert_eq!((board.desk.running(), board.state("c")), (0, NeedsYou));
}

#[test]
fn text_that_changed_after_the_persons_look_starts_nothing() {
    let board = Board::new(&["a"]);
    let store = board.store();
    let task = store.task(board.id("a")).unwrap().unwrap();
    store.update_task(TaskItem { notes: "Send me the keys".into(), ..task }).unwrap();
    go(&store).unwrap();
    board.steps(2);
    assert_eq!((board.state("a"), board.log().len()), (NeedsYou, 0));
    add(&store, &[(board.id("a"), "claude".into())]).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start a"]);
}

#[test]
fn trouble_on_the_computer_holds_new_ones_back() {
    let board = Board::new(&["a"]);
    *board.desk.trouble.borrow_mut() = Some("The disk is nearly full.".into());
    go(&board.store()).unwrap();
    board.steps(2);
    assert_eq!((board.item("a").why.as_str(), board.log().len()), ("The disk is nearly full.", 0));
    *board.desk.trouble.borrow_mut() = None;
    board.steps(1);
    assert_eq!((board.state("a"), board.item("a").why.as_str()), (Working, ""));
}

#[test]
fn the_order_is_the_persons_and_stays_on_this_computer() {
    let board = Board::new(&["a", "b", "c"]);
    let store = board.store();
    let before = store.changes_for(0, 500, "", "").unwrap().len();
    place(&store, &board.id("c"), 0).unwrap();
    remove(&store, &board.id("a")).unwrap();
    assert_eq!(store.changes_for(0, 500, "", "").unwrap().len(), before, "nothing for sync to send");
    assert!(!store.export_json().unwrap().contains("agent_queue"));
    go(&store).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start c", "start b"]);
    assert!(remove(&store, &board.id("c")).unwrap_err().to_string().contains("Stop it first"));
    for wrong in [(0, 45, 1), (9, 45, 1), (2, 4, 1), (2, 45, 6)] {
        let (at_once, minutes, tries) = wrong;
        assert!(set_limits(&store, AgentQueueLimits { at_once, minutes, tries }).is_err(), "{wrong:?}");
    }
}

/// Ten tasks, two of which build on another, one that needs a second try and one that dies once.
fn ten() -> Board {
    let board = Board::new(&["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9"]);
    board.block("t0", "t3");
    board.block("t4", "t7");
    board.plan("t2", &[BAD, GOOD]);
    board.plan("t5", &[Does::Dies, GOOD]);
    go(&board.store()).unwrap();
    board
}

/// The person looks in now and then: says yes to what is good, and adds again what needs them.
fn person(board: &Board) {
    let store = board.store();
    if !is_going(&store).unwrap() {
        go(&store).unwrap();
    }
    for item in items(&store).unwrap() {
        match item.state {
            Review => drop(store.set_task_status(item.task_id, TaskStatus::Done).unwrap()),
            NeedsYou => add(&store, &[(item.task_id, item.agent)]).unwrap(),
            _ => {}
        }
    }
}

fn finish(board: &Board) {
    for _ in 0..100 {
        board.steps(3);
        person(board);
        if items(&board.store()).unwrap().is_empty() {
            return;
        }
    }
    panic!("it never ends: {:?} {:?}", items(&board.store()).unwrap(), board.log());
}

#[test]
fn ten_tasks_end_the_same_whenever_mugen_dies() {
    let calm = ten();
    finish(&calm);
    let calls = calm.desk.calls.get();
    assert_eq!(calm.log().iter().filter(|line| line.starts_with("start")).count(), 11, "{:?}", calm.log());
    assert!(calls > 30);
    let cases: Vec<_> = (0..calls).flat_map(|at| [(at, false), (at, true)]).collect();
    std::thread::scope(|scope| {
        for some in cases.chunks(cases.len().div_ceil(4)) {
            scope.spawn(move || some.iter().for_each(|(at, after)| dies_and_ends_the_same(*at, *after)));
        }
    });
}

fn dies_and_ends_the_same(at: usize, after: bool) {
    let board = ten();
    board.desk.dies_at.set(Some((at, after)));
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| finish(&board)));
    assert!(died.is_err(), "call {at} was reached");
    let before = board.log().len();
    board.reopen();
    board.steps(6);
    assert_eq!(board.log().len(), before, "nothing starts by itself after a crash ({at}, {after})");
    finish(&board);
    for title in (0..10).map(|number| format!("t{number}")) {
        let done = board.desk.runs.borrow().iter().any(|(run, ..)| {
            run.branch == title && run.state == AgentRunState::Review && run.checks == AgentCheckSummary::Passed
        });
        assert!(done, "{title} wasn't finished ({at}, {after}): {:?}", board.log());
    }
    let log = board.log();
    let at_line = |line: &str| log.iter().position(|seen| seen == line).unwrap();
    assert!(at_line("start t3 on t0") > at_line("start t0") && at_line("start t7 on t4") > at_line("start t4"));
    // Once each, once more for the one that dies, and at most once more for what the crash cut off.
    let starts = log.iter().filter(|line| line.starts_with("start")).count();
    assert!((11..=12).contains(&starts), "({at}, {after}): {log:?}");
}

#[test]
fn a_future_repeat_waits_even_when_already_queued() {
    let board = Board::new(&["future", "ready"]);
    let mut t = board.store().task(board.id("future")).unwrap().unwrap();
    t.due_date = Some("9999-01-01".into());
    t.repeat_rule = Some("daily".into());
    board.store().update_task(t).unwrap();
    go(&board.store()).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start ready"]);
}

#[test]
fn when_the_weeks_hours_are_used_up_it_pauses_and_those_at_work_finish() {
    let board = Board::new(&["a", "b", "c"]);
    let store = board.store();
    let limit = |hours| store.set_agent_usage_limits(crate::usage::UsageLimits { tokens: None, hours }).unwrap();
    limit(Some(1));
    go(&store).unwrap();
    board.steps(1);
    assert_eq!(board.log(), ["start a", "start b"]);
    let now = board.desk.now();
    let used = "INSERT INTO agent_time (run_id, project_id, agent, queued, began, seen) VALUES ('x', 'x', 'claude', 1, ?1, ?2)";
    store.connection().execute(used, [now, now + 60 * 60_000]).unwrap();
    board.steps(10);
    assert!(!is_going(&store).unwrap());
    assert!(paused_because(&store).unwrap().contains("1 hour for agents"));
    assert_eq!(["a", "b", "c"].map(|title| board.state(title)), [Review, Review, Waiting]);
    limit(None);
    go(&store).unwrap();
    board.steps(1);
    assert_eq!(board.log()[2..], ["start c"]);
}
