//! The HTTPS client for GitHub. TLS is the system's own on macOS and Windows, and rustls on Linux.

use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use ureq::http::Response;
use ureq::tls::TlsConfig;

use crate::error::CoreError;

/// The largest answer read: GitHub's pages of 100 issues stay well under it.
const MAX_ANSWER: u64 = 32 * 1024 * 1024;

pub(super) struct Http {
    agent: Agent,
    /// `https://github.com`, where people sign in.
    web: String,
    /// `https://api.github.com`.
    api: String,
}

pub(super) struct Answer {
    pub status: u16,
    pub body: Value,
}

impl Http {
    pub fn github() -> Http {
        Http::new("https://github.com", "https://api.github.com", true)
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
        Http { agent, web: web.into(), api: api.into() }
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
        let sent = self
            .agent
            .get(format!("{}{path}", self.api))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("Authorization", format!("Bearer {token}"))
            .call();
        answer(sent)
    }
}

fn answer(sent: Result<Response<ureq::Body>, ureq::Error>) -> Result<Answer, CoreError> {
    let mut response = sent.map_err(|error| match error {
        ureq::Error::Timeout(_) => CoreError::invalid("GitHub took too long to answer. Try again."),
        error => CoreError::invalid(format!("Couldn't reach GitHub. Check the internet connection. ({error})")),
    })?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string()
        .map_err(|_| CoreError::invalid("GitHub's answer couldn't be read. Try again."))?;
    Ok(Answer { status, body: serde_json::from_str(&text).unwrap_or(Value::Null) })
}

#[cfg(any(target_os = "macos", windows))]
fn tls() -> TlsConfig {
    TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn tls() -> TlsConfig {
    TlsConfig::default()
}
