//! Just enough HTTP/1.1 for a relay behind an HTTPS proxy: one request on each connection, with a
//! length that is known beforehand. Whatever is unclear is refused, so a proxy and this can never
//! read one request differently.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

const HEAD: usize = 16 * 1024;
const FOR_THE_HEAD: Duration = Duration::from_secs(10);
/// For all that is sent, however slowly it comes.
const FOR_THE_BODY: Duration = Duration::from_secs(300);
/// Without a single byte.
const SILENCE: Duration = Duration::from_secs(20);

pub(crate) struct Head {
    pub method: String,
    /// With its question mark, as it was signed.
    pub path: String,
    headers: Vec<(String, String)>,
    pub length: u64,
    /// What came along with the head already.
    rest: Vec<u8>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(key, _)| key == name);
        let first = found.next()?;
        found.next().is_none().then_some(first.1.as_str())
    }
}

pub(crate) struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    pub is_json: bool,
}

/// Why a request couldn't be read: a status to answer with, or nobody to answer.
pub(crate) enum Bad {
    Status(u16),
    Gone,
}

impl From<std::io::Error> for Bad {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            ErrorKind::WouldBlock | ErrorKind::TimedOut => Self::Status(408),
            _ => Self::Gone,
        }
    }
}

/// Reads some more, but not past `until`.
fn read(stream: &mut TcpStream, into: &mut [u8], until: Instant) -> Result<usize, Bad> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Bad::Status(408));
    }
    stream.set_read_timeout(Some(left.min(SILENCE)))?;
    match stream.read(into)? {
        0 => Err(Bad::Gone),
        some => Ok(some),
    }
}

pub(crate) fn head(stream: &mut TcpStream) -> Result<Head, Bad> {
    let until = Instant::now() + FOR_THE_HEAD;
    let (mut all, mut part) = (Vec::new(), [0; 4096]);
    loop {
        let some = read(stream, &mut part, until)?;
        all.extend(&part[..some]);
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&all) {
            Ok(httparse::Status::Complete(at)) => return whole(&request, all[at..].to_vec()),
            Ok(httparse::Status::Partial) if all.len() < HEAD => {}
            Ok(httparse::Status::Partial) => return Err(Bad::Status(431)),
            Err(_) => return Err(Bad::Status(400)),
        }
    }
}

fn whole(request: &httparse::Request, rest: Vec<u8>) -> Result<Head, Bad> {
    let mut headers = Vec::new();
    for header in request.headers.iter() {
        let value = std::str::from_utf8(header.value).map_err(|_| Bad::Status(400))?;
        headers.push((header.name.to_ascii_lowercase(), value.trim().to_string()));
    }
    let lengths: Vec<&str> =
        headers.iter().filter(|(name, _)| name == "content-length").map(|(_, value)| value.as_str()).collect();
    let length = match lengths[..] {
        [] => 0,
        [one] if one.bytes().all(|byte| byte.is_ascii_digit()) => one.parse().map_err(|_| Bad::Status(400))?,
        _ => return Err(Bad::Status(400)),
    };
    if headers.iter().any(|(name, _)| name == "transfer-encoding") {
        return Err(Bad::Status(411));
    }
    let (method, path) = (request.method.unwrap_or_default().to_string(), request.path.unwrap_or_default().to_string());
    Ok(Head { method, path, headers, length, rest })
}

/// The rest of a request. Whoever calls this has checked its length.
pub(crate) fn body(stream: &mut TcpStream, head: &mut Head) -> Result<Vec<u8>, Bad> {
    let length = usize::try_from(head.length).map_err(|_| Bad::Status(413))?;
    let mut all = std::mem::take(&mut head.rest);
    if all.len() > length {
        return Err(Bad::Status(400));
    }
    if all.len() < length && head.header("expect").is_some_and(|value| value.eq_ignore_ascii_case("100-continue")) {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let until = Instant::now() + FOR_THE_BODY;
    // Grows with what really comes, not with what was announced.
    let mut part = vec![0; 64 * 1024];
    while all.len() < length {
        let some = read(stream, &mut part, until)?;
        all.extend(&part[..some]);
    }
    head.length = 0;
    if all.len() == length { Ok(all) } else { Err(Bad::Status(400)) }
}

/// Sends the answer. `unread` is how much of the request wasn't read: closing with that still on its way
/// would take the answer from whoever sent it.
pub(crate) fn answer(stream: &mut TcpStream, answer: &Answer, unread: u64) {
    let reason = match answer.status {
        200 => "OK",
        404 => "Not Found",
        _ => "Refused",
    };
    let kind = if answer.is_json { "application/json" } else { "application/octet-stream" };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        answer.status,
        answer.body.len()
    );
    let _ = stream.set_write_timeout(Some(SILENCE));
    let sent = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&answer.body));
    if sent.is_err() || stream.shutdown(Shutdown::Write).is_err() {
        return;
    }
    let (until, mut part, mut left) = (Instant::now() + FOR_THE_HEAD, [0; 16 * 1024], unread.min(64 * 1024 * 1024));
    while left > 0 {
        match read(stream, &mut part, until) {
            Ok(some) => left = left.saturating_sub(some as u64),
            Err(_) => break,
        }
    }
}
