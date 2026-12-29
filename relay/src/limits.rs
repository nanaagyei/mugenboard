//! How much there may be of everything. The address is public, so all of it counts from the start.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Limits {
    pub projects: u64,
    /// Bytes of one project, and of all of them.
    pub project: u64,
    pub total: u64,
    /// Requests a second from one computer, once it used up what it may send at once.
    pub rate: f64,
    pub at_once: f64,
    /// Connections at the same time. Each is a thread, and most only wait for something new.
    pub connections: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { projects: 50, project: 1024 * MB, total: 10 * 1024 * MB, rate: 10.0, at_once: 600.0, connections: 256 }
    }
}

/// The largest of each thing, as sent. The core has the same for batches and files.
pub(crate) const BATCH: u64 = 32 * MB;
pub(crate) const FILE: u64 = 10 * MB + 1024;
pub(crate) const ENTRY: u64 = 512 * 1024;
/// Read before it's known who asks, so it's small: enough for a project with 250 computers.
pub(crate) const REQUEST: u64 = 128 * 1024;
/// Requests to join with one invitation. Two are a warning already.
pub(crate) const REQUESTS: u64 = 4;
/// What the member list may take beyond a full project: someone can always be removed.
pub(crate) const FOR_THE_LIST: u64 = 16 * MB;
/// Bytes of all that is being received at one time.
pub(crate) const RECEIVING: u64 = 128 * MB;
/// Bytes and batches in one answer.
pub(crate) const PAGE: u64 = 8 * MB;
pub(crate) const PAGE_BATCHES: usize = 200;
/// How many requests of one computer wait for news at one time.
pub(crate) const WAITING: usize = 3;
/// Tries at the password for new projects, a minute, by everyone together.
pub(crate) const TRIES: f64 = 30.0;

/// Fills up again by itself, a little each second.
struct Bucket {
    left: f64,
    at: Instant,
}

/// Counts what each one takes. Forgets those that are full again.
#[derive(Default)]
pub(crate) struct Buckets(Mutex<HashMap<String, Bucket>>);

impl Buckets {
    const MANY: usize = 10_000;

    pub(crate) fn take(&self, who: &str, size: f64, rate: f64, now: Instant) -> bool {
        let mut all = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let filled = |bucket: &Bucket| (bucket.left + (now - bucket.at).as_secs_f64() * rate).min(size);
        if all.len() >= Self::MANY {
            all.retain(|_, bucket| filled(bucket) < size);
        }
        let bucket = all.entry(who.into()).or_insert(Bucket { left: size, at: now });
        (bucket.left, bucket.at) = (filled(bucket), now);
        let is_enough = bucket.left >= 1.0;
        if is_enough {
            bucket.left -= 1.0;
        }
        is_enough
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_bucket_empties_and_fills_again() {
        let (buckets, now) = (Buckets::default(), Instant::now());
        let take = |who: &str, now| buckets.take(who, 3.0, 2.0, now);
        assert!((0..3).all(|_| take("a", now)));
        assert!(!take("a", now));
        assert!(take("b", now), "everyone has their own");
        let later = now + Duration::from_millis(500);
        assert!(take("a", later) && !take("a", later));
        let much_later = now + Duration::from_secs(3600);
        assert_eq!((0..9).filter(|_| take("a", much_later)).count(), 3, "never more than it holds");
    }
}
