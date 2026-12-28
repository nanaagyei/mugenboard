//! The queue with real programs: `mugen agents serve`, a stand-in terminal, and a pretend agent that
//! claims its task, commits, and leaves a program running. Linux only: `script` gives the terminal.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openboard_core::agents::{AgentHub, AgentProfile, AgentQueueItem, AgentQueueState};
use openboard_core::{LinkKind, ProjectStore, TaskItem, TaskStatus};

const MUGEN: &str = env!("CARGO_BIN_EXE_openboard");

/// Makes a terminal and runs its words there. Its own input never ends, as a window's doesn't.
const TERMINAL: &str = r#"#!/bin/sh
pipe=$(mktemp -u) && mkfifo "$pipe" && exec 0<>"$pipe" && rm "$pipe"
line=
for word; do line="$line '$word'"; done
exec script -qec "$line" /dev/null
"#;

/// Its first try isn't good enough for the checks. It stays open when it's finished, as agents do.
const AGENT: &str = r#"#!/bin/sh
for word; do brief=$word; done
id=$(echo "$brief" | grep -o 'WEB-[0-9]*' | head -1)
echo "$id" >> "$LOG"
key=$("$MUGEN_COMMAND" claim "$id" --agent pretend | sed -n 's/.*"claim": *"\([^"]*\)".*/\1/p')
echo "$id" > "$id.txt"
[ "$1" = --again ] && echo good > good.txt
git add . && git commit --quiet -m "$id"
sleep 7654 &
"$MUGEN_COMMAND" agents finish "$id" --agent pretend --claim "$key" --summary "Did $id"
wait
"#;

const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
];

struct Site {
    root: PathBuf,
    store: Arc<ProjectStore>,
    hub: Arc<AgentHub>,
    serve: Option<Child>,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.hub.queue_stop_all();
        if let Some(mut serve) = self.serve.take() {
            let _ = serve.kill();
            let _ = serve.wait();
        }
        std::thread::sleep(Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git").current_dir(folder).args(args).envs(IDENTITY).status().unwrap();
    assert!(done.success(), "git {args:?}");
}

impl Site {
    fn new() -> Site {
        let root = std::env::temp_dir().join(format!("mugen-queue-{}", std::process::id()));
        let site = root.join("site");
        std::fs::create_dir_all(&site).unwrap();
        git(&site, &["init", "--quiet", "--initial-branch=main"]);
        git(&site, &["commit", "--quiet", "--allow-empty", "-m", "Begin"]);
        for (name, text) in [("terminal", TERMINAL), ("pretend", AGENT)] {
            std::fs::write(root.join(name), text).unwrap();
            std::fs::set_permissions(root.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = |name: &str| root.join(name).to_string_lossy().into_owned();
        let store = ProjectStore::open(path("b.sqlite")).unwrap();
        let project = store.create_project("Website".into()).unwrap().id;
        store.set_project_repository(project.clone(), Some(path("site"))).unwrap();
        let lane = store.lanes(project.clone()).unwrap()[1].id.clone();
        let [wall, roof] =
            ["Wall", "Roof"].map(|title| store.create_task(lane.clone(), title.into(), false).unwrap().id);
        store.create_item_link(wall.clone(), LinkKind::Blocks, Some(roof.clone()), None).unwrap();
        let hub = AgentHub::new(store.clone());
        hub.save_profile(AgentProfile {
            id: "pretend".into(),
            name: "Pretend".into(),
            program: path("pretend"),
            version: vec![],
            open: vec!["{brief}".into()],
            headless: vec![],
            resume: vec!["--again".into(), "{brief}".into()],
        })
        .unwrap();
        hub.set_terminal(path("terminal")).unwrap();
        // Without the file's name: a check made of what the agent changed would wait for the person.
        hub.set_project_checks(project, "ls | grep -q good".into()).unwrap();
        hub.queue_add(vec![wall, roof], Some("pretend".into())).unwrap();
        Site { root, store, hub, serve: None }
    }

    fn serve(&mut self) {
        let mut command = Command::new(MUGEN);
        command.arg("--store").arg(self.root.join("b.sqlite")).args(["agents", "serve"]).envs(IDENTITY);
        command.env("LOG", self.root.join("log")).env("MUGEN_COMMAND", MUGEN);
        self.serve = Some(command.stdout(Stdio::null()).spawn().unwrap());
        self.wait("someone works on the queue", |site| site.hub.queue().unwrap().is_served);
        // It has the lock, and pauses the queue right after.
        std::thread::sleep(Duration::from_secs(1));
    }

    fn item(&self, at: usize) -> AgentQueueItem {
        self.hub.queue().unwrap().items[at].clone()
    }

    /// One line for each time the agent began.
    fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }

    fn wait(&self, what: &str, is_so: impl Fn(&Site) -> bool) {
        let until = Instant::now() + Duration::from_secs(60);
        while !is_so(self) {
            let seen = || format!("{:?}\n{:?}\n{}", self.hub.queue(), self.hub.runs(None), self.log());
            assert!(Instant::now() < until, "waited for: {what}\n{}", seen());
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Programs that still run in a branch's folder.
    fn left_running(&self) -> Vec<String> {
        let mut left = Vec::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let at = std::fs::read_link(entry.path().join("cwd")).unwrap_or_default();
            if at.starts_with(self.root.join("site.worktrees")) {
                left.push(std::fs::read_to_string(entry.path().join("cmdline")).unwrap_or_default().replace('\0', " "));
            }
        }
        left
    }
}

#[test]
fn two_tasks_that_build_on_each_other_go_through() {
    let mut site = Site::new();
    site.serve();
    // Whoever takes the queue over pauses it first; then the person lets it go.
    site.hub.queue_go().unwrap();
    // The first try fails the checks, the second one passes.
    site.wait("the wall is good", |site| site.item(0).state == AgentQueueState::Review);
    assert_eq!(site.item(0).tries, 1);
    assert_eq!(site.log(), "WEB-1\nWEB-1\n");
    assert_eq!(site.left_running(), Vec::<String>::new(), "a finished agent leaves nothing running");
    assert_eq!(site.item(1).why, "Waits for WEB-1.");

    // Mugen dies while the second one works. The agent goes on; nothing new starts.
    site.store.set_task_status(site.item(0).task_id, TaskStatus::Done).unwrap();
    site.wait("the roof is worked on", |site| site.item(0).state == AgentQueueState::Working);
    let mut serve = site.serve.take().unwrap();
    serve.kill().unwrap();
    serve.wait().unwrap();
    site.serve();
    assert!(!site.hub.queue().unwrap().is_going);
    // It has the wall's `good.txt`, so its checks pass at once: its branch began on the wall's.
    site.wait("the roof is good", |site| site.item(0).state == AgentQueueState::Review);
    assert_eq!((site.item(0).tries, site.log().as_str()), (0, "WEB-1\nWEB-1\nWEB-2\n"));
    let run = site.hub.runs(Some(site.item(0).task_id)).unwrap().remove(0);
    assert!(Path::new(&run.folder).join("WEB-1.txt").exists());
    let files: Vec<_> = site.hub.run_files(run.id.clone()).unwrap().into_iter().map(|file| file.path).collect();
    assert_eq!(files, ["WEB-2.txt"], "the wall's files aren't the roof's changes");

    // Someone wrote in the task after the agent got it: nothing is accepted before the person saw that.
    let task = site.store.task(run.task_id).unwrap().unwrap();
    site.store.update_task(TaskItem { notes: "Blue tiles".into(), ..task }).unwrap();
    assert!(site.hub.accept(run.id.clone(), None).unwrap_err().to_string().contains("changed while the agent worked"));
    let changes = site.hub.review(run.id.clone()).unwrap().task_changes;
    assert_eq!(changes.into_iter().map(|line| line.text).collect::<Vec<_>>(), ["Blue tiles"]);
    assert_eq!(site.hub.accept(run.id, None).unwrap().status, TaskStatus::Done);
}
