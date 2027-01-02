//! Mugen for Linux: a GTK 4 window over the same Rust core as the Mac app.
//!
//! The window is rebuilt from the store after each change (`App::refresh`): the store is the only
//! state that matters, and a board is a few hundred widgets. Started with arguments, the same
//! executable is the `openboard` agent command and never opens a display.

mod assets;
mod comments;
mod dependencies;
mod dialogs;
mod due;
mod icons;
mod inbox;
mod markdown;
mod news;
mod pages;
mod panel;
mod people;
mod pickers;
mod queue;
mod reminders;
mod runs;
mod sharing;
mod shortcuts;
mod sidebar;
mod ui;
mod updates;
mod usage;
mod views;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use openboard_core::agents::{AgentHub, AgentQueue, AgentRun};
use openboard_core::comments::Inbox;
use openboard_core::github::GitHub;
use openboard_core::github::import::CONNECTOR;
use openboard_core::github::people::{Holder, on_github};
use openboard_core::github::pulls::{self, PullRequest};
use openboard_core::github::sync::{self, Watcher};
use openboard_core::news::News;
use openboard_core::share::app::{SharedProject, SharingHub};
use openboard_core::updates::UpdateState;
use openboard_core::views::SavedView;
use openboard_core::web_image::WebImages;
use openboard_core::{
    CoreError, Lane, Member, MemberState, Module, OutsideLink, Pin, PinKind, Priority, Profile, Project, ProjectStore,
    SwimlaneMove, TaskItem, TaskKind, TaskLabel, TaskStatus,
};

/// What the task panel shows of the selected item.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Details,
    History,
    Runs,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum View {
    Home,
    /// Every agent started on this computer, whatever the project.
    Agents,
    /// What others did that is for the person here, in every project.
    Inbox,
    Overview,
    #[default]
    Items,
    Modules,
    Labels,
    /// What everyone did, for projects with others in them.
    Activity,
    Dependencies,
    Archived,
    /// A saved view of all projects: `State::saved`.
    Saved,
}

/// The Filters menu. What passes is decided in the core.
pub use openboard_core::views::TaskFilter as Filter;

/// What the board does with its filter besides hiding items.
pub trait FilterUse: Sized {
    fn module(id: &str) -> Self;
    fn label(id: &str) -> Self;
    /// Who a new work item goes to while the board shows one person's items.
    fn assignee(&self, people: &[Member]) -> Option<String>;
    /// Module and label IDs to auto-assign to a new work item, intersected with the project's
    /// existing modules and labels so stale filter IDs are ignored.
    fn assign_context(&self, modules: &[Module], labels: &[TaskLabel]) -> (Option<String>, Vec<String>);
    /// The type and priority of a new work item, so it doesn't drop out of view: what a new item has
    /// anyway when that passes, else the first that does, in the menus' order.
    fn start_as(&self) -> (TaskKind, Priority);
}

impl FilterUse for Filter {
    fn module(id: &str) -> Filter {
        Filter { module_ids: vec![id.to_string()], ..Filter::default() }
    }

    fn label(id: &str) -> Filter {
        Filter { label_ids: vec![id.to_string()], ..Filter::default() }
    }

    fn assignee(&self, people: &[Member]) -> Option<String> {
        let [id] = self.people.as_slice() else { return None };
        people.iter().any(|m| &m.id == id && m.state == MemberState::Active).then(|| id.clone())
    }

    fn assign_context(&self, modules: &[Module], labels: &[TaskLabel]) -> (Option<String>, Vec<String>) {
        let module_id = match self.module_ids.as_slice() {
            [id] => modules.iter().find(|m| &m.id == id).map(|m| m.id.clone()),
            _ => None,
        };
        let label_ids = labels.iter().filter(|l| self.label_ids.contains(&l.id)).map(|l| l.id.clone()).collect();
        (module_id, label_ids)
    }

    fn start_as(&self) -> (TaskKind, Priority) {
        fn first<T: Copy + PartialEq>(plain: T, filter: &[T], menu: &[T]) -> T {
            if filter.contains(&plain) {
                return plain;
            }
            menu.iter().copied().find(|value| filter.contains(value)).unwrap_or(plain)
        }
        (first(TaskKind::Task, &self.kinds, &ui::KINDS), first(Priority::NoPriority, &self.priorities, &ui::PRIOS))
    }
}

#[derive(Default)]
pub struct State {
    pub projects: Vec<Project>,
    /// The current project's id; empty when there are no projects.
    pub pid: String,
    pub view: View,
    pub list: bool,
    pub filter: Filter,
    /// The project's items that pass the filter, or `None` while none is set.
    pub passing: Option<HashSet<String>>,
    /// The project's saved views and those of all projects.
    pub views: Vec<SavedView>,
    /// Whether a newer Mugen is out, as last seen.
    pub update: Option<UpdateState>,
    /// The one `View::Saved` shows.
    pub saved: Option<String>,
    pub lanes: Vec<Lane>,
    pub tasks: Vec<TaskItem>,
    pub progress: HashMap<String, (usize, usize)>,
    pub blocked: HashSet<String>,
    /// Items that stopped waiting in the last reload.
    pub ready: Vec<TaskItem>,
    /// Items with an open subtask, and those whose last one was finished in the last reload.
    pub waiting: Vec<String>,
    pub parts_done: Vec<TaskItem>,
    /// The item the line at the bottom offers to finish.
    pub offered: Option<String>,
    pub labels: Vec<TaskLabel>,
    pub modules: Vec<Module>,
    /// Everyone who is or was in any project, since Home shows items of all of them.
    pub people: Vec<Member>,
    /// This computer's person, their name empty until it's set.
    pub profile: Profile,
    /// The project's repository on GitHub, and why its last sync failed.
    pub github: Option<String>,
    pub github_problem: String,
    /// The project's local folder, which Start Work needs.
    pub folder: Option<String>,
    /// By work item, for this project.
    pub issues: HashMap<String, OutsideLink>,
    pub pulls: HashMap<String, PullRequest>,
    /// Who has the issues on GitHub, by work item of any project.
    pub holders: HashMap<String, Vec<Holder>>,
    /// Of every project, as last looked at.
    pub runs: Vec<AgentRun>,
    /// Tasks lined up for agents.
    pub queue: Option<AgentQueue>,
    pub pins: Vec<Pin>,
    /// Every shared project, and those this computer asked to join.
    pub shared: Vec<SharedProject>,
    /// Moves when someone asks to join, which the store doesn't know.
    pub asked: u64,
    /// What others changed in the open project since the person here last looked.
    pub news: News,
    /// The Activity page: whose changes, and how many it reads.
    pub activity_of: Option<String>,
    pub activity_rows: u32,
    pub inbox: Inbox,
    /// Tell what arrives there in a notification.
    pub notify: bool,
    pub selected: Option<String>,
    pub tab: Tab,
    pub sidebar: bool,
    /// 0 follows the system, 1 light, 2 dark.
    pub appearance: u8,
    shortcut: bool,
    pub accent: String,
    /// What cards show: id, priority, due date, labels, module, assignee.
    pub show: [bool; 6],
    pub backlog_column: bool,
    /// Subtasks have cards of their own; without, they show only on their parent's.
    pub subtask_cards: bool,
    /// Items whose card lists their subtasks, until the app closes.
    pub unfolded: HashSet<String>,
    pub swimlanes: usize,
    pub collapsed_rows: Vec<(String, SwimlaneMove)>,
    pub dense: bool,
    /// Solid cards instead of the default glass ones, which let the theme show through, as on the Mac.
    pub solid: bool,
    /// Done lanes show items finished in this many days; 0 shows all.
    pub done_days: i64,
    /// Backups keep a copy of the attached files too.
    pub back_up_files: bool,
    /// The app icon chosen in Settings, like `mugen-dark`.
    pub icon: String,
    /// The window is narrow (half a screen in a tiling layout): less sits side by side.
    pub compact: bool,
    pub version: i64,
}

impl State {
    /// The selected task, destination lane and insertion index for Ctrl+[ and Ctrl+].
    fn keyboard_move_target(&self, step: isize) -> Option<(String, String, u32)> {
        let selected = self.selected.as_ref()?;
        let task = self.tasks.iter().find(|task| &task.id == selected)?;
        let current = self.lanes.iter().position(|lane| lane.id == task.lane_id)?;
        let destination = self.lanes.get(current.checked_add_signed(step)?)?;
        Some((task.id.clone(), destination.id.clone(), 0))
    }

    /// Hidden by Ctrl S, and while a narrow window shows the task panel.
    pub fn sidebar_shown(&self) -> bool {
        self.sidebar && !(self.compact && self.selected.is_some())
    }
}

pub struct App {
    portal: RefCell<Option<Rc<shortcuts::Portal>>>,
    shortcut_status: gtk::Label,
    /// The switch in Settings while that is open.
    shortcut_switch: glib::WeakRef<gtk::Switch>,
    quick_window: glib::WeakRef<gtk::Window>,
    pub store: Arc<ProjectStore>,
    pub store_path: String,
    pub win: gtk::ApplicationWindow,
    pub sidebar: gtk::Box,
    pub page: gtk::Box,
    pub panel: gtk::Box,
    pub st: RefCell<State>,
    /// Scroll positions by name, so a rebuilt board stays where it was.
    pub scroll: RefCell<HashMap<String, gtk::Adjustment>>,
    /// What the task panel last showed; it is rebuilt only when this changes, so typing survives.
    pub panel_key: RefCell<Option<panel::Key>>,
    /// A project as the theme editor has it now, shown in place of the stored one until it closes.
    /// A project that isn't created yet has no id.
    pub preview: RefCell<Option<Project>>,
    /// Shared by the windows, so a rest GitHub asked for holds for all of them.
    pub github: Arc<GitHub>,
    /// Keeps linked projects and GitHub the same while the app is open.
    watcher: Watcher,
    /// Shared projects: what people do with them, and their sync while the app is open.
    pub sharing: Arc<SharingHub>,
    /// When Sync Now last worked, by project.
    pub synced: RefCell<HashMap<String, i64>>,
    /// Work items an issue is being made for.
    pub creating: RefCell<HashSet<String>>,
    /// Finished runs whose checks were started from this window.
    pub checking: RefCell<HashSet<(String, Option<i64>, String)>>,
    /// Works on the queue as long as the window is open, unless another Mugen does.
    pub agents: Arc<AgentHub>,
    /// Loads the images in notes that are on the web.
    pub images: Arc<WebImages>,
    /// Comments that aren't sent yet, by work item, so they are still there after looking elsewhere.
    pub drafts: RefCell<HashMap<String, comments::Draft>>,
    css: gtk::CssProvider,
    last_css: RefCell<String>,
    pending: Cell<bool>,
    /// The line at the bottom of the window, and how many it has shown.
    notice: gtk::Box,
    /// Stop All for the queue, while the sidebar that has it is hidden.
    stop: gtk::Box,
    notices: Cell<u32>,
    system: Option<gio::Settings>,
}

pub type A = Rc<App>;

fn settings_path() -> PathBuf {
    glib::user_config_dir().join("Mugen/settings")
}

/// Applies `state`'s active module and label filters to `current` when it belongs to `state.pid`.
fn apply_filter_to_task(store: &ProjectStore, state: &State, mut current: TaskItem) -> (TaskItem, Vec<CoreError>) {
    if state.pid != current.project_id {
        return (current, Vec::new());
    }
    let (module_id, label_ids) = state.filter.assign_context(&state.modules, &state.labels);
    let (kind, priority) = state.filter.start_as();
    let mut errors = Vec::new();
    let edited = TaskItem { module_id: module_id.or(current.module_id.clone()), kind, priority, ..current.clone() };
    if edited != current {
        match store.update_task(edited) {
            Ok(updated) => current = updated,
            Err(error) => errors.push(error),
        }
    }
    if !label_ids.is_empty() {
        match store.set_task_labels(current.id.clone(), label_ids) {
            Ok(labeled) => current = labeled,
            Err(error) => errors.push(error),
        }
    }
    if let Some(member) = state.filter.assignee(&state.people) {
        match store.set_assignee(current.id.clone(), Some(member)) {
            Ok(assigned) => current = assigned,
            Err(error) => errors.push(error),
        }
    }
    (current, errors)
}

impl App {
    pub fn task(&self, id: &str) -> Option<TaskItem> {
        self.st.borrow().tasks.iter().find(|t| t.id == id).cloned()
    }

    pub fn project(&self) -> Option<Project> {
        let s = self.st.borrow();
        s.projects.iter().find(|p| p.id == s.pid).cloned()
    }

    pub fn dark(&self) -> bool {
        match self.st.borrow().appearance {
            1 => false,
            2 => true,
            _ => self.system.as_ref().is_some_and(|s| s.string("color-scheme") == "prefer-dark"),
        }
    }

    /// When the project was last found or made the same as GitHub since the app started.
    pub fn last_sync(&self, project: &str) -> Option<i64> {
        self.watcher.checked().max(self.synced.borrow().get(project).copied())
    }

    /// The accent color: the chosen one, or the desktop's for `system`.
    pub fn accent(&self) -> ui::Rgb {
        let chosen = self.st.borrow().accent.clone();
        if chosen == "system" { self.system_accent() } else { ui::Rgb::token(&chosen) }
    }

    /// The desktop's accent color (GNOME 47 and later); blue where there is none.
    pub fn system_accent(&self) -> ui::Rgb {
        let desktop = self
            .system
            .as_ref()
            .filter(|s| s.settings_schema().is_some_and(|schema| schema.has_key("accent-color")))
            .map(|s| s.string("accent-color").to_string());
        ui::Rgb::token(desktop.as_deref().unwrap_or("blue"))
    }

    /// Loads the colors again, for the stored project or the one being previewed.
    pub fn restyle(&self) {
        let dark = self.dark();
        ui::set_dark(dark);
        let pid = self.st.borrow().pid.clone();
        let shown = self.preview.borrow().clone().filter(|p| p.id.is_empty() || p.id == pid).or_else(|| self.project());
        let css = ui::stylesheet(shown.as_ref(), dark, self.accent());
        if *self.last_css.borrow() != css {
            self.css.load_from_string(&css);
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_application_prefer_dark_theme(dark);
            }
            self.last_css.replace(css);
        }
    }

    pub fn adjustment(&self, name: &str) -> gtk::Adjustment {
        self.scroll.borrow_mut().entry(name.to_string()).or_default().clone()
    }

    /// Shows an error alert on the next idle, so a field that fails to save as it loses focus
    /// (for example leaving Due date for Notes) doesn't open a modal dialog mid-focus-change.
    pub fn error(&self, message: &str) {
        let message = message.to_string();
        let win = self.win.clone();
        glib::idle_add_local_once(move || {
            gtk::AlertDialog::builder().message(message).modal(true).build().show(Some(&win));
        });
    }

    /// `act` for an item the person moved: reaching In Progress may offer to start an agent on it.
    pub fn act_move(self: &Rc<Self>, moved: Result<TaskItem, CoreError>) -> Option<TaskItem> {
        let moved = self.act(moved)?;
        // The window's copy is from before the move until the next idle.
        let was = self.task(&moved.id).map(|task| task.status);
        if moved.status == TaskStatus::Doing && was != Some(TaskStatus::Doing) {
            dialogs::agents::offer(self, &moved);
        }
        Some(moved)
    }

    /// Runs `go`, which moves an item to a lane. When that finishes it and leaves open subtasks behind, asks
    /// first what to do with them. Returns whether it moved now.
    pub fn moving(self: &Rc<Self>, id: &str, lane_id: &str, go: impl Fn(&A) -> bool + 'static) -> bool {
        let finishes = {
            let s = self.st.borrow();
            s.lanes.iter().any(|lane| lane.id == lane_id && lane.status == TaskStatus::Done)
                && s.tasks.iter().any(|task| task.id == id && task.status != TaskStatus::Done)
        };
        if finishes { self.closing(id, false, go) } else { go(self) }
    }

    /// The same for a `go` that finishes or archives the item.
    pub fn closing(self: &Rc<Self>, id: &str, archives: bool, go: impl Fn(&A) -> bool + 'static) -> bool {
        let open = self.store.open_subtasks(id.into()).unwrap_or_default();
        if open.is_empty() {
            return go(self);
        }
        dialogs::open_subtasks(self, id, open.len(), archives, go);
        false
    }

    pub fn move_to(self: &Rc<Self>, id: &str, lane_id: &str, index: u32) {
        let (task, lane) = (id.to_string(), lane_id.to_string());
        self.moving(id, lane_id, move |app| {
            app.act_move(app.store.move_task(task.clone(), lane.clone(), index)).is_some()
        });
    }

    /// Shows a failed store call, or redraws after one that worked.
    pub fn act<T>(self: &Rc<Self>, result: Result<T, CoreError>) -> Option<T> {
        match result {
            Ok(value) => {
                self.refresh();
                Some(value)
            }
            Err(error) => {
                self.error(&error.to_string());
                None
            }
        }
    }

    /// Redraws on the next idle. Deferred so several changes draw once, and so a field that saves
    /// as it loses focus during a redraw can't start a second one inside the first.
    pub fn refresh(self: &Rc<Self>) {
        if self.pending.replace(true) {
            return;
        }
        let app = self.clone();
        glib::idle_add_local_once(move || app.rebuild());
    }

    fn reload(&self) {
        let mut s = self.st.borrow_mut();
        s.projects = self.store.projects(false).unwrap_or_default();
        if !s.projects.iter().any(|p| p.id == s.pid) {
            s.pid = s.projects.first().map(|p| p.id.clone()).unwrap_or_default();
        }
        let pid = s.pid.clone();
        s.lanes = self.store.lanes(pid.clone()).unwrap_or_default();
        s.tasks = self.store.tasks(pid.clone()).unwrap_or_default();
        s.progress = panel::subtasks::progress(&s.tasks);
        // Home also displays tasks from other projects.
        let before = std::mem::take(&mut s.blocked);
        s.blocked = self.store.blocked_task_ids(None).unwrap_or_default().into_iter().collect();
        s.ready = self.store.newly_ready(before.into_iter().collect()).unwrap_or_default();
        let before = std::mem::replace(&mut s.waiting, self.store.waiting_parents().unwrap_or_default());
        s.parts_done = self.store.parts_finished(before).unwrap_or_default();
        // Finished meanwhile, or a subtask is open again.
        if let Some(id) = &s.offered
            && (s.waiting.contains(id) || s.tasks.iter().any(|t| &t.id == id && t.status == TaskStatus::Done))
        {
            s.offered = None;
            self.notice.set_visible(false);
        }
        s.passing = s.filter.is_active().then(|| {
            self.store.filter_tasks(Some(pid.clone()), s.filter.clone()).unwrap_or_default().into_iter().collect()
        });
        s.views = self.store.views(Some(pid.clone())).unwrap_or_default();
        s.update = self.store.update_state().ok();
        s.labels = self.store.labels(pid.clone()).unwrap_or_default();
        s.modules = self.store.modules(pid.clone()).unwrap_or_default();
        s.people = self.store.members(None).unwrap_or_default();
        s.profile = self.store.profile().unwrap_or_default();
        s.github = self.store.github_repository(&pid).ok().flatten();
        s.github_problem = sync::problem(&self.store, &pid).unwrap_or_default();
        s.folder = self.store.project_repository(pid.clone()).ok().flatten();
        let links = self.store.outside_links(None, Some(CONNECTOR.into())).unwrap_or_default();
        s.issues = links.into_iter().map(|link| (link.task_id.clone(), link)).collect();
        s.pulls = pulls::pull_requests(&self.store, &pid).unwrap_or_default();
        s.holders = on_github(&self.store).unwrap_or_default();
        s.pins = self.store.pins(pid.clone()).unwrap_or_default();
        s.news = if pid.is_empty() {
            News::default()
        } else {
            news::load(self, &pid, s.selected.as_ref().filter(|_| self.win.is_active()))
        };
        s.inbox = inbox::load(self, &s);
        s.runs = runs::load(self);
        s.queue = queue::load(self);
        s.asked = self.sharing.generation();
        s.shared = self.sharing.projects().unwrap_or_default();
        s.version = self.store.data_version().unwrap_or(0);
        if let Some(id) = &s.selected
            && !s.tasks.iter().any(|t| &t.id == id)
        {
            s.selected = None;
        }
    }

    fn rebuild(self: &Rc<Self>) {
        self.pending.set(false);
        self.reload();
        let runs = self.st.borrow().runs.clone();
        runs::check_finished(self, &runs);
        self.say_ready();
        self.restyle();
        self.sidebar.set_visible(self.st.borrow().sidebar_shown());
        ui::clear(&self.stop);
        if !self.st.borrow().sidebar_shown()
            && let Some(line) = queue::line(self, &self.st.borrow())
        {
            line.remove_css_class("ob-update");
            line.add_css_class("ob-notice");
            self.stop.append(&line);
        }
        self.stop.set_visible(self.stop.first_child().is_some());
        if self.st.borrow().solid {
            self.page.remove_css_class("ob-glass");
        } else {
            self.page.add_css_class("ob-glass");
        }
        if self.st.borrow().dense {
            self.page.add_css_class("ob-dense");
        } else {
            self.page.remove_css_class("ob-dense");
        }
        sidebar::build(self);
        pages::build(self);
        panel::build(self);
    }

    /// A line at the bottom of the window when finishing an item was the last part of another one, or lets
    /// another one start.
    fn say_ready(self: &Rc<Self>) {
        let (text, first, finishes) = {
            let s = self.st.borrow();
            let finishes = !s.parts_done.is_empty();
            let Some(first) = s.parts_done.first().or(s.ready.first()) else { return };
            let key = s.projects.iter().find(|p| p.id == first.project_id).map(|p| p.key.as_str()).unwrap_or_default();
            let id = pages::task_id(key, first);
            let text = match s.ready.len() {
                _ if finishes => format!("All subtasks of {id} are done"),
                1 => format!("{id} is ready to start"),
                count => format!("{id} and {} more are ready to start", count - 1),
            };
            (text, first.clone(), finishes)
        };
        self.st.borrow_mut().offered = finishes.then(|| first.id.clone());
        ui::clear(&self.notice);
        self.notice.append(&ui::icon("check"));
        let label = ui::lbl(&text, "strong");
        label.set_tooltip_text(Some(&first.title));
        self.notice.append(&label);
        if finishes {
            let (app, id) = (self.clone(), first.id.clone());
            self.notice.append(&ui::text_button("Finish It Too", "pill", move || {
                app.notice.set_visible(false);
                app.finish(&id);
            }));
        }
        let app = self.clone();
        self.notice.append(&ui::text_button("Open", "pill", move || {
            app.notice.set_visible(false);
            app.open_task(&first);
        }));
        let notice = self.notice.clone();
        self.notice.append(&ui::button(&ui::icon("close"), "bare", "Close", move || notice.set_visible(false)));
        self.notice.set_visible(true);
        // Only the newest line's own timer takes it away.
        let shown = self.notices.get().wrapping_add(1);
        self.notices.set(shown);
        let app = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(8), move || {
            if app.notices.get() == shown {
                app.notice.set_visible(false);
            }
        });
    }

    pub fn save_settings(&self) {
        let s = self.st.borrow();
        let show: String = s.show.iter().map(|on| if *on { '1' } else { '0' }).collect();
        let swimlanes = s.swimlanes;
        let (width, height) = self.win.default_size();
        let maximized = self.win.is_maximized();
        let text = format!(
            "size={width}x{height}\nmaximized={maximized}\nswimlanes={swimlanes}\nproject={}\nlist={}\nappearance={}\nshortcut={}\naccent={}\nsidebar={}\nshow={show}\nbacklog={}\nsubtasks={}\ndense={}\nsolid={}\ndone={}\nbackup_files={}\nnotify={}\nicon={}\n",
            s.pid,
            s.list,
            s.appearance,
            s.shortcut,
            s.accent,
            s.sidebar,
            s.backlog_column,
            s.subtask_cards,
            s.dense,
            s.solid,
            s.done_days,
            s.back_up_files,
            s.notify,
            s.icon
        );
        let path = settings_path();
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(path, text);
    }

    pub fn go(self: &Rc<Self>, view: View) {
        {
            let mut s = self.st.borrow_mut();
            s.view = view;
            s.filter = Filter::default();
        }
        self.refresh();
    }

    /// Only a project with others in it has the page.
    pub fn show_activity(self: &Rc<Self>) {
        if news::has_activity(&self.st.borrow()) {
            self.go(View::Activity);
        }
    }

    pub fn show_inbox(self: &Rc<Self>) {
        if inbox::is_used(&self.st.borrow()) {
            self.go(View::Inbox);
        }
    }

    pub fn open_project(self: &Rc<Self>, pid: &str) {
        {
            let mut s = self.st.borrow_mut();
            if s.pid != pid {
                s.pid = pid.to_string();
                s.selected = None;
                s.filter = Filter::default();
                s.activity_of = None;
            }
            if matches!(s.view, View::Archived | View::Home | View::Agents | View::Inbox | View::Activity | View::Saved)
            {
                s.view = View::Items;
            }
        }
        self.save_settings();
        self.refresh();
    }

    pub fn select(self: &Rc<Self>, id: Option<String>) {
        self.st.borrow_mut().selected = id;
        self.refresh();
    }

    /// Applies the active project's module and label filters to a freshly created task.
    pub fn apply_filter_to_new_task(self: &Rc<Self>, created: TaskItem) -> TaskItem {
        let before = created.clone();
        let (updated, errors) = {
            let s = self.st.borrow();
            apply_filter_to_task(&self.store, &s, created)
        };
        if updated != before {
            self.refresh();
        }
        for error in errors {
            self.error(&error.to_string());
        }
        updated
    }

    /// Shows a work item of any project on its board.
    pub fn open_task(self: &Rc<Self>, task: &TaskItem) {
        {
            let mut s = self.st.borrow_mut();
            // On a board that shows it already, the filter stays.
            let is_shown = s.view == View::Items && s.passing.as_ref().is_some_and(|ids| ids.contains(&task.id));
            if !is_shown {
                s.pid = task.project_id.clone();
                s.view = View::Items;
                s.filter = Filter::default();
            }
            s.selected = Some(task.id.clone());
        }
        self.save_settings();
        self.refresh();
    }

    /// Changes the stored task, read now rather than when a widget was built, so two fields edited
    /// one after the other don't undo each other.
    pub fn edit_task(self: &Rc<Self>, id: &str, change: impl FnOnce(&mut TaskItem)) {
        let Some(mut task) = self.task(id) else { return };
        let before = task.clone();
        change(&mut task);
        if task != before {
            self.act(self.store.update_task(task));
        }
    }

    /// Shows the board with `filter` on.
    pub fn show_items(self: &Rc<Self>, filter: Filter) {
        {
            let mut s = self.st.borrow_mut();
            s.view = View::Items;
            s.filter = filter;
        }
        self.refresh();
    }

    pub fn toggle_pin(self: &Rc<Self>, kind: PinKind, id: &str, pinned: bool) {
        if pinned {
            self.act(self.store.unpin_item(kind, id.to_string()));
        } else {
            self.act(self.store.pin_item(kind, id.to_string()));
        }
    }

    /// The project `step` places along the bottom bar, for a swipe.
    pub fn step_project(self: &Rc<Self>, step: i64) {
        let pid = {
            let s = self.st.borrow();
            let at = s.projects.iter().position(|p| p.id == s.pid).unwrap_or(0) as i64;
            usize::try_from(at + step).ok().and_then(|i| s.projects.get(i)).map(|p| p.id.clone())
        };
        if let Some(pid) = pid {
            self.open_project(&pid);
        }
    }

    pub fn toggle_sidebar(self: &Rc<Self>) {
        {
            let mut s = self.st.borrow_mut();
            s.sidebar = !s.sidebar;
        }
        self.save_settings();
        self.refresh();
    }

    pub fn set_list(self: &Rc<Self>, list: bool) {
        self.st.borrow_mut().list = list;
        self.save_settings();
        self.refresh();
    }

    /// Ctrl+[ and Ctrl+] move the selected work item to the top of the previous or next lane.
    pub fn move_selected(self: &Rc<Self>, step: isize) {
        let Some((task_id, lane_id, index)) = self.st.borrow().keyboard_move_target(step) else { return };
        self.move_to(&task_id, &lane_id, index);
    }

    /// Lists the subtasks of an item on its card, or folds them away again.
    pub fn unfold(self: &Rc<Self>, id: &str) {
        {
            let mut s = self.st.borrow_mut();
            if !s.unfolded.remove(id) {
                s.unfolded.insert(id.into());
            }
        }
        self.refresh();
    }

    pub fn unfold_selected(self: &Rc<Self>) {
        let selected = self.st.borrow().selected.clone();
        if let Some(id) = selected.filter(|id| self.st.borrow().progress.contains_key(id)) {
            self.unfold(&id);
        }
    }

    pub fn toggle_subtask_cards(self: &Rc<Self>) {
        {
            let mut s = self.st.borrow_mut();
            s.subtask_cards = !s.subtask_cards;
        }
        self.save_settings();
        self.refresh();
    }

    pub fn done_selected(self: &Rc<Self>) {
        let selected = self.st.borrow().selected.clone();
        if let Some(id) = selected {
            self.finish(&id);
        }
    }

    fn finish(self: &Rc<Self>, id: &str) {
        let task = id.to_string();
        self.closing(id, false, move |app| {
            app.act(app.store.set_task_status(task.clone(), TaskStatus::Done)).is_some()
        });
    }

    fn data_folder(&self) -> &Path {
        Path::new(&self.store_path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
    }

    fn backups(&self) -> PathBuf {
        self.data_folder().join("Backups")
    }

    /// Writes a JSON export to `Backups/Mugen <today> <tag>.json`; false when it couldn't. The
    /// attached files follow on a thread of their own: the first time there may be gigabytes to copy.
    pub fn write_backup(&self, tag: &str) -> bool {
        let folder = self.backups();
        let name = format!("Mugen {} {tag}", ui::today());
        let Ok(json) = self.store.export_json() else { return false };
        let written = std::fs::create_dir_all(&folder).is_ok()
            && std::fs::write(folder.join(format!("{}.json", name.trim_end())), json).is_ok();
        if !written {
            eprintln!("mugen: backup to {} failed", folder.display());
            return false;
        }
        let (store, copying) = (self.store.clone(), self.st.borrow().back_up_files);
        std::thread::spawn(move || {
            if let Err(error) = store.back_up_attachments(copying) {
                eprintln!("mugen: some attachments weren't backed up: {error}");
            }
        });
        true
    }

    /// A JSON export next to the data file once a day, the newest 14 kept, as the Mac app does.
    fn back_up_if_due(&self) {
        let folder = self.backups();
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .map(|entries| entries.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        names.retain(|name| name.ends_with(".json"));
        if names.iter().any(|name| name.starts_with(&format!("Mugen {}", ui::today()))) || !self.write_backup("") {
            return;
        }
        names.sort();
        for old in names.iter().rev().skip(13) {
            let _ = std::fs::remove_file(folder.join(old));
        }
    }
}

fn window_size(value: &str) -> Option<(i32, i32)> {
    let (width, height) = value.split_once('x')?;
    let size = (width.parse().ok()?, height.parse().ok()?);
    matches!(size, (1..=32768, 1..=32768)).then_some(size)
}

#[test]
fn window_size_rejects_broken_settings() {
    assert_eq!(window_size("1152x720"), Some((1152, 720)));
    for value in ["", "0x800", "800x-1", "40000x500", "800x"] {
        assert_eq!(window_size(value), None);
    }
}

fn load_settings(state: &mut State, win: &gtk::ApplicationWindow) {
    state.sidebar = true;
    state.accent = "blue".into();
    state.show = [true; 6];
    state.backlog_column = true;
    state.subtask_cards = true;
    state.done_days = 30;
    state.back_up_files = true;
    state.notify = true;
    let Ok(text) = std::fs::read_to_string(settings_path()) else { return };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "size" => {
                if let Some((width, height)) = window_size(value) {
                    win.set_default_size(width, height);
                }
            }
            "maximized" if value == "true" => win.maximize(),
            "project" => state.pid = value.into(),
            "list" => state.list = value == "true",
            "appearance" => state.appearance = value.parse().unwrap_or(0),
            "shortcut" => state.shortcut = value == "true",
            "accent" => state.accent = value.into(),
            "sidebar" => state.sidebar = value != "false",
            "show" => value.chars().zip(state.show.iter_mut()).for_each(|(c, on)| *on = c != '0'),
            "swimlanes" => state.swimlanes = value.parse().ok().filter(|n| *n < 4).unwrap_or_default(),
            "backlog" => state.backlog_column = value != "false",
            "subtasks" => state.subtask_cards = value != "false",
            "dense" => state.dense = value == "true",
            "solid" => state.solid = value == "true",
            "done" => state.done_days = value.parse().unwrap_or(30),
            "notify" => state.notify = value != "false",
            "backup_files" => state.back_up_files = value != "false",
            "icon" => state.icon = value.into(),
            _ => {}
        }
    }
}

/// A desktop launch usually has no visible stderr. Keep the original store selected.
fn startup_error(application: &gtk::Application, path: &str, error: &str) {
    let window = gtk::ApplicationWindow::builder().application(application).title("Mugen").default_width(480).build();
    let body = ui::vbox(14);
    body.set_margin_top(24);
    body.set_margin_bottom(24);
    body.set_margin_start(24);
    body.set_margin_end(24);
    let title = gtk::Label::builder().label("Can’t open your data").xalign(0.0).build();
    title.add_css_class("title-2");
    body.append(&title);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(240)
        .child(
            &gtk::Label::builder()
                .label(format!("{path}\n\n{error}"))
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .selectable(true)
                .build(),
        )
        .build();
    body.append(&scroll);
    let actions = ui::hbox(8);
    actions.set_halign(gtk::Align::End);
    let quit = gtk::Button::with_label("Quit");
    let weak = window.downgrade();
    quit.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    actions.append(&quit);
    let retry = gtk::Button::with_label("Retry");
    retry.add_css_class("suggested-action");
    let weak = window.downgrade();
    retry.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade()
            && let Some(app) = window.application()
        {
            build(&app);
            window.close();
        }
    });
    actions.append(&retry);
    body.append(&actions);
    window.set_child(Some(&body));
    retry.grab_focus();
    window.present();
}

fn build(application: &gtk::Application) {
    let store_path = std::env::var("OPENBOARD_STORE")
        .ok()
        .filter(|path| !path.is_empty())
        .unwrap_or_else(openboard_core::cli::default_store);
    let store = match ProjectStore::open(store_path.clone()) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("mugen: {store_path}: {error}");
            startup_error(application, &store_path, &error.to_string());
            return;
        }
    };

    let win = gtk::ApplicationWindow::builder()
        .application(application)
        .title("Mugen")
        .default_width(1280)
        .default_height(800)
        .build();
    win.add_css_class("ob-ob");
    // A hidden title bar: the sidebar carries the window buttons and drags the window, as on the Mac.
    let no_title = ui::hbox(0);
    no_title.set_visible(false);
    win.set_titlebar(Some(&no_title));

    let root = ui::hbox(0);
    let sidebar = ui::vbox(0);
    sidebar.add_css_class("ob-sidebar");
    sidebar.set_size_request(240, -1);
    // Rows inside expand; without this the sidebar would share spare width with the page.
    sidebar.set_hexpand(false);
    let page = ui::vbox(0);
    page.set_hexpand(true);
    let panel = ui::vbox(0);
    panel.add_css_class("ob-panel");
    panel.set_hexpand(false);
    root.append(&sidebar);
    root.append(&page);
    root.append(&panel);
    let notice = ui::hbox(10);
    notice.add_css_class("ob-notice");
    notice.set_halign(gtk::Align::Center);
    notice.set_valign(gtk::Align::End);
    notice.set_visible(false);
    let over = gtk::Overlay::new();
    over.set_child(Some(&root));
    over.add_overlay(&notice);
    let stop = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    stop.set_halign(gtk::Align::Start);
    stop.set_valign(gtk::Align::End);
    stop.set_margin_start(16);
    stop.set_margin_bottom(16);
    over.add_overlay(&stop);
    win.set_child(Some(&over));

    let css = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        // Above the user's gtk.css: desktop themes installed there restyle every button otherwise.
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_USER + 1);
    }
    let system = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .filter(|schema| schema.has_key("color-scheme"))
        .map(|_| gio::Settings::new("org.gnome.desktop.interface"));

    let mut state = State::default();
    load_settings(&mut state, &win);
    assets::ensure_icon(&state.icon);
    // What a sync changes comes back through the check for other connections' writes below.
    let watcher = Watcher::start(store.clone(), store_path.clone(), |_| {});
    let sharing = SharingHub::new(store.clone(), store_path.clone());
    sharing.start_syncing();
    let app = Rc::new(App {
        portal: Default::default(),
        shortcut_status: ui::wrapped("", "dim small", 42),
        shortcut_switch: Default::default(),
        quick_window: Default::default(),
        agents: AgentHub::new(store.clone()),
        images: WebImages::new(store.clone(), store_path.clone()),
        sharing,
        github: Arc::new(GitHub::for_store(&store_path)),
        watcher,
        synced: RefCell::default(),
        creating: RefCell::default(),
        checking: RefCell::default(),
        drafts: RefCell::default(),
        store,
        store_path,
        win: win.clone(),
        sidebar,
        page,
        panel,
        st: RefCell::new(state),
        scroll: RefCell::default(),
        panel_key: RefCell::default(),
        preview: RefCell::default(),
        css,
        last_css: RefCell::default(),
        pending: Cell::new(false),
        notice,
        stop,
        notices: Cell::new(0),
        system,
    });

    if let Some(system) = &app.system {
        let a = app.clone();
        system.connect_changed(None, move |_, key| {
            if matches!(key, "color-scheme" | "accent-color") {
                a.refresh();
            }
        });
    }

    // What arrived about the open item while the window was behind others is read now.
    let a = app.clone();
    win.connect_is_active_notify(move |win| {
        if win.is_active() && a.st.borrow().inbox.unread > 0 {
            a.refresh();
        }
    });

    // The surface width, not the window's default size: a tiling compositor resizes without it.
    let a = app.clone();
    win.connect_realize(move |win| {
        let Some(surface) = win.surface() else { return };
        let a = a.clone();
        surface.connect_width_notify(move |surface| {
            let compact = surface.width() < 1100;
            if a.st.borrow().compact != compact {
                a.st.borrow_mut().compact = compact;
                a.refresh();
            }
        });
    });

    // A two-finger sideways swipe on the sidebar goes to the next project, once per swipe. A wheel
    // has no start or end, so each notch is one project.
    let swipe = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::HORIZONTAL);
    swipe.set_propagation_phase(gtk::PropagationPhase::Capture);
    let travelled = Rc::new(Cell::new(0.0));
    let reset = travelled.clone();
    swipe.connect_scroll_begin(move |_| reset.set(0.0));
    let a = app.clone();
    swipe.connect_scroll(move |swipe, dx, _| {
        let surface = swipe.unit() == gdk::ScrollUnit::Surface;
        let total: f64 = travelled.get() + dx;
        // NaN marks a swipe that already switched; it stays NaN until the next one begins.
        if surface && total.abs() > 90.0 {
            travelled.set(f64::NAN);
            a.step_project(total.signum() as i64);
        } else if surface {
            travelled.set(total);
        } else if dx != 0.0 {
            a.step_project(dx.signum() as i64);
        }
        glib::Propagation::Proceed
    });
    app.sidebar.add_controller(swipe);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let a = app.clone();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = mods.contains(gdk::ModifierType::ALT_MASK);
        let name = key.to_lower().name().map(|n| n.to_string()).unwrap_or_default();
        match (name.as_str(), ctrl, shift, alt) {
            ("k", true, false, false) => dialogs::palette(&a),
            ("l", true, false, false) => dialogs::links::show(&a),
            ("j", true, false, false) => a.unfold_selected(),
            ("h", true, false, false) => a.toggle_subtask_cards(),
            ("n", true, true, false) => dialogs::edit_project(&a, None),
            ("n", true, false, false) => dialogs::new_task(&a, None),
            ("n", true, false, true) => dialogs::quick::show(&a),
            ("o", true, false, false) => dialogs::edit_selected(&a),
            ("m", true, true, false) => dialogs::people::assign_selected_to_me(&a),
            ("a", true, true, false) => dialogs::people::assign_selected(&a),
            ("0", true, false, false) => a.go(View::Home),
            ("6", true, false, false) if !a.st.borrow().pid.is_empty() => a.go(View::Dependencies),
            ("7", true, false, false) => dialogs::planning::open(&a),
            ("j", true, true, false) => a.go(View::Agents),
            ("r", true, true, false) => a.show_activity(),
            ("v", true, true, false) => views::save(&a),
            ("b", true, true, false) => a.show_inbox(),
            ("q", true, true, false) => queue::add_selected(&a),
            ("l", true, true, false) => usage::set_limits(&a),
            ("y", true, true, false) => dialogs::review::show_selected(&a),
            ("s", true, false, false) => a.toggle_sidebar(),
            ("comma", true, false, false) => dialogs::settings(&a),
            ("e", true, true, false) => dialogs::export(&a, None),
            ("i", true, true, false) => dialogs::import(&a),
            ("bracketright", true, false, false) => a.move_selected(1),
            ("bracketleft", true, false, false) => a.move_selected(-1),
            ("Return", true, false, false) if comments::send_typed(&a) => {}
            ("Return", true, false, false) => a.done_selected(),
            ("Escape", false, false, false) if comments::leave_typed(&a) => {}
            ("Escape", false, false, false) if a.st.borrow().selected.is_some() => a.select(None),
            (digit, false, false, true) if matches!(digit, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") => {
                let index = digit.parse::<usize>().unwrap_or(1) - 1;
                let pid = a.st.borrow().projects.get(index).map(|p| p.id.clone());
                if let Some(pid) = pid {
                    a.open_project(&pid);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    win.add_controller(keys);

    // Agents write through their own connection; `data_version` moves only then. One cheap query a
    // second while the window exists, and a backup check once an hour.
    let a = app.clone();
    let ticks = Cell::new(0u32);
    glib::timeout_add_seconds_local(1, move || {
        // An agent whose terminal was closed can't write that down, and the time it runs moves on.
        let has_news = {
            let s = a.st.borrow();
            a.store.data_version().unwrap_or(0) != s.version
                || a.sharing.generation() != s.asked
                || runs::needs_watching(&s.runs) && (ticks.get().is_multiple_of(60) || runs::load(&a) != s.runs)
        };
        if has_news {
            a.refresh();
        }
        if ticks.get().is_multiple_of(queue::ASK_AGAIN) {
            // One that can't now, in a store that is busy say, asks again.
            let _ = a.agents.serve_queue();
        }
        // Soon after the start, and within a minute of waking up.
        if ticks.get() % 60 == 2 {
            reminders::tell(&a);
            usage::tell(&a);
            updates::look(&a);
        }
        if ticks.replace(ticks.get() + 1).is_multiple_of(3600) {
            a.back_up_if_due();
        }
        glib::ControlFlow::Continue
    });

    app.rebuild();
    let weak = Rc::downgrade(&app);
    win.connect_close_request(move |_| {
        if let Some(app) = weak.upgrade() {
            app.save_settings();
            app.portal.take();
            if let Some(w) = app.quick_window.upgrade() {
                w.close()
            }
        }
        glib::Propagation::Proceed
    });
    win.present();
    if app.st.borrow().shortcut {
        dialogs::shortcut(&app, true);
    }
    WINDOW.replace(Rc::downgrade(&app));
}

thread_local! {
    /// The window a link opens in.
    static WINDOW: RefCell<Weak<App>> = RefCell::default();
}

/// Brings the app that is open to the front, or opens it, with an invitation when there is one.
fn open(application: &gtk::Application, link: &str) {
    match application.active_window() {
        Some(window) => window.present(),
        None => build(application),
    }
    if link.is_empty() {
        return;
    }
    // Only shown: joining takes a click there.
    if let Some(app) = WINDOW.with_borrow(Weak::upgrade) {
        dialogs::share::join(&app, link);
    }
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // What a browser or a chat hands over when someone clicks an invitation.
    let link = args.first().filter(|first| args.len() == 1 && first.starts_with("mugen:")).cloned();
    if !args.is_empty() && link.is_none() {
        std::process::exit(openboard_core::cli::run(args));
    }
    // Flat fills and text need no GPU. Measured on an RTX 5060 with a 22-item board: the default
    // GPU renderer rests at 206 MB (46 MB of video memory, 0.5 % CPU), Cairo at 69 MB and 0.1 %.
    // `GSK_RENDERER=gl openboard` brings the GPU back.
    if std::env::var_os("GSK_RENDERER").is_none() {
        // Safe here: the first thing the process does, before GTK or any thread starts.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
    assets::load_font();
    // Every window, dialogs too, carries the app id, so the desktop file and window rules match.
    glib::set_prgname(Some("io.github.nanaagyei.Mugen"));
    let application = gtk::Application::builder().application_id("io.github.nanaagyei.Mugen").build();
    let invitation = gio::SimpleAction::new("open-link", Some(glib::VariantTy::STRING));
    let weak = application.downgrade();
    invitation.connect_activate(move |_, link| {
        if let (Some(application), Some(link)) = (weak.upgrade(), link.and_then(|link| link.str())) {
            open(&application, link);
        }
    });
    application.add_action(&invitation);
    // A click on a notification: a work item by its id, or the Inbox.
    let told = gio::SimpleAction::new("open-task", Some(glib::VariantTy::STRING));
    let weak = application.downgrade();
    told.connect_activate(move |_, id| {
        let (Some(application), Some(id)) = (weak.upgrade(), id.and_then(|id| id.str())) else { return };
        open(&application, "");
        if let Some(app) = WINDOW.with_borrow(Weak::upgrade) {
            inbox::open(&app, id);
        }
    });
    application.add_action(&told);
    let limits = gio::SimpleAction::new("show-agents", None);
    let weak = application.downgrade();
    limits.connect_activate(move |_, _| {
        let Some(application) = weak.upgrade() else { return };
        open(&application, "");
        if let Some(app) = WINDOW.with_borrow(Weak::upgrade) {
            app.go(View::Agents);
        }
    });
    application.add_action(&limits);
    for name in reminders::ACTIONS {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        let weak = application.downgrade();
        action.connect_activate(move |_, id| {
            let (Some(application), Some(id)) = (weak.upgrade(), id.and_then(|id| id.str())) else { return };
            // Finishing an item from its notification doesn't bring up a window that is open already.
            if name == "show-task" || application.active_window().is_none() {
                open(&application, "");
            }
            if let Some(app) = WINDOW.with_borrow(Weak::upgrade) {
                reminders::act(&app, name, id);
            }
        });
        application.add_action(&action);
    }
    if let Some(link) = &link
        && application.register(gio::Cancellable::NONE).is_ok()
        && application.is_remote()
    {
        // Mugen is open already: it shows the link, and this one is done.
        application.activate_action("open-link", Some(&link.to_variant()));
        if let Some(bus) = application.dbus_connection() {
            let _ = bus.flush_sync(gio::Cancellable::NONE);
        }
        return glib::ExitCode::SUCCESS;
    }
    let first = RefCell::new(link);
    application.connect_activate(move |application| open(application, &first.take().unwrap_or_default()));
    application.run_with_args::<&str>(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_moves_target_the_top_of_adjacent_lanes_and_stop_at_the_edges() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Keyboard moves".into()).unwrap();
        let lanes = store.lanes(project.id.clone()).unwrap();
        for lane in &lanes {
            store.create_task(lane.id.clone(), "First".into(), false).unwrap();
            store.create_task(lane.id.clone(), "Second".into(), false).unwrap();
        }
        let tasks = store.tasks(project.id).unwrap();
        let mut state = State { lanes, tasks, ..Default::default() };

        for (i, lane) in state.lanes.iter().enumerate() {
            let task = state.tasks.iter().find(|task| task.lane_id == lane.id).unwrap();
            state.selected = Some(task.id.clone());
            let target = |lane: &Lane| (task.id.clone(), lane.id.clone(), 0);
            assert_eq!(state.keyboard_move_target(1), state.lanes.get(i + 1).map(target));
            assert_eq!(state.keyboard_move_target(-1), state.lanes[..i].last().map(target));
        }
    }

    #[test]
    fn filter_assign_context_seeds_valid_module_and_labels() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Filtered".into()).unwrap();
        let bug = store.create_label(project.id.clone(), "Bug".into(), "red".into()).unwrap();
        let design = store.create_label(project.id.clone(), "Design".into(), "pink".into()).unwrap();
        let launch = store.create_module(project.id.clone(), "Launch".into(), String::new()).unwrap();
        let modules = vec![launch.clone()];
        let labels = vec![bug.clone(), design.clone()];

        // Empty filter -> nothing assigned
        let empty = Filter::default();
        assert_eq!(empty.assign_context(&modules, &labels), (None, vec![]));

        // Single label filter
        let single = Filter::label(&bug.id);
        assert_eq!(single.assign_context(&modules, &labels), (None, vec![bug.id.clone()]));

        // Multiple labels + module filter, ignoring stale IDs
        let combined = Filter {
            label_ids: vec![bug.id.clone(), design.id.clone(), "stale-label".into()],
            module_ids: vec![launch.id.clone()],
            ..Default::default()
        };
        assert_eq!(
            combined.assign_context(&modules, &labels),
            (Some(launch.id.clone()), vec![bug.id.clone(), design.id.clone()])
        );

        let stale_module = Filter::module("stale-module");
        assert_eq!(stale_module.assign_context(&modules, &labels), (None, vec![]));

        // End-to-end: apply_filter_to_task updates matching-project items and ignores other projects.
        let other = store.create_project("Other".into()).unwrap();
        let todo = store.lanes(project.id.clone()).unwrap().into_iter().find(|l| l.status == TaskStatus::Todo).unwrap();
        let other_todo =
            store.lanes(other.id.clone()).unwrap().into_iter().find(|l| l.status == TaskStatus::Todo).unwrap();

        let state = State {
            pid: project.id.clone(),
            filter: combined.clone(),
            modules: modules.clone(),
            labels: labels.clone(),
            ..Default::default()
        };

        let task = store.create_task(todo.id, "Filtered task".into(), false).unwrap();
        let (updated, errors) = apply_filter_to_task(&store, &state, task);
        assert!(errors.is_empty());
        assert_eq!(updated.module_id.as_deref(), Some(launch.id.as_str()));
        let expected_labels: HashSet<&str> = [bug.id.as_str(), design.id.as_str()].into_iter().collect();
        assert_eq!(updated.label_ids.iter().map(String::as_str).collect::<HashSet<_>>(), expected_labels);

        // One person's items, or no one's; a new item goes to the one person shown.
        let ben = store.add_member(project.id.clone(), "Ben".into()).unwrap();
        let bens = Filter { people: vec![ben.id.clone()], ..Filter::default() };
        let everyone = store.members(Some(project.id.clone())).unwrap();
        let state = State { pid: project.id.clone(), filter: bens.clone(), people: everyone, ..Default::default() };
        let (assigned, errors) = apply_filter_to_task(&store, &state, updated.clone());
        assert!(errors.is_empty() && assigned.assignee_id == Some(ben.id.clone()));
        let both = Filter { people: vec![ben.id, String::new()], ..Filter::default() };
        assert_eq!(both.assignee(&state.people), None);
        let project_id = project.id.clone();
        let stored = store.tasks(project.id).unwrap().into_iter().find(|t| t.id == updated.id).unwrap();
        assert_eq!(stored.module_id.as_deref(), Some(launch.id.as_str()));
        assert_eq!(stored.label_ids.iter().map(String::as_str).collect::<HashSet<_>>(), expected_labels);

        // The type and priority filters: what a new item has anyway when it passes, else the menu's first.
        assert_eq!(empty.start_as(), (TaskKind::Task, Priority::NoPriority));
        let urgent_bugs =
            Filter { kinds: vec![TaskKind::Bug], priorities: vec![Priority::Urgent], ..Filter::default() };
        let several = Filter {
            kinds: vec![TaskKind::Bug, TaskKind::Feature],
            priorities: vec![Priority::Low, Priority::NoPriority],
            ..Filter::default()
        };
        assert_eq!(several.start_as(), (TaskKind::Feature, Priority::NoPriority));
        let milder = Filter { priorities: vec![Priority::Low, Priority::High], ..Filter::default() };
        assert_eq!(milder.start_as(), (TaskKind::Task, Priority::High));
        let lane = updated.lane_id.clone();
        let state = State { pid: project_id.clone(), filter: urgent_bugs.clone(), ..Default::default() };
        let plain = store.create_task(lane, "Typed".into(), false).unwrap();
        let (typed, errors) = apply_filter_to_task(&store, &state, plain);
        assert!(errors.is_empty());
        assert_eq!((typed.kind, typed.priority), (TaskKind::Bug, Priority::Urgent));
        assert!(store.filter_tasks(Some(project_id), urgent_bugs).unwrap().contains(&typed.id));

        // Task in a different project is left untouched even with active filters.
        let other_task = store.create_task(other_todo.id, "Other task".into(), false).unwrap();
        let (other_updated, other_errors) = apply_filter_to_task(&store, &state, other_task);
        assert!(other_errors.is_empty());
        assert_eq!(other_updated.module_id, None);
        assert!(other_updated.label_ids.is_empty());
        let other_stored = store.tasks(other.id).unwrap().into_iter().find(|t| t.id == other_updated.id).unwrap();
        assert_eq!(other_stored.module_id, None);
        assert!(other_stored.label_ids.is_empty());
    }
}
