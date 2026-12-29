//! A relay as the way to travel: a small server somebody runs (`relay/`), which stores what is sent and
//! hands it out. It knows which keys belong to a project and reads nothing. Every request is signed as
//! `wire.rs` says, by this computer's key for the project, or by the invitation of someone who has only
//! that.
//!
//! Its address is `https://…`, or `http://` for one on this computer, to try things out.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use zeroize::Zeroizing;

use super::crypto::{DeviceKeys, Signer};
use super::git::{BUSY, NO_CONNECTION};
use super::sync::{Page, Put, Route};
use super::{crypto, files, wire};
use crate::error::CoreError;

const SHORT: Duration = Duration::from_secs(30);
/// For what can be large, on a slow line.
const LONG: Duration = Duration::from_secs(300);
/// A little more than a relay waits.
const WAIT: Duration = Duration::from_secs(wire::WAIT + 20);
/// One page of changes: 8 MB, or a single batch as large as they get, with room for how it's written.
const MAX_ANSWER: u64 = 80 * 1024 * 1024;
/// How often to ask again when the relay wants a moment, a second apart.
const TRIES: usize = 3;

/// How this computer proves who it is.
enum As {
    /// In the project, or asking to join with this request.
    Computer(DeviceKeys, String),
    /// Has the link, and no keys yet.
    Invited(Signer),
}

pub(super) struct RelayRoute {
    agent: Agent,
    address: String,
    who: RefCell<As>,
    /// Only while a project is being made.
    password: Option<Zeroizing<String>>,
    /// How far the relay's clock is ahead of the one here, in milliseconds.
    ahead: Cell<i64>,
    /// The project's version there, as last heard.
    seen: Cell<u64>,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }

    /// The relay's word for what is wrong.
    fn word(&self) -> String {
        self.json()["error"].as_str().unwrap_or_default().into()
    }
}

/// The address of a relay as it's kept. An invitation brings one from somebody else.
pub(super) fn checked_address(address: &str) -> Result<String, CoreError> {
    let address = address.trim().trim_end_matches('/');
    let refused = |reason: &str| Err(CoreError::invalid(reason));
    let (rest, is_plain) = match (address.strip_prefix("https://"), address.strip_prefix("http://")) {
        (Some(rest), _) => (rest, false),
        (_, Some(rest)) => (rest, true),
        _ => return refused("The address of a relay starts with https://."),
    };
    let host = rest.split('/').next().unwrap_or_default();
    let is_odd = |c: char| !c.is_ascii_graphic() || "?#@\\\"<>".contains(c);
    if host.is_empty() || host.starts_with(':') || rest.contains(is_odd) || address.len() > 500 {
        return refused("That isn't the address of a relay. It looks like https://relay.example.org.");
    }
    let name = host.strip_suffix(|c: char| c.is_ascii_digit()).map_or(host, |_| {
        host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit())).map_or(host, |it| it.0)
    });
    if is_plain && !["127.0.0.1", "localhost", "[::1]"].contains(&name) {
        return refused("A relay needs https://. Without it, everyone on the way sees who asks for what.");
    }
    Ok(address.into())
}

fn host(address: &str) -> &str {
    address.split("//").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or(address)
}

fn agent(address: &str) -> Agent {
    Agent::config_builder()
        .https_only(address.starts_with("https://"))
        .http_status_as_error(false)
        // A request is signed for one relay's path; nothing good comes of following it elsewhere.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Mugen")
        .tls_config(crate::github::http::tls())
        .build()
        .new_agent()
}

/// What a relay said, in words for people.
fn explain(address: &str, answer: &Answer) -> CoreError {
    let place = host(address);
    CoreError::invalid(match (answer.status, answer.word().as_str()) {
        (_, "unknown") => format!("This project isn't on {place}, or you're not in it."),
        (_, "password") => format!("That isn't the password for new projects on {place}. Ask whoever runs it."),
        (_, "projects") => format!("{place} has no room for another project. Ask whoever runs it."),
        (_, "full") => format!("{place} is full. Whoever runs it can make room."),
        (_, "large") => format!("This is too large for {place}."),
        (_, "newer") => format!("The relay on {place} is older than this Mugen. Ask whoever runs it to update it."),
        (_, "clock") => "This computer's clock is wrong. Set it right, then try again.".into(),
        (_, "taken") => "Other changes are stored in the place of these.".into(),
        (_, "gap") => format!(
            "{place} no longer has all that this computer sent, so nothing more is sent. It may have been set back \
             to an older copy of its data."
        ),
        (_, "busy") => BUSY.into(),
        // The proxy in front answers for a relay that is down.
        (500..=504, _) => format!("{NO_CONNECTION}{place}. Mugen tries again."),
        (_, "wrong") => format!("{place} didn't take what was sent."),
        _ => format!("{place} doesn't answer like a relay. Check the address."),
    })
}

fn send(
    agent: &Agent,
    address: &str,
    (method, path): (&str, &str),
    headers: &[(&str, String)],
    body: &[u8],
    longest: Duration,
) -> Result<Answer, CoreError> {
    let mut request = ureq::http::Request::builder().method(method).uri(format!("{address}{path}"));
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let unreachable = || CoreError::invalid(format!("{NO_CONNECTION}{}. Mugen tries again.", host(address)));
    let request = if body.is_empty() && matches!(method, "GET" | "DELETE") {
        let request = request.body(()).map_err(|_| unreachable())?;
        agent.run(agent.configure_request(request).timeout_global(Some(longest)).build())
    } else {
        let request = request.body(body).map_err(|_| unreachable())?;
        agent.run(agent.configure_request(request).timeout_global(Some(longest)).build())
    };
    let mut answer = request.map_err(|_| unreachable())?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().map_err(|_| unreachable())?;
    Ok(Answer { status, body })
}

/// Whether a project can be made on this relay. Nothing is stored there.
pub(super) fn try_out(address: &str, password: &str) -> Result<(), CoreError> {
    let headers = [(wire::PASSWORD, checked_password(password)?.to_string())];
    let answer = send(&agent(address), address, ("POST", "/v1/check"), &headers, &[], SHORT)?;
    if answer.status == 200 && answer.json()["relay"] == 1 { Ok(()) } else { Err(explain(address, &answer)) }
}

fn checked_password(password: &str) -> Result<Zeroizing<String>, CoreError> {
    let password = password.trim();
    if password.is_empty() || !password.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(CoreError::invalid("Enter the relay's password for new projects. Whoever runs it has it."));
    }
    Ok(Zeroizing::new(password.into()))
}

impl RelayRoute {
    fn new(address: &str, who: As, password: Option<Zeroizing<String>>) -> Result<Self, CoreError> {
        let address = checked_address(address)?;
        let (who, ahead, seen) = (RefCell::new(who), Cell::default(), Cell::default());
        Ok(Self { agent: agent(&address), address, who, password, ahead, seen })
    }

    /// For a project this computer is in, or asked to join with `request`.
    pub(super) fn open(address: &str, keys: DeviceKeys, request: String) -> Result<Self, CoreError> {
        Self::new(address, As::Computer(keys, request), None)
    }

    /// For one that is being shared from here.
    pub(super) fn create(address: &str, keys: DeviceKeys, password: &str) -> Result<Self, CoreError> {
        Self::new(address, As::Computer(keys, String::new()), Some(checked_password(password)?))
    }

    /// For someone with a link.
    pub(super) fn invited(address: &str, link: Signer) -> Result<Self, CoreError> {
        Self::new(address, As::Invited(link), None)
    }

    /// From here on as the computer that made this request.
    pub(super) fn becomes(&self, keys: DeviceKeys, request: String) {
        self.who.replace(As::Computer(keys, request));
    }

    pub(super) fn address(&self) -> &str {
        &self.address
    }

    /// One signed request. A relay with another idea of the time says what it is.
    fn ask(&self, method: &str, path: &str, body: &[u8], longest: Duration) -> Result<Answer, CoreError> {
        let hash = wire::hash(body);
        let mut left = TRIES;
        loop {
            let time = crate::db::now_millis().saturating_add(self.ahead.get()).max(0) as u64;
            let (name, id, signature) = match &*self.who.borrow() {
                As::Computer(keys, _) => {
                    (wire::DEVICE, keys.device().id(), wire::sign(&keys.signer, method, path, time, &hash))
                }
                As::Invited(link) => (wire::INVITE, link.public().into(), wire::sign(link, method, path, time, &hash)),
            };
            let mut headers = vec![
                (name, id),
                (wire::TIME, time.to_string()),
                (wire::HASH, hash.into()),
                (wire::SIGNATURE, signature),
            ];
            if let Some(password) = self.password.as_ref().filter(|_| path == "/v1/projects") {
                headers.push((wire::PASSWORD, password.to_string()));
            }
            let answer = send(&self.agent, &self.address, (method, path), &headers, body, longest)?;
            left -= 1;
            if left == 0 {
                return Ok(answer);
            }
            match (answer.status, answer.json()["now"].as_i64()) {
                (401, Some(now)) => self.ahead.set(now.saturating_sub(crate::db::now_millis())),
                (429 | 503, _) if longest != WAIT => std::thread::sleep(Duration::from_secs(1)),
                _ => return Ok(answer),
            }
        }
    }

    fn get(&self, number: &str, what: &str) -> Result<Value, CoreError> {
        let answer = self.ask("GET", &format!("/v1/projects/{number}/{what}"), &[], LONG)?;
        if answer.status == 200 { Ok(answer.json()) } else { Err(explain(&self.address, &answer)) }
    }

    fn put(&self, method: &str, number: &str, what: &str, body: &[u8]) -> Result<Put, CoreError> {
        let answer = self.ask(method, &format!("/v1/projects/{number}/{what}"), body, LONG)?;
        match (answer.status, answer.word().as_str()) {
            (200, _) if answer.json()["stored"] == true => Ok(Put::Stored),
            (409, "behind") => Ok(Put::Behind),
            _ => Err(explain(&self.address, &answer)),
        }
    }

    /// Takes the project off the relay. Only the last one in it may.
    pub(super) fn remove(&self, number: &str) -> Result<(), CoreError> {
        let answer = self.ask("DELETE", &format!("/v1/projects/{number}"), &[], SHORT)?;
        if answer.status == 200 { Ok(()) } else { Err(explain(&self.address, &answer)) }
    }

    /// Waits until something was stored there, up to a minute, and says whether there was.
    pub(super) fn news(&self, number: &str) -> Result<bool, CoreError> {
        let path = format!("/v1/projects/{number}/news?seen={}", self.seen.get());
        let answer = self.ask("GET", &path, &[], WAIT)?;
        match (answer.status, answer.json()["seen"].as_u64()) {
            (200, Some(seen)) => Ok(self.seen.replace(seen) != seen),
            _ => Err(explain(&self.address, &answer)),
        }
    }
}

fn texts(value: &Value) -> Result<Vec<String>, CoreError> {
    let all = value.as_array().ok_or_else(crypto::unreadable)?;
    all.iter().map(|text| text.as_str().map(str::to_string).ok_or_else(crypto::unreadable)).collect()
}

impl Route for RelayRoute {
    fn entries(&self, number: &str, from: u64) -> Result<Vec<String>, CoreError> {
        let mut all = Vec::new();
        loop {
            let path = format!("/v1/projects/{number}/members?from={}", from + all.len() as u64);
            let mut answer = self.ask("GET", &path, &[], LONG)?;
            if answer.status == 404 && self.password.is_some() {
                // Not made yet.
                return Ok(Vec::new());
            }
            let request = match &*self.who.borrow() {
                As::Computer(_, request) if answer.status == 404 && all.is_empty() => request.clone(),
                _ => String::new(),
            };
            // Asked to join, but that didn't arrive. The relay knows this computer only from it.
            if !request.is_empty() && self.put_request(number, &request).is_ok() {
                answer = self.ask("GET", &path, &[], LONG)?;
            }
            if answer.status != 200 {
                return Err(explain(&self.address, &answer));
            }
            let page = answer.json();
            let entries = texts(&page["entries"])?;
            let is_last = page["more"] != true || entries.is_empty();
            all.extend(entries);
            if is_last {
                return Ok(all);
            }
        }
    }

    fn add_entry(&self, number: &str, n: u64, entry: &str) -> Result<Put, CoreError> {
        if n > 0 {
            return self.put("POST", number, "members", entry.as_bytes());
        }
        let answer = self.ask("POST", "/v1/projects", entry.as_bytes(), LONG)?;
        if answer.status == 200 { Ok(Put::Stored) } else { Err(explain(&self.address, &answer)) }
    }

    /// The batch itself names the entry it was made with; the relay compares that with its newest.
    fn send(&self, number: &str, _: u64, batch: &str) -> Result<Put, CoreError> {
        self.put("POST", number, "batches", batch.as_bytes())
    }

    fn receive(&self, number: &str, place: &str) -> Result<Page, CoreError> {
        let after: u64 = place.parse().unwrap_or_default();
        let page = self.get(number, &format!("batches?after={after}"))?;
        let next = page["place"].as_str().and_then(|place| place.parse::<u64>().ok());
        Ok(Page {
            batches: texts(&page["batches"])?,
            place: next.ok_or_else(crypto::unreadable)?.to_string(),
            more: page["more"] == true,
        })
    }

    fn copy(&self, number: &str) -> Result<Option<String>, CoreError> {
        Ok(self.get(number, "base")?["base"].as_str().map(str::to_string))
    }

    fn put_copy(&self, number: &str, copy: &str) -> Result<(), CoreError> {
        self.put("PUT", number, "base", copy.as_bytes()).map(|_| ())
    }

    fn requests(&self, number: &str) -> Result<Vec<String>, CoreError> {
        texts(&self.get(number, "requests")?["requests"])
    }

    fn put_request(&self, number: &str, request: &str) -> Result<(), CoreError> {
        self.put("POST", number, "requests", request.as_bytes()).map(|_| ())
    }

    fn put_files(&self, number: &str, all: &[(String, Vec<u8>)]) -> Result<(), CoreError> {
        for (name, sealed) in all {
            self.put("PUT", number, &format!("files/{name}"), sealed)?;
        }
        Ok(())
    }

    fn file(&self, number: &str, name: &str) -> Result<Option<Vec<u8>>, CoreError> {
        // From a change someone else made: nothing but a name may get into the path.
        if !files::is_name(name) {
            return Ok(None);
        }
        let answer = self.ask("GET", &format!("/v1/projects/{number}/files/{name}"), &[], LONG)?;
        match (answer.status, answer.word().as_str()) {
            (200, _) => Ok(Some(answer.body)),
            (404, "missing") => Ok(None),
            _ => Err(explain(&self.address, &answer)),
        }
    }

    fn wait(&self, number: &str, _: &str) -> Result<(), CoreError> {
        self.news(number).map(|_| ())
    }
}

/// The address in an invitation says which project of the relay it's for.
pub(super) fn with_number(address: &str, number: &str) -> String {
    format!("{address}#{number}")
}

pub(super) fn without_number(address: &str) -> (&str, &str) {
    address.split_once('#').unwrap_or((address, ""))
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
