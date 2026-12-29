//! Everything a program started, however deep, so Stop ends all of it: a server or a watcher an agent
//! left running would go on in its folder otherwise. Windows has jobs for this (`windows.rs`).

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A process, and when it began. The number alone could be another program's later.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Member {
    id: libc::pid_t,
    parent: libc::pid_t,
    began: String,
}

/// The programs below one, as last seen.
#[derive(Debug, Default)]
pub(super) struct Family(Vec<Member>);

impl Family {
    /// Those below `root` now. Look while it still runs: what it leaves behind has another parent.
    pub fn of(root: u32) -> Family {
        let Ok(root) = libc::pid_t::try_from(root) else { return Family::default() };
        Family(below(&[root], &everyone()))
    }

    /// Lets each put its things in order.
    pub fn ask_to_end(&self) {
        self.signal(&everyone(), libc::SIGTERM);
    }

    /// Waits for them until `deadline`, then ends what is left, with what that started since.
    pub fn end_by(mut self, deadline: Instant) {
        loop {
            let everyone = everyone();
            self.0.retain(|member| everyone.contains_like(member));
            let ids: Vec<_> = self.0.iter().map(|member| member.id).collect();
            for new in below(&ids, &everyone) {
                if !self.0.iter().any(|member| member.id == new.id) {
                    self.0.push(new);
                }
            }
            if self.0.is_empty() {
                return;
            }
            if Instant::now() >= deadline {
                return self.signal(&everyone, libc::SIGKILL);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn signal(&self, everyone: &[Member], signal: libc::c_int) {
        for member in self.0.iter().filter(|member| member.id > 1 && everyone.contains_like(member)) {
            // SAFETY: a plain system call, to a process that was just seen to be the same one.
            unsafe { libc::kill(member.id, signal) };
        }
    }
}

trait ContainsLike {
    fn contains_like(&self, member: &Member) -> bool;
}

impl ContainsLike for [Member] {
    /// The same process, whoever its parent is by now.
    fn contains_like(&self, member: &Member) -> bool {
        self.iter().any(|one| one.id == member.id && one.began == member.began)
    }
}

fn everyone() -> Vec<Member> {
    let mut command = Command::new("ps");
    command.args(["-A", "-o", "pid=,ppid=,lstart="]).env("LC_ALL", "C").stdin(Stdio::null());
    command.output().map(|answer| read(&String::from_utf8_lossy(&answer.stdout))).unwrap_or_default()
}

fn read(said: &str) -> Vec<Member> {
    let member = |line: &str| {
        let mut words = line.split_whitespace();
        let (id, parent) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        Some(Member { id, parent, began: words.collect::<Vec<_>>().join(" ") })
    };
    said.lines().filter_map(member).collect()
}

fn below(roots: &[libc::pid_t], everyone: &[Member]) -> Vec<Member> {
    let mut found: Vec<Member> = Vec::new();
    let mut parents = roots.to_vec();
    while let Some(parent) = parents.pop() {
        for member in everyone.iter().filter(|member| member.parent == parent && !roots.contains(&member.id)) {
            if !found.iter().any(|seen| seen.id == member.id) {
                parents.push(member.id);
                found.push(member.clone());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_below_are_found_however_deep_and_no_others() {
        let everyone = read(
            " 1 0 Mon Dec 28 08:00:00 2026\n 10 1 a\n 11 10 b\n 12 11 c\n 13 12 d\n 20 1 e\n 21 20 f\nnot a line\n",
        );
        assert_eq!(everyone[0].began, "Mon Dec 28 08:00:00 2026");
        let mut ids: Vec<_> = below(&[10], &everyone).iter().map(|member| member.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, [11, 12, 13]);
        let later = Member { id: 21, parent: 1, began: "another".into() };
        assert!(!everyone.contains_like(&later), "a number that was given again is someone else");
    }

    #[test]
    fn a_child_in_a_session_of_its_own_ends_too() {
        // The outer shell ends at once when asked; the inner one has a session of its own and won't.
        let mut command = Command::new("sh");
        command.args(["-c", "(trap '' TERM; sleep 60 & wait; sleep 60) & wait"]).stdout(Stdio::null());
        super::super::find::detach(&mut command);
        let mut child = command.spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let family = loop {
            let family = Family::of(child.id());
            if family.0.len() >= 2 || Instant::now() > until {
                break family;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let members = family.0.clone();
        assert!(members.len() >= 2, "{members:?}");
        family.ask_to_end();
        child.kill().unwrap();
        child.wait().unwrap();
        family.end_by(Instant::now() + Duration::from_millis(400));
        std::thread::sleep(Duration::from_millis(200));
        let left = everyone();
        assert!(!members.iter().any(|member| left.contains_like(member)), "{members:?}");
    }
}
