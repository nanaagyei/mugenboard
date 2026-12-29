//! Changes on their way: signed by the computer that sends them and encrypted with the project key.
//!
//! What's outside the encryption is what the storing place needs to know: which project, which
//! computer, which number. It's checked in this order: size, signature, membership, number. Only
//! then is anything decrypted, and only then does `scope::coming_in` look at a line.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::chain::Members;
use super::crypto::{self, DeviceKeys, Key, Public};
use crate::error::CoreError;

const BATCH: &str = "mugen share batch v1";
const VERSION: u32 = 1;
/// The largest batch that is read, as stored.
pub(crate) const MAX_BATCH: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Changes,
    /// The project as it is, for people who join. It has no number of its own.
    Copy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    v: u32,
    project: String,
    kind: Kind,
    /// The newest entry of the member list the sender knew, by number and hash.
    entry: u64,
    head: Public,
    n: u64,
    previous: Option<Public>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    by: String,
    header: String,
    contents: String,
    signature: String,
}

/// The last batch seen from a computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Seen {
    pub n: u64,
    pub hash: Option<Public>,
    pub entry: u64,
}

/// A batch that passed every check.
pub(crate) struct Opened {
    pub by: String,
    pub kind: Kind,
    pub contents: Zeroizing<Vec<u8>>,
    pub seen: Seen,
}

/// What a batch turned out to be.
pub(crate) enum Read {
    New(Opened),
    /// Seen before.
    Known,
    /// The member list has to be read further first.
    ListIsOld,
    /// An earlier batch of the same computer isn't here.
    Missing,
    /// Made by a newer version of Mugen.
    Newer,
}

/// Encrypts and signs the batch after `last`. Returns it with what others will have seen then.
pub(crate) fn seal(
    members: &Members,
    keys: &DeviceKeys,
    kind: Kind,
    last: &Seen,
    contents: &[u8],
) -> Result<(String, Seen), CoreError> {
    let by = keys.device().id();
    if members.person_at(&by).is_none() {
        return Err(CoreError::invalid("You're no longer in this project."));
    }
    let entry = members.head();
    let header = Header {
        v: VERSION,
        project: members.number.clone(),
        kind,
        entry,
        head: members.hash_at(entry).ok_or_else(crypto::unreadable)?,
        n: if kind == Kind::Copy { 0 } else { last.n + 1 },
        previous: if kind == Kind::Copy { None } else { last.hash },
    };
    let (text, hash) = wrap(keys, &members.key_at(entry, keys)?, &header, contents)?;
    if text.len() > MAX_BATCH {
        return Err(CoreError::invalid("This is too much to send at once."));
    }
    Ok((text, Seen { n: last.n + 1, hash: Some(hash), entry }))
}

fn wrap(keys: &DeviceKeys, key: &Key, header: &Header, contents: &[u8]) -> Result<(String, Public), CoreError> {
    let by = keys.device().id();
    let header = serde_json::to_vec(header).map_err(|_| crypto::unreadable())?;
    let contents = key.encrypt(BATCH, &[by.as_bytes(), &header], contents)?;
    let parts: [&[u8]; 3] = [by.as_bytes(), &header, &contents];
    let stored = Stored {
        signature: keys.signer.sign(BATCH, &parts),
        header: crypto::text(&header),
        contents: crypto::text(&contents),
        by: by.clone(),
    };
    let text = serde_json::to_string(&stored).map_err(|_| crypto::unreadable())?;
    Ok((text, crypto::hash(BATCH, &parts)))
}

/// Checks a batch and decrypts it. `last` is the newest one seen from a computer.
pub(crate) fn open(
    members: &Members,
    keys: &DeviceKeys,
    last: impl Fn(&str) -> Result<Seen, CoreError>,
    text: &str,
) -> Result<Read, CoreError> {
    if text.len() > MAX_BATCH {
        return Err(CoreError::invalid("A batch of changes is too large."));
    }
    let stored: Stored = serde_json::from_str(text).map_err(|_| crypto::unreadable())?;
    let (header, contents) = (crypto::bytes(&stored.header)?, crypto::bytes(&stored.contents)?);
    let parts: [&[u8]; 3] = [stored.by.as_bytes(), &header, &contents];
    let Some(computer) = members.computers.get(&stored.by) else {
        // Let in by an entry that isn't here yet, or nobody at all.
        return Ok(Read::ListIsOld);
    };
    if !crypto::verify(&computer.device.sign, BATCH, &parts, &stored.signature) {
        return Err(CoreError::invalid("A batch of changes has a wrong signature."));
    }
    let version = serde_json::from_slice::<serde_json::Value>(&header).ok().and_then(|header| header["v"].as_u64());
    if version > Some(VERSION.into()) {
        return Ok(Read::Newer);
    }
    let header: Header = serde_json::from_slice(&header).map_err(|_| crypto::unreadable())?;
    if header.project != members.number {
        return Err(CoreError::invalid("These changes are for another project."));
    }
    let Some(head) = members.hash_at(header.entry) else { return Ok(Read::ListIsOld) };
    if head != header.head {
        return Err(CoreError::invalid(
            "These changes were made with another member list. Someone may have changed what is stored.",
        ));
    }
    let was_in = header.entry >= computer.since && computer.until.is_none_or(|(entry, _)| header.entry < entry);
    if !was_in || (header.kind == Kind::Changes && computer.until.is_some_and(|(_, last)| header.n > last)) {
        return Err(CoreError::invalid("These changes come from a computer that was removed."));
    }
    let hash = crypto::hash(BATCH, &parts);
    if header.kind == Kind::Changes {
        let last = last(&stored.by)?;
        if header.n < last.n || (header.n == last.n && last.hash == Some(hash)) {
            return Ok(Read::Known);
        }
        if header.n == last.n {
            return Err(CoreError::invalid("A computer sent two different batches with one number."));
        }
        if header.n > last.n + 1 {
            return Ok(Read::Missing);
        }
        if header.previous != last.hash || header.entry < last.entry {
            return Err(CoreError::invalid("These changes don't follow the ones before them."));
        }
    }
    let contents = members.key_at(header.entry, keys)?.decrypt(BATCH, &[stored.by.as_bytes(), parts[1]], &contents)?;
    let seen = Seen { n: header.n, hash: Some(hash), entry: header.entry };
    Ok(Read::New(Opened { by: stored.by, kind: header.kind, contents, seen }))
}

/// What a batch says about itself, for where it's stored. Nothing of it is checked here.
#[allow(dead_code)] // relay/ reads all of it
pub(crate) struct About {
    pub project: String,
    pub kind: Kind,
    pub by: String,
    pub n: u64,
    pub entry: u64,
}

pub(crate) fn about(text: &str) -> Option<About> {
    let stored: Stored = serde_json::from_str(text).ok()?;
    let header: Header = serde_json::from_slice(&crypto::bytes(&stored.header).ok()?).ok()?;
    let Header { project, kind, n, entry, .. } = header;
    crate::clock::is_device_id(&stored.by).then_some(About { project, kind, by: stored.by, n, entry })
}

/// Whether the computer a batch names, with this key, really signed it. A relay asks this: it can
/// open nothing.
#[allow(dead_code)] // for relay/
pub(crate) fn is_signed(by: &Public, text: &str) -> bool {
    let check = || -> Option<bool> {
        let stored: Stored = serde_json::from_str(text).ok()?;
        let (header, contents) = (crypto::bytes(&stored.header).ok()?, crypto::bytes(&stored.contents).ok()?);
        Some(crypto::verify(by, BATCH, &[stored.by.as_bytes(), &header, &contents], &stored.signature))
    };
    check().unwrap_or_default()
}

/// The computer a batch says it's from, before anything is checked.
pub(crate) fn sender(text: &str) -> Option<String> {
    serde_json::from_str::<Stored>(text).ok().map(|stored| stored.by)
}

#[cfg(test)]
mod tests {
    use super::super::chain::tests::Group;
    use super::*;

    fn read(group: &Group, keys: &DeviceKeys, last: &Seen, text: &str) -> Result<Read, CoreError> {
        open(&group.members, keys, |_| Ok(last.clone()), text)
    }

    /// What a repository or relay holds, kept forever: a later version must still read it.
    const FORMAT: &str = include_str!("format.json");

    fn fixed_keys() -> DeviceKeys {
        DeviceKeys::from_bytes(&std::array::from_fn::<u8, 64, _>(|at| at as u8)).unwrap()
    }

    #[test]
    fn whole_entries_and_batches_stay_readable() {
        let format: serde_json::Value = serde_json::from_str(FORMAT).unwrap();
        let [first, entry, batch] = ["first", "entry", "batch"].map(|name| format[name].as_str().unwrap());
        let first = Public(crypto::bytes(first).unwrap().try_into().unwrap());
        let members = Members::read(&first, [entry]).ok().unwrap();
        assert_eq!((members.head(), members.person_at(&fixed_keys().device().id())), (0, Some("ama")));
        let Ok(Read::New(opened)) = open(&members, &fixed_keys(), |_| Ok(Seen::default()), batch) else {
            panic!("it can't be read any more");
        };
        assert_eq!(opened.contents.as_slice(), br#"{"after":{},"lines":[]}"#);
    }

    #[test]
    #[ignore = "prints a new `format.json`; only for a new format version"]
    fn print_a_whole_entry_and_batch() {
        let (entry, first) = Members::start(&fixed_keys(), "0123456789abcdef", Public([9; 32]), "ama").unwrap();
        let members = Members::read(&first, [entry.as_str()]).ok().unwrap();
        let contents = br#"{"after":{},"lines":[]}"#;
        let (batch, _) = seal(&members, &fixed_keys(), Kind::Changes, &Seen::default(), contents).unwrap();
        let format = serde_json::json!({"first": first, "entry": entry, "batch": batch});
        println!("{format:#}");
    }

    fn is_new(read: Result<Read, CoreError>, contents: &[u8]) -> bool {
        matches!(read, Ok(Read::New(opened)) if opened.contents.as_slice() == contents)
    }

    #[test]
    fn batches_open_in_order_and_only_for_members() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        let none = Seen::default();
        let (one, seen) = seal(&group.members, &ama, Kind::Changes, &none, b"one").unwrap();
        let (two, _) = seal(&group.members, &ama, Kind::Changes, &seen, b"two").unwrap();
        assert!(is_new(read(&group, &ben, &none, &one), b"one"));
        assert!(is_new(read(&group, &ben, &seen, &two), b"two"));
        assert!(matches!(read(&group, &ben, &seen, &one), Ok(Read::Known)));
        assert!(matches!(read(&group, &ben, &none, &two), Ok(Read::Missing)), "one is missing");
        // Another batch in the place of one that was seen.
        let (other, _) = seal(&group.members, &ama, Kind::Changes, &none, b"other").unwrap();
        assert!(read(&group, &ben, &seen, &other).is_err());
        // A stranger, and the same project number in another list.
        let stranger = DeviceKeys::new().unwrap();
        assert!(seal(&group.members, &stranger, Kind::Changes, &none, b"x").is_err());
        assert!(read(&group, &stranger, &none, &one).is_err());
        let elsewhere = Group::new(&ama);
        let (foreign, _) = seal(&elsewhere.members, &ama, Kind::Changes, &none, b"x").unwrap();
        assert!(read(&group, &ben, &none, &foreign).is_err());
    }

    #[test]
    fn whoever_was_removed_neither_reads_nor_writes() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        let old = group.members.clone();
        let none = Seen::default();
        let (his, seen) = seal(&old, &ben, Kind::Changes, &none, b"in time").unwrap();
        let (late, _) = seal(&old, &ben, Kind::Changes, &seen, b"too late").unwrap();
        let (copy, _) = seal(&old, &ben, Kind::Copy, &none, b"copy").unwrap();
        let who = super::super::chain::Who::Person("ben".into());
        group.put(group.members.remove_entry(&ama, who, |_| 1)).unwrap();
        assert!(is_new(read(&group, &ama, &none, &his), b"in time"));
        assert!(read(&group, &ama, &seen, &late).is_err());
        assert!(is_new(read(&group, &ama, &none, &copy), b"copy"), "from when he was in");
        assert!(seal(&group.members, &ben, Kind::Changes, &seen, b"x").is_err());
        let (new, _) = seal(&group.members, &ama, Kind::Changes, &none, b"news").unwrap();
        assert!(read(&group, &ben, &none, &new).is_err());
        // With the old list he only learns that there is a newer one.
        assert!(matches!(open(&old, &ben, |_| Ok(Seen::default()), &new), Ok(Read::ListIsOld)));
    }

    /// Every header here is signed and encrypted right, by someone who has the key.
    #[test]
    fn a_header_that_lies_is_refused() {
        let ama = DeviceKeys::new().unwrap();
        let mut group = Group::new(&ama);
        let ben = group.join(&ama, "ben", false).unwrap();
        let (_, one) = seal(&group.members, &ben, Kind::Changes, &Seen::default(), b"one").unwrap();
        let before = group.members.head();
        group.remove(&ama, "ben").unwrap();
        let eve = group.join(&ama, "eve", false).unwrap();
        let members = &group.members;
        // He keeps the old key, and pretends to have the new one too.
        let honest = |entry: u64| Header {
            v: VERSION,
            project: members.number.clone(),
            kind: Kind::Changes,
            entry,
            head: members.hash_at(entry).unwrap(),
            n: 1,
            previous: None,
        };
        let refused = |keys: &DeviceKeys, header: &Header, last: &Seen| {
            let key = members.key_at(header.entry, &ama).unwrap();
            read(&group, &ama, last, &wrap(keys, &key, header, b"x").unwrap().0).is_err()
        };
        let none = Seen::default();
        let head = members.head();
        assert!(!refused(&eve, &honest(head), &none), "an honest one is fine");
        for entry in [before + 1, head] {
            assert!(refused(&ben, &Header { kind: Kind::Copy, n: 0, ..honest(entry) }, &none), "after he was out");
            assert!(refused(&ben, &honest(entry), &none), "after he was out");
        }
        assert!(refused(&eve, &Header { kind: Kind::Copy, n: 0, ..honest(before) }, &none), "before she was in");
        assert!(refused(&eve, &Header { project: "another".into(), ..honest(head) }, &none));
        assert!(refused(&eve, &Header { head: Public([4; 32]), ..honest(head) }, &none));
        let newer = wrap(&eve, &members.key_at(head, &ama).unwrap(), &Header { v: VERSION + 1, ..honest(head) }, b"x");
        assert!(matches!(read(&group, &ama, &none, &newer.unwrap().0), Ok(Read::Newer)));
        // The number is right, and it follows another batch than the one that was seen.
        let next = Header { n: 2, previous: Some(Public([4; 32])), ..honest(head) };
        assert!(refused(&eve, &next, &one));
        assert!(!refused(&eve, &Header { previous: one.hash, ..next }, &one));
    }

    #[test]
    fn a_flipped_byte_is_always_refused() {
        let ama = DeviceKeys::new().unwrap();
        let group = Group::new(&ama);
        let none = Seen::default();
        let (text, _) = seal(&group.members, &ama, Kind::Changes, &none, b"some text").unwrap();
        for at in 0..text.len() {
            let mut bad = text.clone().into_bytes();
            bad[at] ^= 1;
            let Ok(bad) = String::from_utf8(bad) else { continue };
            assert!(!matches!(read(&group, &ama, &none, &bad), Ok(Read::New(_))), "byte {at}: {bad}");
        }
    }
}
