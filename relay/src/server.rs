//! Answers requests: who asks, whether they may, and what they get. A project that doesn't exist and one
//! that is none of someone's business get the same answer, and nothing about either is ever printed.
//!
//! | Request | Does |
//! |---|---|
//! | `GET /health` | For monitoring |
//! | `POST /v1/check` | Whether a project could be made, with the password |
//! | `POST /v1/projects` | Makes one from the first entry of its member list, with the password |
//! | `DELETE /v1/projects/{id}` | By the last computer that is in it |
//! | `GET`, `POST /v1/projects/{id}/members` | The member list `?from=` an entry; the next entry |
//! | `GET`, `POST /v1/projects/{id}/batches` | Changes `?after=` a place; more of them |
//! | `GET`, `PUT /v1/projects/{id}/base` | The starting copy |
//! | `GET`, `POST /v1/projects/{id}/requests` | Requests to join |
//! | `GET`, `PUT /v1/projects/{id}/files/{name}` | Attached files |
//! | `GET /v1/projects/{id}/news?seen=` | Waits up to a minute for anything new |

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http::{self, Answer, Bad, Head};
use crate::limits::{self, Buckets, Limits};
use crate::share::{Public, wire};
use crate::store::{self, About, Refused, Store, Who};

/// Enough for what one request does. The usual size would be reserved for every connection.
const STACK: usize = 1024 * 1024;

pub struct Relay {
    store: Store,
    limits: Limits,
    /// The hash of the password for new projects. Without one, nobody can make any.
    password: Option<Public>,
    connections: AtomicUsize,
    receiving: AtomicU64,
    asked: Buckets,
    tried: Buckets,
    waiting: Mutex<HashMap<String, usize>>,
}

/// A relay that answers, until this is dropped. For tests; the program never stops by itself.
pub struct Running {
    pub address: SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The thread waits for a connection.
        let _ = TcpStream::connect(self.address);
    }
}

type Done = Result<Answer, Refused>;

fn said(value: Value) -> Answer {
    Answer { status: 200, body: value.to_string().into_bytes(), is_json: true }
}

fn stored(done: Result<(), Refused>) -> Done {
    done.map(|()| said(json!({ "stored": true })))
}

fn refusal(status: u16, word: &str) -> Answer {
    Answer { status, body: json!({ "error": word }).to_string().into_bytes(), is_json: true }
}

impl From<Refused> for Answer {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Unknown => refusal(404, "unknown"),
            Refused::Conflict("missing") => refusal(404, "missing"),
            Refused::Conflict(word) => refusal(409, word),
            Refused::Wrong => refusal(422, "wrong"),
            Refused::Newer => refusal(422, "newer"),
            Refused::Full(word) => refusal(507, word),
            Refused::Broken(why) => {
                eprintln!("mugen-relay: {why}");
                refusal(500, "broken")
            }
        }
    }
}

fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |since| since.as_millis() as u64)
}

/// Counts something while it's there.
struct Held<'a>(&'a AtomicU64, u64);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}

/// What a request says about who made it. Nothing of it is proven yet.
struct Signed<'a> {
    time: u64,
    body: Public,
    signature: &'a str,
}

impl<'a> Signed<'a> {
    fn of(head: &'a Head) -> Option<Self> {
        Some(Self {
            time: head.header(wire::TIME)?.parse().ok()?,
            body: Public::try_from(head.header(wire::HASH)?.to_string()).ok()?,
            signature: head.header(wire::SIGNATURE)?,
        })
    }

    fn is_by(&self, key: &Public, head: &Head) -> bool {
        wire::is_signed(key, &head.method, &head.path, self.time, &self.body, self.signature)
    }
}

/// The one number a question asks with, such as `?after=12`.
fn number(query: &str, name: &str) -> Option<u64> {
    let (key, value) = query.split_once('=')?;
    // As large as SQLite counts.
    value.parse().ok().filter(|number| key == name && *number <= i64::MAX as u64)
}

impl Relay {
    /// `password` is what someone needs to make a project here. Without one, nobody can.
    pub fn open(data: &Path, password: Option<&str>, limits: Limits) -> Result<Self, String> {
        let store = Store::open(data, limits.clone()).map_err(|error| format!("{}: {error}", data.display()))?;
        Ok(Self {
            store,
            limits,
            password: password.map(|password| wire::hash(password.as_bytes())),
            connections: AtomicUsize::new(0),
            receiving: AtomicU64::new(0),
            asked: Buckets::default(),
            tried: Buckets::default(),
            waiting: Mutex::default(),
        })
    }

    pub fn projects(&self) -> Result<Vec<About>, String> {
        self.store.all().map_err(|error| format!("{error:?}"))
    }

    pub fn remove(&self, number: &str) -> Result<bool, String> {
        self.store.remove(number).map_err(|error| format!("{error:?}"))
    }

    /// Writes a whole copy to a new file.
    pub fn back_up(&self, to: &Path) -> Result<(), String> {
        self.store.back_up(to).map_err(|error| format!("{error:?}"))
    }

    /// Puts a backup in the place of the data at `data`. The relay can't be running.
    pub fn restore(data: &Path, from: &mut impl std::io::Read) -> Result<(), String> {
        store::restore(data, from)
    }

    /// Answers whatever comes, for good.
    pub fn serve(self: &Arc<Self>, listener: &TcpListener) {
        self.serve_until(listener, &std::sync::atomic::AtomicBool::new(false));
    }

    /// Answers on another thread, on any free port of this computer.
    pub fn start(self: Arc<Self>) -> std::io::Result<Running> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let running = Running { address: listener.local_addr()?, stop: Arc::default() };
        let stop = running.stop.clone();
        std::thread::spawn(move || self.serve_until(&listener, &stop));
        Ok(running)
    }

    fn serve_until(self: &Arc<Self>, listener: &TcpListener, stop: &std::sync::atomic::AtomicBool) {
        for stream in listener.incoming() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else {
                // Out of file handles, most likely: some come back in a moment.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if self.connections.fetch_add(1, Ordering::Relaxed) >= self.limits.connections {
                self.connections.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let relay = self.clone();
            let answers = move || {
                // Also given back when a request makes it panic.
                struct Leaves(Arc<Relay>);
                impl Drop for Leaves {
                    fn drop(&mut self) {
                        self.0.connections.fetch_sub(1, Ordering::Relaxed);
                    }
                }
                let relay = Leaves(relay);
                relay.0.connection(stream);
            };
            if std::thread::Builder::new().stack_size(STACK).spawn(answers).is_err() {
                self.connections.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn connection(&self, mut stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let mut head = match http::head(&mut stream) {
            Ok(head) => head,
            Err(Bad::Status(status)) => return http::answer(&mut stream, &refusal(status, "unclear"), 0),
            Err(Bad::Gone) => return,
        };
        let answer = match self.answer(&mut stream, &mut head) {
            Ok(answer) => answer,
            Err(Bad::Status(status)) => refusal(status, "unclear"),
            Err(Bad::Gone) => return,
        };
        http::answer(&mut stream, &answer, head.length);
    }

    /// All that is sent, if it's not too much, and what was signed.
    fn body(&self, stream: &mut TcpStream, head: &mut Head, most: u64) -> Result<Result<Vec<u8>, Answer>, Bad> {
        if head.length > most {
            return Ok(Err(refusal(413, "large")));
        }
        let length = head.length;
        let before = self.receiving.fetch_add(length, Ordering::Relaxed);
        let _held = Held(&self.receiving, length);
        if before + length > limits::RECEIVING {
            return Ok(Err(refusal(503, "busy")));
        }
        let signed = Signed::of(head).map(|signed| signed.body);
        let body = http::body(stream, head)?;
        if signed != Some(wire::hash(&body)) {
            return Ok(Err(refusal(400, "unclear")));
        }
        Ok(Ok(body))
    }

    fn answer(&self, stream: &mut TcpStream, head: &mut Head) -> Result<Answer, Bad> {
        let (path, query) = head.path.split_once('?').unwrap_or((&head.path, ""));
        let (path, query) = (path.to_string(), query.to_string());
        let parts: Vec<&str> = path.split('/').skip(1).collect();
        match (head.method.as_str(), &parts[..]) {
            ("GET", ["health"]) => {
                let is_well = self.store.is_well();
                Ok(if is_well { said(json!({ "relay": 1 })) } else { refusal(500, "broken") })
            }
            ("POST", ["v1", "check"]) => Ok(match self.may_create(head) {
                Ok(()) => self.store.has_room().map_or_else(Answer::from, |()| said(json!({ "relay": 1 }))),
                Err(answer) => answer,
            }),
            ("POST", ["v1", "projects"]) => {
                if let Err(answer) = self.may_create(head) {
                    return Ok(answer);
                }
                let body = match self.body(stream, head, limits::ENTRY)? {
                    Ok(body) => body,
                    Err(answer) => return Ok(answer),
                };
                Ok(self.create(head, &body).unwrap_or_else(Answer::from))
            }
            (_, ["v1", "projects", number, rest @ ..]) if store::is_number(number) => {
                self.in_project(stream, head, number, rest, &query)
            }
            _ => Ok(refusal(404, "unknown")),
        }
    }

    fn may_create(&self, head: &Head) -> Result<(), Answer> {
        if !self.tried.take("", limits::TRIES, limits::TRIES / 60.0, Instant::now()) {
            return Err(refusal(429, "busy"));
        }
        // Hashes are compared, so how long it takes says nothing about the password.
        let given = head.header(wire::PASSWORD).map(|password| wire::hash(password.as_bytes()));
        if given.is_some() && given == self.password { Ok(()) } else { Err(refusal(403, "password")) }
    }

    fn create(&self, head: &Head, body: &[u8]) -> Done {
        let entry = std::str::from_utf8(body).map_err(|_| Refused::Wrong)?;
        let (computer, members) = Store::starts(entry)?;
        let signed = Signed::of(head).ok_or(Refused::Wrong)?;
        if !signed.is_by(&computer.sign, head) {
            return Err(Refused::Wrong);
        }
        stored(self.store.create(members, entry))
    }

    /// Everything below a project. Who asks is settled before anything long is read, except for
    /// requests to join: those prove themselves.
    fn in_project(
        &self,
        stream: &mut TcpStream,
        head: &mut Head,
        number: &str,
        rest: &[&str],
        query: &str,
    ) -> Result<Answer, Bad> {
        let unknown = || Ok(refusal(404, "unknown"));
        let project = match self.store.project(number) {
            Ok(project) => Some(project),
            Err(Refused::Unknown) => None,
            Err(refused) => return Ok(refused.into()),
        };
        if head.method == "POST" && rest == ["requests"] {
            let body = match self.body(stream, head, limits::REQUEST)? {
                Ok(body) => body,
                Err(answer) => return Ok(answer),
            };
            let Some(project) = project else { return unknown() };
            let Some((_, computer)) = std::str::from_utf8(&body).ok().and_then(|text| Store::asks(&project, text))
            else {
                return unknown();
            };
            let (id, text) = (computer.id(), String::from_utf8_lossy(&body));
            return Ok(match self.let_through(head, Some((computer.sign, Who::Asking)), &id) {
                Ok(_) => stored(self.store.put_request(number, &text)).unwrap_or_else(Answer::from),
                Err(answer) => answer,
            });
        }
        let (id, known) = match (&project, head.header(wire::DEVICE), head.header(wire::INVITE)) {
            (Some(project), Some(device), None) => match self.store.who(project, device) {
                Ok(known) => (device.to_string(), known),
                Err(refused) => return Ok(refused.into()),
            },
            (Some(project), None, Some(invite)) => {
                let open = Public::try_from(invite.to_string()).ok();
                let open = open.filter(|invite| project.members.invites.contains_key(invite));
                (invite.to_string(), open.map(|invite| (invite, Who::Asking)))
            }
            _ => (String::new(), None),
        };
        let who = match self.let_through(head, known, &id) {
            Ok(who) => who,
            Err(answer) => return Ok(answer),
        };
        let method = head.method.clone();
        let is_get = |what: &str| method == "GET" && rest == [what];
        let by = match &who {
            Who::In(by) => by.clone(),
            _ if is_get("members") => String::new(),
            // Whoever waits to be let in hears of it at once.
            Who::Asking if is_get("news") => id.clone(),
            _ => return unknown(),
        };
        let most = match (method.as_str(), rest) {
            ("POST", ["members"]) => limits::ENTRY,
            ("POST", ["batches"]) | ("PUT", ["base"]) => limits::BATCH,
            ("PUT", ["files", name]) if store::is_file(name) => limits::FILE,
            _ => 0,
        };
        let body = match self.body(stream, head, most)? {
            Ok(body) => body,
            Err(answer) => return Ok(answer),
        };
        let text = std::str::from_utf8(&body).unwrap_or_default();
        let done = match (method.as_str(), rest) {
            ("GET", ["members"]) => {
                self.store.entries(number, crate::server::number(query, "from").unwrap_or_default(), &who).map(said)
            }
            ("POST", ["members"]) => stored(self.store.add_entry(number, &by, text)),
            ("GET", ["batches"]) => {
                self.store.batches(number, crate::server::number(query, "after").unwrap_or_default()).map(said)
            }
            ("POST", ["batches"]) => stored(self.store.add_batch(number, &by, text)),
            ("GET", ["base"]) => self.store.base(number).map(said),
            ("PUT", ["base"]) => stored(self.store.put_base(number, &by, text)),
            ("GET", ["requests"]) => self.store.requests(number).map(said),
            ("GET", ["files", name]) if store::is_file(name) => {
                self.store.file(number, name).map(|body| Answer { status: 200, body, is_json: false })
            }
            ("PUT", ["files", name]) if store::is_file(name) => stored(self.store.put_file(number, name, &body)),
            ("GET", ["news"]) => self.news(number, &by, crate::server::number(query, "seen").unwrap_or_default()),
            ("DELETE", []) => match project {
                // The others would lose what they didn't get yet.
                Some(project) if project.members.current().count() > 1 => Err(Refused::Conflict("others")),
                _ => stored(self.store.remove(number).map(|_| ())),
            },
            _ => Err(Refused::Unknown),
        };
        Ok(done.unwrap_or_else(Answer::from))
    }

    /// Checks the signature, the time, and how much this one asks. `known` is nothing for a stranger,
    /// who gets the same answer as for a wrong signature, after the same work.
    fn let_through(&self, head: &Head, known: Option<(Public, Who)>, id: &str) -> Result<Who, Answer> {
        let unknown = || refusal(404, "unknown");
        let signed = Signed::of(head).ok_or_else(unknown)?;
        // A key like any other, that nobody has.
        let nobody = Public([
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07, 0x3a, 0x0e, 0xe1,
            0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07, 0x51, 0x1a,
        ]);
        let is_right = signed.is_by(known.as_ref().map_or(&nobody, |(key, _)| key), head);
        let who = known.filter(|_| is_right).ok_or_else(unknown)?.1;
        let now = now();
        if signed.time.abs_diff(now) > wire::CLOCK {
            let mut answer = refusal(401, "clock");
            answer.body = json!({ "error": "clock", "now": now }).to_string().into_bytes();
            return Err(answer);
        }
        if !self.asked.take(id, self.limits.at_once, self.limits.rate, Instant::now()) {
            return Err(refusal(429, "busy"));
        }
        Ok(who)
    }

    fn news(&self, number: &str, by: &str, seen: u64) -> Done {
        /// Gives the place back however the waiting ends.
        struct Waits<'a>(&'a Relay, &'a str);
        impl Drop for Waits<'_> {
            fn drop(&mut self) {
                let mut waiting = self.0.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(count) = waiting.get_mut(self.1) {
                    *count -= 1;
                    if *count == 0 {
                        waiting.remove(self.1);
                    }
                }
            }
        }
        let is_too_many = {
            let mut waiting = self.waiting.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            // Some connections stay free for those who bring something.
            let all: usize = waiting.values().sum();
            let own = waiting.entry(by.into()).or_default();
            *own += 1;
            *own > limits::WAITING || all >= self.limits.connections * 3 / 4
        };
        let _waits = Waits(self, by);
        // Then the answer comes at once, and they ask again as often as they would without waiting.
        if is_too_many {
            return Ok(refusal(429, "busy"));
        }
        let version = self.store.wait(number, seen, Duration::from_secs(wire::WAIT))?;
        Ok(said(json!({ "seen": version })))
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
