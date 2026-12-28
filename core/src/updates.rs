//! Whether a newer Mugen is out.
//!
//! Mugen asks nobody anything by itself until the person here says yes. Then it reads the latest
//! release's number from GitHub, once a day: the request is the same for everyone and says nothing
//! about them or their boards. Nothing is ever downloaded or installed here; the apps show a link to the
//! release. A build from source carries no release number, so there it stays quiet.
//!
//! All of this is for this device only: nothing here is in the change feed or an export.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db;
use crate::error::CoreError;
use crate::github::http::Http;
use crate::store::ProjectStore;

const LATEST: &str = "/repos/nanaagyei/mugenboard/releases/latest";
/// Where a release's page has to be, whatever the answer says.
const PAGES: &str = "https://github.com/nanaagyei/mugenboard/releases/";
const DAY: i64 = 24 * 60 * 60 * 1000;
/// What's new, cut to what a window shows.
const LONGEST_NOTES: usize = 6000;

pub(crate) fn create_tables(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "CREATE TABLE update_check (
            one     INTEGER PRIMARY KEY CHECK (one = 1),
            -- NULL until the person here was asked.
            allowed INTEGER,
            -- When GitHub was last asked, reached or not.
            tried   INTEGER NOT NULL DEFAULT 0,
            version TEXT NOT NULL DEFAULT '',
            notes   TEXT NOT NULL DEFAULT '',
            page    TEXT NOT NULL DEFAULT '',
            -- The version the person doesn't want to see in the sidebar any more.
            hidden  TEXT NOT NULL DEFAULT ''
         );
         INSERT INTO update_check (one) VALUES (1);",
    )?;
    Ok(())
}

/// Whether Mugen may look for a new version by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePermission {
    NotAsked,
    Yes,
    No,
}

/// A release that is newer than this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NewVersion {
    /// "0.4.0"
    pub version: String,
    /// What's new, in Markdown.
    pub notes: String,
    /// The page to download it from.
    pub page: String,
    /// The person put it away: it shows in Settings only.
    pub is_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UpdateState {
    /// The version that runs, or empty for a build from source.
    pub current: String,
    pub permission: UpdatePermission,
    pub new_version: Option<NewVersion>,
    /// When GitHub was last asked, in milliseconds, or 0.
    pub checked_at: i64,
}

/// "v0.10.0" as numbers. `None` for anything else, a preview such as "1.0.0-beta" included.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let version = version.trim();
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.').map(|part| {
        let is_number = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        if is_number { part.parse().ok() } else { None }
    });
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(version), Some(than)) if version > than)
}

/// The version stamped by a release. A debug build can pretend one, to look at the screens.
fn current() -> String {
    #[cfg(debug_assertions)]
    if let Ok(version) = std::env::var("OPENBOARD_PRETEND_VERSION") {
        return version;
    }
    option_env!("OPENBOARD_VERSION").filter(|version| numbers(version).is_some()).unwrap_or_default().to_string()
}

struct Release {
    version: String,
    notes: String,
    page: String,
}

fn latest(http: &Http) -> Result<Release, CoreError> {
    let answer = http.get_public(LATEST)?;
    if answer.status != 200 {
        return Err(CoreError::invalid(format!(
            "GitHub didn't say what the latest version is ({}). Try again later.",
            answer.status
        )));
    }
    let text = |name: &str| answer.body[name].as_str().unwrap_or_default().trim().to_string();
    let (tag, page) = (text("tag_name"), text("html_url"));
    let is_preview = answer.body["draft"] == Value::Bool(true) || answer.body["prerelease"] == Value::Bool(true);
    let [major, minor, patch] = numbers(&tag)
        .filter(|_| !is_preview && page.starts_with(PAGES))
        .ok_or_else(|| CoreError::invalid("GitHub's answer about the latest version couldn't be read."))?;
    let notes = text("body").chars().take(LONGEST_NOTES).collect();
    Ok(Release { version: format!("{major}.{minor}.{patch}"), notes, page })
}

impl ProjectStore {
    fn update_state_of(&self, current: String) -> Result<UpdateState, CoreError> {
        let read = |row: &rusqlite::Row<'_>| {
            let version: String = row.get("version")?;
            let is_hidden = version == row.get::<_, String>("hidden")?;
            let new_version = NewVersion { version, notes: row.get("notes")?, page: row.get("page")?, is_hidden };
            Ok(UpdateState {
                permission: match row.get("allowed")? {
                    None => UpdatePermission::NotAsked,
                    Some(true) => UpdatePermission::Yes,
                    Some(false) => UpdatePermission::No,
                },
                checked_at: row.get("tried")?,
                // Not after it was installed.
                new_version: is_newer(&new_version.version, &current).then_some(new_version),
                current: current.clone(),
            })
        };
        Ok(self.connection().query_row("SELECT * FROM update_check", [], read)?)
    }

    fn check_is_due_at(&self, current: String, now: i64) -> Result<bool, CoreError> {
        let state = self.update_state_of(current)?;
        // A clock that was set back must not keep it from ever asking again.
        let is_recent = (0..DAY).contains(&(now - state.checked_at));
        Ok(!state.current.is_empty() && state.permission == UpdatePermission::Yes && !is_recent)
    }

    fn check_for_update_at(&self, http: &Http, current: String, now: i64) -> Result<UpdateState, CoreError> {
        if current.is_empty() {
            return Err(CoreError::invalid("This Mugen was built from source, so it has no version to compare."));
        }
        // First, so a computer that is offline asks once a day too.
        self.connection().execute("UPDATE update_check SET tried = ?1", [now])?;
        let release = latest(http)?;
        self.connection().execute(
            "UPDATE update_check SET version = ?1, notes = ?2, page = ?3",
            params![release.version, release.notes, release.page],
        )?;
        self.update_state_of(current)
    }
}

#[uniffi::export]
impl ProjectStore {
    /// What is known already. Asks nobody.
    pub fn update_state(&self) -> Result<UpdateState, CoreError> {
        self.update_state_of(current())
    }

    pub fn allow_update_checks(&self, allowed: bool) -> Result<(), CoreError> {
        self.connection().execute("UPDATE update_check SET allowed = ?1", [allowed])?;
        Ok(())
    }

    /// Whether to ask GitHub now: allowed, and not asked for a day.
    pub fn update_check_is_due(&self) -> Result<bool, CoreError> {
        self.check_is_due_at(current(), db::now_millis())
    }

    /// Asks GitHub for the latest version. Only when `update_check_is_due`, or when the person here
    /// presses Check Now. It waits for the network: not on the window's thread.
    pub fn check_for_update(&self) -> Result<UpdateState, CoreError> {
        self.check_for_update_at(&Http::for_store(), current(), db::now_millis())
    }

    /// Puts the line about this version away. The next version shows again.
    pub fn hide_update(&self, version: String) -> Result<(), CoreError> {
        self.connection().execute("UPDATE update_check SET hidden = ?1", [version])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::testing::stand_in;
    use crate::store::IN_MEMORY;
    use serde_json::json;

    fn release(tag: &str) -> Value {
        json!({ "tag_name": tag, "html_url": format!("{PAGES}tag/{tag}"), "body": "## New\n- Views" })
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.10.0", "0.9.0") && is_newer("v1.0.0", "0.99.99") && is_newer("0.4.1", "0.4.0"));
        assert!(!is_newer("0.9.0", "0.10.0") && !is_newer("0.4.0", "0.4.0"));
        for odd in ["", "1.0", "1.0.0.0", "1.0.0-beta", "+1.0.0", "1.+0.0", "one.0.0", "99999999999999999999.0.0"] {
            assert_eq!(numbers(odd), None, "{odd}");
            assert!(!is_newer(odd, "0.1.0") && !is_newer("9.0.0", odd), "{odd}");
        }
    }

    #[test]
    fn it_asks_only_with_permission_and_once_a_day() {
        let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
        let due = |now| store.check_is_due_at("0.3.0".into(), now).unwrap();
        let now = 1_800_000_000_000;
        assert_eq!(store.update_state().unwrap().permission, UpdatePermission::NotAsked);
        assert!(!due(now));
        store.allow_update_checks(false).unwrap();
        assert!(!due(now));
        store.allow_update_checks(true).unwrap();
        assert!(due(now));
        assert!(!store.check_is_due_at(String::new(), now).unwrap(), "a build from source has nothing to compare");

        // Offline counts as asked too.
        let nobody = Http::new("http://127.0.0.1:1", "http://127.0.0.1:1", false);
        assert!(store.check_for_update_at(&nobody, "0.3.0".into(), now).is_err());
        assert!(!due(now + DAY - 1) && due(now + DAY));
        assert!(due(now - DAY), "the clock was set back");
    }

    #[test]
    fn a_newer_version_shows_until_it_is_put_away_or_installed() {
        let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
        let (url, asked) =
            stand_in(vec![(200, release("v0.10.0")), (200, release("v0.11.0")), (200, release("v0.9.0"))]);
        let http = Http::new(&url, &url, false);
        let check = || store.check_for_update_at(&http, "0.9.0".into(), 5).unwrap();
        let new = check().new_version.unwrap();
        assert_eq!((new.version.as_str(), new.is_hidden), ("0.10.0", false));
        assert_eq!((new.notes.as_str(), new.page), ("## New\n- Views", format!("{PAGES}tag/v0.10.0")));

        store.hide_update("0.10.0".into()).unwrap();
        assert!(store.update_state_of("0.9.0".into()).unwrap().new_version.unwrap().is_hidden);
        assert_eq!(store.update_state_of("0.10.0".into()).unwrap().new_version, None);
        let next = check().new_version.unwrap();
        assert_eq!((next.version.as_str(), next.is_hidden), ("0.11.0", false));
        assert_eq!(check().new_version, None);

        // The same for everyone: no sign-in, and nothing but the name of the app.
        for request in asked.lock().unwrap().iter() {
            let head = request.to_lowercase();
            assert!(head.starts_with(&format!("get {LATEST} ")), "{head}");
            assert!(!head.contains("authorization") && !head.contains("0.9.0") && head.contains("user-agent: mugen\r"));
        }
    }

    #[test]
    fn answers_that_are_not_a_release_change_nothing() {
        let store = ProjectStore::open(IN_MEMORY.into()).unwrap();
        let mut preview = release("v0.9.0");
        preview["prerelease"] = json!(true);
        let mut elsewhere = release("v0.9.0");
        elsewhere["html_url"] = json!("https://example.com/mugen.dmg");
        let answers =
            vec![(200, preview), (200, elsewhere), (200, release("nightly")), (404, json!({})), (200, json!("no"))];
        let count = answers.len();
        let (url, _) = stand_in(answers);
        let http = Http::new(&url, &url, false);
        for _ in 0..count {
            assert!(store.check_for_update_at(&http, "0.3.0".into(), 5).is_err());
            assert_eq!(store.update_state_of("0.3.0".into()).unwrap().new_version, None);
        }
        assert!(store.check_for_update_at(&http, String::new(), 5).is_err());
    }
}
