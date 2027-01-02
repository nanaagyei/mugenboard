//! A stand-in for GitHub on this computer, for tests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

pub(crate) use super::auth::signed_in;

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
            let answer = format!(
                "HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            // In one piece, and then the other side hangs up first: Windows can otherwise cut the
            // connection before the answer was read.
            stream.write_all(answer.as_bytes()).unwrap();
            let _ = stream.shutdown(Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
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
    pub pulls: Vec<Value>,
    /// `GET /repos/…` and so on, without the query.
    pub asked: Vec<String>,
    /// Seconds after 2030-01-01 of the next change. Tests that need an older or newer one set it.
    pub clock: i64,
    /// Reaches the repository but may not label: GitHub then ignores labels without a word.
    pub drops_labels: bool,
    /// The same for who has an issue.
    pub drops_people: bool,
    /// Does the next write, then hangs up before answering.
    pub hang_up: bool,
    /// The sign-in may not read pull requests.
    pub hides_pulls: bool,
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

    /// Who has the issue, from now on.
    pub fn assign(&mut self, number: i64, people: &[&str]) {
        let people: Vec<Value> = people.iter().map(|login| json!({ "login": login })).collect();
        self.edit(number, json!({ "assignees": people }));
    }

    pub fn people(&mut self, number: i64) -> Vec<String> {
        let people = self.issue(number)["assignees"].as_array().cloned().unwrap_or_default();
        people.iter().map(|person| person["login"].as_str().unwrap().to_string()).collect()
    }

    pub fn labels(&mut self, number: i64) -> Vec<String> {
        let labels = self.issue(number)["labels"].as_array().unwrap().clone();
        labels.iter().map(|label| label["name"].as_str().unwrap().to_string()).collect()
    }

    /// Opens a pull request from `branch` in the repository `from`. Numbers start at 1001 here, so
    /// they can't be mistaken for issues.
    pub fn open_pull(&mut self, branch: &str, from: &str, body: &str) -> i64 {
        let number = 1001 + self.pulls.len() as i64;
        self.pulls.push(json!({ "number": number, "title": branch, "body": body, "state": "open", "draft": false,
            "merged_at": null, "closed_at": null, "head": { "ref": branch, "repo": { "full_name": from } },
            "html_url": format!("https://github.com/ama/site/pull/{number}"), "reviews": [] }));
        self.edit_pull(number, json!({}));
        number
    }

    pub fn edit_pull(&mut self, number: i64, fields: Value) {
        self.clock += 1;
        let at = time(self.clock);
        let pull = self.pulls.iter_mut().find(|pull| pull["number"] == number).unwrap();
        for (name, value) in fields.as_object().unwrap() {
            pull[name] = value.clone();
        }
        pull["updated_at"] = json!(at);
    }

    pub fn merge(&mut self, number: i64) {
        let at = time(self.clock + 1);
        self.edit_pull(number, json!({ "state": "closed", "merged_at": at, "closed_at": at }));
    }

    pub fn review(&mut self, number: i64, person: &str, verdict: &str) {
        self.edit_pull(number, json!({}));
        let pull = self.pulls.iter_mut().find(|pull| pull["number"] == number).unwrap();
        pull["reviews"].as_array_mut().unwrap().push(json!({ "user": { "login": person }, "state": verdict }));
    }

    fn list_pulls(&self, rest: &str, page: usize, head: &str) -> (u16, String, Value) {
        if self.hides_pulls {
            return (403, String::new(), json!({ "message": "Resource not accessible by integration" }));
        }
        if let Some(number) = rest.strip_prefix('/').and_then(|rest| rest.strip_suffix("/reviews")) {
            let pull = self.pulls.iter().find(|pull| pull["number"].as_i64() == number.parse().ok()).unwrap();
            return (200, String::new(), pull["reviews"].clone());
        }
        let mut found = self.pulls.clone();
        found.sort_by_key(|pull| std::cmp::Reverse(pull["updated_at"].as_str().unwrap().to_string()));
        let etag = format!(
            "\"p{page}-{}\"",
            found.first().map(|pull| pull["updated_at"].to_string()).unwrap_or_default().replace('"', "")
        );
        if head.to_lowercase().contains(&format!("if-none-match: {}", etag.to_lowercase())) {
            return (304, String::new(), Value::Null);
        }
        let found: Vec<Value> = found.into_iter().skip((page - 1) * 100).take(100).collect();
        (200, format!("ETag: {etag}\r\n"), json!(found))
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
        if let Some(rest) = path.strip_prefix("/repos/ama/site/pulls") {
            return Some(self.list_pulls(rest, option("page").parse().unwrap_or(1), head));
        }
        let sent: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let who = path.strip_prefix("/repos/ama/site/issues/").and_then(|rest| rest.strip_suffix("/assignees"));
        if let Some(number) = who.map(|number| number.parse::<i64>().unwrap()) {
            let mut people = self.people(number);
            for login in sent["assignees"].as_array().unwrap().iter().map(|login| login.as_str().unwrap()) {
                people.retain(|one| one != login);
                if method == "POST" {
                    people.push(login.into());
                }
            }
            if !self.drops_people {
                let people: Vec<&str> = people.iter().map(String::as_str).collect();
                self.assign(number, &people);
            }
            let status = if method == "POST" { 201 } else { 200 };
            return Some((status, String::new(), self.issue(number).clone()));
        }
        let number = path.strip_prefix("/repos/ama/site/issues/").and_then(|text| text.parse::<i64>().ok());
        let missing = Some((404, String::new(), json!({ "message": "Not Found" })));
        let answer = match (method, number) {
            ("GET", None) => {
                let mut found: Vec<Value> = self.issues.clone();
                found.retain(|issue| issue["updated_at"].as_str().unwrap() >= option("since"));
                found.retain(|issue| option("state") == "all" || issue["state"] == "open");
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
