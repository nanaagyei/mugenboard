//! The C ABI the Windows app (C#, `windows/src/OpenBoard.Core/Native.cs`) uses to reach the store.
//!
//! The Swift app goes through UniFFI. C# has no UniFFI generator that keeps up with it, so this is a
//! small, fixed C surface instead, with JSON as the wire format: every model already serializes with
//! serde, so a new store method needs one line in [`dispatch`] and nothing else changes shape.
//!
//! Safety rules, kept by every function here:
//! - No panic crosses the boundary: each entry point runs inside `catch_unwind` and reports a panic
//!   as an error value.
//! - Null pointers and strings that aren't UTF-8 are errors, never undefined behavior.
//! - Strings returned to the caller are owned by Rust and must go back through [`ob_string_free`];
//!   a store handle from [`ob_store_open`] goes back through [`ob_store_close`], once.
//!
//! A call answers `{"ok": <value>}` or `{"error": {"kind": "...", "message": "..."}}`. Kinds are
//! `storage`, `not_found`, `invalid_input`, `import` (the [`CoreError`] cases), and `bad_call` for a
//! method or argument the bridge doesn't know.
//!
//! Methods starting with `hub_` are the connector hub's, those with `github_` the GitHub hub's, and
//! those with `agent_` the agent hub's, those with `share_` the sharing hub's, and those with `quick_`
//! Quick Add's. Any call that can take a while goes through `job_start` with
//! `{"method", "args"}` instead, which answers at once ([`jobs`]).

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::agents::{AgentHub, AgentRun, agent_queue_notice};
use crate::connector::app::ConnectorHub;
use crate::error::CoreError;
use crate::github::app::{GitHubHub, explain_github_problem};
use crate::model::{
    AgentSession, Cycle, LinkKind, Module, NewProject, PinKind, Project, TaskItem, TaskLabel, TaskStatus,
};
use crate::people::{Member, Profile};
use crate::picture::note_gist;
use crate::quick;
use crate::share::app::{SharingHub, read_sharing_link, sharing_warning};
use crate::share::guide::sharing_guide;
use crate::store::ProjectStore;
use crate::transfer::ImportMode;
use crate::web_image::WebImages;

mod jobs;

use jobs::{Job, Jobs};

/// Bumped when a function here changes signature or a call changes meaning.
pub const ABI_VERSION: u32 = 1;

/// An open store, as the caller holds it.
pub struct StoreHandle {
    core: Core,
    jobs: Jobs,
}

/// What the calls reach; a job keeps a copy of its own.
#[derive(Clone)]
struct Core {
    store: Arc<ProjectStore>,
    hub: Arc<ConnectorHub>,
    github: Arc<GitHubHub>,
    agents: Arc<AgentHub>,
    sharing: Arc<SharingHub>,
    images: Arc<WebImages>,
}

impl StoreHandle {
    fn open(path: String) -> Result<StoreHandle, CoreError> {
        let store = ProjectStore::open(path.clone())?;
        let hub = ConnectorHub::new(Arc::clone(&store), path.clone());
        let github = GitHubHub::new(Arc::clone(&store), path.clone());
        let agents = AgentHub::new(Arc::clone(&store));
        let sharing = SharingHub::new(Arc::clone(&store), path.clone());
        let images = WebImages::new(Arc::clone(&store), path);
        Ok(StoreHandle { core: Core { store, hub, github, agents, sharing, images }, jobs: Jobs::default() })
    }

    fn call(&self, method: &str, args: &Value) -> Value {
        match method.strip_prefix("job_") {
            Some(op) => answer(self.job_call(op, args)),
            None => {
                if method == "hub_stop" {
                    self.jobs.finish();
                }
                self.core.call(method, args, &Job::default())
            }
        }
    }

    fn job_call(&self, op: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
        let a = Args(args);
        Ok(match op {
            "start" => {
                let (method, args) = (a.get::<String>("method")?, a.optional("args")?.unwrap_or(Value::Null));
                let core = self.core.clone();
                to_json(self.jobs.start(move |job| core.call(&method, &args, job)))
            }
            "state" => self.jobs.state(a.get("job")?),
            "cancel" => {
                self.jobs.cancel(a.get("job")?);
                Ok(json!(true))
            }
            _ => return Err(format!("Unknown job operation '{op}'.")),
        })
    }
}

impl Core {
    fn provider_call(&self, method: &str, args: &Value, job: &Job) -> Result<Result<Value, CoreError>, String> {
        let a = Args(args);
        Ok(match method {
            "ai_helpers" => to_json(self.store.planning_helpers(a.get("project")?)),
            "ai_plan" => to_json(self.store.plan_with_stop(
                a.get("project")?,
                a.get("provider")?,
                a.get("kind")?,
                a.get("source")?,
                a.get("input")?,
                &job.stop,
            )),
            "ai_plan_add" => to_json(self.store.add_plan(a.get("token")?, a.get("rows")?)),
            "ai_plan_undo" => to_json(self.store.undo_plan(a.get("token")?).map(|()| true)),
            "ai_providers" => to_json(self.store.ai_providers()),
            "ai_usage" => to_json(self.store.agent_usage(a.optional("day")?)),
            "ai_usage_limits" => to_json(self.store.set_agent_usage_limits(a.get("limits")?).map(|()| true)),
            "ai_usage_to_tell" => to_json(self.store.agent_usage_to_tell()),
            "ai_test" => to_json(self.store.ai_models(a.get("name")?, a.get("key")?, &job.stop)),
            "ai_add" => to_json(self.store.ai_save(a.get("name")?, a.get("key")?, a.get("model")?, &job.stop)),
            "ai_select" => to_json(self.store.ai_select(a.get("id")?, a.get("remove")?).map(|()| true)),
            _ => return Err("Unknown provider operation.".into()),
        })
    }
    fn call(&self, method: &str, args: &Value, job: &Job) -> Value {
        if method.starts_with("ai_") {
            return answer(self.provider_call(method, args, job));
        }
        if let Some(op) = method.strip_prefix("hub_") {
            answer(hub_call(&self.hub, op, args, job))
        } else if let Some(op) = method.strip_prefix("github_") {
            answer(github_call(&self.github, op, args))
        } else if let Some(op) = method.strip_prefix("agent_") {
            answer(agent_call(&self.agents, op, args))
        } else if let Some(op) = method.strip_prefix("share_") {
            answer(share_call(&self.sharing, op, args))
        } else if let Some(op) = method.strip_prefix("quick_") {
            answer(quick_call(&self.store, op, args))
        } else if method == "web_image" {
            answer(Args(args).get::<String>("url").map(|url| {
                Ok(match crate::web_image::address(&url) {
                    Some(url) => json!(self.images.look(url)),
                    None => json!({ "kind": "off" }),
                })
            }))
        } else {
            call(&self.store, method, args)
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ob_abi_version() -> u32 {
    ABI_VERSION
}

/// Opens or creates the store at `path`. Returns null and sets `*error` (when `error` isn't null) to
/// an owned message on failure.
///
/// # Safety
/// `path` must be null or a NUL-terminated string; `error` must be null or point to writable memory
/// for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ob_store_open(path: *const c_char, error: *mut *mut c_char) -> *mut StoreHandle {
    let opened = catch_unwind(|| {
        // SAFETY: the caller passes null or a NUL-terminated string.
        let path = unsafe { text(path) }.map_err(|message| CoreError::InvalidInput { message })?;
        StoreHandle::open(path)
    });
    let failure = match opened {
        Ok(Ok(handle)) => return Box::into_raw(Box::new(handle)),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "The store panicked while opening.".to_string(),
    };
    if !error.is_null() {
        // SAFETY: the caller passes null or a pointer to writable memory for one pointer.
        unsafe { *error = owned(failure) };
    }
    std::ptr::null_mut()
}

/// Closes a store from [`ob_store_open`]. Null is ignored.
///
/// # Safety
/// `handle` must be null or a handle from [`ob_store_open`] that hasn't been closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ob_store_close(handle: *mut StoreHandle) {
    if !handle.is_null() {
        // SAFETY: the handle came from `Box::into_raw` in `ob_store_open` and is closed once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(handle) })));
    }
}

/// Runs one store method with JSON arguments (an object, or null for none) and returns the JSON
/// answer described in the module docs. Never returns null.
///
/// # Safety
/// `handle` must be null or a live handle from [`ob_store_open`]; `method` and `arguments` must be
/// null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ob_store_call(
    handle: *const StoreHandle,
    method: *const c_char,
    arguments: *const c_char,
) -> *mut c_char {
    let answer = catch_unwind(AssertUnwindSafe(|| {
        if handle.is_null() {
            return bad_call("The store is not open.");
        }
        // SAFETY: a non-null handle is live, per the contract above.
        let handle = unsafe { &*handle };
        // SAFETY: the caller passes null or NUL-terminated strings.
        let (method, arguments) = match unsafe { (text(method), optional_text(arguments)) } {
            (Ok(method), Ok(arguments)) => (method, arguments),
            (Err(message), _) | (_, Err(message)) => return bad_call(&message),
        };
        let arguments = match arguments.map(|raw| serde_json::from_str::<Value>(&raw)).transpose() {
            Ok(value) => value.unwrap_or(Value::Null),
            Err(error) => return bad_call(&format!("The arguments are not JSON: {error}")),
        };
        handle.call(&method, &arguments)
    }))
    .unwrap_or_else(|_| panicked());
    owned(answer.to_string())
}

/// Frees a string this library returned. Null is ignored.
///
/// # Safety
/// `value` must be null or a string from this library that hasn't been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ob_string_free(value: *mut c_char) {
    if !value.is_null() {
        // SAFETY: the string came from `CString::into_raw` in `owned` and is freed once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { CString::from_raw(value) })));
    }
}

/// The store the app and the `openboard` command use when no other is given, for this platform.
#[unsafe(no_mangle)]
pub extern "C" fn ob_default_store_path() -> *mut c_char {
    owned(crate::cli::default_store_path().to_string_lossy().into_owned())
}

/// The agent guide (`openboard help`), for the app's Help menu.
#[unsafe(no_mangle)]
pub extern "C" fn ob_guide() -> *mut c_char {
    owned(crate::agent::guide().to_string())
}

/// Runs `method` on `store`: the same answer [`ob_store_call`] returns, as a value.
pub fn call(store: &Arc<ProjectStore>, method: &str, arguments: &Value) -> Value {
    answer(dispatch(store, method, arguments))
}

fn panicked() -> Value {
    json!({ "error": { "kind": "panic", "message": "The store panicked." } })
}

/// Runs `op` (a method without its `hub_`) on the connector hub the Mac app uses through UniFFI.
/// `job` is what stops it and sees how it goes. A secret goes in through `set` and never comes out.
fn hub_call(h: &ConnectorHub, op: &str, args: &Value, job: &Job) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    let id = || a.get::<String>("id");
    Ok(match op {
        "start" => Ok(json!(h.start())),
        "stop" => {
            h.stop();
            Ok(json!(true))
        }
        "generation" => Ok(json!(h.generation())),
        "github_checked" => Ok(json!(h.github_checked())),
        "list" => to_json(h.list()),
        "get" => to_json(h.get(id()?)),
        "project" => to_json(h.project(id()?, a.get("project_id")?)),
        "inspect" => to_json(h.inspect(a.get("folder")?)),
        "add" => to_json(h.add(a.get("folder")?)),
        "reset" => to_json(h.reset(id()?)),
        "remove" => to_json(h.remove(id()?)),
        "set" => {
            h.set_value(id()?, a.get("key")?, a.optional("value_json")?, a.optional("project_id")?).map(|_| json!(true))
        }
        "enable" => h.set_enabled(id()?, a.get("enabled")?, a.optional("project_id")?).map(|_| json!(true)),
        "every" => h.set_every(id()?, a.optional("every")?).map(|_| json!(true)),
        "run" => h.run_now(id()?).map(|_| json!(true)),
        "cancel" => {
            h.stop_run(id()?);
            Ok(json!(true))
        }
        "check" => to_json(h.check_until(&id()?, &job.stop)),
        "options" => to_json(h.options_until(&id()?, a.get("name")?, &job.stop)),
        "action" => {
            to_json(h.run_action_until(&id()?, a.get("action")?, a.optional("input")?, &job.stop, |line| job.saw(line)))
        }
        "log" => to_json(h.log(id()?)),
        _ => return Err(format!("Unknown connector operation '{op}'.")),
    })
}

/// Runs `op` (a method without its `github_`) on the GitHub hub the Mac app uses through UniFFI. All
/// but `access_url` and the last five reach GitHub, the password store, or Git: `job_start` is for those. The sign-in
/// never comes out, only who it is.
fn github_call(h: &GitHubHub, op: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    let project = || a.get::<String>("project_id");
    let task = || a.get::<String>("task_id");
    Ok(match op {
        "access_url" => Ok(json!(h.access_url())),
        "account" => to_json(h.account()),
        "begin_sign_in" => to_json(h.begin_sign_in()),
        "poll_sign_in" => to_json(h.poll_sign_in()),
        "sign_in_with_gh" => h.sign_in_with_gh().map(|_| json!(true)),
        "sign_out" => h.sign_out().map(|_| json!(true)),
        "repositories" => to_json(h.repositories()),
        "link" => h.link(project()?, a.get("repository")?).map(|_| json!(true)),
        "add_project" => to_json(h.add_project(a.get("repository")?)),
        "preview" => to_json(h.preview(project()?)),
        "import" => to_json(h.import_issues(project()?, a.get("numbers")?)),
        "sync" => to_json(h.sync_now(project()?)),
        "set_adds_new" => h.set_adds_new(project()?, a.get("on")?).map(|_| json!(true)),
        "set_sends_all" => h.set_sends_all(project()?, a.get("on")?).map(|_| json!(true)),
        "assign_me" => to_json(h.assign_me(task()?, a.get("join")?)),
        "send_words" => h.send_words(task()?).map(|_| json!(true)),
        "use_github_words" => h.use_github_words(task()?).map(|_| json!(true)),
        "create_issue" => h.create_issue(task()?).map(|_| json!(true)),
        "start_work" => to_json(h.start_work(task()?, a.get("branch")?, a.get("offline")?)),
        "suggested_branch" => to_json(h.suggested_branch(task()?)),
        "unlink" => h.unlink(project()?).map(|_| json!(true)),
        "links" => {
            let mut links = serde_json::Map::new();
            for id in a.get::<Vec<String>>("project_ids")? {
                match h.repository_link(id.clone()) {
                    Ok(Some(link)) => drop(links.insert(id, json!(link))),
                    Ok(None) => {}
                    Err(error) => return Ok(Err(error)),
                }
            }
            Ok(Value::Object(links))
        }
        "tasks" => to_json(h.tasks(a.get("project_ids")?)),
        "explain" => Ok(json!(explain_github_problem(&a.get::<String>("message")?))),
        _ => return Err(format!("Unknown GitHub operation '{op}'.")),
    })
}

/// Runs `op` (a method without its `share_`) on the sharing hub the Mac app uses through UniFFI. From
/// `check` on they run Git or ask a relay, and read the password store: `job_start` is for those. No key comes out; the
/// link of an invitation does, since a person passes it on.
fn share_call(h: &SharingHub, op: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    let project = || a.get::<String>("project_id");
    Ok(match op {
        "warning" => Ok(json!(sharing_warning())),
        "guide" => Ok(json!(sharing_guide())),
        "read_link" => to_json(read_sharing_link(&a.get::<String>("link")?)),
        "start_syncing" => {
            h.start_syncing();
            Ok(json!(true))
        }
        "generation" => Ok(json!(h.generation())),
        "projects" => to_json(h.projects()),
        "people" => to_json(h.people(project()?)),
        "requests" => to_json(h.requests(project()?)),
        "what_is_shared" => to_json(h.what_is_shared(project()?)),
        "place" => to_json(h.place(project()?)),
        "clashes" => to_json(h.clashes(a.get("task_id")?)),
        "settle_clash" => h.settle_clash(a.get("task_id")?, a.get("field")?, a.get("swap")?).map(|_| json!(true)),
        "check" => h.check(a.get("address")?).map(|_| json!(true)),
        "share" => h.share(project()?, a.get("address")?).map(|_| json!(true)),
        "check_relay" => h.check_relay(a.get("address")?, a.get("password")?).map(|_| json!(true)),
        "share_relay" => h.share_relay(project()?, a.get("address")?, a.get("password")?).map(|_| json!(true)),
        "invite" => to_json(h.invite(project()?, a.get("for_me")?)),
        "cancel_invitation" => h.cancel_invitation(project()?, a.get("invitation")?).map(|_| json!(true)),
        "join" => to_json(h.join(a.get("link")?)),
        "look" => to_json(h.look(project()?)),
        "let_in" => h.let_in(project()?, a.get("code")?, a.optional("member")?).map(|_| json!(true)),
        "remove" => h.remove(project()?, a.get("person")?).map(|_| json!(true)),
        "set_owner" => h.set_owner(project()?, a.get("person")?, a.get("owner")?).map(|_| json!(true)),
        "sync" => h.sync(a.get("number")?).map(|_| json!(true)),
        "leave" => h.leave(project()?, a.get("delete")?).map(|_| json!(true)),
        "stop_here" => h.stop_here(project()?, a.get("delete")?).map(|_| json!(true)),
        "forget_request" => h.forget_request(a.get("number")?).map(|_| json!(true)),
        _ => return Err(format!("Unknown sharing operation '{op}'.")),
    })
}

/// Runs `op` (a method without its `agent_`) on the agent hub the Mac app uses through UniFFI. `find`,
/// `brief`, `start`, `resume`, `run_files`, and all from `run_checks` to `discard` start programs or ask Git:
/// `job_start` is for those. `start`, `resume`, and the three answers to a review are only for what
/// the person just did in the window.
fn agent_call(h: &AgentHub, op: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    let id = || a.get::<String>("id");
    let project = || a.get::<String>("project_id");
    let run = || a.get::<String>("run_id");
    Ok(match op {
        "find" => to_json(h.find(a.get("again")?)),
        "profiles" => to_json(h.profiles()),
        "save_profile" => to_json(h.save_profile(a.get("profile")?)),
        "remove_profile" => h.remove_profile(id()?).map(|_| json!(true)),
        "default" => to_json(h.default_agent()),
        "set_default" => h.set_default_agent(a.optional("id")?).map(|_| json!(true)),
        "project" => to_json(h.project_agent(project()?)),
        "set_project" => h.set_project_agent(project()?, a.optional("id")?).map(|_| json!(true)),
        "suggested" => to_json(h.suggested_agent(project()?)),
        "terminal" => to_json(h.terminal()),
        "set_terminal" => h.set_terminal(a.get("terminal")?).map(|_| json!(true)),
        "offers_start" => to_json(h.offers_start()),
        "set_offers_start" => h.set_offers_start(a.get("offers")?).map(|_| json!(true)),
        "project_brief" => to_json(h.project_brief(project()?)),
        "set_project_brief" => h.set_project_brief(project()?, a.get("lines")?).map(|_| json!(true)),
        "project_checks" => to_json(h.project_checks(project()?)),
        "set_project_checks" => h.set_project_checks(project()?, a.get("lines")?).map(|_| json!(true)),
        "brief" => to_json(h.brief(a.get("task_id")?, a.get("agent")?, a.get("branch")?)),
        "start" => h.start(a.get("start")?).map(|_| json!(true)),
        // With the first words of what each said last, which is what a card has room for.
        "runs" => h.runs(a.optional("task_id")?).map(|runs| {
            let shown = |run: &AgentRun| {
                let mut shown = json!(run);
                let words = if run.summary.is_empty() { &run.note } else { &run.summary };
                shown["gist"] = json!(note_gist(words.clone()));
                shown
            };
            runs.iter().map(shown).collect()
        }),
        "run_files" => to_json(h.run_files(run()?)),
        "resume" => h.resume(run()?).map(|_| json!(true)),
        "stop" => h.stop(run()?).map(|_| json!(true)),
        "run_checks" => h.run_checks(run()?, a.get("by_hand")?).map(|_| json!(true)),
        "review" => to_json(h.review(run()?)),
        "review_file" => to_json(h.review_file(run()?, a.get("path")?)),
        "accept" => to_json(h.accept(run()?, a.optional("message")?)),
        "ask_for_changes" => h.ask_for_changes(run()?, a.get("comment")?).map(|_| json!(true)),
        "discard" => h.discard(run()?).map(|_| json!(true)),
        "queue" => to_json(h.queue()),
        "queue_notice" => Ok(json!(agent_queue_notice())),
        "queue_serve" => to_json(h.serve_queue()),
        "queue_add" => h.queue_add(a.get("task_ids")?, a.optional("agent")?).map(|_| json!(true)),
        "queue_candidates" => to_json(h.queue_candidates(a.get("module_id")?)),
        "queue_remove" => h.queue_remove(a.get("task_id")?).map(|_| json!(true)),
        "queue_move" => h.queue_move(a.get("task_id")?, a.get("index")?).map(|_| json!(true)),
        "queue_go" => h.queue_go().map(|_| json!(true)),
        "queue_pause" => h.queue_pause().map(|_| json!(true)),
        "queue_limits" => h.set_queue_limits(a.get("limits")?).map(|_| json!(true)),
        "queue_stop_all" => h.queue_stop_all().map(|_| json!(true)),
        _ => return Err(format!("Unknown agent operation '{op}'.")),
    })
}

/// Quick Add. `read` says what a line means and on which `day`; `add` takes the same line, day, and
/// `literal` (the byte offsets of the words kept as text) and saves exactly that, after midnight too.
fn quick_call(store: &Arc<ProjectStore>, op: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    let line: String = a.get("line")?;
    let literal: Vec<usize> = a.get("literal")?;
    Ok(match op {
        "read" => {
            let day = quick::today();
            quick::parse(store, &line, &day, &literal).map(|draft| {
                let mut read = json!(draft);
                read["day"] = json!(day);
                read
            })
        }
        "add" => {
            let (day, top): (String, bool) = (a.get("day")?, a.get("top")?);
            quick::parse(store, &line, &day, &literal).and_then(|draft| quick::create_at(store, draft, top))
        }
        _ => return Err(format!("Unknown quick add operation '{op}'.")),
    })
}

fn answer(result: Result<Result<Value, CoreError>, String>) -> Value {
    match result {
        Ok(Ok(value)) => json!({ "ok": value }),
        Ok(Err(error)) => {
            let kind = match &error {
                CoreError::Storage { .. } => "storage",
                CoreError::NotFound { .. } => "not_found",
                CoreError::InvalidInput { .. } => "invalid_input",
                CoreError::Import { .. } => "import",
            };
            json!({ "error": { "kind": kind, "message": error.to_string() } })
        }
        Err(message) => bad_call(&message),
    }
}

/// The outer `Result` is a bad call (unknown method, missing or malformed argument); the inner one is
/// the store's own answer.
fn dispatch(store: &ProjectStore, method: &str, args: &Value) -> Result<Result<Value, CoreError>, String> {
    let a = Args(args);
    Ok(match method {
        "project_repository" => to_json(store.project_repository(a.get("project_id")?).map(Option::unwrap_or_default)),
        "set_project_repository" => to_json(store.set_project_repository(a.get("project_id")?, a.get("path")?)),
        "commit_details" => to_json(store.commit_details(a.get("project_id")?, a.get("id")?)),
        "update_task_preserving_commit" => {
            to_json(store.update_task_fields(a.get("task")?, false, args["task"].get("repeat_rule").is_some()))
        }
        "set_task_commit" => {
            let base: TaskItem = a.get("task")?;
            let mut edited = base.clone();
            edited.commit_id = a.get("commit_id")?;
            if edited.commit_id != base.commit_id {
                edited.commit_date = None;
            }
            to_json(store.update_task_from(base, edited))
        }
        "projects" => to_json(store.projects(a.get("include_archived")?)),
        "create_project" => to_json(store.create_project(a.get("name")?)),
        "create_project_from" => to_json(store.create_project_from(a.get::<NewProject>("draft")?)),
        // A key being typed, before there is a project to save it on.
        "check_project_key" => to_json(crate::model::normalized_key(&a.get::<String>("key")?)),
        "suggest_project_key" => to_json(store.suggest_project_key(a.get("name")?)),
        "rename_project" => to_json(store.rename_project(a.get("id")?, a.get("name")?)),
        "update_project" => to_json(store.update_project(a.get::<Project>("project")?)),
        "save_project_labels" => {
            to_json(store.save_project_labels(a.get("project")?, a.get("edits")?, a.get("deleted")?))
        }
        "save_project_settings" => to_json(store.save_project_settings(
            a.get::<Project>("project")?,
            a.get::<Vec<TaskLabel>>("labels")?,
            a.get("new_label_name")?,
            a.get("new_label_color")?,
            a.get("repository")?,
        )),
        "move_project" => to_json(store.move_project(a.get("id")?, a.get("index")?)),
        "set_project_archived" => to_json(store.set_project_archived(a.get("id")?, a.get("archived")?)),
        "delete_project" => to_json(store.delete_project(a.get("id")?)),

        "labels" => to_json(store.labels(a.get("project_id")?)),
        "create_label" => to_json(store.create_label(a.get("project_id")?, a.get("name")?, a.get("color")?)),
        "update_label" => to_json(store.update_label(a.get::<TaskLabel>("label")?)),
        "delete_label" => to_json(store.delete_label(a.get("id")?)),
        "set_task_labels" => to_json(store.set_task_labels(a.get("task_id")?, a.get("label_ids")?)),

        "profile" => to_json(store.profile()),
        "set_profile" => to_json(store.set_profile(a.get::<Profile>("profile")?)),
        "members" => to_json(store.members(a.optional("project_id")?).map(|members| {
            // `is_me` is left out of JSON everywhere else, where it would tell others.
            members
                .into_iter()
                .map(|member| {
                    let is_me = member.is_me;
                    let mut value = json!(member);
                    value["is_me"] = json!(is_me);
                    value
                })
                .collect::<Vec<_>>()
        })),
        "add_member" => to_json(store.add_member(a.get("project_id")?, a.get("name")?)),
        "update_member" => to_json(store.update_member(a.get::<Member>("member")?)),
        "remove_member" => to_json(store.remove_member(a.get("id")?)),
        "return_member" => to_json(store.return_member(a.get("id")?)),
        "set_me" => to_json(store.set_me(a.get("member_id")?)),
        "set_assignee" => to_json(store.set_assignee(a.get("task_id")?, a.get("member_id")?)),
        "assign_to_me" => to_json(store.assign_to_me(a.get("task_id")?)),
        "my_tasks" => to_json(store.my_tasks()),
        "news" => to_json(store.news(a.get("project_id")?)),
        "see_news" => store.see_news(a.get("project_id")?, a.get("through")?).map(|_| json!(true)),
        "see_task" => store.see_task(a.get("task_id")?).map(|_| json!(true)),
        "comments" => to_json(store.comments(a.get("task_id")?)),
        "add_comment" => to_json(store.add_comment(a.get("task_id")?, a.get("text")?)),
        "mention_choices" => to_json(store.mention_choices(a.get("project_id")?, a.get("before")?)),
        "edit_comment" => to_json(store.edit_comment(a.get("id")?, a.get("text")?)),
        "delete_comment" => store.delete_comment(a.get("id")?).map(|_| json!(true)),
        "inbox" => to_json(store.inbox()),
        "see_inbox" => store.see_inbox(a.get("through")?).map(|_| json!(true)),
        "see_inbox_entry" => store.see_inbox_entry(a.get("id")?).map(|_| json!(true)),
        "inbox_to_tell" => to_json(store.inbox_to_tell()),
        "filter_tasks" => to_json(store.filter_tasks(a.get("project_id")?, a.get("filter")?)),
        "views" => to_json(store.views(a.get("project_id")?)),
        "view_tasks" => to_json(store.view_tasks(a.get("id")?)),
        "save_view" => to_json(store.save_view(a.get("view")?)),
        "delete_view" => store.delete_view(a.get("id")?).map(|_| json!(true)),
        "move_view" => store.move_view(a.get("id")?, a.get("index")?).map(|_| json!(true)),
        "update_state" => to_json(store.update_state()),
        "web_images_allowed" => to_json(store.web_images_allowed()),
        "allow_web_images" => store.allow_web_images(a.get("allowed")?).map(|_| json!(true)),
        "note_pictures" => Ok(json!(crate::picture::note_pictures(a.get("notes")?))),
        "allow_update_checks" => store.allow_update_checks(a.get("allowed")?).map(|_| json!(true)),
        "update_check_is_due" => to_json(store.update_check_is_due()),
        // It waits for the network: through `job_start`.
        "check_for_update" => to_json(store.check_for_update()),
        "hide_update" => store.hide_update(a.get("version")?).map(|_| json!(true)),
        "reminder_settings" => to_json(store.reminder_settings()),
        "set_reminder_settings" => store.set_reminder_settings(a.get("settings")?).map(|_| json!(true)),
        "task_reminder" => to_json(store.task_reminder(a.get("task_id")?)),
        "set_task_reminder" => store.set_task_reminder(a.get("reminder")?).map(|_| json!(true)),
        "remove_task_reminder" => store.remove_task_reminder(a.get("task_id")?).map(|_| json!(true)),
        "reminders_to_tell" => to_json(store.reminders_to_tell()),
        "postpone_task" => to_json(store.postpone_task(a.get("id")?)),
        "activity" => to_json(store.activity(
            a.get("project_id")?,
            a.optional("member_id")?,
            a.optional("before")?,
            a.get("limit")?,
        )),

        "lanes" => to_json(store.lanes(a.get("project_id")?)),
        "create_lane" => {
            to_json(store.create_lane(a.get("project_id")?, a.get("name")?, a.get::<TaskStatus>("status")?))
        }
        "rename_lane" => to_json(store.rename_lane(a.get("id")?, a.get("name")?)),
        "set_lane_status" => to_json(store.set_lane_status(a.get("id")?, a.get::<TaskStatus>("status")?)),
        "move_lane" => to_json(store.move_lane(a.get("id")?, a.get("index")?)),
        "delete_lane" => to_json(store.delete_lane(a.get("id")?, a.get("move_tasks_to")?)),

        "tasks" => to_json(store.tasks(a.get("project_id")?)),
        "create_task" => to_json(store.create_task_with_parent(
            a.get("lane_id")?,
            a.get("title")?,
            a.get("at_top")?,
            a.optional("parent_id")?,
        )),
        "update_task" => {
            // Older clients (including the Windows UI) do not serialize commit fields.
            // Omission preserves the stored reference; explicit null still unlinks it.
            let update_commit = args.get("task").and_then(|task| task.get("commit_id")).is_some();
            to_json(store.update_task_fields(
                a.get::<TaskItem>("task")?,
                update_commit,
                args["task"].get("repeat_rule").is_some(),
            ))
        }
        "update_task_from" => to_json(store.update_task_from(a.get::<TaskItem>("base")?, a.get::<TaskItem>("task")?)),
        "move_task" => to_json(store.move_task(a.get("id")?, a.get("lane_id")?, a.get("index")?)),
        "set_task_status" => to_json(store.set_task_status(a.get("id")?, a.get::<TaskStatus>("status")?)),
        "delete_task" => to_json(store.delete_task(a.get("id")?)),
        "archive_task" => to_json(store.archive_task(a.get("id")?)),
        "restore_task" => to_json(store.restore_task(a.get("id")?)),
        "claim_task" => to_json(store.claim_task(
            a.get("id")?,
            a.get("agent")?,
            a.optional("claim")?,
            a.optional("force")?.unwrap_or(false),
        )),
        "release_task" => to_json(store.release_task(a.get("id")?, a.optional("agent")?, a.optional("claim")?)),
        "set_agent_session" => to_json(store.set_agent_session(
            a.get("id")?,
            a.get::<AgentSession>("session")?,
            a.optional("agent")?,
            a.optional("claim")?,
        )),
        "archived_tasks" => to_json(store.archived_tasks(a.get("project_id")?)),
        "task_history" => to_json(store.task_history(a.get("task_id")?)),
        "restore_change" => to_json(store.restore_change(a.get("change")?)),
        "subtasks" => to_json(store.subtasks(a.get("task_id")?)),
        "open_subtasks" => to_json(store.open_subtasks(a.get("task_id")?)),
        "close_subtasks" => to_json(store.close_subtasks(a.get("task_id")?)),
        "dependencies" => to_json(store.dependencies(
            a.get("project_id")?,
            a.get("action")?,
            a.get("x")?,
            a.get("y")?,
            a.get("width")?,
            a.get("height")?,
        )),
        "repeat_choices" => to_json(Ok(crate::repeat::repeat_choices(a.optional("current")?))),
        "open_steps" => to_json(Ok(crate::checklist::open_steps(a.get("notes")?))),
        "subtask_from_step" => to_json(store.subtask_from_step(
            a.get("task_id")?,
            crate::checklist::ChecklistStep { line: a.get("line")?, text: a.get("text")? },
        )),
        "waiting_parents" => to_json(store.waiting_parents()),
        "parts_finished" => to_json(store.parts_finished(a.get("waiting_before")?)),

        "item_links" => to_json(store.item_links(a.get("task_id")?)),
        "create_item_link" => to_json(store.create_item_link(
            a.get("source_item")?,
            a.get::<LinkKind>("kind")?,
            a.get("target_item")?,
            a.get("target_ref")?,
        )),
        "delete_item_link" => to_json(store.delete_item_link(a.get("id")?)),
        "blocked_task_ids" => to_json(store.blocked_task_ids(a.get("project_id")?)),
        "attachments" => to_json(store.attachments(a.get("task_id")?)),
        "attachment_notes" => to_json(store.attachment_notes(a.get("task_id")?)),
        "add_attachment" => {
            to_json(store.add_attachment(a.get("task_id")?, a.get("source_path")?, a.optional("filename")?))
        }
        "remove_attachment" => to_json(store.remove_attachment(a.get("id")?)),
        "attachment_path" => to_json(store.attachment_path(a.get("id")?)),
        "outside_links" => to_json(store.outside_links(a.get("task_id")?, a.get("connector")?)),
        "outside_link" => to_json(store.outside_link(a.get("connector")?, a.get("outside_id")?)),
        "connect_task" => to_json(store.connect_task(
            a.get("task_id")?,
            a.get("connector")?,
            a.get("outside_id")?,
            a.optional::<String>("url")?.unwrap_or_default(),
        )),
        "set_outside_state" => {
            to_json(store.set_outside_state(a.get("task_id")?, a.get("connector")?, a.get("agreed")?))
        }
        "disconnect_task" => to_json(store.disconnect_task(a.get("task_id")?, a.get("connector")?)),
        "connector_state" => to_json(store.connector_state(a.get("connector")?)),
        "set_connector_state" => to_json(store.set_connector_state(
            a.get("connector")?,
            a.optional("set")?.unwrap_or_default(),
            a.optional("unset")?.unwrap_or_default(),
            a.optional("clear")?.unwrap_or_default(),
        )),

        "search" => to_json(store.search(a.get("query")?, a.get("limit")?)),
        "search_tasks" => to_json(store.search_tasks(a.get("query")?, a.get("limit")?)),

        "cycles" => to_json(store.cycles(a.get("project_id")?)),
        "create_cycle" => {
            to_json(store.create_cycle(a.get("project_id")?, a.get("name")?, a.get("start_date")?, a.get("end_date")?))
        }
        "update_cycle" => to_json(store.update_cycle(a.get::<Cycle>("cycle")?)),
        "delete_cycle" => to_json(store.delete_cycle(a.get("id")?)),

        "modules" => to_json(store.modules(a.get("project_id")?)),
        "create_module" => to_json(store.create_module(a.get("project_id")?, a.get("name")?, a.get("description")?)),
        "update_module" => to_json(store.update_module(a.get::<Module>("module")?)),
        "set_module_archived" => to_json(store.set_module_archived(a.get("id")?, a.get("archived")?)),
        "delete_module" => to_json(store.delete_module(a.get("id")?)),

        "pins" => to_json(store.pins(a.get("project_id")?)),
        "pin_item" => to_json(store.pin_item(a.get::<PinKind>("kind")?, a.get("item_id")?)),
        "unpin_item" => to_json(store.unpin_item(a.get::<PinKind>("kind")?, a.get("item_id")?)),
        "move_pin" => to_json(store.move_pin(a.get("id")?, a.get("index")?)),

        "data_version" => to_json(store.data_version()),
        "export_json" => to_json(store.export_json()),
        "export_project_json" => to_json(store.export_project_json(a.get("project_id")?)),
        "import_json" => to_json(store.import_json(a.get("json")?, a.get::<ImportMode>("mode")?)),
        "back_up_attachments" => to_json(store.back_up_attachments(a.get("copying")?)),
        "restore_attachments" => to_json(store.restore_attachments(a.get("imported_file")?)),
        "export_bundle" => to_json(store.export_bundle(a.get("destination")?)),
        "export_project_bundle" => to_json(store.export_project_bundle(a.get("project_id")?, a.get("destination")?)),
        "import_bundle" => to_json(store.import_bundle(a.get("source")?, a.get::<ImportMode>("mode")?)),
        "import_external" => to_json(store.import_external(a.get("project_id")?, a.get("content")?)),
        "start_timer" => to_json(store.start_timer(a.get("task_id")?, a.get("note")?)),
        "stop_timer" => to_json(store.stop_timer(a.get("task_id")?)),
        "log_time" => to_json(store.log_time(a.get("task_id")?, a.get("seconds")?, a.get("note")?)),
        "time_entries" => to_json(store.time_entries(a.get("task_id")?)),
        "delete_time_entry" => to_json(store.delete_time_entry(a.get("id")?)),
        _ => return Err(format!("Unknown store method '{method}'.")),
    })
}

struct Args<'a>(&'a Value);

impl Args<'_> {
    fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T, String> {
        let value = self.0.get(name).ok_or_else(|| format!("Missing argument '{name}'."))?;
        serde_json::from_value(value.clone()).map_err(|error| format!("Argument '{name}': {error}"))
    }

    /// An argument that may be left out or null.
    fn optional<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => self.get(name).map(Some),
        }
    }
}

fn to_json<T: serde::Serialize>(result: Result<T, CoreError>) -> Result<Value, CoreError> {
    result.and_then(|value| {
        serde_json::to_value(value).map_err(|error| CoreError::Storage { message: error.to_string() })
    })
}

fn bad_call(message: &str) -> Value {
    json!({ "error": { "kind": "bad_call", "message": message } })
}

/// A C string handed to the caller; NUL bytes inside (impossible in JSON, possible in a path) are dropped.
fn owned(value: String) -> *mut c_char {
    let value = CString::new(value).unwrap_or_else(|error| {
        let mut bytes = error.into_vec();
        bytes.retain(|byte| *byte != 0);
        CString::new(bytes).unwrap_or_default()
    });
    value.into_raw()
}

/// # Safety
/// `value` must be null or a NUL-terminated string.
unsafe fn text(value: *const c_char) -> Result<String, String> {
    // SAFETY: forwarded from the caller.
    unsafe { optional_text(value) }?.ok_or_else(|| "A required string was null.".to_string())
}

/// # Safety
/// `value` must be null or a NUL-terminated string.
unsafe fn optional_text(value: *const c_char) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller passes a NUL-terminated string.
    let value = unsafe { CStr::from_ptr(value) };
    value.to_str().map(|text| Some(text.to_string())).map_err(|_| "A string was not UTF-8.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing::{FakeGitHub, signed_in};
    use crate::store::IN_MEMORY;

    fn store() -> Arc<ProjectStore> {
        ProjectStore::open(IN_MEMORY.to_string()).unwrap()
    }

    fn ok(answer: Value) -> Value {
        assert!(answer.get("error").is_none(), "unexpected error: {answer}");
        answer["ok"].clone()
    }
    #[test]
    fn repeat_menu_and_old_editors() {
        let s = ProjectStore::open(":memory:".into()).unwrap();
        let p = s.create_project("Web".into()).unwrap();
        let lane = s.lanes(p.id).unwrap().remove(1);
        let mut task = s.create_task(lane.id, "Water".into(), false).unwrap();
        let choices = ok(call(&s, "repeat_choices", &json!({"current":"weekly:mon"})));
        assert!(choices.as_array().unwrap().iter().any(|c| c["rule"] == "weekly:mon,thu"));
        task.repeat_rule = Some("daily".into());
        let mut saved = ok(call(&s, "update_task_preserving_commit", &json!({"task":task})));
        saved.as_object_mut().unwrap().remove("repeat_rule");
        let kept = ok(call(&s, "update_task", &json!({"task":saved})));
        assert_eq!(kept["repeat_rule"], "daily");
        saved["repeat_rule"] = Value::Null;
        assert!(ok(call(&s, "update_task", &json!({"task":saved})))["repeat_rule"].is_null());
    }

    #[test]
    fn quick_add_saves_what_it_showed_as_the_app() {
        let handle = StoreHandle::open(IN_MEMORY.to_string()).unwrap();
        let project = ok(handle.call("create_project", &json!({ "name": "Website" })));
        let id = &project["id"];
        ok(handle.call("create_label", &json!({ "project_id": id, "name": "Bug", "color": "red" })));
        let key = project["key"].as_str().unwrap();
        let line = format!("🧑‍💻 Fix today tomorrow !high *bug #{key}");
        let kept = [line.find("tomorrow").unwrap()];

        let read = ok(handle.call("quick_read", &json!({ "line": line, "literal": kept })));
        assert_eq!((&read["title"], &read["project"]), (&json!("🧑‍💻 Fix tomorrow"), &json!(key)));
        assert_eq!((&read["due"], &read["day"]), (&json!(quick::today()), &json!(quick::today())));

        // The day it was read counts, not the one it's saved on.
        let add = |line: &str, top: bool| {
            handle.call("quick_add", &json!({ "line": line, "day": "2027-01-04", "literal": kept, "top": top }))
        };
        let task = ok(add(&line, false))["task"].clone();
        assert_eq!((&task["title"], &task["due"]), (&json!("🧑‍💻 Fix tomorrow"), &json!("2027-01-04")));
        assert_eq!((&task["priority"], &task["labels"]), (&json!("high"), &json!(["Bug"])));
        ok(add("First", true));
        let store = &handle.core.store;
        let mut tasks = store.tasks(id.as_str().unwrap().into()).unwrap();
        tasks.sort_by_key(|task| task.sort_order);
        assert_eq!(tasks.iter().map(|task| task.title.as_str()).collect::<Vec<_>>(), ["First", "🧑‍💻 Fix tomorrow"]);
        for task in tasks {
            let history = store.task_history(task.id).unwrap();
            assert!(!history.is_empty() && history.iter().all(|change| change.actor.is_empty()));
        }

        assert_eq!(add("#NO", false)["error"]["kind"], Value::Null, "an unknown key is a title");
        assert_eq!(add("today", false)["error"]["kind"], "invalid_input");
        assert_eq!(handle.call("quick_read", &json!({ "line": "a" }))["error"]["kind"], "bad_call");
        assert_eq!(handle.call("quick_look", &json!({ "line": "a", "literal": [] }))["error"]["kind"], "bad_call");
    }

    #[test]
    fn windows_commit_links_resolve_and_preserve_concurrent_edits() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Git".into()).unwrap();
        let lane = store.lanes(project.id.clone()).unwrap().remove(0);
        let (path, id) = crate::git::test_repository();
        let repo = json!({"project_id":project.id, "path":path});
        ok(call(&store, "set_project_repository", &repo));
        assert_eq!(ok(call(&store, "project_repository", &repo)), crate::git::repository(&path).unwrap());
        let task = store.create_task(lane.id, "Before".into(), false).unwrap();
        store.update_task(TaskItem { title: "Changed".into(), ..task.clone() }).unwrap();
        let saved = ok(call(&store, "set_task_commit", &json!({"task":task, "commit_id":&id[..7]})));
        assert_eq!(saved["title"], "Changed");
        assert_eq!(saved["commit_id"], id);
        assert!(saved["commit_date"].is_string());
        let unchanged = ok(call(&store, "set_task_commit", &json!({"task":saved, "commit_id":id})));
        assert_eq!(unchanged["commit_date"], saved["commit_date"]);
        let details = ok(call(&store, "commit_details", &json!({"project_id":project.id, "id":id})));
        assert_eq!(details["id"], id);
        assert!(details["text"].as_str().is_some_and(|text| !text.is_empty()));
        let cleared = ok(call(&store, "set_task_commit", &json!({"task":saved, "commit_id":null})));
        assert!(cleared["commit_date"].is_null());
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn legacy_task_updates_preserve_commit_metadata_but_explicit_null_clears_it() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let project = store.create_project("Git bridge".into()).unwrap();
        let lane = store.lanes(project.id.clone()).unwrap().remove(0);
        let (path, id) = crate::git::test_repository();
        store.set_project_repository(project.id.clone(), Some(path.clone())).unwrap();
        let mut task = store.create_task(lane.id, "Before".into(), false).unwrap();
        task.commit_id = Some(id);
        let saved = store.update_task(task).unwrap();
        store.set_project_repository(project.id, None).unwrap();
        std::fs::remove_dir_all(path).unwrap();
        let mut legacy = json!(saved);
        legacy.as_object_mut().unwrap().remove("commit_id");
        legacy.as_object_mut().unwrap().remove("commit_date");
        legacy["title"] = json!("Edited by Windows");
        let updated = ok(call(&store, "update_task", &json!({"task": legacy})));
        assert_eq!(updated["title"], "Edited by Windows");
        assert_eq!(updated["commit_id"], json!(saved.commit_id));
        assert_eq!(updated["commit_date"], json!(saved.commit_date));
        legacy["commit_id"] = Value::Null;
        let cleared = ok(call(&store, "update_task", &json!({"task": legacy})));
        assert!(cleared["commit_id"].is_null());
        assert!(cleared["commit_date"].is_null());
    }

    #[test]
    fn runs_store_methods_with_json_arguments() {
        let store = store();
        let project = ok(call(&store, "create_project", &json!({ "name": "Personal Website" })));
        assert_eq!(project["key"], "PW");
        let project_id = project["id"].as_str().unwrap();

        let lanes = ok(call(&store, "lanes", &json!({ "project_id": project_id })));
        let statuses: Vec<_> = lanes.as_array().unwrap().iter().map(|lane| lane["status"].clone()).collect();
        assert_eq!(statuses, [json!("backlog"), json!("todo"), json!("doing"), json!("done")]);

        let todo = lanes[1]["id"].as_str().unwrap();
        let mut task = ok(call(&store, "create_task", &json!({ "lane_id": todo, "title": "Write", "at_top": false })));
        assert_eq!(task["priority"], "none");
        task["priority"] = json!("high");
        task["due_date"] = json!("2026-12-01");
        let saved = ok(call(&store, "update_task", &json!({ "task": task })));
        assert_eq!(saved["priority"], "high");
        assert_eq!(saved["due_date"], "2026-12-01");
        let mut stale = task.clone();
        stale["priority"] = json!("none");
        let mut renamed = stale.clone();
        renamed["title"] = json!("Write more");
        let patched = ok(call(&store, "update_task_from", &json!({ "base": stale, "task": renamed })));
        assert_eq!((&patched["title"], &patched["priority"]), (&json!("Write more"), &json!("high")));

        let found = ok(call(&store, "search", &json!({ "query": "write", "limit": 10 })));
        assert_eq!(found["tasks"].as_array().unwrap().len(), 1);

        let history = ok(call(&store, "task_history", &json!({ "task_id": saved["id"] })));
        assert!(history.as_array().unwrap().iter().any(|change| change["field"] == "priority"));
        // Each entry carries its number; restoring the title entry sets that title again.
        let seq = history.as_array().unwrap().iter().find(|change| change["field"] == "title").unwrap()["seq"].clone();
        assert!(ok(call(&store, "restore_change", &json!({ "change": format!("t{seq}") }))).is_null());
        assert!(call(&store, "restore_change", &json!({ "change": "t0" })).get("error").is_some());

        let exported = ok(call(&store, "export_json", &Value::Null));
        let fresh = self::store();
        let summary = ok(call(&fresh, "import_json", &json!({ "json": exported, "mode": "replace" })));
        assert_eq!(summary, json!({ "projects": 1, "tasks": 1 }));
    }

    #[test]
    fn archives_and_restores_a_module() {
        let store = store();
        let project = ok(call(&store, "create_project", &json!({"name": "Mobile"})));
        let module = ok(call(
            &store,
            "create_module",
            &json!({"project_id": project["id"], "name": "Launch", "description": ""}),
        ));
        assert_eq!(module["archived"], false);
        for archived in [true, false] {
            let saved = ok(call(&store, "set_module_archived", &json!({"id": module["id"], "archived": archived})));
            assert_eq!(saved["archived"], archived);
            let modules = ok(call(&store, "modules", &json!({"project_id": project["id"]})));
            assert_eq!(modules[0]["archived"], archived);
        }
    }

    #[test]
    fn links_items_to_each_other_and_to_outside_items() {
        let store = store();
        let project = ok(call(&store, "create_project", &json!({ "name": "Website" })));
        let lanes = ok(call(&store, "lanes", &json!({ "project_id": project["id"] })));
        let todo = lanes[1]["id"].as_str().unwrap();
        let a = ok(call(&store, "create_task", &json!({ "lane_id": todo, "title": "A", "at_top": false })));
        let b = ok(call(&store, "create_task", &json!({ "lane_id": todo, "title": "B", "at_top": false })));

        let blocks = json!({ "source_item": a["id"], "kind": "blocks", "target_item": b["id"], "target_ref": null });
        let link = ok(call(&store, "create_item_link", &blocks));
        assert_eq!(call(&store, "create_item_link", &blocks)["error"]["kind"], "invalid_input");
        assert_eq!(ok(call(&store, "item_links", &json!({ "task_id": b["id"] }))).as_array().unwrap().len(), 1);
        assert_eq!(ok(call(&store, "blocked_task_ids", &json!({ "project_id": null }))), json!([b["id"]]));
        assert!(ok(call(&store, "delete_item_link", &json!({ "id": link["id"] }))).is_null());
        assert_eq!(ok(call(&store, "item_links", &json!({ "task_id": null }))), json!([]));

        let connect = json!({ "task_id": a["id"], "connector": "github", "outside_id": "o/r#24", "url": "https://x" });
        let outside = ok(call(&store, "connect_task", &connect));
        assert_eq!((&outside["connector"], &outside["outside_id"]), (&json!("github"), &json!("o/r#24")));
        let taken = json!({ "task_id": b["id"], "connector": "github", "outside_id": "o/r#24" });
        assert_eq!(call(&store, "connect_task", &taken)["error"]["kind"], "invalid_input");
        let found = ok(call(&store, "outside_link", &json!({ "connector": "github", "outside_id": "o/r#24" })));
        assert_eq!(found["task_id"], a["id"]);
        let state = json!({ "task_id": a["id"], "connector": "github", "agreed": "{\"title\":\"A\"}" });
        assert_eq!(ok(call(&store, "set_outside_state", &state))["agreed"], "{\"title\":\"A\"}");
        let all = ok(call(&store, "outside_links", &json!({ "task_id": null, "connector": "github" })));
        assert_eq!(all.as_array().unwrap().len(), 1);
        let gone = json!({ "task_id": a["id"], "connector": "github" });
        assert!(ok(call(&store, "disconnect_task", &gone)).is_null());
        assert!(ok(call(&store, "outside_link", &json!({ "connector": "github", "outside_id": "o/r#24" }))).is_null());

        let saved = json!({ "connector": "github", "set": { "position": "12", "cursor": "\"abc\"" } });
        assert_eq!(ok(call(&store, "set_connector_state", &saved))["position"], "12");
        let state = ok(call(&store, "connector_state", &json!({ "connector": "GitHub" })));
        assert_eq!(state, json!({ "position": "12", "cursor": "\"abc\"" }));
        let cleared = json!({ "connector": "github", "clear": true });
        assert_eq!(ok(call(&store, "set_connector_state", &cleared)), json!({}));
    }

    #[test]
    fn claims_and_releases_tasks_for_agents() {
        let store = store();
        let project = ok(call(&store, "create_project", &json!({ "name": "Website" })));
        let lanes = ok(call(&store, "lanes", &json!({ "project_id": project["id"] })));
        let task =
            ok(call(&store, "create_task", &json!({ "lane_id": lanes[1]["id"], "title": "Ship", "at_top": false })));

        let claimed = ok(call(&store, "claim_task", &json!({ "id": task["id"], "agent": "Claude" })));
        assert_eq!((claimed["agent"].clone(), claimed["agent_session"].clone()), (json!("claude"), json!("working")));
        assert_eq!(claimed["status"], "doing");
        let refused = call(&store, "claim_task", &json!({ "id": task["id"], "agent": "codex" }));
        assert_eq!(refused["error"]["kind"], "invalid_input");

        let blocked = ok(call(&store, "set_agent_session", &json!({ "id": task["id"], "session": "blocked" })));
        assert_eq!(blocked["agent_session"], "blocked");
        let released = ok(call(&store, "release_task", &json!({ "id": task["id"], "agent": null })));
        assert_eq!((released["agent"].clone(), released["agent_session"].clone()), (json!("claude"), json!("idle")));
        let taken = ok(call(&store, "claim_task", &json!({ "id": task["id"], "agent": "codex", "force": false })));
        assert_eq!(taken["agent"], "codex");
    }

    #[test]
    fn creates_a_project_from_a_draft() {
        let store = store();
        let draft = json!({
            "name": "Apartment Move", "key": "", "icon": "house.fill", "color": "",
            "theme_colors": ["#f2a65a"], "theme_mode": "dark", "theme_intensity": 60, "theme_grain": 10
        });
        let project = ok(call(&store, "create_project_from", &json!({ "draft": draft })));
        assert_eq!(project["key"], "AM");
        assert_eq!(project["theme_colors"], json!(["#F2A65A"]));
        assert_eq!(project["theme_mode"], "dark");
    }

    #[test]
    fn checks_a_project_key_before_there_is_a_project() {
        let store = store();
        assert_eq!(ok(call(&store, "check_project_key", &json!({ "key": " web2 " }))), "WEB2");
        for key in ["", "1AB", "A!", "TOOLONG"] {
            let answer = call(&store, "check_project_key", &json!({ "key": key }));
            assert_eq!(answer["error"]["kind"], "invalid_input", "{key}");
        }
    }

    #[test]
    fn reports_store_errors_by_kind() {
        let store = store();
        let answer = call(&store, "delete_task", &json!({ "id": "missing" }));
        assert_eq!(answer["error"]["kind"], "not_found");
        let answer = call(&store, "create_project", &json!({ "name": "  " }));
        assert_eq!(answer["error"]["kind"], "invalid_input");
    }

    #[test]
    fn refuses_unknown_methods_and_bad_arguments() {
        let store = store();
        assert_eq!(call(&store, "drop_everything", &Value::Null)["error"]["kind"], "bad_call");
        assert_eq!(call(&store, "lanes", &json!({}))["error"]["kind"], "bad_call");
        assert_eq!(
            call(&store, "move_task", &json!({ "id": "x", "lane_id": "y", "index": -1 }))["error"]["kind"],
            "bad_call"
        );
    }

    #[test]
    fn hub_methods_reach_the_connector_hub() {
        let root = std::env::temp_dir().join(format!("openboard-ffi-hub-{}", uuid::Uuid::new_v4()));
        let folder = root.join("source");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("run.cmd"), "").unwrap();
        let manifest = json!({
            "id": "echo", "name": "Echo", "version": "1.0.0", "contract": 1, "mode": "schedule", "every": "5m",
            "run": { "macos": "run.cmd", "linux": "run.cmd", "windows": "run.cmd" }, "permissions": ["read"],
            "settings": [
                { "key": "limit", "label": "Limit", "type": "number", "max": 100 },
                { "key": "drafts", "label": "Drafts", "type": "toggle" },
                { "key": "peers", "label": "Peers", "type": "list" }
            ],
            "project_settings": [{ "key": "repo", "label": "Repository", "type": "text", "required": true }]
        });
        std::fs::write(folder.join("connector.json"), manifest.to_string()).unwrap();
        let path = root.join("OpenBoard.sqlite").to_string_lossy().into_owned();
        let handle = StoreHandle::open(path).unwrap();
        let project = handle.core.store.create_project("Web".into()).unwrap().id;
        let run = |op: &str, args: Value| handle.call(&format!("hub_{op}"), &args);

        assert_eq!(ok(run("inspect", json!({ "folder": folder })))["id"], "echo");
        assert_eq!(ok(run("add", json!({ "folder": folder })))["enabled"], false);
        let before = ok(run("generation", Value::Null)).as_u64().unwrap();
        for (key, value) in [("limit", "10"), ("drafts", "true"), ("peers", r#"["a","b"]"#)] {
            ok(run("set", json!({ "id": "echo", "key": key, "value_json": value })));
        }
        assert!(ok(run("generation", Value::Null)).as_u64().unwrap() > before);
        let saved = ok(run("get", json!({ "id": "echo" })))["values"].clone();
        let value = |key: &str| {
            let found = saved.as_array().unwrap().iter().find(|value| value["key"] == key).unwrap();
            serde_json::from_str::<Value>(found["value_json"].as_str().unwrap()).unwrap()
        };
        assert_eq!((value("limit"), value("drafts"), value("peers")), (json!(10.0), json!(true), json!(["a", "b"])));
        let refused = run("set", json!({ "id": "echo", "key": "limit", "value_json": "101" }));
        assert_eq!(refused["error"]["kind"], "invalid_input", "{refused}");

        // A project's settings and switch are its own.
        let of_project = json!({ "id": "echo", "project_id": project, "enabled": true });
        assert!(run("enable", of_project.clone()).get("error").is_some(), "a required setting is missing");
        ok(run("set", json!({ "id": "echo", "key": "repo", "value_json": "\"o/r\"", "project_id": project })));
        ok(run("enable", of_project.clone()));
        assert_eq!(ok(run("project", of_project))["enabled"], true);
        ok(run("every", json!({ "id": "echo", "every": "10m" })));
        assert_eq!(ok(run("list", Value::Null))[0]["every"], "10m");

        assert_eq!(run("launch", Value::Null)["error"]["kind"], "bad_call");
        assert_eq!(run("get", json!({}))["error"]["kind"], "bad_call");
        assert!(run("get", json!({ "id": "nobody" })).get("error").is_some());
        assert_eq!(ok(run("start", Value::Null)), true);
        ok(run("stop", Value::Null));
        ok(run("remove", json!({ "id": "echo" })));
        assert_eq!(ok(run("list", Value::Null)), json!([]));
        // Windows keeps the open store's file.
        let _ = std::fs::remove_dir_all(root);
    }

    /// A connector whose program is `script`, added to a store of its own.
    #[cfg(unix)]
    fn with_connector(script: &str) -> (StoreHandle, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("openboard-ffi-jobs-{}", uuid::Uuid::new_v4()));
        let folder = root.join("source");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("run"), script).unwrap();
        std::fs::set_permissions(folder.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let manifest = json!({
            "id": "echo", "name": "Echo", "version": "1.0.0", "contract": 1, "mode": "manual", "check": true,
            "run": { "macos": "run", "linux": "run" }, "permissions": ["read"],
            "settings": [{ "key": "repo", "label": "Repository", "type": "choice", "options_from": "repos" }],
            "actions": [{ "id": "import", "label": "Import" }]
        });
        std::fs::write(folder.join("connector.json"), manifest.to_string()).unwrap();
        let handle = StoreHandle::open(root.join("Mugen.sqlite").to_string_lossy().into_owned()).unwrap();
        ok(handle.call("hub_add", &json!({ "folder": folder })));
        (handle, root)
    }

    /// Asks for a job's state until `until` likes it.
    fn wait_for(handle: &StoreHandle, job: &Value, until: impl Fn(&Value) -> bool) -> Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let state = ok(handle.call("job_state", &json!({ "job": job })));
            if until(&state) {
                return state;
            }
            assert!(std::time::Instant::now() < deadline, "it never came: {state}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    const SLOW: &str = "#!/bin/sh\ncat > /dev/null\ncase \"$1\" in\n  options) echo '{\"options\": [\"o/r\"]}' ;;\n  *) echo '{\"status\": \"Halfway\", \"progress\": 0.5}'; exec sleep 30 ;;\nesac\n";

    #[cfg(unix)]
    #[test]
    fn a_job_answers_at_once_says_how_it_goes_and_can_be_cancelled() {
        let (handle, root) = with_connector(SLOW);
        let start =
            |method: &str, args: Value| ok(handle.call("job_start", &json!({ "method": method, "args": args })));

        // An answer is handed over once.
        let job = start("hub_options", json!({ "id": "echo", "name": "repos" }));
        let done = wait_for(&handle, &job, |state| state["done"] == true);
        assert_eq!(ok(done["answer"].clone())[0]["value"], "o/r");
        assert_eq!(handle.call("job_state", &json!({ "job": job }))["error"]["kind"], "not_found");

        // An action: its status shows, other calls go on meanwhile, and it stops when asked.
        let asked = std::time::Instant::now();
        let action = json!({ "id": "echo", "action": "import" });
        let job = start("hub_action", action.clone());
        let going = wait_for(&handle, &job, |state| state["status"] == "Halfway");
        assert_eq!((going["done"].clone(), going["progress"].clone()), (json!(false), json!(0.5)));
        let info = ok(handle.call("hub_get", &json!({ "id": "echo" })));
        assert_eq!((info["running"].clone(), info["progress"].clone()), (json!(true), json!(0.5)));
        ok(handle.call("job_cancel", &json!({ "job": job })));
        let done = wait_for(&handle, &job, |state| state["done"] == true);
        assert_eq!(ok(done["answer"].clone()), json!({ "ok": false, "message": "Stopped.", "setting": "" }));
        assert_eq!(ok(handle.call("hub_get", &json!({ "id": "echo" })))["running"], false);

        // The connector's own Stop ends an action too, and so does Validate's Cancel.
        let job = start("hub_action", action);
        wait_for(&handle, &job, |state| state["status"] == "Halfway");
        ok(handle.call("hub_cancel", &json!({ "id": "echo" })));
        wait_for(&handle, &job, |state| state["done"] == true);
        let job = start("hub_check", json!({ "id": "echo" }));
        ok(handle.call("job_cancel", &json!({ "job": job })));
        let done = wait_for(&handle, &job, |state| state["done"] == true);
        assert_eq!(ok(done["answer"].clone())["message"], "Stopped.");

        // A refusal comes back as the answer, the same as from a call that waits.
        let job = start("hub_check", json!({ "id": "nobody" }));
        assert!(wait_for(&handle, &job, |state| state["done"] == true)["answer"]["error"].is_object());
        assert_eq!(handle.call("job_pause", &Value::Null)["error"]["kind"], "bad_call");
        assert!(asked.elapsed() < std::time::Duration::from_secs(20), "nothing waited for the program");
        drop(handle);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn github_goes_through_jobs_from_linking_to_syncing_and_keeps_the_sign_in_to_itself() {
        let root = std::env::temp_dir().join(format!("openboard-ffi-github-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("board.sqlite").to_string_lossy().into_owned();
        let mut handle = StoreHandle::open(path.clone()).unwrap();
        let fake = FakeGitHub::new();
        let store = Arc::clone(&handle.core.store);
        handle.core.github = GitHubHub::with(signed_in(&fake.url), Arc::clone(&store), path);
        let project = store.create_project("Website".into()).unwrap();
        let numbers = ["Header", "Footer"].map(|title| fake.repo().add(title, "", &["bug"]));
        let of = json!({ "project_id": project.id });
        let ids = json!({ "project_ids": [project.id] });
        let job = |method: &str, args: &Value| {
            let job = ok(handle.call("job_start", &json!({ "method": method, "args": args })));
            wait_for(&handle, &job, |state| state["done"] == true)["answer"].clone()
        };

        assert_eq!(ok(handle.call("github_links", &ids)), json!({}));
        store.set_github_repository(&project.id, Some("ama/site")).unwrap();
        let link = json!({ (project.id.as_str()): { "repository": "ama/site", "problem": null, "adds_new": false, "sends_all": true } });
        assert_eq!(ok(handle.call("github_links", &ids)), link);
        let shown = ok(job("github_preview", &of));
        assert_eq!((shown["issues"][0]["labels"].clone(), shown["already_linked"].clone()), (json!(["bug"]), json!(0)));
        let wanted = json!({ "project_id": project.id, "numbers": [numbers[0]] });
        assert_eq!(ok(job("github_import", &wanted)), 1);
        assert_eq!(job("github_import", &wanted)["error"]["kind"], "invalid_input");
        fake.repo().edit(numbers[0], json!({ "title": "Header, fixed" }));
        assert_eq!(ok(job("github_sync", &of)), json!(["1 work item updated from GitHub."]));

        let tasks = ok(handle.call("github_tasks", &ids));
        let (id, task) = tasks.as_object().unwrap().iter().next().unwrap();
        assert_eq!((task["issue"].clone(), task["pull"].clone()), (json!("#1"), Value::Null));
        let branch = ok(handle.call("github_suggested_branch", &json!({ "task_id": id })));
        assert_eq!(branch, "fix/1-header-fixed");
        ok(handle.call("github_unlink", &of));
        assert_eq!(ok(handle.call("github_links", &ids)), json!({}));

        let help = ok(handle.call("github_explain", &json!({ "message": "GitHub isn't connected. Run `mugen x`." })));
        assert_eq!(
            (help["message"].clone(), help["needs_sign_in"].clone()),
            (json!("GitHub isn't connected."), json!(true))
        );
        assert_eq!(handle.call("github_token", &Value::Null)["error"]["kind"], "bad_call");
        assert_eq!(ok(handle.call("hub_github_checked", &Value::Null)), Value::Null);
        // Windows doesn't remove a file that is still open.
        drop((handle, store));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Two computers of one person's test, each with a handle of its own and keys in a file.
    #[test]
    fn a_project_is_shared_and_joined_through_the_bridge() {
        let folder = std::env::temp_dir().join(format!("mugen-ffi-share-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let address = folder.join("remote.git").to_string_lossy().to_string();
        let made = std::process::Command::new("git").args(["init", "--quiet", "--bare", &address]).status();
        assert!(made.unwrap().success());
        let person = |name: &str| {
            let own = folder.join(name);
            let path = own.join("store.sqlite").to_string_lossy().to_string();
            let mut handle = StoreHandle::open(path.clone()).unwrap();
            let store = Arc::clone(&handle.core.store);
            handle.core.sharing = SharingHub::in_folder(&own, store, path);
            ok(handle.call("set_profile", &json!({ "profile": { "name": name } })));
            handle
        };
        let (ama, ben) = (person("Ama"), person("Ben"));
        let quick = |who: &StoreHandle, op: &str, args: Value| ok(who.call(&format!("share_{op}"), &args));
        let job = |who: &StoreHandle, op: &str, args: Value| {
            let start = json!({ "method": format!("share_{op}"), "args": args });
            let id = ok(who.call("job_start", &start));
            loop {
                let state = ok(who.call("job_state", &json!({ "job": id })));
                if state["done"] == true {
                    return ok(state["answer"].clone());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        let project = ama.core.store.create_project("Launch".into()).unwrap().id;
        let of = json!({ "project_id": project });
        assert_eq!((quick(&ama, "projects", Value::Null), quick(&ama, "people", of.clone())), (json!([]), Value::Null));
        assert!(quick(&ama, "warning", Value::Null).as_str().unwrap().contains("review"));
        assert!(quick(&ama, "what_is_shared", of.clone()).as_str().unwrap().contains("whole project"));
        job(&ama, "check", json!({ "address": address }));
        job(&ama, "share", json!({ "project_id": project, "address": address }));
        let shared = quick(&ama, "projects", Value::Null);
        assert_eq!((&shared[0]["state"], &shared[0]["is_owner"]), (&json!("up_to_date"), &json!(true)));

        let link = job(&ama, "invite", json!({ "project_id": project, "for_me": false }));
        let read = quick(&ben, "read_link", json!({ "link": link }));
        assert_eq!((&read["project"], &read["from"]), (&json!("Launch"), &json!("Ama")));
        let code = job(&ben, "join", json!({ "link": link }));
        assert_eq!(quick(&ben, "projects", Value::Null)[0]["state"], "joining");
        let asking = job(&ama, "look", of.clone());
        assert_eq!((&asking[0]["name"], &asking[0]["code"]), (&json!("Ben"), &code));
        assert_eq!(quick(&ama, "requests", of.clone()), asking);
        job(&ama, "let_in", json!({ "project_id": project, "code": code, "member": null }));
        job(&ben, "sync", json!({ "number": shared[0]["number"] }));
        assert_eq!(ben.core.store.projects(false).unwrap()[0].name, "Launch");
        assert_eq!(quick(&ama, "people", of.clone())["people"].as_array().unwrap().len(), 2);

        job(&ben, "leave", json!({ "project_id": project, "delete": true }));
        assert_eq!(quick(&ben, "projects", Value::Null), json!([]));
        assert_eq!(ama.call("share_keys", &Value::Null)["error"]["kind"], "bad_call");
        // Windows doesn't remove a file that is still open, or one of Git's read-only ones.
        drop((ama, ben));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn usage_and_its_limits_go_over_the_bridge() {
        let h = StoreHandle::open(IN_MEMORY.to_owned()).unwrap();
        assert_eq!(h.call("ai_usage_limits", &json!({"limits":{"tokens":5000,"hours":null}}))["ok"], json!(true));
        let week = h.call("ai_usage", &json!({"day":"2026-12-30"}))["ok"].clone();
        assert_eq!((&week["week"], &week["limits"]["tokens"]), (&json!("2026-12-28"), &json!(5000)));
        assert_eq!(week["token_words"], "0 of 5,000 tokens for planning helpers");
        assert!(h.call("ai_usage_limits", &json!({"limits":{"tokens":1}})).get("error").is_some());
        assert_eq!(h.call("ai_usage_to_tell", &json!({}))["ok"], json!([]));
    }

    #[test]
    fn provider_calls_refuse_public_http_without_echoing_keys() {
        let h = StoreHandle::open(IN_MEMORY.to_owned()).unwrap();
        assert_eq!(h.call("ai_providers", &json!({}))["ok"], json!([]));
        for op in ["ai_add", "ai_test"] {
            let result = h.call(op, &json!({"name":"http://example.invalid","key":"hidden-key","model":"fake"}));
            assert!(result.get("error").is_some());
            assert!(!result.to_string().contains("hidden-key"));
        }
        assert!(h.call("ai_select", &json!({"id":"missing","remove":true})).get("error").is_some());
    }

    #[test]
    fn agents_are_chosen_and_briefed_and_one_that_is_missing_changes_nothing() {
        let handle = StoreHandle::open(IN_MEMORY.to_string()).unwrap();
        let store = Arc::clone(&handle.core.store);
        let project = store.create_project("Website".into()).unwrap();
        let lane = store.lanes(project.id.clone()).unwrap()[1].id.clone();
        let task = store.create_task(lane, "Fix \"%PATH%\"".into(), false).unwrap();
        let (path, _) = crate::git::test_repository();
        store.set_project_repository(project.id.clone(), Some(path.clone())).unwrap();
        let get = |method: &str, args: Value| ok(handle.call(&format!("agent_{method}"), &args));
        let of = |more: Value| {
            let mut args = json!({ "project_id": project.id });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            args
        };

        let words = |words: &[&str]| json!(words);
        let gone = std::env::temp_dir().join("mugen-no-such-agent.exe");
        let profile = json!({ "id": "", "name": "My Agent", "program": gone, "version": words(&[]),
            "open": words(&["{brief}"]), "headless": words(&[]), "resume": words(&[]) });
        assert_eq!(get("save_profile", json!({ "profile": profile }))["id"], "my-agent");
        assert_eq!(get("profiles", Value::Null).as_array().unwrap().len(), 5);
        get("set_default", json!({ "id": "codex" }));
        get("set_project", of(json!({ "id": "my-agent" })));
        assert_eq!((get("default", Value::Null), get("project", of(json!({})))), (json!("codex"), json!("my-agent")));
        assert_eq!(get("suggested", of(json!({}))), "my-agent");
        get("set_terminal", json!({ "terminal": "wt -p Work" }));
        assert_eq!(get("terminal", Value::Null), "wt -p Work");
        assert_eq!(get("offers_start", Value::Null), false);
        get("set_offers_start", json!({ "offers": true }));
        assert_eq!(get("offers_start", Value::Null), true);
        get("set_project_checks", of(json!({ "lines": "cargo test\n" })));
        assert_eq!(get("project_checks", of(json!({}))), "cargo test");
        get("set_project_brief", of(json!({ "lines": "Use tabs." })));
        assert_eq!(get("project_brief", of(json!({}))), "Use tabs.");

        let brief = get("brief", json!({ "task_id": task.id, "agent": "my-agent", "branch": "fix/1-path" }));
        let brief = brief.as_str().unwrap();
        assert!(brief.contains("Fix \"%PATH%\"") && brief.contains("Use tabs."), "{brief}");
        let start =
            json!({ "task_id": task.id, "agent": "my-agent", "branch": "fix/1-path", "offline": true, "brief": brief });
        let refused = handle.call("agent_start", &json!({ "start": start }));
        assert_eq!(refused["error"]["kind"], "invalid_input", "{refused}");
        assert_eq!(get("runs", Value::Null), json!([]));
        assert_eq!(store.task(task.id.clone()).unwrap().unwrap().status, TaskStatus::Todo);
        assert!(handle.call("agent_review", &json!({ "run_id": "x" })).get("error").is_some());

        get("set_project", of(json!({ "id": null })));
        get("remove_profile", json!({ "id": "my-agent" }));
        assert_eq!(get("project", of(json!({}))), Value::Null);
        assert_eq!(handle.call("agent_claim", &Value::Null)["error"]["kind"], "bad_call");
        std::fs::remove_dir_all(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn closing_the_store_stops_what_is_going_on() {
        let (handle, root) = with_connector(SLOW);
        let action = json!({ "method": "hub_action", "args": { "id": "echo", "action": "import" } });
        let job = ok(handle.call("job_start", &action));
        wait_for(&handle, &job, |state| state["status"] == "Halfway");
        let hub = Arc::clone(&handle.core.hub);
        drop(handle);
        let last = hub.get("echo".into()).unwrap().last_run.unwrap();
        assert_eq!((last.exit_code, last.error.as_str()), (None, "Stopped."), "it ended before the store closed");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_c_functions_round_trip_and_survive_bad_pointers() {
        unsafe {
            let path = CString::new(IN_MEMORY).unwrap();
            let mut error = std::ptr::null_mut();
            let handle = ob_store_open(path.as_ptr(), &mut error);
            assert!(!handle.is_null());
            assert!(error.is_null());

            let method = CString::new("create_project").unwrap();
            let args = CString::new(r#"{"name":"Reading List"}"#).unwrap();
            let answer = ob_store_call(handle, method.as_ptr(), args.as_ptr());
            let text = CStr::from_ptr(answer).to_str().unwrap().to_string();
            ob_string_free(answer);
            assert!(text.contains(r#""key":"RL""#), "{text}");

            let method_hub = CString::new("hub_list").unwrap();
            let answer = ob_store_call(handle, method_hub.as_ptr(), std::ptr::null());
            assert!(CStr::from_ptr(answer).to_str().unwrap().contains(r#""ok":[]"#));
            ob_string_free(answer);

            let answer = ob_store_call(handle, std::ptr::null(), std::ptr::null());
            assert!(CStr::from_ptr(answer).to_str().unwrap().contains("bad_call"));
            ob_string_free(answer);

            let answer = ob_store_call(std::ptr::null(), method.as_ptr(), args.as_ptr());
            assert!(CStr::from_ptr(answer).to_str().unwrap().contains("not open"));
            ob_string_free(answer);

            let bad = CString::new("{not json").unwrap();
            let answer = ob_store_call(handle, method.as_ptr(), bad.as_ptr());
            assert!(CStr::from_ptr(answer).to_str().unwrap().contains("not JSON"));
            ob_string_free(answer);

            ob_store_close(handle);
            ob_store_close(std::ptr::null_mut());
            ob_string_free(std::ptr::null_mut());

            let handle = ob_store_open(std::ptr::null(), &mut error);
            assert!(handle.is_null());
            assert!(!error.is_null());
            ob_string_free(error);
            assert_eq!(ob_abi_version(), ABI_VERSION);
        }
    }

    #[test]
    fn project_label_changes_roll_back_together() {
        let store = ProjectStore::open(":memory:".into()).unwrap();
        let mut project = store.create_project("Before".into()).unwrap();
        let label = store.create_label(project.id.clone(), "Keep".into(), "blue".into()).unwrap();
        project.name = "After".into();
        let mut added = label.clone();
        added.id.clear();
        added.name.clear();
        let mut args = json!({"project": project, "deleted": [label.id], "edits": [added]});
        assert!(call(&store, "save_project_labels", &args).get("error").is_some());
        assert_eq!(store.projects(false).unwrap()[0].name, "Before");
        assert!(store.labels(project.id.clone()).unwrap().iter().any(|item| item.id == label.id));
        args["edits"][0]["name"] = json!("Added");
        ok(call(&store, "save_project_labels", &args));
        let labels = store.labels(project.id).unwrap();
        assert!(labels.iter().any(|item| item.name == "Added"));
        assert!(!labels.iter().any(|item| item.id == label.id));
    }

    #[test]
    fn saves_project_settings_in_one_call() {
        let store = store();
        let project = ok(call(&store, "create_project", &json!({ "name": "Website" })));
        let mut label =
            ok(call(&store, "create_label", &json!({ "project_id": project["id"], "name": "Bug", "color": "red" })));
        label["name"] = json!("Defect");
        let args = json!({ "project": project, "labels": [label], "new_label_name": "Design", "new_label_color": "pink", "repository": null });
        ok(call(&store, "save_project_settings", &args));
        let labels = ok(call(&store, "labels", &json!({ "project_id": project["id"] })));
        let names: Vec<_> = labels.as_array().unwrap().iter().map(|label| label["name"].clone()).collect();
        assert_eq!(names, [json!("Defect"), json!("Design")]);
    }

    #[test]
    fn manages_attachments_through_ffi_dispatch() {
        let root = std::env::temp_dir().join(format!("openboard-attach-ffi-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("note.txt");
        std::fs::write(&src, b"hello").unwrap();

        let store = ProjectStore::open(root.join("store.sqlite").to_string_lossy().into_owned()).unwrap();
        let project = ok(call(&store, "create_project", &json!({ "name": "Files" })));
        let lanes = ok(call(&store, "lanes", &json!({ "project_id": project["id"] })));
        let task =
            ok(call(&store, "create_task", &json!({ "lane_id": lanes[1]["id"], "title": "Attach", "at_top": false })));

        let added =
            ok(call(&store, "add_attachment", &json!({ "task_id": task["id"], "source_path": src.to_string_lossy() })));
        assert_eq!(added["filename"], "note.txt");
        assert_eq!(added["mime_type"], "text/plain");
        assert_eq!(added["size_bytes"], 5);

        let list = ok(call(&store, "attachments", &json!({ "task_id": task["id"] })));
        assert_eq!(list.as_array().unwrap().len(), 1);

        let path = ok(call(&store, "attachment_path", &json!({ "id": added["id"] })));
        let path_buf = std::path::PathBuf::from(path.as_str().unwrap());
        assert_eq!(std::fs::read(&path_buf).unwrap(), b"hello");

        let notes = ok(call(&store, "attachment_notes", &json!({ "task_id": task["id"] })));
        assert_eq!(notes, json!([{ "id": added["id"], "note": "", "opens": true }]));
        assert!(ok(call(&store, "remove_attachment", &json!({ "id": added["id"] }))).is_null());
        assert!(!path_buf.exists());
        assert_eq!(ok(call(&store, "attachments", &json!({ "task_id": task["id"] }))), json!([]));

        let readded =
            ok(call(&store, "add_attachment", &json!({ "task_id": task["id"], "source_path": src.to_string_lossy() })));
        let bundle = root.join("bundle");
        let exported = ok(call(&store, "export_bundle", &json!({ "destination": bundle.to_string_lossy() })));
        assert_eq!(exported["attachments_copied"], 1);
        let project_bundle = root.join("project-bundle");
        let p_exported = ok(call(
            &store,
            "export_project_bundle",
            &json!({ "project_id": project["id"], "destination": project_bundle.to_string_lossy() }),
        ));
        assert_eq!(p_exported["attachments_copied"], 1);

        let dst = ProjectStore::open(root.join("dst/store.sqlite").to_string_lossy().into_owned()).unwrap();
        let imported =
            ok(call(&dst, "import_bundle", &json!({ "source": bundle.to_string_lossy(), "mode": "replace" })));
        assert_eq!(imported["attachments_copied"], 1);
        let dst_path = ok(call(&dst, "attachment_path", &json!({ "id": readded["id"] })));
        assert_eq!(std::fs::read(dst_path.as_str().unwrap()).unwrap(), b"hello");

        let backed_up = ok(call(&dst, "back_up_attachments", &json!({ "copying": true })));
        assert_eq!(backed_up, json!({ "copied": 1, "missing": 0 }));
        std::fs::remove_file(dst_path.as_str().unwrap()).unwrap();
        let file = root.join("export.json").to_string_lossy().into_owned();
        let restored = ok(call(&dst, "restore_attachments", &json!({ "imported_file": file })));
        assert_eq!(restored, json!({ "copied": 1, "missing": 0 }));

        drop(dst);
        drop(store);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn people_and_assignees_through_the_bridge() {
        let store = ProjectStore::open(crate::store::IN_MEMORY.into()).unwrap();
        let project = ok(call(&store, "create_project", &json!({ "name": "Website" })));
        assert_eq!(ok(call(&store, "profile", &Value::Null))["name"], "");
        let me = json!({ "profile": { "name": "Ama" } });
        assert_eq!(ok(call(&store, "set_profile", &me))["name"], "Ama");
        let mut ben = ok(call(&store, "add_member", &json!({ "project_id": project["id"], "name": "Ben" })));
        ben["color"] = json!("red");
        ok(call(&store, "update_member", &json!({ "member": ben })));
        let members = ok(call(&store, "members", &json!({ "project_id": project["id"] })));
        assert_eq!((&members[0]["is_me"], &members[1]["is_me"]), (&json!(true), &json!(false)));
        assert_eq!(members[1]["color"], "red");
        let lanes = ok(call(&store, "lanes", &json!({ "project_id": project["id"] })));
        let task =
            ok(call(&store, "create_task", &json!({ "lane_id": lanes[1]["id"], "title": "T", "at_top": false })));
        ok(call(&store, "assign_to_me", &json!({ "task_id": task["id"] })));
        assert_eq!(ok(call(&store, "my_tasks", &Value::Null)).as_array().unwrap().len(), 1);
        let assigned = json!({ "task_id": task["id"], "member_id": ben["id"] });
        assert_eq!(ok(call(&store, "set_assignee", &assigned))["assignee_id"], ben["id"]);
        assert_eq!(ok(call(&store, "task_history", &json!({ "task_id": task["id"] })))[0]["who"], "Ama");
        assert_eq!(ok(call(&store, "remove_member", &json!({ "id": ben["id"] })))["state"], "removed");
        ok(call(&store, "return_member", &json!({ "id": ben["id"] })));
        let of_task = json!({ "task_id": task["id"], "text": "Ask @ben" });
        let comment = ok(call(&store, "add_comment", &of_task));
        assert_eq!((&comment["text"], &comment["mentions"]), (&json!("Ask @Ben"), &json!(["@Ben"])));
        let typing = json!({ "project_id": project["id"], "before": "Ask @b" });
        assert_eq!(ok(call(&store, "mention_choices", &typing))["people"][0]["name"], "Ben");
        let edited = ok(call(&store, "edit_comment", &json!({ "id": comment["id"], "text": "Done" })));
        assert_eq!(ok(call(&store, "comments", &of_task)), json!([edited]));
        ok(call(&store, "delete_comment", &json!({ "id": comment["id"] })));
        let inbox = ok(call(&store, "inbox", &Value::Null));
        assert_eq!((&inbox["entries"], &inbox["unread"]), (&json!([]), &json!(0)));
        ok(call(&store, "see_inbox", &json!({ "through": inbox["through"] })));
        ok(call(&store, "see_inbox_entry", &json!({ "id": 1 })));
        assert_eq!(ok(call(&store, "inbox_to_tell", &Value::Null)), json!([]));
        ok(call(&store, "postpone_task", &json!({ "id": task["id"] })));
        let wanted = json!({ "name": "Late", "project_id": project["id"], "filter": { "due": ["late"] } });
        let view = ok(call(&store, "save_view", &json!({ "view": wanted })));
        assert_eq!((&view["filter"]["due"], &view["is_list"]), (&json!(["late"]), &json!(false)));
        ok(call(&store, "move_view", &json!({ "id": view["id"], "index": 0 })));
        assert_eq!(ok(call(&store, "views", &json!({ "project_id": project["id"] }))), json!([view]));
        assert!(ok(call(&store, "view_tasks", &json!({ "id": view["id"] }))).is_array());
        let bugs = json!({ "project_id": null, "filter": { "kinds": ["bug"] } });
        assert_eq!(ok(call(&store, "filter_tasks", &bugs)), json!([]));
        ok(call(&store, "delete_view", &json!({ "id": view["id"] })));
        ok(call(&store, "allow_update_checks", &json!({ "allowed": false })));
        let notes = json!({ "notes": "<img width=\"40\" src=\"http://a.b/x\">\n\n| a | b |\n|---|---|\n| 1 | 2 |" });
        let pictures = ok(call(&store, "note_pictures", &notes));
        assert_eq!(
            pictures[0]["content"],
            json!({ "kind": "web_image", "url": "https://a.b/x", "alt": "", "width": 40 })
        );
        assert_eq!((&pictures[0]["keeps_text"], &pictures[1]["first_line"]), (&json!(false), &json!(2)));
        let drawing = &pictures[1]["content"]["drawing"];
        assert!(drawing["width"].as_f64().unwrap() > 0.0 && drawing["shapes"][0]["kind"].is_string());
        assert_eq!(ok(call(&store, "web_images_allowed", &json!({}))), json!(true));
        ok(call(&store, "allow_web_images", &json!({ "allowed": false })));
        assert_eq!(ok(call(&store, "web_images_allowed", &json!({}))), json!(false));
        assert_eq!(ok(call(&store, "update_state", &Value::Null))["permission"], "no");
        assert_eq!(ok(call(&store, "update_check_is_due", &Value::Null)), false);
        ok(call(&store, "hide_update", &json!({ "version": "9.0.0" })));
        let settings = json!({ "is_on": true, "minute": 480 });
        ok(call(&store, "set_reminder_settings", &json!({ "settings": settings })));
        assert_eq!(ok(call(&store, "reminder_settings", &Value::Null)), settings);
        let reminder = json!({ "task_id": task["id"], "days_before": 0, "minute": 600 });
        ok(call(&store, "set_task_reminder", &json!({ "reminder": reminder })));
        assert_eq!(ok(call(&store, "task_reminder", &of_task)), reminder);
        assert!(ok(call(&store, "reminders_to_tell", &Value::Null)).is_array());
        ok(call(&store, "remove_task_reminder", &of_task));
        assert_eq!(ok(call(&store, "task_reminder", &of_task)), Value::Null);
        ok(call(&store, "set_me", &json!({ "member_id": ben["id"] })));
        let of = json!({ "project_id": project["id"], "limit": 50 });
        let news = ok(call(&store, "news", &of));
        assert_eq!((&news["summary"], &news["entries"]), (&json!(""), &json!([])));
        ok(call(&store, "see_news", &json!({ "project_id": project["id"], "through": news["through"] })));
        ok(call(&store, "see_task", &json!({ "task_id": task["id"] })));
        let activity = ok(call(&store, "activity", &of));
        assert_eq!((&activity["entries"][0]["who"], &activity["before"]), (&json!("Ama"), &Value::Null));
        let nobody = json!({ "task_id": task["id"], "member_id": null });
        assert!(ok(call(&store, "set_assignee", &nobody)).get("assignee_id").is_none());
    }
}
