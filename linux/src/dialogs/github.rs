//! GitHub's windows: signing in, a project's repository, choosing the issues to import, and Start
//! Work. What talks to GitHub or Git runs on another thread (`work`), and the window it was asked
//! from shows the progress and what went wrong.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use openboard_core::github::app::{explain_github_problem, label_names, told};
use openboard_core::github::import::{self, INSTALL, Issue, Preview, Repository};
use openboard_core::github::{Account, DeviceCode, GitHub, Poll, SignIn, people, sync};
use openboard_core::{CoreError, Project, ProjectStore, TaskItem, worktree};

use super::{ask, modal};
use crate::{A, ui};

/// Text in these windows wraps at this many characters.
const WIDE: i32 = 52;

/// Runs `job` on another thread with a store of its own, since GitHub's work holds a store's one
/// connection across several calls, and hands the answer to `done` on the window's thread.
pub(crate) fn work<T: Send + 'static>(
    app: &A,
    job: impl FnOnce(&GitHub, &ProjectStore) -> Result<T, CoreError> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let (github, path) = (app.github.clone(), app.store_path.clone());
    glib::spawn_future_local(async move {
        let answer = gio::spawn_blocking(move || job(&github, &*ProjectStore::open(path)?)).await;
        done(match answer {
            Ok(answer) => answer.map_err(|error| error.to_string()),
            Err(_) => Err("Something went wrong. Try again.".into()),
        });
    });
}

/// A message of the core as the windows say it, and whether giving Mugen access would help.
pub(crate) fn plain(message: &str) -> (String, bool) {
    let problem = explain_github_problem(message);
    (problem.message, problem.needs_access)
}

/// Opens a web page. Without a browser to open it, says so and shows the address.
pub(crate) fn open_page(window: &impl IsA<gtk::Window>, url: &str) {
    let (window, url) = (window.clone().upcast::<gtk::Window>(), url.to_string());
    glib::spawn_future_local(async move {
        if gtk::UriLauncher::new(&url).launch_future(Some(&window)).await.is_err() {
            gtk::AlertDialog::builder()
                .message("Couldn’t open the browser")
                .detail(format!("Open this address yourself: {url}"))
                .modal(true)
                .build()
                .show(Some(&window));
        }
    });
}

pub(super) fn waiting(text: &str) -> gtk::Box {
    let row = ui::hbox(8);
    let spinner = gtk::Spinner::new();
    spinner.start();
    row.append(&spinner);
    row.append(&ui::lbl(text, "dim"));
    row
}

/// Empties `slot` when the window closes: the buttons in it hold on to what drew them, which holds
/// the window. An answer that comes later has nothing to show (`is_open`).
pub(super) fn clear_on_close(window: &gtk::Window, slot: &gtk::Box) {
    let slot = slot.clone();
    window.connect_close_request(move |_| {
        ui::clear(&slot);
        glib::Propagation::Proceed
    });
}

pub(super) fn is_open(window: &gtk::Window) -> bool {
    window.is_visible()
}

/// Whether signing in again is the way out of a failure.
fn needs_sign_in(message: &str) -> bool {
    explain_github_problem(message).needs_sign_in
}

/// The buttons of a state, at the right like the other windows' buttons.
pub(super) fn actions(buttons: Vec<gtk::Button>) -> gtk::Box {
    let row = ui::hbox(8);
    row.set_margin_top(6);
    row.append(&ui::spacer());
    for button in buttons {
        row.append(&button);
    }
    row
}

fn give_access(window: &gtk::Window, class: &str) -> gtk::Button {
    let window = window.downgrade();
    ui::text_button("Choose Repositories on GitHub…", class, move || {
        if let Some(window) = window.upgrade() {
            open_page(&window, INSTALL);
        }
    })
}

/// A message about something that failed, and the way to give access when that is what's missing.
fn problem(window: &gtk::Window, message: &str) -> gtk::Box {
    let slot = ui::vbox(8);
    let (text, access) = plain(message);
    slot.append(&ui::wrapped(&text, "problem", WIDE));
    if access {
        let give = give_access(window, "pill");
        give.set_halign(gtk::Align::Start);
        slot.append(&give);
    }
    slot
}

/// Syncs an item's project right away, so GitHub hears who has it now and not within a minute. What goes
/// wrong shows with the item and the project.
pub(crate) fn tell_soon(app: &A, task: &str) {
    let is_tied = app.st.borrow().issues.contains_key(task);
    let (a, id) = (app.clone(), task.to_string());
    if !is_tied {
        return;
    }
    work(
        app,
        move |github, store| {
            let task = store.task(id.clone())?.ok_or(CoreError::NotFound { id })?;
            let project = store.projects(false)?.into_iter().find(|project| project.id == task.project_id);
            project.map_or(Ok(()), |project| github.sync(store, &project, false).map(drop))
        },
        move |_| a.refresh(),
    );
}

/// What each sign-in sees, since only one of them reaches someone else's repository by itself.
const GH_SEES: &str = "Working in someone else’s repository? gh’s sign-in sees every repository you can open. Mugen’s \
                       own sees those whose owner installed its GitHub app.";

// ---- signing in ----

/// The Connect GitHub window. `done` runs once someone is signed in.
struct Connect {
    app: A,
    window: gtk::Window,
    slot: gtk::Box,
    /// The code being waited for (`expects`).
    round: Cell<u32>,
    done: Box<dyn Fn()>,
}

pub(crate) fn connect(app: &A, parent: &gtk::Window, done: impl Fn() + 'static) {
    let (window, body) = modal(app, "Connect GitHub", 420);
    window.set_transient_for(Some(parent));
    let slot = ui::vbox(12);
    body.append(&slot);
    let this =
        Rc::new(Connect { app: app.clone(), window: window.clone(), slot, round: Cell::new(0), done: Box::new(done) });
    clear_on_close(&window, &this.slot);
    this.start();
    window.present();
}

impl Connect {
    /// False for answers about an older code, and once the window is closed.
    fn expects(&self, round: u32) -> bool {
        self.round.get() == round && is_open(&self.window)
    }

    fn start(self: &Rc<Self>) {
        let round = self.round.get().wrapping_add(1);
        self.round.set(round);
        ui::clear(&self.slot);
        self.slot.append(&waiting("Asking GitHub for a code…"));
        let this = self.clone();
        work(
            &self.app,
            |github, _| github.begin(),
            move |answer| {
                if !this.expects(round) {
                    return;
                }
                match answer {
                    Ok(code) => this.show(Arc::new(code), round),
                    Err(error) => this.failed(&error),
                }
            },
        );
    }

    fn show(self: &Rc<Self>, code: Arc<DeviceCode>, round: u32) {
        ui::clear(&self.slot);
        self.slot.append(&ui::wrapped("Enter this code on GitHub to connect it to Mugen.", "", WIDE));
        let shown = ui::lbl(&code.code, "code");
        shown.set_ellipsize(gtk::pango::EllipsizeMode::None);
        shown.set_selectable(true);
        shown.set_focusable(false);
        shown.set_halign(gtk::Align::Center);
        self.slot.append(&shown);

        let row = ui::hbox(8);
        row.set_halign(gtk::Align::Center);
        let (clipboard, text) = (self.window.clipboard(), code.code.clone());
        let copy = gtk::Button::with_label("Copy Code");
        copy.add_css_class("ob-pill");
        copy.connect_clicked(move |button| {
            clipboard.set_text(&text);
            button.set_label("Copied");
        });
        row.append(&copy);
        let (window, url) = (self.window.downgrade(), code.url.clone());
        row.append(&ui::text_button("Open GitHub", "pill primary", move || {
            if let Some(window) = window.upgrade() {
                open_page(&window, &url);
            }
        }));
        self.slot.append(&row);
        let left = waiting("Waiting for you to enter it…");
        left.set_halign(gtk::Align::Center);
        self.slot.append(&left);
        self.slot.append(&ui::wrapped(GH_SEES, "dim small", WIDE));
        let this = self.clone();
        let gh = ui::text_button("Use gh’s Sign-In", "pill", move || this.use_gh());
        gh.set_halign(gtk::Align::Start);
        self.slot.append(&gh);
        let deadline = glib::monotonic_time() + code.expires_in as i64 * 1_000_000;
        self.wait(code.clone(), round, code.interval, deadline);
    }

    /// Asks again after `seconds`, until the code was entered, ran out, or the window closed.
    fn wait(self: &Rc<Self>, code: Arc<DeviceCode>, round: u32, seconds: u64, deadline: i64) {
        let this = self.clone();
        glib::timeout_add_seconds_local_once(seconds.clamp(1, 60) as u32, move || {
            if !this.expects(round) {
                return;
            }
            if glib::monotonic_time() >= deadline {
                return this.failed("The code expired before it was entered.");
            }
            let asked = code.clone();
            let app = this.app.clone();
            work(
                &app,
                move |github, _| github.poll(&asked),
                move |answer| {
                    if !this.expects(round) {
                        return;
                    }
                    match answer {
                        Ok(Poll::Waiting(seconds)) => this.wait(code, round, seconds, deadline),
                        Ok(Poll::SignedIn(_)) => this.finish(),
                        Err(error) => this.failed(&error),
                    }
                },
            );
        });
    }

    fn finish(&self) {
        self.window.close();
        (self.done)();
    }

    fn failed(self: &Rc<Self>, message: &str) {
        ui::clear(&self.slot);
        self.slot.append(&problem(&self.window, message));
        let (this, gh) = (self.clone(), self.clone());
        self.slot.append(&actions(vec![
            ui::button(
                &gtk::Label::new(Some("Use gh’s Sign-In")),
                "pill",
                "Use the GitHub command’s sign-in on this computer",
                move || gh.use_gh(),
            ),
            ui::text_button("Get a New Code", "pill primary", move || this.start()),
        ]));
    }

    fn use_gh(self: &Rc<Self>) {
        let round = self.round.get().wrapping_add(1);
        self.round.set(round);
        ui::clear(&self.slot);
        self.slot.append(&waiting("Asking the GitHub command…"));
        let this = self.clone();
        work(
            &self.app,
            |github, _| github.sign_in_with_gh(),
            move |answer| {
                if !this.expects(round) {
                    return;
                }
                match answer {
                    Ok(_) => this.finish(),
                    Err(error) => this.failed(&error),
                }
            },
        );
    }
}

/// GitHub's part of Settings: who is signed in, or Connect.
pub(super) fn account(app: &A, window: &gtk::Window) -> gtk::Box {
    let slot = ui::hbox(8);
    fill_account(app, window, &slot);
    slot
}

fn fill_account(app: &A, window: &gtk::Window, slot: &gtk::Box) {
    ui::clear(slot);
    slot.append(&waiting("Checking…"));
    let (a, weak, slot) = (app.clone(), window.downgrade(), slot.clone());
    work(
        app,
        |github, _| github.account(),
        move |account| {
            let Some(window) = weak.upgrade() else { return };
            ui::clear(&slot);
            let account = match account {
                Ok(account) => account,
                Err(error) => {
                    slot.append(&ui::wrapped(&error, "problem small", 40));
                    return;
                }
            };
            let again = {
                let (a, weak, slot) = (a.clone(), weak.clone(), slot.clone());
                move || {
                    if let Some(window) = weak.upgrade() {
                        fill_account(&a, &window, &slot);
                    }
                }
            };
            let Some(Account { login, sign_in }) = account else {
                slot.append(&ui::text_button("Connect…", "pill", move || connect(&a, &window, again.clone())));
                return;
            };
            let who = ui::lbl(&format!("Signed in as {login}"), "");
            who.set_hexpand(true);
            if sign_in == SignIn::Gh {
                who.set_tooltip_text(Some("With the GitHub command’s sign-in"));
            }
            slot.append(&who);
            let shown = slot.clone();
            slot.append(&ui::text_button("Disconnect", "pill", move || {
                let (a, slot, weak, again) = (a.clone(), shown.clone(), window.downgrade(), again.clone());
                ask(
                    &window,
                    "Disconnect GitHub?",
                    "Linked projects stop syncing until you connect again. Nothing is deleted, here or on GitHub.",
                    "Disconnect",
                    move || {
                        let (weak, slot, again) = (weak.clone(), slot.clone(), again.clone());
                        work(
                            &a,
                            |github, _| github.sign_out(),
                            move |answer| match (answer, weak.upgrade()) {
                                (Err(error), Some(window)) => {
                                    ui::clear(&slot);
                                    slot.append(&problem(&window, &error));
                                }
                                _ => again(),
                            },
                        );
                    },
                );
            }));
        },
    );
}

// ---- a project's repository ----

/// The GitHub window of a project: choosing its repository, then its sync, import, and Unlink.
struct Link {
    app: A,
    /// Nothing while a project is still to be made, of the repository that is chosen.
    project: RefCell<Option<Project>>,
    window: gtk::Window,
    slot: gtk::Box,
}

pub(crate) fn repository(app: &A, parent: Option<&gtk::Window>, project: &Project) {
    let (window, body) = modal(app, &format!("{} on GitHub", project.name), 460);
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    Rc::new(Link { app: app.clone(), project: RefCell::new(Some(project.clone())), window: window.clone(), slot })
        .show();
    window.present();
}

/// Makes a project of a repository: connect, choose it, then its issues.
pub(crate) fn add_project(app: &A) {
    let (window, body) = modal(app, "Add from GitHub", 460);
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    Rc::new(Link { app: app.clone(), project: RefCell::new(None), window: window.clone(), slot }).show();
    window.present();
}

/// The repositories the sign-in can reach, or `None` when nobody is signed in.
type Choices = Option<(Account, Vec<Repository>)>;

impl Link {
    /// Only for the steps after a repository was chosen: from then on there is one.
    fn project(&self) -> Project {
        self.project.borrow().clone().expect("a repository is chosen before its project is used")
    }

    fn show(self: &Rc<Self>) {
        let Some(project) = self.project.borrow().clone() else { return self.load() };
        match self.app.store.github_repository(&project.id) {
            Ok(Some(name)) => self.linked(&name, None),
            Ok(None) => self.load(),
            Err(error) => self.failed(&error.to_string()),
        }
    }

    fn failed(self: &Rc<Self>, message: &str) {
        ui::clear(&self.slot);
        self.slot.append(&problem(&self.window, message));
        let this = self.clone();
        self.slot.append(&actions(vec![if needs_sign_in(message) {
            ui::text_button("Connect Again…", "pill primary", move || this.connect())
        } else {
            ui::text_button("Try Again", "pill primary", move || this.show())
        }]));
    }

    fn connect(self: &Rc<Self>) {
        let this = self.clone();
        connect(&self.app, &self.window, move || this.show());
    }

    fn load(self: &Rc<Self>) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Loading your repositories…"));
        let this = self.clone();
        work(
            &self.app,
            |github, _| -> Result<Choices, CoreError> {
                let Some(account) = github.account()? else { return Ok(None) };
                Ok(Some((account, github.repositories()?)))
            },
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(None) => this.signed_out(),
                Ok(Some((account, found))) if found.is_empty() => this.nothing(&account),
                Ok(Some((account, found))) => this.choose(found, account.sign_in),
                Err(error) => this.failed(&error),
            },
        );
    }

    fn signed_out(self: &Rc<Self>) {
        ui::clear(&self.slot);
        let what = if self.project.borrow().is_some() {
            "Link this project to a repository to import its issues and keep both sides the same."
        } else {
            "Make a project of a repository, with its issues as work items, and keep both sides the same."
        };
        self.slot.append(&ui::wrapped(what, "", WIDE));
        self.slot.append(&ui::wrapped("Connect GitHub first. It takes a minute.", "dim", WIDE));
        let this = self.clone();
        self.slot.append(&actions(vec![ui::text_button("Connect GitHub…", "pill primary", move || this.connect())]));
    }

    fn nothing(self: &Rc<Self>, account: &Account) {
        ui::clear(&self.slot);
        self.slot.append(&ui::lbl("No repositories yet", "strong"));
        let this = self.clone();
        let again = ui::text_button("Check Again", "pill", move || this.load());
        if account.sign_in == SignIn::Gh {
            let text = format!("{} has no repositories on GitHub. Create one there, then check again.", account.login);
            self.slot.append(&ui::wrapped(&text, "dim", WIDE));
            self.slot.append(&actions(vec![again]));
            return;
        }
        self.slot.append(&ui::wrapped(
            "On GitHub, choose which repositories Mugen may use. It sees only the ones you pick. Then check again.",
            "dim",
            WIDE,
        ));
        self.slot.append(&actions(vec![again, give_access(&self.window, "pill primary")]));
    }

    fn choose(self: &Rc<Self>, found: Vec<Repository>, sign_in: SignIn) {
        ui::clear(&self.slot);
        self.slot.append(&ui::lbl("Choose a repository", "strong"));
        let search = gtk::Entry::new();
        search.set_placeholder_text(Some("Search repositories"));
        self.slot.append(&search);
        let list = ui::vbox(0);
        // Clear of the scrollbar, which is drawn over the list.
        list.set_margin_end(12);
        self.slot.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .min_content_height(240)
                .max_content_height(240)
                .build(),
        );
        let this = self.clone();
        let fill = Rc::new(move |query: &str| {
            ui::clear(&list);
            let query = query.trim().to_lowercase();
            let mut any = false;
            for repository in found.iter().filter(|r| r.name.to_lowercase().contains(&query)) {
                any = true;
                let row = ui::tab_stop(gtk::Orientation::Horizontal, 8);
                row.add_css_class("ob-lrow");
                let name = ui::lbl(&repository.name, "");
                name.set_hexpand(true);
                row.append(&name);
                if repository.private {
                    row.append(&ui::lbl("Private", "dim small"));
                }
                let (link, name) = (this.clone(), repository.name.clone());
                ui::on_click(&row, move || link.link(&name));
                list.append(&row);
            }
            if !any {
                let none = ui::lbl("No repository by that name.", "dim");
                none.set_margin_top(10);
                list.append(&none);
            }
        });
        fill("");
        search.connect_changed(move |search| fill(&search.text()));
        // gh's sign-in has no list of chosen repositories: there is nothing to add to it.
        if sign_in == SignIn::App {
            self.missing();
        }
        search.grab_focus();
    }

    /// What to do when a repository isn't in the list.
    fn missing(self: &Rc<Self>) {
        let text = "Is one missing? Choose it on GitHub if it’s yours. If it’s someone else’s, its owner has to \
                    install Mugen’s GitHub app, or you use gh’s sign-in, which sees all you can open.";
        self.slot.append(&ui::wrapped(text, "dim small", WIDE));
        let foot = ui::hbox(8);
        foot.append(&give_access(&self.window, "pill"));
        let clipboard = self.window.clipboard();
        let copy = gtk::Button::with_label("Copy Link for the Owner");
        copy.add_css_class("ob-pill");
        copy.connect_clicked(move |button| {
            clipboard.set_text(INSTALL);
            button.set_label("Copied");
        });
        foot.append(&copy);
        self.slot.append(&foot);
        let this = self.clone();
        let gh = ui::text_button("Use gh’s Sign-In", "pill", move || this.use_gh());
        gh.set_halign(gtk::Align::Start);
        self.slot.append(&gh);
    }

    fn use_gh(self: &Rc<Self>) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Asking the GitHub command…"));
        let this = self.clone();
        work(
            &self.app,
            |github, _| github.sign_in_with_gh(),
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(_) => this.load(),
                Err(error) => this.failed(&error),
            },
        );
    }

    /// Which issues come onto the board: every open one from now on, or some chosen by hand.
    fn bring_in(self: &Rc<Self>) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Looking at the open issues…"));
        let (this, project) = (self.clone(), self.project());
        work(
            &self.app,
            move |github, store| github.preview(store, &project, &[]),
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(preview) => this.which(&preview),
                Err(error) => this.failed(&error),
            },
        );
    }

    fn which(self: &Rc<Self>, preview: &Preview) {
        ui::clear(&self.slot);
        self.slot.append(&ui::lbl("Which issues do you want on the board?", "strong"));
        let now = preview.issues.len();
        let text = match now {
            0 => "No open issue is waiting to come in now. New ones can be added as they’re opened.".to_string(),
            _ => format!("{} can come in now, and new ones as they’re opened.", open_issues(now)),
        };
        self.slot.append(&ui::wrapped(&text, "", WIDE));
        let about = "Moving a work item to Done closes its issue for everyone. Deleting one here leaves the issue, and \
                     it doesn’t come back.";
        self.slot.append(&ui::wrapped(about, "dim small", WIDE));
        let (later, some, all) = (self.clone(), self.clone(), self.clone());
        let mut buttons = vec![ui::text_button("Not Now", "pill", move || later.show())];
        if now > 0 {
            buttons.push(ui::text_button("Choose Issues…", "pill", move || some.import()));
        }
        let title = if now == 0 { "Add New Issues" } else { "Add All of Them" };
        buttons.push(ui::text_button(title, "pill primary", move || {
            if all.app.act(people::set_adds_new(&all.app.store, &all.project().id, true)).is_some() {
                all.sync();
            }
        }));
        self.slot.append(&actions(buttons));
    }

    fn link(self: &Rc<Self>, name: &str) {
        ui::clear(&self.slot);
        self.slot.append(&waiting(&format!("Linking {name}…")));
        let (this, project, name) = (self.clone(), self.project.borrow().clone(), name.to_string());
        work(
            &self.app,
            move |github, store| match project {
                Some(project) => github.link(store, &project, &name).map(|_| project),
                None => github.add_project(store, &name),
            },
            move |answer| match answer {
                Ok(project) => {
                    let is_new = this.project.borrow_mut().replace(project.clone()).is_none();
                    if is_new {
                        this.app.open_project(&project.id);
                    }
                    this.app.refresh();
                    if is_open(&this.window) {
                        this.bring_in();
                    }
                }
                _ if !is_open(&this.window) => this.app.refresh(),
                Err(error) => this.failed(&error),
            },
        );
    }

    fn import(&self) {
        choose_issues(&self.app, &self.window, &self.project());
    }

    /// `said` is what the last Sync Now has to tell.
    fn linked(self: &Rc<Self>, name: &str, said: Option<Vec<String>>) {
        ui::clear(&self.slot);
        let head = ui::hbox(8);
        let title = ui::lbl(name, "strong");
        title.set_hexpand(true);
        head.append(&title);
        let (weak, url) = (self.window.downgrade(), format!("https://github.com/{name}"));
        head.append(&ui::text_button("Open on GitHub", "pill", move || {
            if let Some(window) = weak.upgrade() {
                open_page(&window, &url);
            }
        }));
        self.slot.append(&head);

        let failing = sync::problem(&self.app.store, &self.project().id).unwrap_or_default();
        let checked = self.app.last_sync(&self.project().id);
        if failing.is_empty() {
            let text = match checked {
                Some(at) => format!("Up to date. Last sync {}.", ui::stamp(at)),
                None => "Syncs about once a minute while Mugen is open.".into(),
            };
            self.slot.append(&ui::wrapped(&text, "dim", WIDE));
        } else {
            self.slot.append(&ui::lbl("Not syncing", "strong"));
            self.slot.append(&problem(&self.window, &failing));
            if needs_sign_in(&failing) {
                let this = self.clone();
                let connect = ui::text_button("Connect Again…", "pill", move || this.connect());
                connect.set_halign(gtk::Align::Start);
                self.slot.append(&connect);
            }
        }
        for line in said.into_iter().flatten() {
            self.slot.append(&ui::wrapped(&line, "dim small", WIDE));
        }

        if let Ok(now) = people::choices(&self.app.store, &self.project().id) {
            let adds = gtk::CheckButton::with_label("Add new issues by themselves");
            adds.set_active(now.adds_new);
            let this = self.clone();
            adds.connect_toggled(move |check| {
                if check.is_active() {
                    // Says first how many would come.
                    this.bring_in();
                } else {
                    this.app.act(people::set_adds_new(&this.app.store, &this.project().id, false));
                }
            });
            self.slot.append(&adds);
            let sends = gtk::CheckButton::with_label("Send edited titles and notes to GitHub");
            sends.set_active(now.sends_all);
            sends.set_tooltip_text(Some("Status, labels, and whether you have an issue are always sent."));
            let this = self.clone();
            sends.connect_toggled(move |check| {
                let set =
                    |this: &Rc<Self>, on| this.app.act(people::set_sends_all(&this.app.store, &this.project().id, on));
                if !check.is_active() {
                    set(&this, false);
                    return;
                }
                // What was kept here until now would go too.
                check.set_active(false);
                let this = this.clone();
                let detail = "Titles and notes you edited here replace those of the issues with the next sync. \
                              Everyone who can see the issues will see them.";
                ask(&this.window.clone(), "Send edited titles and notes to GitHub?", detail, "Send", move || {
                    set(&this, true);
                    this.show();
                });
            });
            self.slot.append(&sends);
        }

        let (unlink, import, sync) = (self.clone(), self.clone(), self.clone());
        self.slot.append(&actions(vec![
            ui::text_button("Unlink…", "pill", move || unlink.unlink()),
            ui::text_button("Import Issues…", "pill", move || import.import()),
            ui::text_button("Sync Now", "pill primary", move || sync.sync()),
        ]));
    }

    fn sync(self: &Rc<Self>) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Syncing with GitHub…"));
        let (this, project) = (self.clone(), self.project());
        work(
            &self.app,
            move |github, store| github.sync(store, &project, true),
            move |answer| {
                let said = answer.ok().map(|report| {
                    this.app.synced.borrow_mut().insert(this.project().id, glib::real_time() / 1000);
                    told(&report)
                });
                this.app.refresh();
                if !is_open(&this.window) {
                    return;
                }
                // What failed is kept with the project, so it is there the next time too.
                match this.app.store.github_repository(&this.project().id) {
                    Ok(Some(name)) => this.linked(&name, said),
                    _ => this.show(),
                }
            },
        );
    }

    fn unlink(self: &Rc<Self>) {
        let this = self.clone();
        ask(
            &self.window,
            "Unlink this repository?",
            "Work items and issues stop following each other. Nothing is deleted, here or on GitHub.",
            "Unlink",
            move || {
                if this.app.act(this.app.store.set_github_repository(&this.project().id, None)).is_some() {
                    this.app.synced.borrow_mut().remove(&this.project().id);
                    this.show();
                }
            },
        );
    }
}

// ---- import ----

/// The import window: the open issues with a box each, and a label to show only some.
struct Import {
    app: A,
    project: Project,
    window: gtk::Window,
    slot: gtk::Box,
    /// The window it was opened from, closed after an import so the board shows.
    parent: gtk::Window,
}

fn choose_issues(app: &A, parent: &gtk::Window, project: &Project) {
    let (window, body) = modal(app, "Import issues", 520);
    window.set_transient_for(Some(parent));
    let slot = ui::vbox(12);
    body.append(&slot);
    clear_on_close(&window, &slot);
    let this = Rc::new(Import {
        app: app.clone(),
        project: project.clone(),
        window: window.clone(),
        slot,
        parent: parent.clone(),
    });
    this.load();
    window.present();
}

fn open_issues(count: usize) -> String {
    if count == 1 { "1 open issue".into() } else { format!("{count} open issues") }
}

fn count(issues: usize) -> String {
    if issues == 1 { "1 Issue".into() } else { format!("{issues} Issues") }
}

/// The issues an import takes: those the label shows, without the ones unticked.
fn wanted(issues: &[Issue], label: Option<&str>, skipped: &HashSet<i64>) -> Vec<Issue> {
    issues.iter().filter(|issue| has(issue, label) && !skipped.contains(&issue.number)).cloned().collect()
}

fn has(issue: &Issue, label: Option<&str>) -> bool {
    label.is_none_or(|name| issue.labels.iter().any(|label| label.name == name))
}

impl Import {
    fn load(self: &Rc<Self>) {
        ui::clear(&self.slot);
        self.slot.append(&waiting("Loading the open issues…"));
        let (this, project) = (self.clone(), self.project.clone());
        work(
            &self.app,
            move |github, store| github.preview(store, &project, &[]),
            move |answer| match answer {
                _ if !is_open(&this.window) => {}
                Ok(preview) if preview.issues.is_empty() => this.nothing(&preview),
                Ok(preview) => this.choose(preview, HashSet::new(), None),
                Err(error) => this.failed(&error),
            },
        );
    }

    fn close(&self) -> gtk::Button {
        let weak = self.window.downgrade();
        ui::text_button("Close", "pill", move || {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        })
    }

    fn failed(self: &Rc<Self>, message: &str) {
        ui::clear(&self.slot);
        self.slot.append(&problem(&self.window, message));
        let this = self.clone();
        self.slot
            .append(&actions(vec![self.close(), ui::text_button("Try Again", "pill primary", move || this.load())]));
    }

    fn nothing(&self, preview: &Preview) {
        ui::clear(&self.slot);
        self.slot.append(&ui::lbl("Nothing to import", "strong"));
        let text = if preview.already_linked == 0 {
            format!("{} has no open issues. New work items can become issues from their panel.", preview.repository)
        } else {
            format!("Every open issue of {} is on a board already.", preview.repository)
        };
        self.slot.append(&ui::wrapped(&text, "dim", WIDE));
        self.slot.append(&actions(vec![self.close()]));
    }

    /// `skipped` and `label` are what was chosen before an import that failed.
    fn choose(self: &Rc<Self>, preview: Preview, skipped: HashSet<i64>, label: Option<String>) {
        ui::clear(&self.slot);
        let names = Rc::new(label_names(&preview.issues));
        let preview = Rc::new(preview);
        let skipped = Rc::new(RefCell::new(skipped));
        let label = Rc::new(RefCell::new(label));

        let head = ui::hbox(8);
        let all = gtk::CheckButton::with_label("All");
        head.append(&all);
        head.append(&ui::spacer());
        let mut options = vec!["Every label"];
        options.extend(names.iter().map(String::as_str));
        let filter = gtk::DropDown::from_strings(&options);
        filter.set_tooltip_text(Some("Show only issues with this label"));
        let at = label.borrow().as_ref().and_then(|chosen| names.iter().position(|name| name == chosen));
        filter.set_selected(at.map_or(0, |at| at as u32 + 1));
        filter.set_visible(!names.is_empty());
        head.append(&filter);
        self.slot.append(&head);

        let list = ui::vbox(0);
        // Clear of the scrollbar, which is drawn over the list.
        list.set_margin_end(12);
        self.slot.append(
            &gtk::ScrolledWindow::builder()
                .child(&list)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(360)
                .build(),
        );
        if preview.already_linked > 0 {
            let text = format!("Not listed because they are on a board already: {}", preview.already_linked);
            self.slot.append(&ui::lbl(&text, "dim small"));
        }

        let import = gtk::Button::new();
        import.add_css_class("ob-pill");
        import.add_css_class("ob-primary");
        // The button's count and the All box follow every tick; `quiet` keeps the All box from
        // answering when it is set from here.
        let quiet = Rc::new(Cell::new(false));
        let tally: Rc<dyn Fn()> = {
            let (preview, skipped, label) = (preview.clone(), skipped.clone(), label.clone());
            let (import, all, quiet) = (import.clone(), all.clone(), quiet.clone());
            Rc::new(move || {
                let label = label.borrow();
                let chosen = wanted(&preview.issues, label.as_deref(), &skipped.borrow()).len();
                let shown = preview.issues.iter().filter(|issue| has(issue, label.as_deref())).count();
                import.set_label(&format!("Import {}", count(chosen)));
                import.set_sensitive(chosen > 0);
                import.set_tooltip_text((chosen == 0).then_some("Tick at least one issue."));
                quiet.set(true);
                all.set_inconsistent(chosen > 0 && chosen < shown);
                all.set_active(chosen == shown);
                quiet.set(false);
            })
        };
        let fill: Rc<dyn Fn()> = {
            let (preview, skipped, label) = (preview.clone(), skipped.clone(), label.clone());
            let tally = tally.clone();
            Rc::new(move || {
                ui::clear(&list);
                for issue in preview.issues.iter().filter(|issue| has(issue, label.borrow().as_deref())) {
                    list.append(&issue_row(issue, &skipped, &tally));
                }
                tally();
            })
        };
        fill();
        let (shown, chosen, names) = (fill.clone(), label.clone(), names.clone());
        filter.connect_selected_notify(move |filter| {
            let at = (filter.selected() as usize).checked_sub(1);
            chosen.replace(at.and_then(|at| names.get(at).cloned()));
            shown();
        });
        let (issues, skip, chosen, quieted) = (preview.clone(), skipped.clone(), label.clone(), quiet);
        all.connect_toggled(move |all| {
            if quieted.get() {
                return;
            }
            for issue in issues.issues.iter().filter(|issue| has(issue, chosen.borrow().as_deref())) {
                if all.is_active() {
                    skip.borrow_mut().remove(&issue.number);
                } else {
                    skip.borrow_mut().insert(issue.number);
                }
            }
            fill();
        });

        let this = self.clone();
        import.connect_clicked(move |_| {
            this.import(&preview, skipped.borrow().clone(), label.borrow().clone());
        });
        import.set_valign(gtk::Align::Center);
        self.slot.append(&actions(vec![self.close(), import]));
    }

    fn import(self: &Rc<Self>, preview: &Preview, skipped: HashSet<i64>, label: Option<String>) {
        let issues = wanted(&preview.issues, label.as_deref(), &skipped);
        ui::clear(&self.slot);
        self.slot.append(&waiting(&format!("Importing {}…", count(issues.len()))));
        let (project, repository) = (self.project.clone(), preview.repository.clone());
        let this = self.clone();
        let again = Preview { issues: preview.issues.clone(), repository: repository.clone(), ..*preview };
        work(
            &self.app,
            move |_, store| import::import(store, &project, &repository, &issues),
            move |answer| match answer {
                Err(error) if !is_open(&this.window) => this.app.error(&plain(&error).0),
                Ok(_) if !is_open(&this.window) => this.app.refresh(),
                Ok(_) => {
                    // The windows under this one belong to choosing; the board is what comes next.
                    let mut open = Some(this.parent.clone());
                    this.window.close();
                    while let Some(window) = open.filter(|window| window != this.app.win.upcast_ref::<gtk::Window>()) {
                        open = window.transient_for();
                        window.close();
                    }
                    this.app.open_project(&this.project.id);
                }
                Err(error) => {
                    this.choose(again, skipped, label);
                    this.slot.prepend(&problem(&this.window, &error));
                }
            },
        );
    }
}

fn issue_row(issue: &Issue, skipped: &Rc<RefCell<HashSet<i64>>>, tally: &Rc<dyn Fn()>) -> gtk::CheckButton {
    let row = ui::hbox(8);
    row.append(&ui::lbl(&format!("#{}", issue.number), "dim"));
    let title = ui::lbl(&issue.title, "");
    title.set_hexpand(true);
    title.set_tooltip_text(Some(&issue.title));
    row.append(&title);
    if !issue.people.is_empty() {
        let who: Vec<String> = issue.people.iter().map(|login| format!("@{login}")).collect();
        let who = ui::lbl(&who.join(", "), "dim small");
        who.set_max_width_chars(18);
        who.set_tooltip_text(Some("Who has it on GitHub"));
        row.append(&who);
    }
    let labels: Vec<&str> = issue.labels.iter().map(|label| label.name.as_str()).collect();
    let labels = ui::lbl(&labels.join(", "), "dim small");
    labels.set_max_width_chars(20);
    row.append(&labels);
    let check = gtk::CheckButton::new();
    check.set_child(Some(&row));
    check.add_css_class("ob-lrow");
    check.set_active(!skipped.borrow().contains(&issue.number));
    let (skipped, tally, number) = (skipped.clone(), tally.clone(), issue.number);
    check.connect_toggled(move |check| {
        if check.is_active() {
            skipped.borrow_mut().remove(&number)
        } else {
            skipped.borrow_mut().insert(number)
        };
        tally();
    });
    check
}

// ---- Start Work ----

/// Asks for the branch's name, then makes it in a folder of its own.
pub(crate) fn start_work(app: &A, project: &Project, task: &TaskItem) {
    let name = match worktree::suggested_branch(&app.store, project, task) {
        Ok(name) => name,
        Err(error) => return app.error(&error.to_string()),
    };
    let (window, body) = modal(app, "Start work", 440);
    let about = "Makes a branch in a folder of its own, beside the project's folder, and moves the work item to In \
                 Progress. What you have open now stays as it is.";
    body.append(&ui::wrapped(about, "dim", WIDE));
    let branch = gtk::Entry::new();
    branch.set_text(&name);
    body.append(&super::field("Branch", &branch));
    let offline = gtk::CheckButton::with_label("Start from what is already here, without fetching");
    offline.set_tooltip_text(Some("For when you’re offline. The branch may miss the newest commits."));
    body.append(&offline);
    let status = ui::vbox(0);
    status.set_visible(false);
    body.append(&status);

    let go = Rc::new(RefCell::new(None::<gtk::Box>));
    let start = {
        let (app, project, id, weak) = (app.clone(), project.clone(), task.id.clone(), window.downgrade());
        let (branch, offline, status, go) = (branch.clone(), offline.clone(), status.clone(), go.clone());
        Rc::new(move || {
            // Return in the field and the button both come here; one at a time.
            let Some(row) = go.borrow().clone().filter(|row| row.is_sensitive()) else { return };
            row.set_sensitive(false);
            ui::clear(&status);
            status.set_visible(true);
            status.append(&waiting(if offline.is_active() {
                "Making the branch…"
            } else {
                "Getting the newest commits, then making the branch…"
            }));
            let (name, offline) = (branch.text().to_string(), offline.is_active());
            let (project, id) = (project.clone(), id.clone());
            let (a, weak, status) = (app.clone(), weak.clone(), status.clone());
            work(
                &app,
                move |_, store| {
                    let task = store.task(id.clone())?.ok_or(CoreError::NotFound { id })?;
                    worktree::start(store, &project, &task, Some(&name), offline)
                },
                move |answer| {
                    a.refresh();
                    let Some(window) = weak.upgrade() else { return };
                    match answer {
                        Ok(_) => window.close(),
                        Err(error) => {
                            row.set_sensitive(true);
                            ui::clear(&status);
                            status.append(&problem(&window, &error));
                        }
                    }
                },
            );
        })
    };
    let on_enter = start.clone();
    branch.connect_activate(move |_| on_enter());
    let row = super::buttons(&window, "Start Work", move || start());
    body.append(&row);
    go.replace(Some(row));
    window.connect_close_request(move |_| {
        go.take();
        glib::Propagation::Proceed
    });
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use openboard_core::github::import::Label;

    fn issue(number: i64, labels: &[&str]) -> Issue {
        let labels = labels.iter().map(|name| Label { name: name.to_string(), color: String::new() }).collect();
        let text = String::new;
        Issue {
            number,
            title: text(),
            body: text(),
            labels,
            people: Vec::new(),
            url: text(),
            updated_at: text(),
            closed: false,
        }
    }

    #[test]
    fn an_import_takes_what_is_shown_and_ticked() {
        let issues = [issue(1, &["bug"]), issue(2, &["docs", "bug"]), issue(3, &[])];
        let numbers = |label, skipped: &[i64]| -> Vec<i64> {
            wanted(&issues, label, &skipped.iter().copied().collect()).iter().map(|issue| issue.number).collect()
        };
        assert_eq!(numbers(None, &[]), [1, 2, 3]);
        assert_eq!(numbers(None, &[2]), [1, 3]);
        assert_eq!(numbers(Some("bug"), &[1]), [2]);
        assert_eq!(label_names(&issues), ["bug", "docs"]);
        assert_eq!((count(1), count(24)), ("1 Issue".into(), "24 Issues".into()));
    }
}
