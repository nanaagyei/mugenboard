//! Sharing through the real relay (`relay/`), which runs in here.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use mugen_relay::{Limits, Relay, Running};
use serde_json::json;

use super::super::hub::{Place, ShareHub};
use super::super::sync::Report;
use super::super::sync::tests::{add_task, attach, board};
use super::super::watch::Listeners;
use super::*;
use crate::db;
use crate::github::http::Http;
use crate::github::testing::stand_in;
use crate::people::Profile;
use crate::store::ProjectStore;

const PASSWORD: &str = "a-password-for-projects";

/// The line between people and the relay. It can be cut, and lose answers.
struct Line {
    address: SocketAddr,
    to: Arc<Mutex<SocketAddr>>,
    /// 0 works, 1 is cut, 2 loses every answer, 3 loses some requests and some answers.
    state: Arc<AtomicU8>,
}

impl Line {
    fn new(to: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (to, state) = (Arc::new(Mutex::new(to)), Arc::new(AtomicU8::new(0)));
        let line = Self { address, to: to.clone(), state: state.clone() };
        std::thread::spawn(move || {
            for (at, stream) in listener.incoming().enumerate() {
                let (Ok(mut near), to, state) = (stream, *to.lock().unwrap(), state.load(Ordering::Relaxed)) else {
                    return;
                };
                if state == 1 || (state == 3 && at % 7 == 0) {
                    continue;
                }
                let loses = state == 2 || (state == 3 && at % 5 == 0);
                std::thread::spawn(move || {
                    let Ok(mut far) = TcpStream::connect(to) else { return };
                    let (mut from, mut into) = (near.try_clone().unwrap(), far.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut into);
                        let _ = into.shutdown(Shutdown::Write);
                    });
                    let mut answer = Vec::new();
                    let _ = far.read_to_end(&mut answer);
                    if !loses {
                        let _ = near.write_all(&answer);
                    }
                    let _ = near.shutdown(Shutdown::Both);
                });
            }
        });
        line
    }

    fn set(&self, state: u8) {
        self.state.store(state, Ordering::Relaxed);
    }
}

struct World {
    folder: PathBuf,
    relay: Option<Running>,
    line: Line,
}

struct Person {
    store: Arc<ProjectStore>,
    hub: ShareHub,
}

impl World {
    fn new() -> Self {
        Self::with(Limits::default())
    }

    fn with(limits: Limits) -> Self {
        let folder = std::env::temp_dir().join(format!("mugen-relay-route-{}", db::new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let relay = Self::run(&folder.join("relay.sqlite"), limits);
        let line = Line::new(relay.address);
        Self { folder, relay: Some(relay), line }
    }

    fn run(data: &std::path::Path, limits: Limits) -> Running {
        Arc::new(Relay::open(data, Some(PASSWORD), limits).unwrap()).start().unwrap()
    }

    /// The operator, beside the running relay.
    fn beside(&self) -> Relay {
        Relay::open(&self.folder.join("relay.sqlite"), Some(PASSWORD), Limits::default()).unwrap()
    }

    fn address(&self) -> String {
        format!("http://{}", self.line.address)
    }

    fn person(&self, name: &str) -> Person {
        let own = self.folder.join(name);
        let store = ProjectStore::open(own.join("store.sqlite").to_string_lossy().into()).unwrap();
        store.connection().execute_batch("PRAGMA synchronous = OFF").unwrap();
        store.set_actor("");
        if store.profile().unwrap().name.is_empty() {
            store.set_profile(Profile { name: name.into(), ..Profile::default() }).unwrap();
        }
        let hub = ShareHub::at(&own, Http::new("http://127.0.0.1:9", "http://127.0.0.1:9", false));
        Person { store, hub }
    }

    /// Ama's project "Launch" with a task, shared with Ben and Eve.
    fn three(&self) -> ([Person; 3], String) {
        let people = ["Ama", "Ben", "Eve"].map(|name| self.person(name));
        let project = people[0].store.create_project("Launch".into()).unwrap().id;
        add_task(&people[0].store, &project, "First");
        people[0].start(&project, &self.address(), PASSWORD).unwrap();
        for new in &people[1..] {
            people[0].let_in(&project, new);
        }
        (people, project)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.relay = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Person {
    fn start(&self, project: &str, address: &str, password: &str) -> Result<Report, CoreError> {
        self.hub.start(&self.store, project, Place::Relay(address, password))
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
        self.hub.let_in(&self.store, project, &asked.code, None).unwrap();
        assert_eq!(new.sync().unwrap().trouble, "");
    }

    fn titles(&self, project: &str) -> Vec<String> {
        let mut titles: Vec<_> = self.store.tasks(project.into()).unwrap().into_iter().map(|task| task.title).collect();
        titles.sort();
        titles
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
fn a_project_travels_through_a_relay_that_can_read_nothing() {
    let world = World::new();
    let (people, project) = world.three();
    let [ama, ben, eve] = &people;
    let task = add_task(&ben.store, &project, "By Ben");
    let made = attach(&ben.store, &task.id, "secret-plan.txt", "Ship it on Friday");
    add_task(&eve.store, &project, "By Eve");
    all_sync(&people);
    let boards = people.each_ref().map(|person| board(&person.store, &project));
    assert!(boards[0].len() > 3 && boards[0] == boards[1] && boards[0] == boards[2]);
    let there = eve.store.attachment_path(made.id).unwrap();
    assert_eq!(std::fs::read_to_string(there).unwrap(), "Ship it on Friday");
    let status = ama.store.share_status(&project).unwrap().unwrap();
    assert!(status.up_to_date(), "{status:?}");

    // All of the relay's data, as it is on its disk, and unpacked once: contents are in Base64.
    let copy = world.folder.join("copy.sqlite");
    world.beside().back_up(&copy).unwrap();
    let data = String::from_utf8_lossy(&std::fs::read(&copy).unwrap()).into_owned();
    let decoded: String = data
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .filter_map(|word| crypto::bytes(word).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    assert!(decoded.contains("\"kind\":\"changes\""), "this did look inside");
    let device = ama.store.device().unwrap();
    for word in ["Launch", "By Ben", "First", "Ama", "Eve", "secret-plan", "Friday", &project, &task.id, &device] {
        // Names are short enough to come up by chance in what's random, so those only as JSON has them.
        let word = if word.len() < 4 { format!("\"{word}\"") } else { word.to_string() };
        assert!(!data.contains(&word) && !decoded.contains(&word), "{word}");
    }
}

#[test]
fn whoever_leaves_or_is_removed_hears_it_and_the_last_one_clears_up() {
    let world = World::new();
    let ([ama, ben, eve], project) = world.three();
    ben.hub.leave(&ben.store, &project).unwrap();
    assert!(ben.store.shared_numbers().unwrap().is_empty());
    add_task(&ama.store, &project, "Without Ben");
    ama.sync().unwrap();
    eve.sync().unwrap();
    assert!(eve.titles(&project).contains(&"Without Ben".into()));
    assert_eq!(ben.titles(&project), ["First"], "a copy of his own");

    let people = ama.store.sharing(&project).unwrap().unwrap().people;
    let me = ama.store.sharing(&project).unwrap().unwrap().me;
    let other = people.into_iter().find(|person| Some(&person.id) != me.as_ref()).unwrap();
    ama.hub.remove(&ama.store, &project, &other.id).unwrap();
    add_task(&ama.store, &project, "Without Eve");
    ama.sync().unwrap();
    let report = eve.sync().unwrap();
    assert!(!report.trouble.is_empty() && !eve.titles(&project).contains(&"Without Eve".into()), "{report:?}");

    assert_eq!(world.beside().projects().unwrap().len(), 1);
    ama.hub.leave(&ama.store, &project).unwrap();
    assert_eq!(world.beside().projects().unwrap().len(), 0);
    assert_eq!(ama.titles(&project).len(), 3);
    // And it can be shared again.
    ama.start(&project, &world.address(), PASSWORD).unwrap();
}

#[test]
fn sharing_that_fails_leaves_nothing_behind() {
    let world = World::with(Limits { projects: 1, ..Limits::default() });
    let ama = world.person("Ama");
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    let refused = |address: &str, password: &str, word: &str| {
        let error = ama.start(&project, address, password).unwrap_err().to_string();
        assert!(error.contains(word), "{error}");
        assert!(ama.store.sharing(&project).unwrap().is_none());
        let check = ama.hub.check(&ama.store, Place::Relay(address, password)).unwrap_err().to_string();
        assert_eq!(check, error);
    };
    let address = world.address();
    refused(&address, "not the password", "password for new projects");
    refused(&address, "", "Enter the relay's password");
    refused("https://", PASSWORD, "address of a relay");
    refused("http://relay.example.org", PASSWORD, "https://");
    world.line.set(1);
    refused(&address, PASSWORD, "Can't reach 127.0.0.1");
    // It's checked, and then the line breaks: nobody knows whether the project was made.
    world.line.set(0);
    ama.hub.check(&ama.store, Place::Relay(&format!(" {address}/ "), PASSWORD)).unwrap();
    ama.start(&project, &address, PASSWORD).unwrap();
    let other = ama.store.create_project("Second".into()).unwrap().id;
    let full = ama.start(&other, &address, PASSWORD).unwrap_err().to_string();
    assert!(full.contains("no room for another project"), "{full}");
    // The password isn't kept anywhere.
    for file in ["store.sqlite", "store.sqlite-wal", "secrets.json"] {
        let data = std::fs::read(world.folder.join("Ama").join(file)).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&data).contains(PASSWORD), "{file}");
    }
}

#[test]
fn a_line_that_loses_things_loses_no_changes() {
    let world = World::new();
    let (people, project) = world.three();
    let ama = &people[0];
    add_task(&ama.store, &project, "Offline");
    world.line.set(1);
    let error = ama.sync().unwrap_err().to_string();
    assert!(error.starts_with(NO_CONNECTION), "{error}");
    assert!(ama.store.share_status(&project).unwrap().unwrap().waiting > 0);
    // Stored, but nobody heard of it.
    world.line.set(2);
    assert!(ama.sync().is_err());
    world.line.set(3);
    for step in 0..40 {
        let person = &people[step % 3];
        let task = add_task(&person.store, &project, &format!("Task {step}"));
        if step % 4 == 0 {
            attach(&person.store, &task.id, "a.txt", &format!("{step}"));
        }
        let _ = person.sync();
    }
    world.line.set(0);
    all_sync(&people);
    let boards = people.each_ref().map(|person| board(&person.store, &project));
    assert_eq!(people[0].titles(&project).len(), 42);
    assert!(boards[0] == boards[1] && boards[0] == boards[2]);
}

#[test]
fn a_request_that_never_arrived_is_sent_again() {
    let world = World::new();
    let (ama, ben) = (world.person("Ama"), world.person("Ben"));
    let project = ama.store.create_project("Launch".into()).unwrap().id;
    ama.start(&project, &world.address(), PASSWORD).unwrap();
    let link = ama.hub.invite(&ama.store, &project, None).unwrap();
    assert!(link.len() < 1000, "{link}");
    world.line.set(1);
    assert!(ben.hub.join(&ben.store, &link).is_err());
    world.line.set(0);
    let asked = ben.hub.join(&ben.store, &link).unwrap();
    // The relay forgets it, as one set back to an older copy would.
    let db = rusqlite::Connection::open(world.folder.join("relay.sqlite")).unwrap();
    assert_eq!(db.execute("DELETE FROM request", []).unwrap(), 1);
    assert!(ama.hub.asking(&ama.store, &project).unwrap().is_empty());
    assert_eq!(ben.sync().unwrap().trouble, "Waiting for an owner to let you in.");
    ama.hub.let_in(&ama.store, &project, &asked.code, None).unwrap();
    assert_eq!(ben.sync().unwrap().trouble, "");
    // A link that was used lets nobody else ask.
    let eve = world.person("Eve");
    let error = eve.hub.join(&eve.store, &link).unwrap_err().to_string();
    assert!(error.contains("isn't on 127.0.0.1"), "{error}");
}

#[test]
fn a_relay_set_back_to_an_older_copy_gets_nothing_wrong() {
    let mut world = World::new();
    let (people, project) = world.three();
    all_sync(&people);
    let copy = world.folder.join("copy.sqlite");
    world.beside().back_up(&copy).unwrap();
    // Meanwhile Ama sent something Ben has and Eve hasn't.
    let [ama, ben, eve] = &people;
    add_task(&ama.store, &project, "Lost there");
    ama.sync().unwrap();
    ben.sync().unwrap();
    world.relay = None;
    let older = World::run(&copy, Limits::default());
    *world.line.to.lock().unwrap() = older.address;
    world.relay = Some(older);
    add_task(&ama.store, &project, "Later");
    let error = ama.sync().map(|report| report.trouble).unwrap_or_else(|error| error.to_string());
    assert!(error.contains("no longer has all that this computer sent"), "{error}");
    // Ben built on what is gone, so his waits for it at Eve's, and both are told. Nobody loses a thing.
    add_task(&ben.store, &project, "By Ben");
    assert_eq!(ben.sync().unwrap().trouble, "");
    assert!(eve.sync().unwrap().trouble.contains("haven't arrived yet"));
    assert_eq!(eve.titles(&project), ["First"]);
    assert_eq!(ben.titles(&project), ["By Ben", "First", "Lost there"]);
    assert_eq!(ama.titles(&project), ["First", "Later", "Lost there"]);
}

#[test]
fn news_comes_within_seconds() {
    let world = World::new();
    let ([ama, ben, _], project) = world.three();
    let (storage, numbers) = (ben.hub.storage().unwrap(), [ben.number()]);
    let mut listeners = Listeners::default();
    listeners.keep(&ben.store, &storage, &ben.hub, &numbers);
    let wait = |listeners: &Listeners, longest: u64| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(longest) {
            if listeners.heard() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };
    // The first answer says where things are.
    assert!(wait(&listeners, 10));
    ben.sync().unwrap();
    while wait(&listeners, 2) {}
    add_task(&ama.store, &project, "Soon there");
    ama.sync().unwrap();
    assert!(wait(&listeners, 10));
    ben.sync().unwrap();
    assert!(ben.titles(&project).contains(&"Soon there".into()));
}

#[test]
fn only_addresses_that_keep_things_private_are_used() {
    let good = [
        ("https://relay.example.org", "https://relay.example.org"),
        (" https://relay.example.org:8443/ ", "https://relay.example.org:8443"),
        ("https://example.org/mugen/", "https://example.org/mugen"),
        ("http://127.0.0.1:8787", "http://127.0.0.1:8787"),
        ("http://localhost", "http://localhost"),
        ("http://[::1]:80", "http://[::1]:80"),
    ];
    for (typed, kept) in good {
        assert_eq!(checked_address(typed).unwrap(), kept);
    }
    let bad = [
        "",
        "relay.example.org",
        "ftp://relay.example.org",
        "https://",
        "https:///path",
        "https://:443",
        "https://me:secret@relay.example.org",
        "https://relay.example.org?x=1",
        "https://relay.example.org#x",
        "https://relay.example.org/a b",
        "https://relay.example.org\\@evil",
        "https://relay.example.org/\r\nHost: evil",
        "http://relay.example.org",
        "http://127.0.0.1.example.org",
        "http://localhost.example.org:80",
        "http://127.0.0.1:80.example.org",
    ];
    for typed in bad {
        assert!(checked_address(typed).is_err(), "{typed}");
    }
    assert!(checked_address(&format!("https://{}", "a".repeat(600))).is_err());
}

fn route(url: &str) -> RelayRoute {
    RelayRoute::open(url, DeviceKeys::new().unwrap(), String::new()).unwrap()
}

#[test]
fn a_clock_that_is_wrong_is_made_up_for() {
    let hour = 60 * 60 * 1000;
    let there = db::now_millis() + hour;
    let said = json!({ "error": "clock", "now": there });
    let (url, asked) =
        stand_in(vec![(401, said.clone()), (200, json!({ "base": null })), (200, json!({ "base": null }))]);
    let route = route(&url);
    assert_eq!(route.copy("0123456789abcdef").unwrap(), None);
    assert_eq!(route.copy("0123456789abcdef").unwrap(), None);
    let times: Vec<i64> = asked
        .lock()
        .unwrap()
        .iter()
        .map(|asked| {
            let line = asked.to_lowercase();
            line.lines().find_map(|line| line.strip_prefix("mugen-time: ")).unwrap().trim().parse().unwrap()
        })
        .collect();
    assert_eq!(times.len(), 3, "and remembered");
    assert!((there - times[0]) > hour - 60_000 && times[1..].iter().all(|time| (there - time).abs() < 60_000));
    // One that never stops saying so isn't asked for ever.
    let (url, asked) = stand_in(vec![(401, said); 9]);
    assert!(self::route(&url).copy("0123456789abcdef").unwrap_err().to_string().contains("clock is wrong"));
    assert_eq!(asked.lock().unwrap().len(), TRIES);
}

#[test]
fn whatever_a_relay_answers_is_an_error_in_plain_words() {
    let number = "0123456789abcdef";
    for (status, body, words) in [
        (200, json!("<html>"), "can't be read"),
        (200, json!([1, 2]), "can't be read"),
        (200, json!({ "entries": "x", "batches": [1], "place": 5 }), "can't be read"),
        (200, json!({ "batches": [], "place": "x" }), "can't be read"),
        (302, json!(null), "doesn't answer like a relay"),
        (404, json!("Not here"), "doesn't answer like a relay"),
        (502, json!(null), "Can't reach"),
        (507, json!({ "error": "full" }), "is full"),
        (422, json!({ "error": "newer" }), "update it"),
    ] {
        let (url, _) = stand_in(vec![(status, body.clone()); 2]);
        let route = route(&url);
        for error in [route.receive(number, "0").unwrap_err(), route.entries(number, 0).unwrap_err()] {
            let error = error.to_string();
            assert!(error.contains(words) || (words == "can't be read" && error.contains("read")), "{body}: {error}");
        }
    }
    // Not everything that answers 200 stored something.
    let (url, _) = stand_in(vec![(200, json!("Welcome!"))]);
    assert!(route(&url).send(number, 0, "x").is_err());
    // Nothing but the name of a file gets into a path.
    let (url, asked) = stand_in(Vec::new());
    for name in ["../base", "", "0123456789abcdef0123456789abcdeF", "0123456789abcdef0123456789abcde/"] {
        assert_eq!(route(&url).file(number, name).unwrap(), None);
    }
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_busy_relay_is_asked_again_a_little_later() {
    let busy = json!({ "error": "busy" });
    let (url, asked) = stand_in(vec![(429, busy.clone()), (200, json!({ "base": "x" }))]);
    assert_eq!(route(&url).copy("0123456789abcdef").unwrap().as_deref(), Some("x"));
    assert_eq!(asked.lock().unwrap().len(), 2);
    let (url, _) = stand_in(vec![(503, busy); 4]);
    assert_eq!(route(&url).copy("0123456789abcdef").unwrap_err().to_string(), BUSY);
}
