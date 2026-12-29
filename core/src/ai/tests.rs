use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;

fn server(replies: Vec<(&'static str, &'static str)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let name = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        replies
            .into_iter()
            .map(|(status, body)| {
                let (mut sock, _) = listener.accept().unwrap();
                let mut input = BufReader::new(&sock);
                let mut request = String::new();
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(input.read_line(&mut request).unwrap(), 0);
                }
                // Closing with some of the request unread resets the connection on Windows.
                let length = request
                    .to_lowercase()
                    .split_once("content-length: ")
                    .map_or(0, |(_, rest)| rest.lines().next().unwrap().parse::<u64>().unwrap());
                std::io::copy(&mut Read::take(&mut input, length), &mut std::io::sink()).unwrap();
                write!(sock, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    .unwrap();
                request.to_lowercase()
            })
            .collect()
    });
    (name, handle)
}
const LIST: &str = r#"{"data":[{"id":"fake-b"},{"id":"fake-a"}]}"#;
const OK: &str = "200 OK";
fn prompt() -> Messages<'static> {
    Messages { system: "system", user: "untrusted text" }
}
#[test]
fn cleartext_only_on_local_addresses() {
    for name in [
        "https://company.example/api",
        "http://[::1]:123/v1",
        "http://[fd00::2]",
        "http://localhost:8000",
        "http://10.3.2.1",
        "http://172.31.1.1",
        "http://192.168.1.2",
        "OpenAI",
        "Anthropic",
        "Google",
        "OpenRouter",
    ] {
        assert!(http::endpoint(name).is_ok(), "{name}");
    }
    for name in [
        "http://public.test",
        "http://127.0.0.1@evil.test",
        "http://172.32.1.1",
        "http://localhost.example",
        "https://user:pass@x",
        "https://x?secret",
        "ftp://localhost",
        "http://8.8.8.8",
        "http://[2001:db8::1]",
    ] {
        assert!(http::endpoint(name).is_err(), "{name}")
    }
}
#[test]
fn json_may_stand_in_a_code_block() {
    for (text, inner) in
        [("```json\n[1]\n```", "[1]\n"), (" [1] ", "[1]"), ("```\n[1]```", "[1]"), ("```[1]", "```[1]")]
    {
        assert_eq!(unfenced(text), inner);
    }
}
#[test]
fn settings_are_local_and_choose_a_tested_model() {
    let (url, thread) = server(vec![(OK, LIST); 3]);
    let s = ProjectStore::open(":memory:".into()).unwrap();
    assert!(s.ai_add(url.clone(), String::new(), "missing".into()).is_err());
    let first = s.ai_add(url.clone(), String::new(), "fake-a".into()).unwrap();
    let second = s.ai_add(url.clone(), String::new(), "fake-b".into()).unwrap();
    assert_eq!(s.ai_providers().unwrap()[0].id, second.id);
    s.ai_select(first.id.clone(), false).unwrap();
    assert_eq!(s.ai_providers().unwrap()[0].id, first.id);
    assert!(!s.export_json().unwrap().contains(&url));
    assert!(s.changes_since(0, 100).unwrap().is_empty());
    s.ai_select(first.id, true).unwrap();
    assert!(!s.ai_providers().unwrap()[0].active);
    assert_eq!(thread.join().unwrap().len(), 3);
}
#[test]
fn reject_redirects_errors_and_echoes() {
    let (url, thread) = server(vec![
        ("302 Found\r\nLocation: http://127.0.0.1:1/secret", "hidden-key"),
        ("400 Bad", "hidden-key"),
        (OK, r#"{"data":[{"id":"hidden-key"}]}"#),
    ]);
    let c = Client::new(&url, "hidden-key".into(), String::new()).unwrap();
    for _ in 0..3 {
        let e = c.models(&AtomicBool::default()).unwrap_err();
        assert!(!e.to_string().contains("hidden-key"));
    }
    for req in thread.join().unwrap() {
        assert!(req.contains("authorization: bearer hidden-key"))
    }
}
#[test]
fn both_formats_and_cancellation() {
    let (url, thread) = server(vec![
        (OK, r#"{"data":[{"id":"one"}],"last_id":"one","has_more":true}"#),
        (OK, LIST),
        (OK, "data: {\"delta\":{\"text\":\"[1]\"}}\n\ndata: {\"type\":\"message_stop\"}\n\n"),
        (OK, "data: {\"choices\":[{\"delta\":{\"content\":\"猫\"}}]}\n\ndata: [DONE]\n\n"),
        (OK, "data: {\"choices\":[{\"delta\":{\"content\":\"part\"}}]}\n\ndata: [DONE]\n\n"),
    ]);
    let mut c = Client::new(&url, "secret".into(), "fake".into()).unwrap();
    let stop = AtomicBool::default();
    c.anthropic = true;
    assert_eq!(c.models(&stop).unwrap().len(), 3);
    assert_eq!(c.json(prompt(), &stop).unwrap(), serde_json::json!([1]));
    c.anthropic = false;
    assert_eq!(c.send(prompt(), &stop).unwrap(), "猫");
    assert!(c.stream(prompt(), &stop, &mut |_| stop.store(true, Ordering::Relaxed)).is_err());
    assert!(c.models(&stop).is_err());
    let headers = thread.join().unwrap();
    assert!(headers[0].contains("x-api-key: secret"));
    assert!(headers[1].contains("/models?after_id=one"));
    assert!(headers[2].contains("post /v1/messages"));
    assert!(headers[3].contains("post /v1/chat/completions"));
}
