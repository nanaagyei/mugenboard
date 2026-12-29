use std::io::{Read, Write};

use super::*;
use crate::share::Members;
use crate::share::batch::{self, Kind, Seen};
use crate::share::chain::tests::Group;
use crate::share::chain::{Change, Who as Whom};
use crate::share::crypto::{DeviceKeys, Signer};
use crate::share::invite::made_by;

const PASSWORD: &str = "sixteen-letters-or-more";

struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Self {
        let mut name = [0; 8];
        getrandom::fill(&mut name).unwrap();
        let path = std::env::temp_dir().join(format!("mugen-relay-{:x}", u64::from_le_bytes(name)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn relay(&self, limits: Limits) -> Arc<Relay> {
        Arc::new(Relay::open(&self.0.join("relay.sqlite"), Some(PASSWORD), limits).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Sends these bytes and reads what comes back until the end.
fn raw(address: SocketAddr, bytes: &[u8]) -> std::io::Result<(u16, Vec<u8>)> {
    let mut stream = TcpStream::connect(address)?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.write_all(bytes)?;
    let mut all = Vec::new();
    stream.read_to_end(&mut all)?;
    let at = all.windows(4).position(|four| four == b"\r\n\r\n").ok_or(std::io::ErrorKind::UnexpectedEof)?;
    let status = std::str::from_utf8(&all[9..12]).unwrap().parse().unwrap();
    let length: usize = String::from_utf8_lossy(&all[..at])
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: ").and_then(|value| value.parse().ok()))
        .unwrap();
    let body = all.split_off(at + 4);
    if body.len() == length { Ok((status, body)) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
}

/// A request before it's sent, to be spoiled by tests.
struct Asks {
    method: &'static str,
    path: String,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Asks {
    fn by(name: &'static str, id: String, key: &Signer, method: &'static str, path: String, body: &[u8]) -> Self {
        let (hash, time) = (wire::hash(body), now());
        let signature = wire::sign(key, method, &path, time, &hash);
        let headers = vec![
            (name, id),
            (wire::TIME, time.to_string()),
            (wire::HASH, hash.into()),
            (wire::SIGNATURE, signature),
            (wire::PASSWORD, PASSWORD.into()),
        ];
        Self { method, path, headers, body: body.into() }
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.iter_mut().find(|(key, _)| *key == name).unwrap().1 = value.into();
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let headers: String = self.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
        let head = format!("{} {} HTTP/1.1\r\nHost: x\r\n{headers}", self.method, self.path);
        [format!("{head}Content-Length: {}\r\n\r\n", self.body.len()).as_bytes(), &self.body].concat()
    }

    fn send(&self, address: SocketAddr) -> (u16, Value) {
        let (status, body) = raw(address, &self.bytes()).unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

fn asks(keys: &DeviceKeys, method: &'static str, path: &str, body: &[u8]) -> Asks {
    Asks::by(wire::DEVICE, keys.device().id(), &keys.signer, method, path.into(), body)
}

/// Ama's project on a relay, and whoever she lets in.
struct World {
    folder: Folder,
    relay: Running,
    ama: DeviceKeys,
    members: Members,
}

fn unknown() -> (u16, Value) {
    (404, json!({ "error": "unknown" }))
}

fn ok() -> (u16, Value) {
    (200, json!({ "stored": true }))
}

fn no(status: u16, word: &str) -> (u16, Value) {
    (status, json!({ "error": word }))
}

fn start(keys: &DeviceKeys, number: &str) -> (Members, String) {
    let (entry, first) = Members::start(keys, number, Public([9; 32]), "ama").unwrap();
    (Members::read(&first, [entry.as_str()]).ok().unwrap(), entry)
}

impl World {
    fn new(limits: Limits) -> Self {
        let folder = Folder::new();
        let relay = folder.relay(limits).start().unwrap();
        let ama = DeviceKeys::new().unwrap();
        let (members, entry) = start(&ama, "0123456789abcdef");
        assert_eq!(asks(&ama, "POST", "/v1/projects", entry.as_bytes()).send(relay.address), ok());
        Self { folder, relay, ama, members }
    }

    fn path(&self, what: &str) -> String {
        format!("/v1/projects/{}/{what}", self.members.number)
    }

    fn ask(&self, keys: &DeviceKeys, method: &'static str, what: &str, body: &[u8]) -> (u16, Value) {
        asks(keys, method, &self.path(what), body).send(self.relay.address)
    }

    /// Stores an entry by Ama and takes it in here.
    fn put(&mut self, entry: &str) {
        assert_eq!(self.ask(&self.ama, "POST", "members", entry.as_bytes()), ok());
        self.members.take(&self.members.hash_at(0).unwrap(), entry).ok().unwrap();
    }

    /// Someone new, by an invitation that nobody asked with.
    fn let_in(&mut self, person: &str) -> DeviceKeys {
        let (new, id) = (DeviceKeys::new().unwrap(), Public(wire::hash(person.as_bytes()).0));
        let invite = Change::Invite { id, person: None, ends: 1 };
        self.put(&self.members.write(&self.ama, invite).unwrap());
        self.put(&self.members.add(&self.ama, person, new.device(), id).unwrap());
        new
    }

    fn batch(&self, keys: &DeviceKeys, last: &Seen, contents: &[u8]) -> (String, Seen) {
        batch::seal(&self.members, keys, Kind::Changes, last, contents).unwrap()
    }

    fn batches(&self, keys: &DeviceKeys, after: u64) -> Vec<String> {
        let (status, page) = self.ask(keys, "GET", &format!("batches?after={after}"), b"");
        assert_eq!(status, 200);
        page["batches"].as_array().unwrap().iter().map(|text| text.as_str().unwrap().into()).collect()
    }
}

#[test]
fn what_is_stored_comes_back_as_it_was() {
    let mut world = World::new(Limits::default());
    let ben = world.let_in("ben");
    let (one, seen) = world.batch(&world.ama, &Seen::default(), b"one");
    let (two, _) = world.batch(&world.ama, &seen, b"two");
    let (his, _) = world.batch(&ben, &Seen::default(), b"his");
    for (keys, text) in [(&world.ama, &one), (&ben, &his), (&world.ama, &two)] {
        assert_eq!(world.ask(keys, "POST", "batches", text.as_bytes()), ok());
    }
    assert_eq!(world.batches(&ben, 0), [one, his, two.clone()]);
    assert_eq!(world.batches(&ben, 2), [two]);
    assert_eq!(world.ask(&ben, "GET", "batches?after=3", b"").1["place"], "3");
    // From before the relay was set back: everything again.
    assert_eq!(world.batches(&ben, 99).len(), 3);

    let (status, list) = world.ask(&ben, "GET", "members?from=1", b"");
    assert_eq!((status, list["entries"].as_array().unwrap().len(), &list["more"]), (200, 2, &json!(false)));

    assert_eq!(world.ask(&ben, "GET", "base", b""), (200, json!({ "base": null })));
    let copy = batch::seal(&world.members, &world.ama, Kind::Copy, &Seen::default(), b"all").unwrap().0;
    assert_eq!(world.ask(&world.ama, "PUT", "base", copy.as_bytes()), ok());
    assert_eq!(world.ask(&ben, "GET", "base", b"").1["base"], copy);

    // Every byte there is, and one that is there already stays.
    let name = "0123456789abcdef0123456789abcdef";
    let file: Vec<u8> = (0..=255).cycle().take(200_000).collect();
    assert_eq!(world.ask(&ben, "GET", &format!("files/{name}"), b""), no(404, "missing"));
    for content in [&file[..], b"other"] {
        assert_eq!(world.ask(&world.ama, "PUT", &format!("files/{name}"), content), ok());
    }
    let there = asks(&ben, "GET", &world.path(&format!("files/{name}")), b"").bytes();
    assert!(raw(world.relay.address, &there).unwrap() == (200, file));
    assert_eq!(raw(world.relay.address, b"GET /health HTTP/1.1\r\n\r\n").unwrap(), (200, b"{\"relay\":1}".to_vec()));
}

/// Every question there is about a project.
fn questions(number: &str) -> Vec<(&'static str, String)> {
    let mut all = vec![("DELETE", format!("/v1/projects/{number}"))];
    for (method, what) in [
        ("GET", "members?from=0"),
        ("POST", "members"),
        ("GET", "batches?after=0"),
        ("POST", "batches"),
        ("GET", "base"),
        ("PUT", "base"),
        ("GET", "requests"),
        ("POST", "requests"),
        ("GET", "files/0123456789abcdef0123456789abcdef"),
        ("PUT", "files/0123456789abcdef0123456789abcdef"),
        ("GET", "news?seen=0"),
        ("GET", "nothing"),
    ] {
        all.push((method, format!("/v1/projects/{number}/{what}")));
    }
    all
}

#[test]
fn nobody_can_tell_a_project_from_none() {
    let world = World::new(Limits::default());
    let stranger = DeviceKeys::new().unwrap();
    for (there, not) in questions(&world.members.number).into_iter().zip(questions("ffffffffffffffff")) {
        let ask = |(method, path): &(&'static str, String)| asks(&stranger, method, path, b"x").bytes();
        let [one, other] = [&there, &not].map(|question| raw(world.relay.address, &ask(question)).unwrap());
        assert_eq!((&one, one.0), (&other, 404), "{there:?}");
        // Neither with Ama's id, nor without any.
        let ama = Asks::by(wire::DEVICE, world.ama.device().id(), &stranger.signer, there.0, there.1.clone(), b"x");
        assert_eq!(raw(world.relay.address, &ama.bytes()).unwrap(), other, "{there:?}");
        let bare = format!("{} {} HTTP/1.1\r\n\r\n", there.0, there.1);
        let status = raw(world.relay.address, bare.as_bytes()).unwrap().0;
        assert!([400, 404].contains(&status), "{there:?}");
        let elsewhere = raw(world.relay.address, bare.replace(&world.members.number, "ffffffffffffffff").as_bytes());
        assert_eq!(elsewhere.unwrap().0, status, "{there:?}");
    }
}

#[test]
fn a_signature_is_for_one_request_only() {
    let world = World::new(Limits::default());
    let (text, _) = world.batch(&world.ama, &Seen::default(), b"one");
    let whole = || asks(&world.ama, "POST", &world.path("batches"), text.as_bytes());
    let refused = |asks: Asks, status: u16| {
        assert_eq!(asks.send(world.relay.address).0, status);
        assert!(world.batches(&world.ama, 0).is_empty());
    };
    refused(Asks { path: world.path("base"), method: "PUT", ..whole() }, 404);
    refused(Asks { path: world.path("batches?x=1"), ..whole() }, 404);
    refused(Asks { method: "PUT", ..whole() }, 404);
    refused(whole().with(wire::TIME, (now() + 1).to_string()), 404);
    refused(whole().with(wire::HASH, String::from(wire::hash(b"other"))), 404);
    refused(whole().with(wire::SIGNATURE, ""), 404);
    // Signed right, with other contents than were signed.
    let mut other = whole();
    other.body[0] ^= 1;
    refused(other, 400);
    assert_eq!(whole().send(world.relay.address), ok());
}

#[test]
fn a_wrong_clock_is_told_the_time_and_strangers_are_not() {
    let world = World::new(Limits::default());
    let at = |keys: &DeviceKeys, time: u64| {
        let path = world.path("base");
        let hash = wire::hash(b"");
        let signature = wire::sign(&keys.signer, "GET", &path, time, &hash);
        let asks = asks(keys, "GET", &path, b"").with(wire::TIME, time.to_string());
        asks.with(wire::SIGNATURE, signature).send(world.relay.address)
    };
    let hour = 60 * 60 * 1000;
    for time in [0, now() - hour, now() + hour, u64::MAX] {
        let (status, said) = at(&world.ama, time);
        assert_eq!((status, &said["error"]), (401, &json!("clock")));
        assert!(said["now"].as_u64().unwrap().abs_diff(now()) < 60_000);
        assert_eq!(at(&DeviceKeys::new().unwrap(), time), unknown());
    }
    assert_eq!(at(&world.ama, now() - 60_000).0, 200);
}

#[test]
fn repeated_and_reordered_requests_do_no_harm() {
    let mut world = World::new(Limits::default());
    let (one, seen) = world.batch(&world.ama, &Seen::default(), b"one");
    let (two, _) = world.batch(&world.ama, &seen, b"two");
    let (other, _) = world.batch(&world.ama, &Seen::default(), b"other");
    let send = |world: &World, text: &str| world.ask(&world.ama, "POST", "batches", text.as_bytes());
    assert_eq!(send(&world, &two), no(409, "gap"));
    assert_eq!(send(&world, &one), ok());
    assert_eq!(send(&world, &one), ok());
    assert_eq!(send(&world, &other), no(409, "taken"));
    assert_eq!(world.batches(&world.ama, 0), std::slice::from_ref(&one));

    let invite = |name: &str| Change::Invite { id: wire::hash(name.as_bytes()), person: None, ends: 1 };
    let entry = world.members.write(&world.ama, invite("a")).unwrap();
    let late = world.members.write(&world.ama, invite("b")).unwrap();
    world.put(&entry);
    let add = |world: &World, entry: &str| world.ask(&world.ama, "POST", "members", entry.as_bytes());
    assert_eq!(add(&world, &entry), ok(), "again");
    assert_eq!(add(&world, &late), no(409, "behind"));
    let mut ahead = world.members.clone();
    let next = ahead.write(&world.ama, invite("c")).unwrap();
    ahead.take(&ahead.hash_at(0).unwrap(), &next).ok().unwrap();
    assert_eq!(add(&world, &ahead.write(&world.ama, invite("d")).unwrap()), no(409, "behind"), "one is missing");
    assert_eq!(world.ask(&world.ama, "GET", "members?from=0", b"").1["entries"].as_array().unwrap().len(), 2);

    // Made with the old list, and stored only when it was before.
    assert_eq!(send(&world, &two), no(409, "behind"));
    assert_eq!(send(&world, &one), ok(), "that one is there");
    // Making the project again, after an answer that got lost, and another under its number.
    let first = world.ask(&world.ama, "GET", "members?from=0", b"").1["entries"][0].as_str().unwrap().to_string();
    assert_eq!(asks(&world.ama, "POST", "/v1/projects", first.as_bytes()).send(world.relay.address), ok());
    let eve = DeviceKeys::new().unwrap();
    let (_, hers) = start(&eve, &world.members.number);
    assert_eq!(asks(&eve, "POST", "/v1/projects", hers.as_bytes()).send(world.relay.address), no(409, "taken"));
}

#[test]
fn a_starting_copy_gives_way_only_to_a_newer_one() {
    let mut world = World::new(Limits::default());
    let copy = |world: &World, keys: &DeviceKeys| {
        batch::seal(&world.members, keys, Kind::Copy, &Seen::default(), b"all").unwrap().0
    };
    let old = copy(&world, &world.ama);
    let ben = world.let_in("ben");
    let new = copy(&world, &ben);
    for text in [&new, &old] {
        let keys = if *text == new { &ben } else { &world.ama };
        assert_eq!(world.ask(keys, "PUT", "base", text.as_bytes()), ok());
        assert_eq!(world.ask(&ben, "GET", "base", b"").1["base"], new);
    }
    // One is no batch of changes, and the other way around, and nobody passes on someone else's.
    assert_eq!(world.ask(&ben, "POST", "batches", new.as_bytes()), no(422, "wrong"));
    let (changes, _) = world.batch(&ben, &Seen::default(), b"x");
    assert_eq!(world.ask(&ben, "PUT", "base", changes.as_bytes()), no(422, "wrong"));
    assert_eq!(world.ask(&world.ama, "POST", "batches", changes.as_bytes()), no(422, "wrong"));
    assert_eq!(world.ask(&world.ama, "PUT", "base", new.as_bytes()), no(422, "wrong"));
}

#[test]
fn whoever_was_removed_learns_that_and_nothing_else() {
    let mut world = World::new(Limits::default());
    let ben = world.let_in("ben");
    let (late, _) = world.batch(&ben, &Seen::default(), b"late");
    let gone = world.members.remove_entry(&world.ama, Whom::Person("ben".into()), |_| 0).unwrap();
    world.put(&gone);
    let after = world.members.write(&world.ama, Change::Invite { id: Public([5; 32]), person: None, ends: 1 });
    world.put(&after.unwrap());
    let (_, list) = world.ask(&ben, "GET", "members?from=0", b"");
    let list = list["entries"].as_array().unwrap();
    assert_eq!((list.len(), &list[3]), (4, &json!(gone)), "not the entry after it");
    for (method, path) in questions(&world.members.number) {
        if path.ends_with("members?from=0") {
            continue;
        }
        assert_eq!(asks(&ben, method, &path, b"").send(world.relay.address), unknown(), "{method} {path}");
    }
    assert_eq!(world.ask(&ben, "POST", "batches", late.as_bytes()), unknown());
    // The last one there may take the project off the relay.
    assert_eq!(world.ask(&world.ama, "GET", "base", b"").0, 200);
    let delete = || asks(&world.ama, "DELETE", &format!("/v1/projects/{}", world.members.number), b"");
    assert_eq!(delete().send(world.relay.address), ok());
    assert_eq!(delete().send(world.relay.address), unknown());
}

#[test]
fn only_the_last_one_may_remove_a_project() {
    let mut world = World::new(Limits::default());
    world.let_in("ben");
    let path = format!("/v1/projects/{}", world.members.number);
    assert_eq!(asks(&world.ama, "DELETE", &path, b"").send(world.relay.address), no(409, "others"));
    assert_eq!(world.ask(&world.ama, "GET", "base", b"").0, 200);
}

#[test]
fn only_owners_change_the_list() {
    let mut world = World::new(Limits::default());
    let ben = world.let_in("ben");
    let entry = world.members.write(&world.ama, Change::Invite { id: Public([5; 32]), person: None, ends: 1 }).unwrap();
    assert_eq!(world.ask(&ben, "POST", "members", entry.as_bytes()), no(422, "wrong"), "someone else's");
    // As Ben would write it if his Mugen let him.
    let mut text: Value = serde_json::from_str(&entry).unwrap();
    text["by"] = ben.device().id().into();
    assert_eq!(world.ask(&ben, "POST", "members", text.to_string().as_bytes()), no(422, "wrong"));
    assert_eq!(world.ask(&world.ama, "POST", "members", b"{}"), no(422, "wrong"));
    assert_eq!(world.ask(&world.ama, "GET", "members?from=0", b"").1["entries"].as_array().unwrap().len(), 3);
}

/// An invitation as in a link, and requests made with it.
struct Invitation(Vec<u8>, Signer, Public);

impl Invitation {
    fn new(name: &str) -> Self {
        let seed = wire::hash(name.as_bytes()).0;
        let key = Signer::from_seed(&seed);
        let id = key.public();
        Self(seed.into(), key, id)
    }

    fn request(&self, members: &Members, keys: &DeviceKeys) -> String {
        use crate::share::crypto::text;
        let body = json!({ "v": 1, "number": members.number, "computer": keys.device(), "names": {} }).to_string();
        let parts: [&[u8]; 2] = [&self.2.0, body.as_bytes()];
        let purpose = "mugen share join v1";
        let request = json!({
            "invite": self.2,
            "request": text(body.as_bytes()),
            "invited": Signer::from_seed(&self.0.clone().try_into().unwrap()).sign(purpose, &parts),
            "signature": keys.signer.sign(purpose, &parts),
        });
        assert!(made_by(members, &request.to_string()).is_some());
        request.to_string()
    }
}

#[test]
fn an_invitation_shows_the_list_and_lets_someone_ask() {
    let mut world = World::new(Limits::default());
    let link = Invitation::new("link");
    let by_link = |world: &World, what: &str| {
        Asks::by(wire::INVITE, link.2.into(), &link.1, "GET", world.path(what), b"").send(world.relay.address)
    };
    assert_eq!(by_link(&world, "members?from=0"), unknown(), "not made yet");
    world.put(&world.members.write(&world.ama, Change::Invite { id: link.2, person: None, ends: 1 }).unwrap());
    assert_eq!(by_link(&world, "members?from=0").0, 200);
    for what in ["batches?after=0", "base", "requests", "files/0123456789abcdef0123456789abcdef"] {
        assert_eq!(by_link(&world, what), unknown(), "{what}");
    }
    let ben = DeviceKeys::new().unwrap();
    let request = link.request(&world.members, &ben);
    assert_eq!(world.ask(&ben, "GET", "members?from=0", b""), unknown(), "hasn't asked");
    // The request of one computer in the name of another, and one without the link.
    let eve = DeviceKeys::new().unwrap();
    assert_eq!(world.ask(&eve, "POST", "requests", request.as_bytes()), unknown());
    let mut forged: Value = serde_json::from_str(&request).unwrap();
    forged["invited"] = forged["signature"].clone();
    assert_eq!(world.ask(&ben, "POST", "requests", forged.to_string().as_bytes()), unknown());
    for _ in 0..2 {
        assert_eq!(world.ask(&ben, "POST", "requests", request.as_bytes()), ok());
    }
    assert_eq!(world.ask(&ben, "GET", "members?from=0", b"").0, 200);
    assert_eq!(world.ask(&ben, "GET", "news?seen=0", b"").0, 200);
    assert_eq!(world.ask(&ben, "GET", "batches?after=0", b""), unknown());
    assert_eq!(world.ask(&world.ama, "GET", "requests", b"").1, json!({ "requests": [request] }));
    // More than a few with one invitation are too many.
    for at in 1..limits::REQUESTS + 2 {
        let other = DeviceKeys::new().unwrap();
        let request = link.request(&world.members, &other);
        let wanted = if at < limits::REQUESTS { ok() } else { no(507, "full") };
        assert_eq!(world.ask(&other, "POST", "requests", request.as_bytes()), wanted, "{at}");
    }
    // Let in: the link and all requests with it are used up.
    world.put(&world.members.add(&world.ama, "ben", ben.device(), link.2).unwrap());
    assert_eq!(world.ask(&world.ama, "GET", "requests", b"").1, json!({ "requests": [] }));
    assert_eq!(by_link(&world, "members?from=0"), unknown());
    assert_eq!(world.ask(&ben, "GET", "batches?after=0", b"").0, 200);
    let late = Invitation::request(
        &link,
        &{
            let mut open = world.members.clone();
            open.invites.insert(link.2, crate::share::chain::Invite { person: None, ends: 1, by: "ama".into() });
            open
        },
        &eve,
    );
    assert_eq!(world.ask(&eve, "POST", "requests", late.as_bytes()), unknown());
}

#[test]
fn there_is_an_end_to_everything() {
    const KB: u64 = 1024;
    let limits = Limits { projects: 2, project: 100 * KB, total: 150 * KB, ..Limits::default() };
    let mut world = World::new(limits);
    let address = world.relay.address;
    let file = |world: &World, keys: &DeviceKeys, name: char, size: u64| {
        let what = format!("files/{}", name.to_string().repeat(32));
        world.ask(keys, "PUT", &what, &vec![7; size as usize])
    };
    // One project, and then all together.
    assert_eq!(file(&world, &world.ama, 'a', 80 * KB), ok());
    assert_eq!(file(&world, &world.ama, 'b', 30 * KB), no(507, "full"));
    assert_eq!(world.ask(&world.ama, "GET", &format!("files/{}", "b".repeat(32)), b""), no(404, "missing"));
    let (batch, _) = world.batch(&world.ama, &Seen::default(), &vec![1; 30_000]);
    assert_eq!(world.ask(&world.ama, "POST", "batches", batch.as_bytes()), no(507, "full"));
    let zoe = DeviceKeys::new().unwrap();
    let (members, entry) = start(&zoe, "fedcba9876543210");
    let create = |keys: &DeviceKeys, entry: &str| asks(keys, "POST", "/v1/projects", entry.as_bytes());
    assert_eq!(create(&zoe, &entry).send(address), ok());
    let hers = World {
        members,
        ama: zoe,
        folder: Folder::new(),
        relay: world.folder.relay(Limits::default()).start().unwrap(),
    };
    let path = hers.path(&format!("files/{}", "a".repeat(32)));
    assert_eq!(asks(&hers.ama, "PUT", &path, &vec![7; 75 * KB as usize]).send(address), no(507, "full"));
    let third = DeviceKeys::new().unwrap();
    let (_, entry) = start(&third, "0000000000000000");
    assert_eq!(create(&third, &entry).send(address), no(507, "projects"));
    // The password, for making one and for asking whether one could.
    let check = |password: &str| asks(&third, "POST", "/v1/check", b"").with(wire::PASSWORD, password).send(address);
    assert_eq!(check(PASSWORD), no(507, "projects"));
    assert_eq!(check("something-else-entirely"), no(403, "password"));
    assert_eq!(create(&third, &entry).with(wire::PASSWORD, "").send(address), no(403, "password"));

    // Someone can be removed from a project that is full.
    assert_eq!(file(&world, &world.ama, 'c', 15 * KB), ok());
    world.let_in("ben");
    world.put(&world.members.remove_entry(&world.ama, Whom::Person("ben".into()), |_| 0).unwrap());

    // Too large is said before anything of it is read.
    let too_large = |method: &'static str, what: &str, most: u64| {
        let mut asks = asks(&world.ama, method, &world.path(what), b"");
        asks.headers.push(("content-length", (most + 1).to_string()));
        let head = String::from_utf8(asks.bytes()).unwrap().replace("Content-Length: 0\r\n", "");
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(head.as_bytes()).unwrap();
        let mut said = [0; 12];
        stream.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"HTTP/1.1 413", "{what}");
    };
    too_large("PUT", &format!("files/{}", "d".repeat(32)), limits::FILE);
    too_large("POST", "batches", limits::BATCH);
    too_large("PUT", "base", limits::BATCH);
    too_large("POST", "members", limits::ENTRY);
    too_large("POST", "requests", limits::REQUEST);
    too_large("GET", "base", 0);
    // Tries at the password, by everyone together.
    let refused = (0..limits::TRIES as usize + 5).filter(|_| check("wrong") == no(429, "busy")).count();
    assert!(refused > 5, "{refused}");
}

#[test]
fn nobody_asks_too_often() {
    let mut world = World::new(Limits { at_once: 5.0, rate: 0.001, ..Limits::default() });
    let ben = world.let_in("ben");
    let busy = |keys: &DeviceKeys| (0..8).filter(|_| world.ask(keys, "GET", "base", b"").0 == 429).count();
    assert_eq!(busy(&ben), 3);
    // Strangers use up nothing of someone's, not even with their id.
    let eve = DeviceKeys::new().unwrap();
    let id = world.ama.device().id();
    for _ in 0..20 {
        let asks = Asks::by(wire::DEVICE, id.clone(), &eve.signer, "GET", world.path("base"), b"");
        assert_eq!(asks.send(world.relay.address), unknown());
    }
    // She used two for the entries that let him in.
    assert_eq!(busy(&world.ama), 5);
}

#[test]
fn news_wakes_those_who_wait_and_nothing_else_does() {
    let mut world = World::new(Limits::default());
    let ben = world.let_in("ben");
    let seen = world.ask(&ben, "GET", "news?seen=0", b"").1["seen"].as_u64().unwrap();
    let wait = || asks(&ben, "GET", &world.path(&format!("news?seen={seen}")), b"");
    let address = world.relay.address;
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| (wait().send(address), Instant::now()));
        // Reading, and storing what is there already, are no news.
        world.batches(&world.ama, 0);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished());
        let (batch, _) = world.batch(&world.ama, &Seen::default(), b"one");
        let sent = Instant::now();
        assert_eq!(world.ask(&world.ama, "POST", "batches", batch.as_bytes()), ok());
        let ((status, said), heard) = waiting.join().unwrap();
        assert_eq!((status, said["seen"].as_u64()), (200, Some(seen + 1)));
        assert!(heard - sent < Duration::from_secs(5));
    });
    // One computer can't take up all the places.
    let seen = seen + 1;
    let open: Vec<TcpStream> = (0..limits::WAITING)
        .map(|_| {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(&asks(&ben, "GET", &world.path(&format!("news?seen={seen}")), b"").bytes()).unwrap();
            stream
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(world.ask(&ben, "GET", &format!("news?seen={seen}"), b""), no(429, "busy"));
    assert_eq!(world.ask(&world.ama, "GET", "news?seen=0", b"").0, 200, "others still can");
    drop(open);
}

#[test]
fn what_is_unclear_is_refused() {
    let world = World::new(Limits::default());
    let status = |bytes: &[u8]| raw(world.relay.address, bytes).unwrap().0;
    assert_eq!(status(b"POST /v1/check HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"), 411);
    assert_eq!(status(b"POST /v1/check HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab"), 400);
    assert_eq!(status(b"POST /v1/check HTTP/1.1\r\nContent-Length: +1\r\n\r\na"), 400);
    assert_eq!(status(b"POST /v1/check HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n"), 400);
    assert_eq!(status(b"nonsense\r\n\r\n"), 400);
    assert_eq!(status(format!("GET / HTTP/1.1\r\nX: {}", "x".repeat(20_000)).as_bytes()), 431);
    assert_eq!(status(b"GET /../health HTTP/1.1\r\n\r\n"), 404);
    // More than was announced: a second request, perhaps, that a proxy didn't see.
    let mut two = asks(&world.ama, "GET", &world.path("base"), b"").bytes();
    two.extend(b"GET /health HTTP/1.1\r\n\r\n");
    assert_eq!(status(&two), 400);
    // Said twice, so nobody knows which counts.
    let mut double = asks(&world.ama, "GET", &world.path("base"), b"");
    double.headers.push((wire::DEVICE, world.ama.device().id()));
    assert_eq!(double.send(world.relay.address), unknown());
}

#[test]
fn too_many_connections_are_closed_and_come_back() {
    let world = World::new(Limits { connections: 4, ..Limits::default() });
    let open: Vec<TcpStream> = (0..4).map(|_| TcpStream::connect(world.relay.address).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(300));
    assert!(raw(world.relay.address, b"GET /health HTTP/1.1\r\n\r\n").is_err());
    drop(open);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(raw(world.relay.address, b"GET /health HTTP/1.1\r\n\r\n").unwrap().0, 200);
}

#[test]
fn many_at_once_lose_nothing() {
    let mut world = World::new(Limits::default());
    let people: Vec<DeviceKeys> = ["ben", "eve", "zoe", "kim"].map(|name| world.let_in(name)).into();
    std::thread::scope(|scope| {
        for keys in &people {
            let world = &world;
            scope.spawn(move || {
                let mut last = Seen::default();
                for at in 0..30 {
                    let (text, seen) = world.batch(keys, &last, format!("{at}").as_bytes());
                    assert_eq!(world.ask(keys, "POST", "batches", text.as_bytes()), ok());
                    last = seen;
                }
            });
        }
    });
    let all = world.batches(&world.ama, 0);
    assert_eq!(all.len(), 120);
    for keys in &people {
        let own: Vec<u64> = all
            .iter()
            .filter_map(|text| batch::about(text).filter(|about| about.by == keys.device().id()))
            .map(|about| about.n)
            .collect();
        assert_eq!(own, (1..=30).collect::<Vec<_>>());
    }
}

#[test]
fn a_long_list_comes_in_pages() {
    let world = World::new(Limits::default());
    let (mut last, mut sent) = (Seen::default(), Vec::new());
    for at in 0..limits::PAGE_BATCHES + 30 {
        let (text, seen) = world.batch(&world.ama, &last, format!("{at}").as_bytes());
        assert_eq!(world.ask(&world.ama, "POST", "batches", text.as_bytes()), ok());
        (last, _) = (seen, sent.push(text));
    }
    let (_, page) = world.ask(&world.ama, "GET", "batches?after=0", b"");
    assert_eq!((page["more"].as_bool(), page["place"].as_str()), (Some(true), Some("200")));
    assert_eq!([world.batches(&world.ama, 0), world.batches(&world.ama, 200)].concat(), sent);
}

#[test]
fn a_backup_is_whole_and_an_operator_can_remove() {
    let world = World::new(Limits::default());
    let (text, _) = world.batch(&world.ama, &Seen::default(), b"one");
    assert_eq!(world.ask(&world.ama, "POST", "batches", text.as_bytes()), ok());
    // Beside the running one, as the command does.
    let beside = world.folder.relay(Limits::default());
    let copy = Folder::new();
    beside.back_up(&copy.0.join("relay.sqlite")).unwrap();
    let all = beside.projects().unwrap();
    assert_eq!((all.len(), all[0].number.as_str(), all[0].idle), (1, "0123456789abcdef", 0));
    assert!(all[0].bytes > text.len() as u64);
    assert!(beside.remove("0123456789abcdef").unwrap() && !beside.remove("0123456789abcdef").unwrap());
    assert_eq!(world.ask(&world.ama, "GET", "base", b""), unknown());
    let restored = World { relay: copy.relay(Limits::default()).start().unwrap(), folder: copy, ..world };
    assert_eq!(restored.batches(&restored.ama, 0), [text]);
}

#[test]
fn a_restore_takes_only_a_whole_backup_and_only_while_it_is_stopped() {
    let world = World::new(Limits::default());
    let backup = world.folder.0.join("backup");
    world.folder.relay(Limits::default()).back_up(&backup).unwrap();
    let backup = std::fs::read(backup).unwrap();
    let (text, _) = world.batch(&world.ama, &Seen::default(), b"later");
    assert_eq!(world.ask(&world.ama, "POST", "batches", text.as_bytes()), ok());
    let data = world.folder.0.join("relay.sqlite");
    let restore = |bytes: &[u8]| Relay::restore(&data, &mut &bytes[..]).map_err(|error| error.contains("running"));
    assert_eq!(restore(&backup), Err(true));
    for broken in [&b"nonsense"[..], b"", &backup[..backup.len() / 2]] {
        assert_eq!(restore(broken), Err(false));
    }
    assert_eq!(world.batches(&world.ama, 0), [text], "still as it was");

    let other = Folder::new();
    let path = other.0.join("relay.sqlite");
    for _ in 0..2 {
        Relay::restore(&path, &mut &backup[..]).unwrap();
    }
    let restored = World { relay: other.relay(Limits::default()).start().unwrap(), folder: other, ..world };
    assert_eq!(restored.batches(&restored.ama, 0), [""; 0]);
    assert!(path.with_extension("before-restore.sqlite").exists() && !path.with_extension("restoring").exists());
}

#[test]
fn without_a_password_nobody_makes_a_project() {
    let folder = Folder::new();
    let relay = Relay::open(&folder.0.join("relay.sqlite"), None, Limits::default()).unwrap();
    let relay = Arc::new(relay).start().unwrap();
    let ama = DeviceKeys::new().unwrap();
    let check = asks(&ama, "POST", "/v1/check", b"");
    assert_eq!(check.send(relay.address), no(403, "password"));
    for given in ["", PASSWORD] {
        let check = asks(&ama, "POST", "/v1/check", b"").with(wire::PASSWORD, given);
        assert_eq!(check.send(relay.address), no(403, "password"));
    }
}

/// What the test below starts and kills: this test binary, as a relay.
#[test]
#[ignore = "started by killed_at_any_moment"]
fn serves_until_it_is_killed() {
    let Ok(folder) = std::env::var("MUGEN_RELAY_TEST") else { return };
    let folder = std::path::PathBuf::from(folder);
    let relay = Arc::new(Relay::open(&folder.join("relay.sqlite"), Some(PASSWORD), Limits::default()).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(folder.join("port.new"), listener.local_addr().unwrap().to_string()).unwrap();
    std::fs::rename(folder.join("port.new"), folder.join("port")).unwrap();
    relay.serve(&listener);
}

#[test]
fn killed_at_any_moment_it_keeps_what_it_said_is_stored() {
    let folder = Folder::new();
    let port = folder.0.join("port");
    let run = || {
        let _ = std::fs::remove_file(&port);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server::tests::serves_until_it_is_killed", "--ignored"])
            .env("MUGEN_RELAY_TEST", &folder.0)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        while !port.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        (child, std::fs::read_to_string(&port).unwrap().parse::<SocketAddr>().unwrap())
    };
    let ama = DeviceKeys::new().unwrap();
    let (members, entry) = start(&ama, "0123456789abcdef");
    let path = "/v1/projects/0123456789abcdef/batches";
    let (mut child, mut address) = run();
    assert_eq!(asks(&ama, "POST", "/v1/projects", entry.as_bytes()).send(address), ok());
    let (mut last, mut stored) = (Seen::default(), Vec::new());
    for round in 0..12u64 {
        let kill = scope_kill(child, Duration::from_millis(20 + round * 17));
        // The same batch goes out again until it's surely stored, as the engine does.
        loop {
            let (text, seen) = batch::seal(&members, &ama, Kind::Changes, &last, &vec![round as u8; 20_000]).unwrap();
            let request = asks(&ama, "POST", path, text.as_bytes()).bytes();
            match raw(address, &request) {
                Ok((status, body)) => {
                    assert_eq!((status, body), (200, b"{\"stored\":true}".to_vec()));
                    (last, _) = (seen, stored.push(text));
                }
                Err(_) => {
                    kill.join().unwrap();
                    (child, address) = run();
                    assert_eq!(asks(&ama, "POST", path, text.as_bytes()).send(address), ok(), "round {round}");
                    (last, _) = (seen, stored.push(text));
                    break;
                }
            }
        }
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let db = rusqlite::Connection::open(folder.0.join("relay.sqlite")).unwrap();
    let whole: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
    let mut query = db.prepare("SELECT text FROM batch ORDER BY seq").unwrap();
    let there: Vec<String> = query.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!((whole.as_str(), there == stored), ("ok", true));
    let sizes =
        "SELECT bytes = (SELECT SUM(LENGTH(text)) FROM batch) + (SELECT SUM(LENGTH(text)) FROM entry) FROM project";
    assert!(db.query_row(sizes, [], |row| row.get::<_, bool>(0)).unwrap(), "counted right");
}

fn scope_kill(mut child: std::process::Child, after: Duration) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(after);
        child.kill().unwrap();
        child.wait().unwrap();
    })
}

#[test]
fn the_list_is_the_one_the_core_tests_use() {
    // Keeps `Group`, which the shared files' own tests need, from being unused here.
    assert_eq!(Group::new(&DeviceKeys::new().unwrap()).members.head(), 0);
}
