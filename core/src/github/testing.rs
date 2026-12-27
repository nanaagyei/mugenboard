//! A stand-in for GitHub on this computer, for tests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

pub(super) use super::auth::signed_in;

/// An answer: status, extra headers (each ending in a line end), and body. `None` hangs up.
type Reply = Option<(u16, String, Value)>;

/// Answers every request with `reply(head, body)` until it hangs up twice in a row or the test ends.
fn serve(mut reply: impl FnMut(&str, &str) -> Reply + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).unwrap();
            let Some((status, headers, body)) = reply(&head, &String::from_utf8(sent).unwrap()) else { continue };
            let body = if status == 304 { String::new() } else { body.to_string() };
            write!(
                stream,
                "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    url
}

/// Answers each request with the next of `answers`, then hangs up, and keeps what was asked.
pub fn stand_in(answers: Vec<(u16, Value)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    let mut answers = answers.into_iter();
    let url = serve(move |head, body| {
        log.lock().unwrap().push(format!("{head}\n{body}"));
        answers.next().map(|(status, body)| (status, String::new(), body))
    });
    (url, asked)
}

/// A repository, `ama/site`, that keeps its issues and answers the calls sync makes.
#[derive(Default)]
pub struct Repo {
    pub issues: Vec<Value>,
    /// `GET /repos/…` and so on, without the query.
    pub asked: Vec<String>,
    /// Seconds after 2030-01-01 of the next change. Tests that need an older or newer one set it.
    pub clock: i64,
    /// Reaches the repository but may not label: GitHub then ignores labels without a word.
    pub drops_labels: bool,
    /// Does the next write, then hangs up before answering.
    pub hang_up: bool,
    /// Runs during the next write, before it is answered.
    pub meanwhile: Option<Box<dyn FnOnce() + Send>>,
    /// Answers everything with this instead.
    pub refuse: Option<(u16, String, Value)>,
}

pub struct FakeGitHub {
    pub url: String,
    repo: Arc<Mutex<Repo>>,
}

impl FakeGitHub {
    pub fn new() -> FakeGitHub {
        let repo = Arc::new(Mutex::new(Repo::default()));
        let served = repo.clone();
        let url = serve(move |head, body| served.lock().unwrap().reply(head, body));
        FakeGitHub { url, repo }
    }

    pub fn repo(&self) -> MutexGuard<'_, Repo> {
        self.repo.lock().unwrap()
    }
}

impl Repo {
    pub fn add(&mut self, title: &str, body: &str, labels: &[&str]) -> i64 {
        let number = self.issues.len() as i64 + 1;
        self.issues.push(json!({ "number": number, "title": title, "body": body, "labels": named(&json!(labels)),
            "state": "open", "html_url": format!("https://github.com/ama/site/issues/{number}"), "updated_at": "" }));
        self.touch(number);
        number
    }

    pub fn issue(&mut self, number: i64) -> &mut Value {
        self.issues.iter_mut().find(|issue| issue["number"] == number).unwrap()
    }

    /// Someone changes `fields` on github.com.
    pub fn edit(&mut self, number: i64, fields: Value) {
        for (name, value) in fields.as_object().unwrap() {
            self.issue(number)[name] = if name == "labels" { named(value) } else { value.clone() };
        }
        self.touch(number);
    }

    pub fn labels(&mut self, number: i64) -> Vec<String> {
        let labels = self.issue(number)["labels"].as_array().unwrap().clone();
        labels.iter().map(|label| label["name"].as_str().unwrap().to_string()).collect()
    }

    /// The writes asked for since the last look.
    pub fn writes(&mut self) -> usize {
        std::mem::take(&mut self.asked).iter().filter(|line| !line.starts_with("GET")).count()
    }

    fn touch(&mut self, number: i64) {
        self.clock += 1;
        let at = time(self.clock);
        self.issue(number)["updated_at"] = json!(at);
    }

    fn reply(&mut self, head: &str, body: &str) -> Reply {
        let mut words = head.split_whitespace();
        let (method, target) = (words.next().unwrap(), words.next().unwrap());
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        self.asked.push(format!("{method} {path}"));
        if let Some(answer) = &self.refuse {
            return Some(answer.clone());
        }
        let option = |name: &str| {
            query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default()
        };
        let sent: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let number = path.strip_prefix("/repos/ama/site/issues/").and_then(|text| text.parse::<i64>().ok());
        let missing = Some((404, String::new(), json!({ "message": "Not Found" })));
        let answer = match (method, number) {
            ("GET", None) => {
                let mut found: Vec<Value> = self.issues.clone();
                found.retain(|issue| issue["updated_at"].as_str().unwrap() >= option("since"));
                if option("direction") == "desc" {
                    found.reverse();
                }
                let page: usize = option("page").parse().unwrap_or(1);
                let size: usize = option("per_page").parse().unwrap();
                let etag = format!("\"{}-{}\"", self.clock, option("since"));
                if head.contains(&format!("if-none-match: {etag}")) || head.contains(&format!("If-None-Match: {etag}"))
                {
                    return Some((304, String::new(), Value::Null));
                }
                let found: Vec<Value> = found.into_iter().skip((page - 1) * size).take(size).collect();
                return Some((200, format!("ETag: {etag}\r\n"), json!(found)));
            }
            ("POST", None) => {
                let number = self.add(sent["title"].as_str().unwrap(), sent["body"].as_str().unwrap(), &[]);
                if !self.drops_labels {
                    self.issue(number)["labels"] = named(&sent["labels"]);
                }
                (201, String::new(), self.issue(number).clone())
            }
            (_, Some(number)) if !self.issues.iter().any(|issue| issue["number"] == number) => return missing,
            ("GET", Some(number)) => (200, String::new(), self.issue(number).clone()),
            ("PATCH", Some(number)) => {
                if sent["title"].as_str().is_some_and(|title| title.chars().count() > 256) {
                    let body = json!({ "message": "Validation Failed" });
                    return Some((422, String::new(), body));
                }
                let mut fields = sent;
                if self.drops_labels {
                    fields.as_object_mut().unwrap().remove("labels");
                }
                self.edit(number, fields);
                (200, String::new(), self.issue(number).clone())
            }
            _ => return missing,
        };
        if method != "GET"
            && let Some(meanwhile) = self.meanwhile.take()
        {
            meanwhile();
        }
        if method != "GET" && std::mem::take(&mut self.hang_up) { None } else { Some(answer) }
    }
}

/// `clock` seconds after the start of 2030, as GitHub writes times.
fn time(clock: i64) -> String {
    super::sync::github_time((1_893_456_000 + clock) * 1000)
}

fn named(names: &Value) -> Value {
    names.as_array().into_iter().flatten().map(|name| json!({ "name": name, "color": "0e8a16" })).collect()
}
