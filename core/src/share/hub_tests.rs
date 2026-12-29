use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde_json::json;

use super::super::sync::{Put, Route};
use super::*;
use crate::db;
use crate::model::{TaskItem, TaskStatus};
use crate::people::Profile;

/// A folder with a bare repository in it, where a Git host would be, and people beside it.
struct World {
    folder: PathBuf,
}

/// Somebody with a computer: a store, and the hub over it.
struct Person {
    store: Arc<ProjectStore>,
    hub: ShareHub,
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=Someone", "-c", "user.email=someone@example.invalid", "-c", "commit.gpgsign=false"];
    let out = Command::new("git").current_dir(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

impl World {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("mugen-git-route-{}", db::new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        git(&folder, &["init", "--quiet", "--bare", "--initial-branch=main", "remote.git"]);
        Self { folder }
    }

    fn remote(&self) -> PathBuf {
        self.folder.join("remote.git")
    }

    fn address(&self) -> String {
        self.remote().to_string_lossy().into()
    }

    fn person(&self, name: &str) -> Person {
        let own = self.folder.join(name);
        let store = ProjectStore::open(own.join("store.sqlite").to_string_lossy().into()).unwrap();
        store.connection().execute_batch("PRAGMA synchronous = OFF").unwrap();
        store.set_actor("");
        if store.profile().unwrap().name.is_empty() {
            store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
        }
        // Nothing here may ask the real GitHub.
        let hub = ShareHub::at(&own, Http::new("http://127.0.0.1:9", "http://127.0.0.1:9", false));
        Person { store, hub }
    }

    /// Someone's own clone, to do things by hand in.
    fn clone(&self) -> PathBuf {
        let clone = self.folder.join(format!("clone-{}", db::new_id()));
        git(&self.folder, &["clone", "--quiet", "remote.git", clone.to_str().unwrap()]);
        clone
    }

    fn files(&self) -> Vec<String> {
        git(&self.remote(), &["ls-tree", "-r", "--name-only", "main"]).lines().map(str::to_string).collect()
    }

    /// Ama's project "Launch" with a task, shared with Ben and Eve.
    fn three(&self) -> ([Person; 3], String) {
        let people = ["Ama", "Ben", "Eve"].map(|name| self.person(name));
        let ama = &people[0];
        let project = ama.store.create_project("Launch".into()).unwrap().id;
        ama.add(&project, "First");
        ama.hub.start(&ama.store, &project, Place::Git(&self.address())).unwrap();
        for new in &people[1..] {
            ama.let_in(&project, new);
        }
        (people, project)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Person {
    fn add(&self, project: &str, title: &str) -> TaskItem {
        let lanes = self.store.lanes(project.into()).unwrap();
        let lane = lanes.into_iter().find(|lane| lane.status == TaskStatus::Todo).unwrap();
        self.store.create_task(lane.id, title.into(), false).unwrap()
    }

    fn number(&self) -> String {
        self.store.shared_numbers().unwrap().remove(0)
    }

    fn sync(&self) -> Result<Report, CoreError> {
        self.hub.sync(&self.store, &self.hub.storage().unwrap(), &self.number())
    }

    fn let_in(&self, project: &str, new: &Person) {
        let link = self.hub.invite(&self.store, project, None).unwrap();
        let asked = new.hub.join(&new.store, &link).unwrap();
        assert_eq!(new.sync().unwrap().trouble, "Waiting for an owner to let you in.");
        // As someone would type it.
        self.hub.let_in(&self.store, project, &asked.code.to_lowercase(), None).unwrap();
        assert_eq!(new.sync().unwrap().trouble, "");
    }

    fn titles(&self, project: &str) -> Vec<String> {
        let mut titles: Vec<_> = self.store.tasks(project.into()).unwrap().into_iter().map(|task| task.title).collect();
        titles.sort();
        titles
    }

    fn route(&self) -> GitRoute {
        match self.hub.way(&self.store, &self.number(), &self.hub.storage().unwrap()).unwrap() {
            Way::Git(route) => route,
            Way::Relay(_) => panic!("not a repository"),
        }
    }
}

fn all_sync(people: &[Person]) {
    for _ in 0..3 {
        for person in people {
            let report = person.sync().unwrap();
            assert_eq!((report.trouble.as_str(), report.refused.len()), ("", 0), "{report:?}");
        }
    }
}

#[test]
fn a_project_travels_through_a_repository() {
    let world = World::new();
    let (people, project) = world.three();
    let [ama, ben, eve] = &people;
    ben.add(&project, "By Ben");
    eve.add(&project, "By Eve");
    all_sync(&people);
    for person in &people {
        assert_eq!(person.titles(&project), ["By Ben", "By Eve", "First"]);
    }
    // Nothing new, nothing written.
    let tip = git(&world.remote(), &["rev-parse", "main"]);
    all_sync(&people);
    assert_eq!(git(&world.remote(), &["rev-parse", "main"]), tip);

    // The names of files and commits say nothing about people or the project.
    for file in world.files() {
        assert!(["README.md", "mugen.json"].contains(&&*file) || file.ends_with(".json"), "{file}");
    }
    let log = git(&world.remote(), &["log", "main", "--format=%an %ae %cn %ce %s"]);
    assert!(log.lines().all(|line| line == "Mugen mugen@localhost Mugen mugen@localhost Mugen"), "{log}");
    let everything = git(&world.remote(), &["log", "-p", "main"]);
    for word in ["Launch", "By Ben", "First", project.as_str(), &ama.store.device().unwrap()] {
        assert!(!everything.contains(word), "{word}");
    }

    // Ben goes, and Ama's copy of the board is gone with leaving only for him.
    ben.hub.leave(&ben.store, &project).unwrap();
    assert!(ben.store.sharing(&project).unwrap().is_none() && ben.store.shared_numbers().unwrap().is_empty());
    assert_eq!(std::fs::read_dir(world.folder.join("Ben/sharing")).unwrap().count(), 0);
    ama.add(&project, "Without Ben");
    all_sync(&people[..1]);
    all_sync(&people[2..]);
    assert!(eve.titles(&project).contains(&"Without Ben".into()));
    assert_eq!(ben.titles(&project).len(), 3);
    assert_eq!(ama.store.sharing(&project).unwrap().unwrap().people.len(), 2);
}

#[test]
fn attachments_travel_through_a_repository_as_they_are() {
    let world = World::new();
    let ([ama, ben, eve], project) = world.three();
    let task = ama.store.tasks(project.clone()).unwrap().remove(0).id;
    // Every byte there is, so nothing on the way may take it for text.
    let picture: Vec<u8> = (0..=255).cycle().take(300_000).collect();
    let from = world.folder.join("picture.png");
    std::fs::write(&from, &picture).unwrap();
    let made = ama.store.add_attachment(task.clone(), from.to_string_lossy().into(), None).unwrap();
    all_sync(&[ama, ben, eve]);
    let read = |who: &str| {
        let store = world.person(who).store;
        std::fs::read(store.attachment_path(made.id.clone()).unwrap()).ok()
    };
    assert!(read("Ben") == Some(picture.clone()) && read("Eve") == Some(picture.clone()));
    let stored: Vec<String> = world.files().into_iter().filter(|path| path.starts_with("files/")).collect();
    assert_eq!(stored.len(), 1);
    assert!(!stored[0].contains("picture"));

    // Taken away and changed by hand: it's put back, and nobody loses theirs.
    let clone = world.clone();
    std::fs::write(clone.join(&stored[0]), "something else").unwrap();
    git(&clone, &["commit", "--quiet", "-am", "by hand"]);
    git(&clone, &["push", "--quiet"]);
    let ben = world.person("Ben");
    std::fs::remove_file(ben.store.attachment_path(made.id.clone()).unwrap()).unwrap();
    ben.sync().unwrap();
    assert!(read("Ben") == Some(picture));
}

#[test]
fn everyone_can_push_at_the_same_time() {
    let world = World::new();
    let (people, project) = world.three();
    std::thread::scope(|scope| {
        for (person, name) in people.iter().zip(["Ama", "Ben", "Eve"]) {
            let project = &project;
            scope.spawn(move || {
                for n in 0..6 {
                    person.add(project, &format!("{name} {n}"));
                    // Being too late too often is said, and the next round goes on.
                    let _ = person.sync();
                }
            });
        }
    });
    all_sync(&people);
    let titles = people[0].titles(&project);
    assert_eq!(titles.len(), 19);
    assert!(people.iter().all(|person| person.titles(&project) == titles));
}

#[test]
fn a_connection_that_fails_loses_nothing() {
    let world = World::new();
    let (people, project) = world.three();
    let [ama, ben, _] = &people;
    ama.add(&project, "Offline");
    let away = world.folder.join("away.git");
    std::fs::rename(world.remote(), &away).unwrap();
    let error = ama.sync().unwrap_err().to_string();
    assert!(error.contains("isn't on") && error.contains("access"), "{error}");
    let status = ama.store.share_status(&project).unwrap().unwrap();
    assert!(status.waiting > 0 && status.line(db::now_millis()).contains("wait"), "{status:?}");
    std::fs::rename(&away, world.remote()).unwrap();

    // The push goes through and the answer is lost: the same batch again is stored once.
    let (storage, number, route) = (ama.hub.storage().unwrap(), ama.number(), ama.route());
    let head = route.entries(&number, 0).unwrap().len() as u64 - 1;
    let batch = ama.store.share_next(&number, &storage, 500).unwrap().unwrap();
    assert_eq!(route.send(&number, head, &batch).unwrap(), Put::Stored);
    let files = world.files();
    assert_eq!(route.send(&number, head, &batch).unwrap(), Put::Stored);
    ama.sync().unwrap();
    assert_eq!(world.files(), files);
    assert!(ama.store.share_status(&project).unwrap().unwrap().up_to_date());
    ben.sync().unwrap();
    assert!(ben.titles(&project).contains(&"Offline".into()));
}

#[test]
fn a_write_based_on_an_old_list_is_refused() {
    let world = World::new();
    let ([ama, ben, _], project) = world.three();
    let (storage, number, route) = (ben.hub.storage().unwrap(), ben.number(), ben.route());
    let entries = route.entries(&number, 0).unwrap();
    let head = entries.len() as u64 - 1;
    // Ama invites someone meanwhile. Ben's copy doesn't know.
    ama.hub.invite(&ama.store, &project, None).unwrap();
    ben.add(&project, "Too early");
    let batch = ben.store.share_next(&number, &storage, 500).unwrap().unwrap();
    assert_eq!(route.send(&number, head, &batch).unwrap(), Put::Behind);
    assert_eq!(route.add_entry(&number, head + 1, "{}").unwrap(), Put::Behind);
    assert_eq!(route.add_entry(&number, head, &entries[head as usize]).unwrap(), Put::Stored);
    assert_eq!(ben.sync().unwrap().sent, 1);
}

#[test]
fn what_someone_takes_away_or_changes_by_hand_is_put_back() {
    let world = World::new();
    let (people, project) = world.three();
    all_sync(&people);
    let before = world.files();
    let start = git(&world.remote(), &["rev-list", "--max-parents=0", "main"]);
    let whole = git(&world.remote(), &["rev-parse", "main^{tree}"]);
    let clone = world.clone();
    let changes: Vec<&String> = before.iter().filter(|file| file.starts_with("changes/")).collect();
    assert!(!changes.is_empty());

    // Changed, deleted, and the format file broken.
    std::fs::write(clone.join(changes[0]), "nonsense").unwrap();
    std::fs::write(clone.join("mugen.json"), "{}").unwrap();
    std::fs::remove_dir_all(clone.join("members")).unwrap();
    git(&clone, &["commit", "--quiet", "--all", "-m", "Tidy up"]);
    git(&clone, &["push", "--quiet"]);
    people[1].sync().unwrap();
    assert_eq!(git(&world.remote(), &["rev-parse", "main^{tree}"]), whole);

    // Rewound to the first commit by force, and then emptied.
    git(&clone, &["push", "--quiet", "--force", "origin", &format!("{start}:refs/heads/main")]);
    all_sync(&people);
    // Requests aren't: whoever still waits asks again by itself.
    let before: Vec<String> = before.into_iter().filter(|file| !file.starts_with("requests/")).collect();
    assert_eq!(world.files(), before);
    git(&world.remote(), &["update-ref", "-d", "refs/heads/main"]);
    people[2].add(&project, "Still here");
    all_sync(&people);
    assert!(before.iter().all(|file| file == "README.md" || world.files().contains(file)));
    assert!(people.iter().all(|person| person.titles(&project).contains(&"Still here".into())));
}

#[test]
fn a_rewritten_member_list_stops_everything_and_junk_can_be_cleaned_up() {
    let world = World::new();
    let ([ama, ben, _], project) = world.three();
    let clone = world.clone();
    let entries: Vec<String> = world.files().into_iter().filter(|file| file.starts_with("members/")).collect();
    // Someone who may push adds an entry that nobody signed.
    let junk = format!("members/{:08}.json", entries.len());
    std::fs::write(clone.join(&junk), "{}").unwrap();
    git(&clone, &["add", "--all"]);
    git(&clone, &["commit", "--quiet", "-m", "Junk"]);
    git(&clone, &["push", "--quiet"]);
    assert!(ama.sync().is_err());
    git(&clone, &["rm", "--quiet", &junk]);
    git(&clone, &["commit", "--quiet", "-m", "No junk"]);
    git(&clone, &["push", "--quiet"]);
    ama.sync().unwrap();
    assert!(!world.files().contains(&junk));

    // Another valid list in the place of this one is never repaired or accepted.
    ben.sync().unwrap();
    std::fs::copy(clone.join(&entries[1]), clone.join(entries.last().unwrap())).unwrap();
    git(&clone, &["commit", "--quiet", "--all", "-m", "Rewrite"]);
    git(&clone, &["push", "--quiet"]);
    ben.add(&project, "Stays here");
    let tip = git(&world.remote(), &["rev-parse", "main"]);
    let said = ben.sync().map(|report| report.trouble).unwrap_or_else(|error| error.to_string());
    assert!(!said.is_empty());
    assert_eq!(git(&world.remote(), &["rev-parse", "main"]), tip, "{said}");
}

#[test]
#[cfg(unix)]
fn nothing_in_the_repository_reaches_this_computer() {
    let world = World::new();
    let (people, project) = world.three();
    all_sync(&people);
    let clone = world.clone();
    let own = world.files().into_iter().find(|file| file.starts_with("changes/")).unwrap();
    let computer = own.split('/').nth(1).unwrap();
    let at = |n: u32| clone.join(format!("changes/{computer}/00000/{n:08}.json"));
    std::os::unix::fs::symlink("/etc/passwd", at(900)).unwrap();
    std::fs::write(clone.join("changes/evil name.json"), "x").unwrap();
    std::fs::write(clone.join(".gitattributes"), "* filter=evil\n").unwrap();
    std::fs::write(clone.join(".gitmodules"), "[submodule \"a\"]\npath = a\nurl = ext::false\n").unwrap();
    std::fs::File::create(at(901)).unwrap().set_len(super::super::batch::MAX_BATCH as u64 + 1).unwrap();
    std::fs::write(at(902), [0xff, 0xfe]).unwrap();
    git(&clone, &["add", "--all"]);
    git(&clone, &["-c", "core.fileMode=true", "update-index", "--chmod=+x", "changes/evil name.json"]);
    git(&clone, &["commit", "--quiet", "-m", "Hostile"]);
    git(&clone, &["push", "--quiet"]);
    people[0].add(&project, "Goes on");
    for person in &people {
        let report = person.sync().unwrap();
        assert_eq!(report.trouble, "");
        // Only the one with a right name and size was even looked at.
        assert!(report.refused.len() <= 1, "{report:?}");
    }
    assert!(people[1].titles(&project).contains(&"Goes on".into()));
    // The copy has Git's own files and nothing that was laid out from the repository.
    let copy = std::fs::read_dir(world.folder.join("Ben/sharing")).unwrap().next().unwrap().unwrap().path();
    assert!(!copy.join("changes").exists() && !copy.join(".gitattributes").exists());
}

#[test]
#[cfg(unix)]
fn without_access_it_says_so_in_plain_words() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let ([ama, ..], project) = world.three();
    ama.add(&project, "Can't go out");
    let refuse_pushes = |repository: &Path| {
        let hook = repository.join("hooks/pre-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        hook
    };
    let hook = refuse_pushes(&world.remote());
    let error = ama.sync().unwrap_err().to_string();
    assert!(error.contains("can't write to this repository"), "{error}");
    std::fs::remove_file(hook).unwrap();
    assert_eq!(ama.sync().unwrap().sent, 1);

    // Sharing that never got anywhere leaves nothing behind, and can be tried again.
    git(&world.folder, &["init", "--quiet", "--bare", "--initial-branch=main", "second.git"]);
    let (second, address) = (world.folder.join("second.git"), world.folder.join("second.git"));
    let hook = refuse_pushes(&second);
    let other = ama.store.create_project("Second".into()).unwrap().id;
    let copies = || std::fs::read_dir(world.folder.join("Ama/sharing")).unwrap().count();
    let start = || ama.hub.start(&ama.store, &other, Place::Git(address.to_str().unwrap()));
    let before = copies();
    assert!(start().unwrap_err().to_string().contains("can't write"));
    assert!(ama.store.sharing(&other).unwrap().is_none());
    assert_eq!(copies(), before);
    std::fs::remove_file(hook).unwrap();
    start().unwrap();
}

#[test]
fn a_project_is_shared_only_through_an_empty_private_repository() {
    let world = World::new();
    let ama = world.person("Ama");
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    let start = |address: &str| ama.hub.start(&ama.store, &project, Place::Git(address)).unwrap_err().to_string();
    let missing = start(world.folder.join("nowhere.git").to_str().unwrap());
    assert!(missing.contains("isn't on"), "{missing}");
    let clone = world.clone();
    std::fs::write(clone.join("README.md"), "Mine").unwrap();
    git(&clone, &["add", "--all"]);
    git(&clone, &["commit", "--quiet", "-m", "Mine"]);
    git(&clone, &["push", "--quiet", "origin", "HEAD:main"]);
    assert!(start(&world.address()).contains("empty"));
    assert!(ama.store.sharing(&project).unwrap().is_none());

    // GitHub says without a sign-in what everyone can see.
    let (url, _) = crate::github::testing::stand_in(vec![(200, json!({ "private": false }))]);
    let hub = ShareHub::at(&world.folder.join("Ama"), Http::new(&url, &url, false));
    let place = Place::Git("https://github.com/ama/launch.git");
    let error = hub.start(&ama.store, &project, place).unwrap_err().to_string();
    assert!(error.contains("Everyone can see ama/launch"), "{error}");
}

#[test]
fn syncing_follows_edits_and_slows_down_when_nothing_happens() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let mut pace = Pace::new();
    assert!(pace.is_due(7, at(0)), "at once when it starts");
    pace.synced(9, true, at(0));
    assert!(!pace.is_due(9, at(59)));
    assert!(pace.is_due(9, at(60)));
    // An edit waits for a pause.
    assert!(!pace.is_due(10, at(20)) && !pace.is_due(10, at(24)) && pace.is_due(10, at(25)));
    pace.synced(10, true, at(25));
    // Someone who doesn't stop typing is sent all the same.
    assert!((26..=55).all(|second| !pace.is_due(second, at(second as u64))));
    assert!(pace.is_due(56, at(56)));
    pace.synced(56, false, at(56));
    let (mut now, mut gaps) = (56, Vec::new());
    for _ in 0..12 {
        let last = now;
        while !pace.is_due(56, at(now)) {
            now += 1;
        }
        pace.synced(56, false, at(now));
        gaps.push(now - last);
    }
    assert!(gaps.is_sorted() && gaps[0] == 60 && *gaps.last().unwrap() == 300, "{gaps:?}");
}
