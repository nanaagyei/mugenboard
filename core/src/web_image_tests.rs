use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use super::*;
use crate::github::testing::signed_in;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02";

/// A site that answers by path, and keeps each request's head.
fn site(reply: impl Fn(&str) -> (u16, String, Vec<u8>) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = String::new();
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let line = line.unwrap_or_default();
                if line.is_empty() {
                    break;
                }
                head.push_str(&line.to_lowercase());
                head.push('\n');
            }
            let (status, headers, body) = reply(&head);
            log.lock().unwrap().push(head);
            let start =
                format!("HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&[start.into_bytes(), body].concat());
        }
    });
    (url, asked)
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        Folder(std::env::temp_dir().join(format!("openboard-web-{}", uuid::Uuid::new_v4())))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn images(folder: &Folder, signed: Vec<String>, is_test: bool) -> Arc<WebImages> {
    let store = ProjectStore::open(":memory:".into()).unwrap();
    WebImages::with(store, Some(folder.0.clone()), signed_in("http://127.0.0.1:1"), signed, is_test)
}

fn wait(images: &WebImages, url: &str) -> WebImageState {
    let start = Instant::now();
    loop {
        match images.look(url.into()) {
            WebImageState::Loading if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            state => return state,
        }
    }
}

fn message(state: WebImageState) -> String {
    match state {
        WebImageState::Failed { message } => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_image_is_loaded_once_and_kept() {
    let (url, asked) = site(|_| (200, "Content-Type: text/plain\r\n".into(), PNG.to_vec()));
    let folder = Folder::new();
    let first = images(&folder, Vec::new(), true);
    let at = format!("{url}/shot");
    let WebImageState::Ready { path } = wait(&first, &at) else { panic!() };
    assert!(path.ends_with(".png"));
    assert_eq!(std::fs::read(&path).unwrap(), PNG);
    // Also after the app was closed.
    assert_eq!(images(&folder, Vec::new(), true).look(at), WebImageState::Ready { path });
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn nothing_is_asked_once_it_is_turned_off() {
    let (url, asked) = site(|_| (200, String::new(), PNG.to_vec()));
    let folder = Folder::new();
    let images = images(&folder, Vec::new(), true);
    assert!(images.store.web_images_allowed().unwrap());
    images.store.allow_web_images(false).unwrap();
    assert_eq!(images.look(format!("{url}/shot")), WebImageState::Off);
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn only_pictures_are_kept() {
    let (url, _) = site(|head| match head.split_whitespace().nth(1).unwrap() {
        "/page" => (200, "Content-Type: image/png\r\n".into(), b"<html>".to_vec()),
        "/badge" => (200, String::new(), b"<?xml version='1.0'?><svg></svg>".to_vec()),
        "/huge" => (200, String::new(), [&PNG[..16], &[0xff; 8]].concat()),
        "/broken" => (500, String::new(), Vec::new()),
        _ => (404, String::new(), Vec::new()),
    });
    let folder = Folder::new();
    let images = images(&folder, Vec::new(), true);
    for (path, said) in
        [("page", "isn't a picture"), ("badge", "SVG"), ("huge", "too many"), ("broken", "500"), ("gone", "private")]
    {
        let told = message(wait(&images, &format!("{url}/{path}")));
        assert!(told.contains(said), "{path}: {told}");
    }
    assert!(!folder.0.exists());
}

#[test]
fn the_sign_in_goes_only_to_github_and_only_when_it_is_needed() {
    let (elsewhere, seen_elsewhere) = site(|_| (200, String::new(), PNG.to_vec()));
    let target = elsewhere.clone();
    let (github, asked) = site(move |head| match head.contains("authorization: bearer") {
        true => (302, format!("Location: {target}/file\r\n"), Vec::new()),
        false => (404, String::new(), Vec::new()),
    });
    let folder = Folder::new();
    let images = images(&folder, vec![format!("{github}/user-attachments/")], true);
    assert!(matches!(wait(&images, &format!("{github}/user-attachments/1")), WebImageState::Ready { .. }));
    assert!(message(wait(&images, &format!("{github}/other/1"))).contains("private"));
    let sent: Vec<bool> = asked.lock().unwrap().iter().map(|head| head.contains("authorization")).collect();
    assert_eq!(sent, [false, true, false]);
    let seen = seen_elsewhere.lock().unwrap();
    assert!(seen.len() == 1 && !seen[0].contains("authorization") && !seen[0].contains("cookie"), "{seen:?}");
}

#[test]
fn the_local_network_is_out_of_reach() {
    let (url, asked) = site(|_| (200, String::new(), PNG.to_vec()));
    let folder = Folder::new();
    let images = images(&folder, Vec::new(), false);
    for at in [url.clone(), url.replace("http://", "https://"), url.replace("http://127.0.0.1", "https://localhost")] {
        message(wait(&images, &at));
    }
    assert!(asked.lock().unwrap().is_empty());
    for inside in [
        "127.0.0.1",
        "10.1.2.3",
        "192.168.1.1",
        "172.16.0.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "fd00::1",
        "::ffff:10.0.0.1",
        "2002:a00:1::",
        "224.0.0.1",
    ] {
        assert!(!is_outside(inside.parse().unwrap()), "{inside}");
    }
    for outside in ["140.82.112.3", "2606:50c0:8000::154"] {
        assert!(is_outside(outside.parse().unwrap()), "{outside}");
    }
}

#[test]
fn addresses_are_read_as_written_or_not_at_all() {
    let is = |target: &str, url: &str| assert_eq!(address(target).as_deref(), Some(url));
    is("http://a.b/x.png", "https://a.b/x.png");
    is("https://a.b/x?a=1&amp;b=2", "https://a.b/x?a=1&b=2");
    is("https://github.com/o/r/blob/main/docs/a.png?raw=true", "https://raw.githubusercontent.com/o/r/main/docs/a.png");
    is("https://github.com/user-attachments/assets/1-2", "https://github.com/user-attachments/assets/1-2");
    for target in
        ["file:///etc/x.png", "data:image/png;base64,AA", "https://", "https://me:pw@a.b/x", "https://a b/x", "x.png"]
    {
        assert_eq!(address(target), None, "{target}");
    }
}

#[test]
fn the_oldest_make_room() {
    let folder = Folder::new();
    std::fs::create_dir_all(&folder.0).unwrap();
    for (name, age) in [("old", 100), ("new", 1)] {
        let file = std::fs::File::create(folder.0.join(name)).unwrap();
        file.set_len(200 * 1024 * 1024).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
    }
    make_room(&folder.0, 10);
    assert!(!folder.0.join("old").exists() && folder.0.join("new").exists());
}

#[test]
fn a_picture_with_too_many_points_is_refused_in_every_format() {
    let jpg = |high: u16, wide: u16| {
        let start = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC2, 0, 17, 8];
        [&start[..], &high.to_be_bytes(), &wide.to_be_bytes()].concat()
    };
    let webp = |rest: &[u8]| [b"RIFF\0\0\0\0WEBP", rest].concat();
    assert_eq!(kind_of(&jpg(600, 800)), Ok("jpg"));
    assert!(kind_of(&jpg(60_000, 60_000)).is_err());
    assert_eq!(kind_of(&webp(b"VP8X\x0a\0\0\0\0\0\0\0\x1f\x03\0\x57\x02\0")), Ok("webp"));
    assert!(kind_of(&webp(b"VP8X\x0a\0\0\0\0\0\0\0\xff\xff\xff\xff\xff\xff")).is_err());
    assert!(kind_of(&webp(b"VP8L\0\0\0\0\x2f\xff\xff\xff\x0f")).is_err());
    for cut in 0..20 {
        let _ = kind_of(&jpg(1, 1)[..cut.min(17)]);
        let _ = kind_of(&webp(b"VP8X\0\0\0\0")[..cut]);
    }
}
