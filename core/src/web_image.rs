//! Images in notes that are on the web: loaded in the background, kept in `WebImages/` beside the store.
//!
//! Notes can come from other people, so an address is only ever read, over HTTPS, without cookies or
//! anything about the person here. It never reaches into the local network, and what comes back is kept
//! only when it is a picture. GitHub shows a private repository's images only to who may see them: for
//! those two places alone, the person's sign-in is sent when GitHub refuses without it.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::Connection;
use sha2::{Digest, Sha256};
use ureq::config::Config;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::attachments;
use crate::db;
use crate::error::CoreError;
use crate::github::{GitHub, http::tls};
use crate::store::ProjectStore;

const MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_KEPT: u64 = 300 * 1024 * 1024;
/// More than this many points would take hundreds of megabytes to show.
const MAX_POINTS: u64 = 80_000_000;
const MAX_ADDRESS: usize = 2048;
const WORKERS: u32 = 3;
/// A failed image is asked for again after this long.
const AGAIN: Duration = Duration::from_secs(120);
const KINDS: [&str; 4] = ["png", "jpg", "gif", "webp"];
/// The only places that are ever sent the GitHub sign-in.
const GITHUB_FILES: [&str; 2] = ["https://github.com/user-attachments/", "https://raw.githubusercontent.com/"];

pub(crate) fn create_table(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE web_image (one INTEGER PRIMARY KEY CHECK (one = 1), allowed INTEGER NOT NULL DEFAULT 1);
         INSERT INTO web_image (one) VALUES (1);",
    )?;
    Ok(())
}

#[uniffi::export]
impl ProjectStore {
    /// Whether images in notes are loaded from the web. For this device only.
    pub fn web_images_allowed(&self) -> Result<bool, CoreError> {
        Ok(self.connection().query_row("SELECT allowed FROM web_image", [], |row| row.get(0))?)
    }

    pub fn allow_web_images(&self, allowed: bool) -> Result<(), CoreError> {
        let connection = self.connection();
        db::in_write(&connection, || {
            connection.execute("UPDATE web_image SET allowed = ?1", [allowed])?;
            Ok(())
        })
    }
}

/// The address to load for one in notes, or nothing when it isn't a web address.
pub(crate) fn address(target: &str) -> Option<String> {
    let target = target.trim().replace("&amp;", "&");
    let rest = target.strip_prefix("https://").or_else(|| target.strip_prefix("http://"))?;
    let is_plain =
        !rest.contains(|letter: char| letter.is_whitespace() || letter.is_control() || "<>\"\\".contains(letter));
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !is_plain || host.is_empty() || host.contains('@') || rest.len() > MAX_ADDRESS {
        return None;
    }
    // GitHub's page about a picture, instead of the picture.
    if let Some(page) = rest.strip_prefix("github.com/") {
        let parts: Vec<&str> = page.split(['?', '#']).next().unwrap_or_default().splitn(4, '/').collect();
        if let [owner, name, "blob" | "raw", file] = parts[..] {
            return Some(format!("https://raw.githubusercontent.com/{owner}/{name}/{file}"));
        }
    }
    Some(format!("https://{rest}"))
}

/// What an app shows for an image on the web.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WebImageState {
    Ready {
        path: String,
    },
    /// Ask again in a moment.
    Loading,
    Failed {
        message: String,
    },
    /// Turned off in Settings: the text shows.
    Off,
}

enum Known {
    Loading,
    Ready(PathBuf),
    Failed(String, Instant),
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<String>,
    known: HashMap<String, Known>,
    workers: u32,
}

/// Loads the images of notes. An app has one, and asks it while it draws: no call waits.
#[derive(uniffi::Object)]
pub struct WebImages {
    store: Arc<ProjectStore>,
    loader: Arc<Loader>,
}

struct Loader {
    dir: Option<PathBuf>,
    github: GitHub,
    agent: ureq::Agent,
    /// Addresses that start so may be asked again with the GitHub sign-in.
    signed: Vec<String>,
    queue: Mutex<Queue>,
}

#[uniffi::export]
impl WebImages {
    #[uniffi::constructor]
    pub fn new(store: Arc<ProjectStore>, store_path: String) -> Arc<Self> {
        let dir = attachments::dir_for_store(&store_path).and_then(|dir| Some(dir.parent()?.join("WebImages")));
        let signed = GITHUB_FILES.map(String::from).to_vec();
        Self::with(store, dir, GitHub::for_store(&store_path), signed, false)
    }

    /// The image at an address from `note_pictures`. The first time it starts loading it.
    pub fn look(&self, url: String) -> WebImageState {
        if !self.store.web_images_allowed().unwrap_or(false) {
            return WebImageState::Off;
        }
        Loader::look(&self.loader, url)
    }
}

impl WebImages {
    fn with(
        store: Arc<ProjectStore>,
        dir: Option<PathBuf>,
        github: GitHub,
        signed: Vec<String>,
        is_test: bool,
    ) -> Arc<Self> {
        let config = Config::builder()
            .http_status_as_error(false)
            .https_only(!is_test)
            .timeout_global(Some(Duration::from_secs(30)))
            .max_redirects(5)
            .user_agent("Mugen")
            .tls_config(tls())
            .build();
        let resolver = Outside { inner: DefaultResolver::default(), allows_here: is_test };
        let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), resolver);
        Arc::new(WebImages { store, loader: Arc::new(Loader { dir, github, agent, signed, queue: Mutex::default() }) })
    }
}

impl Loader {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn look(this: &Arc<Self>, url: String) -> WebImageState {
        let Some(dir) = &this.dir else {
            return WebImageState::Failed { message: "There is no folder to keep it in.".into() };
        };
        let mut queue = this.queue();
        match queue.known.get(&url) {
            Some(Known::Loading) => return WebImageState::Loading,
            Some(Known::Ready(path)) if path.exists() => return ready(path),
            Some(Known::Failed(message, at)) if at.elapsed() < AGAIN => {
                return WebImageState::Failed { message: message.clone() };
            }
            _ => {}
        }
        let name = file_name(&url);
        if let Some(path) = KINDS.iter().map(|kind| dir.join(format!("{name}.{kind}"))).find(|path| path.is_file()) {
            let state = ready(&path);
            queue.known.insert(url, Known::Ready(path));
            return state;
        }
        queue.known.insert(url.clone(), Known::Loading);
        queue.waiting.push_back(url);
        if queue.workers < WORKERS {
            queue.workers += 1;
            let worker = Arc::clone(this);
            std::thread::spawn(move || worker.work());
        }
        WebImageState::Loading
    }

    fn work(&self) {
        loop {
            let url = {
                let mut queue = self.queue();
                let Some(url) = queue.waiting.pop_front() else {
                    queue.workers -= 1;
                    return;
                };
                url
            };
            let known = match self.load(&url) {
                Ok(path) => Known::Ready(path),
                Err(message) => Known::Failed(message, Instant::now()),
            };
            self.queue().known.insert(url, known);
        }
    }

    fn load(&self, url: &str) -> Result<PathBuf, String> {
        let dir = self.dir.as_deref().ok_or("There is no folder to keep it in.")?;
        let (mut status, mut bytes) = self.ask(url, None)?;
        if matches!(status, 401 | 403 | 404)
            && self.signed.iter().any(|place| url.starts_with(place.as_str()))
            && let Ok(token) = self.github.token()
        {
            (status, bytes) = self.ask(url, Some(&token))?;
        }
        match status {
            200 => {}
            401 | 403 | 404 => return Err("It isn't there, or it's private.".into()),
            status => return Err(format!("The site answered with error {status}.")),
        }
        let kind = kind_of(&bytes)?;
        keep(dir, &format!("{}.{kind}", file_name(url)), &bytes)
            .map_err(|error| format!("It couldn't be kept: {error}"))
    }

    fn ask(&self, url: &str, token: Option<&str>) -> Result<(u16, Vec<u8>), String> {
        let mut request = self.agent.get(url).header("Accept", "image/png,image/jpeg,image/gif,image/webp,*/*;q=0.1");
        if let Some(token) = token {
            // Not sent on to where GitHub redirects.
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut answer = request.call().map_err(|error| match error {
            ureq::Error::Timeout(_) => "The site took too long to answer.".to_string(),
            ureq::Error::HostNotFound => "The site wasn't found.".into(),
            _ => "The site couldn't be reached.".into(),
        })?;
        let status = answer.status().as_u16();
        if status != 200 {
            return Ok((status, Vec::new()));
        }
        let bytes = answer.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => "It is larger than 20 MB.".to_string(),
            _ => "It didn't arrive whole.".into(),
        })?;
        Ok((status, bytes))
    }
}

fn ready(path: &Path) -> WebImageState {
    WebImageState::Ready { path: path.to_string_lossy().into_owned() }
}

fn file_name(url: &str) -> String {
    Sha256::digest(url.as_bytes()).iter().take(20).map(|byte| format!("{byte:02x}")).collect()
}

/// What a file is, by its first bytes and never by what the site or its name says.
fn kind_of(bytes: &[u8]) -> Result<&'static str, String> {
    let number = |at: usize, size: usize, is_big: bool| -> u64 {
        let part = bytes.get(at..at + size).unwrap_or_default();
        let add = |sum: u64, byte: &u8| sum << 8 | u64::from(*byte);
        if is_big { part.iter().fold(0, add) } else { part.iter().rev().fold(0, add) }
    };
    let (kind, points) = match bytes {
        [0x89, b'P', b'N', b'G', ..] => ("png", number(16, 4, true).saturating_mul(number(20, 4, true))),
        [b'G', b'I', b'F', b'8', ..] => ("gif", number(6, 2, false) * number(8, 2, false)),
        [0xFF, 0xD8, 0xFF, ..] => {
            // Its parts each say how long they are; the size is in the one that starts the frame.
            let mut at = 2;
            let mut points = 0;
            while let Some([0xFF, part, ..]) = bytes.get(at..) {
                match part {
                    0xFF => at += 1,
                    0xC0..=0xCF if !matches!(part, 0xC4 | 0xC8 | 0xCC) => {
                        points = number(at + 5, 2, true) * number(at + 7, 2, true);
                        break;
                    }
                    _ => at += 2 + (number(at + 2, 2, true) as usize).max(2),
                }
            }
            ("jpg", points)
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', kind @ ..] => {
            let points = match kind {
                [b'V', b'P', b'8', b'X', ..] => (number(24, 3, false) + 1) * (number(27, 3, false) + 1),
                [b'V', b'P', b'8', b'L', ..] => {
                    let both = number(21, 4, false);
                    ((both & 0x3fff) + 1) * ((both >> 14 & 0x3fff) + 1)
                }
                _ => (number(26, 2, false) & 0x3fff) * (number(28, 2, false) & 0x3fff),
            };
            ("webp", points)
        }
        _ => {
            let start = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
            let is_drawing = start.contains("<svg");
            return Err(if is_drawing { "Mugen doesn't show SVG images yet." } else { "It isn't a picture." }.into());
        }
    };
    if points > MAX_POINTS { Err("It has too many pixels to show.".into()) } else { Ok(kind) }
}

fn keep(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    make_room(dir, bytes.len() as u64);
    let path = dir.join(name);
    // Whole or not at all, also when another window loads the same one.
    let part = dir.join(format!("{}.part", db::new_id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &path).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok(path)
}

/// The oldest go first once there are too many: they load again when they are shown.
fn make_room(dir: &Path, coming: u64) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = files
        .flatten()
        .filter_map(|file| {
            let about = file.metadata().ok().filter(|about| about.is_file())?;
            Some((about.modified().ok()?, about.len(), file.path()))
        })
        .collect();
    kept.sort();
    let mut total = coming + kept.iter().map(|(_, size, _)| size).sum::<u64>();
    for (_, size, path) in kept {
        if total <= MAX_KEPT {
            return;
        }
        let _ = std::fs::remove_file(path);
        total -= size;
    }
}

/// Looks a name up, and refuses one that leads to this computer or its own network.
#[derive(Debug)]
struct Outside {
    inner: DefaultResolver,
    allows_here: bool,
}

impl Resolver for Outside {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.inner.resolve(uri, config, timeout)?;
        // With a proxy, this is the proxy's own address, and it looks the name up.
        if self.allows_here || config.proxy().is_some() {
            return Ok(found);
        }
        let mut outside = self.empty();
        found.iter().filter(|at: &&SocketAddr| is_outside(at.ip())).for_each(|at| outside.push(*at));
        if outside.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(outside) }
    }
}

fn is_outside(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            let is_shared = a == 100 && (64..128).contains(&b);
            let is_special = a == 0 || a >= 224 || (a == 198 && (b == 18 || b == 19)) || (a == 192 && b == 0);
            !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || is_shared || is_special)
        }
        IpAddr::V6(ip) => {
            if let Some(inner) = ip.to_ipv4_mapped() {
                return is_outside(IpAddr::V4(inner));
            }
            // 2000::/3 is the public internet, except the parts that carry an IPv4 address inside.
            let [first, second, ..] = ip.segments();
            first & 0xe000 == 0x2000 && first != 0x2002 && !(first == 0x2001 && second == 0)
        }
    }
}

#[cfg(test)]
#[path = "web_image_tests.rs"]
mod tests;
