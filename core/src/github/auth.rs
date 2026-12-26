//! Signing in to GitHub. Either Mugen's GitHub App with GitHub's device flow (a short code typed on
//! github.com; no secret is needed in the app), or the GitHub command's (`gh`) own sign-in, asked
//! for its token each time and never copied. The session is kept with the connectors' secrets in the
//! system's password store.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http::{Answer, Http};
use crate::connector::{Connectors, secrets::Secrets};
use crate::error::CoreError;

/// The client id of Mugen's GitHub App. Public, not a secret. Empty until the app is registered.
const CLIENT_ID: &str = "";

/// Where the session sits among the secrets. The space keeps it apart from any connector's id.
const OWNER: &str = "mugen github";
const SESSION: &str = "session";
/// Access tokens last 8 hours; one with less than this left is renewed first.
const RENEW_BEFORE: i64 = 5 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignIn {
    /// Mugen's GitHub App.
    App,
    /// The `gh` command's own sign-in.
    Gh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Account {
    pub login: String,
    pub sign_in: SignIn,
}

/// What a person needs to finish signing in: open `url` and type `code`.
pub struct DeviceCode {
    pub code: String,
    pub url: String,
    pub expires_in: u64,
    /// Seconds to wait between polls; GitHub refuses faster ones.
    pub interval: u64,
    secret: String,
}

pub enum Poll {
    /// Not confirmed yet: poll again after this many seconds.
    Waiting(u64),
    SignedIn(Account),
}

/// Not `Debug`, so a token can't end up in a log.
#[derive(Clone, Serialize, Deserialize)]
struct Session {
    login: String,
    sign_in: SignIn,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    refresh: String,
    /// Unix seconds; `None` when the token doesn't expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires: Option<i64>,
}

pub struct GitHub {
    http: Http,
    client_id: String,
    secrets: Secrets,
    lock: PathBuf,
    gh: PathBuf,
}

impl GitHub {
    /// GitHub for the store at `store_path`; each store has its own sign-in.
    pub fn for_store(store_path: &str) -> GitHub {
        let connectors = Connectors::for_store(store_path);
        GitHub::new(Http::github(), CLIENT_ID, connectors.root(), Secrets::for_root(connectors.root()), gh_program())
    }

    fn new(http: Http, client_id: &str, root: &Path, secrets: Secrets, gh: PathBuf) -> GitHub {
        GitHub { http, client_id: client_id.into(), secrets, lock: root.join(".github.lock"), gh }
    }

    /// Who is signed in, without asking GitHub.
    pub fn account(&self) -> Result<Option<Account>, CoreError> {
        Ok(self.session()?.map(|session| Account { login: session.login, sign_in: session.sign_in }))
    }

    /// Starts signing in with Mugen's GitHub App. Show the code, then call `poll`.
    pub fn begin(&self) -> Result<DeviceCode, CoreError> {
        if self.client_id.is_empty() {
            return Err(CoreError::invalid(
                "Mugen isn't registered with GitHub yet. Sign in with the GitHub command instead: \
                 `gh auth login`, then `openboard github login --gh`.",
            ));
        }
        let answer = self.http.sign_in("/login/device/code", &[("client_id", &self.client_id)])?;
        let text = |name: &str| answer.body[name].as_str().map(str::to_string);
        let (Some(secret), Some(code), Some(url)) = (text("device_code"), text("user_code"), text("verification_uri"))
        else {
            return Err(refused(&answer));
        };
        Ok(DeviceCode {
            code,
            url,
            expires_in: answer.body["expires_in"].as_u64().unwrap_or(900),
            interval: answer.body["interval"].as_u64().unwrap_or(5),
            secret,
        })
    }

    /// Asks once whether the code was confirmed, and saves the session when it was.
    pub fn poll(&self, code: &DeviceCode) -> Result<Poll, CoreError> {
        let answer = self.http.sign_in(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("device_code", &code.secret),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        match answer.body["error"].as_str() {
            Some("authorization_pending") => return Ok(Poll::Waiting(code.interval)),
            Some("slow_down") => {
                return Ok(Poll::Waiting(answer.body["interval"].as_u64().unwrap_or(code.interval + 5)));
            }
            Some("expired_token") => return Err(CoreError::invalid("The code expired. Start again to get a new one.")),
            Some("access_denied") => return Err(CoreError::invalid("The sign-in was cancelled on GitHub.")),
            _ => {}
        }
        let mut session = session_from(&answer, String::new()).ok_or_else(|| refused(&answer))?;
        session.login = self.login(&session.token)?;
        self.save(&session)?;
        Ok(Poll::SignedIn(Account { login: session.login, sign_in: SignIn::App }))
    }

    /// Uses the GitHub command's sign-in from now on.
    pub fn sign_in_with_gh(&self) -> Result<Account, CoreError> {
        let login = self.login(&self.gh_token()?)?;
        self.save(&Session {
            login: login.clone(),
            sign_in: SignIn::Gh,
            token: String::new(),
            refresh: String::new(),
            expires: None,
        })?;
        Ok(Account { login, sign_in: SignIn::Gh })
    }

    /// Forgets the session on this computer. The app stays allowed on GitHub until it is removed
    /// there (Settings, Applications), which can't be done from here without a secret.
    pub fn sign_out(&self) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        self.secrets.delete(OWNER, SESSION)
    }

    /// Asks GitHub who the saved sign-in belongs to, renewing it when needed.
    pub fn check(&self) -> Result<String, CoreError> {
        self.login(&self.token()?)
    }

    /// A token that works now. Renewing one ends the old pair, so the lock is held from the read to
    /// the save: the app and the command can't both spend the same refresh token.
    pub(super) fn token(&self) -> Result<String, CoreError> {
        let session = self.session()?.ok_or_else(signed_out)?;
        if session.sign_in == SignIn::Gh {
            return self.gh_token();
        }
        if session.is_fresh() {
            return Ok(session.token);
        }
        let _lock = self.lock()?;
        let session = self.session()?.ok_or_else(signed_out)?;
        if session.sign_in == SignIn::App && session.is_fresh() {
            return Ok(session.token);
        }
        let answer = self.http.sign_in(
            "/login/oauth/access_token",
            &[("client_id", &self.client_id), ("grant_type", "refresh_token"), ("refresh_token", &session.refresh)],
        )?;
        let Some(renewed) = session_from(&answer, session.login) else {
            return Err(match answer.body["error"].as_str() {
                Some("bad_refresh_token") => CoreError::invalid("The GitHub sign-in ended. Sign in again."),
                _ => refused(&answer),
            });
        };
        self.write(&renewed)?;
        Ok(renewed.token)
    }

    fn login(&self, token: &str) -> Result<String, CoreError> {
        let answer = self.http.get("/user", token)?;
        match (answer.status, answer.body["login"].as_str()) {
            (200, Some(login)) => Ok(login.to_string()),
            (401, _) => Err(CoreError::invalid("GitHub no longer accepts this sign-in. Sign in again.")),
            _ => Err(refused(&answer)),
        }
    }

    fn gh_token(&self) -> Result<String, CoreError> {
        let mut command = Command::new(&self.gh);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let output = command
            .args(["auth", "token", "--hostname", "github.com"])
            .output()
            .map_err(|_| CoreError::invalid("The GitHub command (gh) isn't installed. Get it from cli.github.com."))?;
        let token = String::from_utf8(output.stdout).unwrap_or_default().trim().to_string();
        if !output.status.success() || token.is_empty() {
            return Err(CoreError::invalid("The GitHub command isn't signed in. Run `gh auth login` first."));
        }
        Ok(token)
    }

    fn session(&self) -> Result<Option<Session>, CoreError> {
        // One that can't be read counts as signed out, so signing in again repairs it.
        Ok(self.secrets.get(OWNER, SESSION)?.and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn save(&self, session: &Session) -> Result<(), CoreError> {
        let _lock = self.lock()?;
        self.write(session)
    }

    fn write(&self, session: &Session) -> Result<(), CoreError> {
        self.secrets.set(OWNER, SESSION, &serde_json::to_string(session).unwrap_or_default())
    }

    /// Let go when the file closes, so a crash can't leave it held.
    fn lock(&self) -> Result<std::fs::File, CoreError> {
        if let Some(parent) = self.lock.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&self.lock)?;
        file.lock()?;
        Ok(file)
    }
}

impl Session {
    fn is_fresh(&self) -> bool {
        self.expires.is_none_or(|expires| expires - now() > RENEW_BEFORE)
    }
}

fn session_from(answer: &Answer, login: String) -> Option<Session> {
    let token = answer.body["access_token"].as_str().filter(|token| !token.is_empty())?;
    Some(Session {
        login,
        sign_in: SignIn::App,
        token: token.to_string(),
        refresh: answer.body["refresh_token"].as_str().unwrap_or_default().to_string(),
        expires: answer.body["expires_in"].as_i64().map(|seconds| now() + seconds),
    })
}

fn signed_out() -> CoreError {
    CoreError::invalid("GitHub isn't connected. Run `openboard github login` first.")
}

/// GitHub's own words for a refusal, never the answer itself: it could hold a token.
fn refused(answer: &Answer) -> CoreError {
    let field = |name: &str| match &answer.body[name] {
        Value::String(text) => Some(text.clone()),
        _ => None,
    };
    let reason = field("error_description").or_else(|| field("message")).or_else(|| field("error"));
    CoreError::invalid(match reason {
        Some(reason) => format!("GitHub said: {reason}"),
        None => format!("GitHub answered with status {}. Try again later.", answer.status),
    })
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|time| time.as_secs() as i64).unwrap_or_default()
}

/// `gh`, also where Homebrew puts it: an app opened from the Dock doesn't have the shell's PATH.
fn gh_program() -> PathBuf {
    let homebrew = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"].map(PathBuf::from);
    let found = if cfg!(target_os = "macos") { homebrew.into_iter().find(|path| path.exists()) } else { None };
    found.unwrap_or_else(|| "gh".into())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    /// Answers each request with the next of `answers` and keeps what was asked.
    fn stand_in(answers: Vec<(u16, Value)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                log.lock().unwrap().push(format!("{head}\n{}", String::from_utf8(sent).unwrap()));
                let body = body.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (url, asked)
    }

    fn github(url: &str, client_id: &str) -> GitHub {
        let root = std::env::temp_dir().join(format!("openboard-github-{}", uuid::Uuid::new_v4()));
        let secrets = Secrets::File(root.join("secrets.json"));
        GitHub::new(Http::new(url, url, false), client_id, &root, secrets, "no-such-gh".into())
    }

    fn session(token: &str, expires_in: i64) -> Session {
        Session {
            login: "ama".into(),
            sign_in: SignIn::App,
            token: token.into(),
            refresh: "ghr_old".into(),
            expires: Some(now() + expires_in),
        }
    }

    #[test]
    fn signing_in_waits_for_the_code_then_keeps_the_session() {
        let (url, asked) = stand_in(vec![
            (
                200,
                json!({ "device_code": "dev", "user_code": "ABCD-1234", "verification_uri": "https://github.com/login/device",
                         "expires_in": 900, "interval": 5 }),
            ),
            (200, json!({ "error": "authorization_pending" })),
            (200, json!({ "error": "slow_down", "interval": 10 })),
            (200, json!({ "access_token": "ghu_new", "refresh_token": "ghr_new", "expires_in": 28800 })),
            (200, json!({ "login": "ama" })),
        ]);
        let github = github(&url, "Iv1.test");
        assert_eq!(github.account().unwrap(), None);
        let code = github.begin().unwrap();
        assert_eq!((code.code.as_str(), code.interval), ("ABCD-1234", 5));
        assert!(matches!(github.poll(&code).unwrap(), Poll::Waiting(5)));
        assert!(matches!(github.poll(&code).unwrap(), Poll::Waiting(10)));
        assert!(matches!(github.poll(&code).unwrap(), Poll::SignedIn(account) if account.login == "ama"));
        assert_eq!(github.account().unwrap().unwrap(), Account { login: "ama".into(), sign_in: SignIn::App });
        assert_eq!(github.token().unwrap(), "ghu_new");
        let asked = asked.lock().unwrap();
        assert!(asked[1].contains("device_code=dev") && !asked[1].to_lowercase().contains("client_secret"));
        assert!(asked[4].contains("Bearer ghu_new") && asked[4].starts_with("GET /user "));
        github.sign_out().unwrap();
        assert_eq!(github.account().unwrap(), None);
    }

    #[test]
    fn a_cancelled_or_expired_code_says_so_and_saves_nothing() {
        for (error, says) in [("access_denied", "cancelled"), ("expired_token", "expired")] {
            let (url, _) = stand_in(vec![(200, json!({ "error": error }))]);
            let github = github(&url, "Iv1.test");
            let code = DeviceCode { code: "A".into(), url: "u".into(), expires_in: 1, interval: 5, secret: "d".into() };
            assert!(github.poll(&code).err().unwrap().to_string().contains(says));
            assert_eq!(github.account().unwrap(), None);
        }
    }

    #[test]
    fn a_token_about_to_expire_is_renewed_once_even_when_two_ask() {
        // One answer only: a second renewal would find nobody listening and fail.
        let (url, asked) =
            stand_in(vec![(200, json!({ "access_token": "ghu_2", "refresh_token": "ghr_2", "expires_in": 28800 }))]);
        let github = Arc::new(github(&url, "Iv1.test"));
        github.save(&session("ghu_1", 60)).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let github = github.clone();
                std::thread::spawn(move || github.token().unwrap())
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), "ghu_2");
        }
        assert!(asked.lock().unwrap()[0].contains("refresh_token=ghr_old"));
        assert_eq!(github.account().unwrap().unwrap().login, "ama");
    }

    #[test]
    fn a_refused_renewal_keeps_the_session_and_never_shows_a_token() {
        let (url, _) = stand_in(vec![
            (200, json!({ "error": "bad_refresh_token" })),
            (500, json!({ "odd": "ghu_leak" })),
            (401, json!({ "message": "Bad credentials" })),
        ]);
        let github = github(&url, "Iv1.test");
        github.save(&session("ghu_1", 0)).unwrap();
        assert!(github.token().unwrap_err().to_string().contains("Sign in again"));
        let error = github.token().unwrap_err().to_string();
        assert!(error.contains("500") && !error.contains("ghu_"), "{error}");
        github.save(&session("ghu_1", 9999)).unwrap();
        assert!(github.check().unwrap_err().to_string().contains("Sign in again"));
        assert!(github.account().unwrap().is_some());
    }

    #[test]
    fn without_an_app_or_gh_it_says_what_to_do() {
        let github = github("http://127.0.0.1:9", "");
        assert!(github.begin().err().unwrap().to_string().contains("--gh"));
        assert!(github.sign_in_with_gh().unwrap_err().to_string().contains("cli.github.com"));
        assert!(github.token().unwrap_err().to_string().contains("isn't connected"));
    }

    #[cfg(unix)]
    #[test]
    fn gh_is_asked_each_time_and_its_token_is_never_kept() {
        use std::os::unix::fs::PermissionsExt;
        let (url, asked) = stand_in(vec![(200, json!({ "login": "ama" }))]);
        let mut github = github(&url, "");
        let folder = github.lock.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        github.gh = folder.join("gh");
        std::fs::write(&github.gh, "#!/bin/sh\necho gho_from_gh\n").unwrap();
        std::fs::set_permissions(&github.gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(github.sign_in_with_gh().unwrap().sign_in, SignIn::Gh);
        assert!(asked.lock().unwrap()[0].contains("Bearer gho_from_gh"));
        assert_eq!(github.token().unwrap(), "gho_from_gh");
        assert!(!std::fs::read_to_string(folder.join("secrets.json")).unwrap().contains("gho_"));
    }
}
