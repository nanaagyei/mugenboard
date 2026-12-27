//! One text kept over several entries of a password store whose entries are small: Credential Manager
//! takes 2,560 bytes each, and the sign-in to GitHub, the connectors' secrets, and the keys of shared
//! projects can be longer together.
//!
//! The first entry holds the text itself while it fits. Longer, it holds `parts N NAME` and the text is
//! in the entries `secrets NAME 1` to `N`. A change writes new parts under a new name before the first
//! entry points at them, so a failure or a crash halfway leaves the text there was.

use std::time::Duration;

const FIRST: &str = "secrets";

/// The entries of a password store, by account.
pub(super) trait Entries {
    fn get(&self, account: &str) -> keyring::Result<Option<Vec<u8>>>;
    fn set(&self, account: &str, contents: &[u8]) -> keyring::Result<()>;
    /// An entry that isn't there is fine.
    fn delete(&self, account: &str) -> keyring::Result<()>;
}

/// The accounts of the parts, or `None` when the first entry holds the text itself (JSON).
fn parts(first: &[u8]) -> Option<Vec<String>> {
    let mut words = std::str::from_utf8(first).ok()?.strip_prefix("parts ")?.split(' ');
    let count: usize = words.next()?.parse().ok().filter(|count| *count <= 1000)?;
    let name = words.next()?;
    Some((1..=count).map(|at| format!("{FIRST} {name} {at}")).collect())
}

pub(super) fn read(entries: &impl Entries) -> keyring::Result<Option<Vec<u8>>> {
    // Someone may be replacing the parts just now: then the first entry names other ones a moment later.
    for _ in 0..10 {
        let Some(first) = entries.get(FIRST)? else { return Ok(None) };
        let Some(accounts) = parts(&first) else { return Ok(Some(first)) };
        let mut whole = Vec::new();
        let mut is_whole = true;
        for account in accounts {
            match entries.get(&account)? {
                Some(part) => whole.extend(part),
                None => {
                    is_whole = false;
                    break;
                }
            }
        }
        if is_whole {
            return Ok(Some(whole));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(keyring::Error::NoStorageAccess("a part of Mugen's secrets is missing".into()))
}

/// Replaces the text. Only one process at a time may do this; reading at the same time is fine.
pub(super) fn write(entries: &impl Entries, contents: &[u8], limit: usize) -> keyring::Result<()> {
    let before = entries.get(FIRST)?.and_then(|first| parts(&first)).unwrap_or_default();
    if contents.len() <= limit {
        entries.set(FIRST, contents)?;
    } else {
        let first = format!("parts {} {}", contents.len().div_ceil(limit), uuid::Uuid::new_v4().simple());
        let accounts = parts(first.as_bytes()).unwrap_or_default();
        let written = accounts
            .iter()
            .zip(contents.chunks(limit))
            .try_for_each(|(account, part)| entries.set(account, part))
            .and_then(|()| entries.set(FIRST, first.as_bytes()));
        if let Err(error) = written {
            forget(entries, &accounts);
            return Err(error);
        }
    }
    forget(entries, &before);
    Ok(())
}

pub(super) fn clear(entries: &impl Entries) -> keyring::Result<()> {
    let before = entries.get(FIRST)?.and_then(|first| parts(&first)).unwrap_or_default();
    entries.delete(FIRST)?;
    forget(entries, &before);
    Ok(())
}

/// Parts nothing points at any more. One that can't go is only in the way.
fn forget(entries: &impl Entries, accounts: &[String]) {
    for account in accounts {
        let _ = entries.delete(account);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::*;

    const LIMIT: usize = 2560;

    /// Entries as small as Credential Manager's, which can start to refuse.
    #[derive(Default)]
    struct Small {
        kept: RefCell<BTreeMap<String, Vec<u8>>>,
        writes_left: Cell<Option<usize>>,
    }

    impl Entries for Small {
        fn get(&self, account: &str) -> keyring::Result<Option<Vec<u8>>> {
            Ok(self.kept.borrow().get(account).cloned())
        }

        fn set(&self, account: &str, contents: &[u8]) -> keyring::Result<()> {
            if contents.len() > LIMIT {
                return Err(keyring::Error::TooLong("secret".into(), LIMIT as u32));
            }
            if let Some(left) = self.writes_left.get() {
                self.writes_left.set(Some(left.checked_sub(1).ok_or(keyring::Error::NoStorageAccess("full".into()))?));
            }
            self.kept.borrow_mut().insert(account.into(), contents.to_vec());
            Ok(())
        }

        fn delete(&self, account: &str) -> keyring::Result<()> {
            self.kept.borrow_mut().remove(account);
            Ok(())
        }
    }

    fn text(length: usize) -> Vec<u8> {
        (0..length).map(|at| b'a' + (at % 26) as u8).collect()
    }

    #[test]
    fn a_text_of_any_length_comes_back_and_leaves_nothing_behind() {
        let small = Small::default();
        assert_eq!(read(&small).unwrap(), None);
        for (length, entries) in [(10, 1), (LIMIT, 1), (LIMIT + 1, 3), (9000, 5), (6000, 4), (20, 1)] {
            write(&small, &text(length), LIMIT).unwrap();
            assert_eq!(read(&small).unwrap(), Some(text(length)));
            assert_eq!(small.kept.borrow().len(), entries, "{length}");
        }
        write(&small, &text(6000), LIMIT).unwrap();
        clear(&small).unwrap();
        assert!(small.kept.borrow().is_empty());
    }

    #[test]
    fn a_write_that_fails_halfway_keeps_what_was_there() {
        let small = Small::default();
        write(&small, &text(6000), LIMIT).unwrap();
        for allowed in 0..4 {
            small.writes_left.set(Some(allowed));
            assert!(write(&small, &text(7000), LIMIT).is_err());
            assert_eq!(read(&small).unwrap(), Some(text(6000)));
            assert_eq!(small.kept.borrow().len(), 4);
        }
    }

    #[test]
    fn a_missing_part_is_an_error_not_a_shorter_text() {
        let small = Small::default();
        write(&small, &text(6000), LIMIT).unwrap();
        let last = small.kept.borrow().keys().last().unwrap().clone();
        small.delete(&last).unwrap();
        assert!(read(&small).is_err());
    }
}
