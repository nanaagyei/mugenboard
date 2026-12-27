//! Calls that take a while (a connector's program, later the network), run on a thread of their own
//! so the window that asks never waits. `job_start` answers a number, `job_state` says how it's going
//! until it hands over the answer, once, and `job_cancel` asks it to stop.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::error::CoreError;

/// How long closing the store waits for calls it just asked to stop.
const LAST_WAIT: Duration = Duration::from_secs(2);

/// One call going on, as the work itself sees it.
#[derive(Default)]
pub(super) struct Job {
    /// Turns true when the person cancels it or the app quits.
    pub stop: Arc<AtomicBool>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    status: String,
    progress: Option<f64>,
    answer: Option<Value>,
}

impl Job {
    /// Takes the status and progress of a line such as `{"status": "Sending", "progress": 0.5}`.
    pub fn saw(&self, line: &Value) {
        let mut seen = lock(&self.seen);
        if let Some(status) = line.get("status").and_then(Value::as_str) {
            seen.status = status.to_string();
        }
        if let Some(progress) = line.get("progress").and_then(Value::as_f64) {
            seen.progress = Some(progress.clamp(0.0, 1.0));
        }
    }
}

#[derive(Default)]
pub(super) struct Jobs {
    going: Mutex<Going>,
}

#[derive(Default)]
struct Going {
    last: u64,
    jobs: HashMap<u64, Arc<Job>>,
}

impl Jobs {
    /// Runs `work` on its own thread. Its answer is a bridge answer: `{"ok": …}` or `{"error": …}`.
    pub fn start(&self, work: impl FnOnce(&Job) -> Value + Send + 'static) -> Result<u64, CoreError> {
        let job = Arc::new(Job::default());
        let mut going = lock(&self.going);
        going.last += 1;
        let id = going.last;
        let own = Arc::clone(&job);
        std::thread::Builder::new().name(format!("job {id}")).spawn(move || {
            let answer = catch_unwind(AssertUnwindSafe(|| work(&own))).unwrap_or_else(|_| super::panicked());
            lock(&own.seen).answer = Some(answer);
        })?;
        going.jobs.insert(id, job);
        Ok(id)
    }

    /// `{"done": false, "status", "progress"}` while it runs, then `{"done": true, "answer": …}` once.
    pub fn state(&self, id: u64) -> Result<Value, CoreError> {
        let mut going = lock(&self.going);
        let job = going.jobs.get(&id).cloned().ok_or_else(|| CoreError::not_found(&format!("call {id}")))?;
        let mut seen = lock(&job.seen);
        Ok(match seen.answer.take() {
            Some(answer) => {
                going.jobs.remove(&id);
                json!({ "done": true, "answer": answer })
            }
            None => json!({ "done": false, "status": seen.status, "progress": seen.progress }),
        })
    }

    /// Asks it to stop. It still ends with an answer, soon after; one that ended already keeps its own.
    pub fn cancel(&self, id: u64) {
        if let Some(job) = lock(&self.going).jobs.get(&id) {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Asks every call to stop and waits a moment for them, so no program outlives the app.
    pub fn finish(&self) {
        let jobs: Vec<Arc<Job>> = lock(&self.going).jobs.values().cloned().collect();
        for job in &jobs {
            job.stop.store(true, Ordering::Relaxed);
        }
        let until = Instant::now() + LAST_WAIT;
        while Instant::now() < until && jobs.iter().any(|job| lock(&job.seen).answer.is_none()) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.finish();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
