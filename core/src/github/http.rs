//! The HTTPS client for GitHub. TLS is the system's own on macOS and Windows, and rustls on Linux.

use std::time::Duration;

use serde_json::Value;
use ureq::http::{HeaderMap, Response};
use ureq::tls::TlsConfig;
use ureq::typestate::WithBody;
use ureq::{Agent, RequestBuilder};

use crate::error::CoreError;

/// The largest answer read: GitHub's pages of 100 issues stay well under it.
const MAX_ANSWER: u64 = 32 * 1024 * 1024;

pub(crate) struct Http {
    agent: Agent,
    /// `https://github.com`, where people sign in.
    web: String,
    /// `https://api.github.com`.
    api: String,
    /// Between two writes: GitHub asks for a second, and limits writes more than reads.
    pub pause: Duration,
}

pub(crate) struct Answer {
    pub status: u16,
    pub body: Value,
    /// Names this version of the answer; asking again with it costs nothing while nothing changed.
    pub etag: String,
    /// Seconds GitHub wants to be left alone, when it refused for being asked too much.
    pub wait: Option<i64>,
}

impl Http {
    pub fn github() -> Http {
        Http::new("https://github.com", "https://api.github.com", true)
    }

    /// GitHub, or in a debug build the stand-in at `OPENBOARD_GITHUB`, to look at the screens in
    /// every state. Never in a release: requests carry the sign-in.
    pub fn for_store() -> Http {
        #[cfg(debug_assertions)]
        if let Some(url) = std::env::var("OPENBOARD_GITHUB").ok().filter(|url| url.starts_with("http://127.0.0.1:")) {
            return Http::new(&url, &url, false);
        }
        Http::github()
    }

    /// Tests talk to a stand-in on this computer, without TLS.
    pub fn new(web: &str, api: &str, https_only: bool) -> Http {
        let agent = Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            // A redirect could carry the token to another host; the API calls used here have none.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            // GitHub asks for a name; it says nothing about the person.
            .user_agent("Mugen")
            .tls_config(tls())
            .build()
            .new_agent();
        Http { agent, web: web.into(), api: api.into(), pause: Duration::from_secs(1) }
    }

    /// A sign-in call: form fields to `github.com`, JSON back.
    pub fn sign_in(&self, path: &str, fields: &[(&str, &str)]) -> Result<Answer, CoreError> {
        let sent = self
            .agent
            .post(format!("{}{path}", self.web))
            .header("Accept", "application/json")
            .send_form(fields.iter().copied());
        answer(sent)
    }

    pub fn get(&self, path: &str, token: &str) -> Result<Answer, CoreError> {
        self.get_if_changed(path, token, "")
    }

    /// Whether everyone can see a repository, asked without a sign-in. No when it can't be told.
    pub fn is_public(&self, name: &str) -> bool {
        let sent = self.agent.get(format!("{}/repos/{name}", self.api)).header("Accept", "application/vnd.github+json");
        answer(sent.call()).is_ok_and(|answer| answer.status == 200 && answer.body["private"] == false)
    }

    /// What everyone can read, asked without a sign-in.
    pub fn get_public(&self, path: &str) -> Result<Answer, CoreError> {
        let request = self.agent.get(format!("{}{path}", self.api));
        answer(request.header("Accept", "application/vnd.github+json").call())
    }

    /// Answers with status 304 and nothing else while `etag` still names the current version.
    pub fn get_if_changed(&self, path: &str, token: &str, etag: &str) -> Result<Answer, CoreError> {
        let mut request = api_call(self.agent.get(format!("{}{path}", self.api)), token);
        if !etag.is_empty() {
            request = request.header("If-None-Match", etag);
        }
        answer(request.call())
    }

    /// Creates (`POST`) with `body`.
    pub fn post(&self, path: &str, token: &str, body: &Value) -> Result<Answer, CoreError> {
        self.write(self.agent.post(format!("{}{path}", self.api)), token, body)
    }

    /// Changes (`PATCH`) what `body` names.
    pub fn patch(&self, path: &str, token: &str, body: &Value) -> Result<Answer, CoreError> {
        self.write(self.agent.patch(format!("{}{path}", self.api)), token, body)
    }

    /// Takes away (`DELETE`) what `body` names.
    pub fn delete(&self, path: &str, token: &str, body: &Value) -> Result<Answer, CoreError> {
        self.write(self.agent.delete(format!("{}{path}", self.api)).force_send_body(), token, body)
    }

    fn write(&self, request: RequestBuilder<WithBody>, token: &str, body: &Value) -> Result<Answer, CoreError> {
        std::thread::sleep(self.pause);
        answer(api_call(request, token).header("Content-Type", "application/json").send(body.to_string()))
    }
}

fn api_call<Kind>(request: RequestBuilder<Kind>, token: &str) -> RequestBuilder<Kind> {
    request
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("Authorization", format!("Bearer {token}"))
}

/// What GitHub's headers say about waiting: `retry-after`, or when an empty allowance refills.
fn wait(headers: &HeaderMap, now: i64) -> Option<i64> {
    let number = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<i64>().ok();
    let refill = || number("x-ratelimit-reset").filter(|_| number("x-ratelimit-remaining") == Some(0));
    number("retry-after").or_else(|| refill().map(|at| at - now)).map(|seconds| seconds.clamp(1, 3600))
}

fn answer(sent: Result<Response<ureq::Body>, ureq::Error>) -> Result<Answer, CoreError> {
    let mut response = sent.map_err(|error| match error {
        ureq::Error::Timeout(_) => CoreError::invalid("GitHub took too long to answer. Try again."),
        error => CoreError::invalid(format!("Couldn't reach GitHub. Check the internet connection. ({error})")),
    })?;
    let status = response.status().as_u16();
    let etag = response.headers().get("etag").and_then(|tag| tag.to_str().ok()).unwrap_or_default().to_string();
    let wait = if matches!(status, 403 | 429) { wait(response.headers(), super::auth::now()) } else { None };
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|_| CoreError::invalid("GitHub's answer couldn't be read. Try again."))?;
    Ok(Answer { status, body: serde_json::from_str(&text).unwrap_or(Value::Null), etag, wait })
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn tls() -> TlsConfig {
    TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn tls() -> TlsConfig {
    TlsConfig::default()
}
