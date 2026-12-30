//! Only the two wire formats. Never forward a provider's errors, response bodies or headers.
use super::{Messages, Provider};
use crate::{CoreError, usage::Used};
use serde_json::{Value, json};
use std::cell::Cell;
use std::io::{BufRead, BufReader, Read};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ureq::http::{HeaderValue, Uri};
use zeroize::Zeroizing;

const LIMIT: u64 = 4 * 1024 * 1024;
fn bad(_: impl std::fmt::Debug) -> CoreError {
    CoreError::invalid("Couldn't read the provider's answer. Check the address and model.")
}
fn refused(status: u16) -> CoreError {
    CoreError::invalid(format!("Provider returned HTTP {status}. Check the address, key and access."))
}
fn stopped(stop: &AtomicBool) -> Result<(), CoreError> {
    if stop.load(Ordering::Relaxed) { Err(CoreError::invalid("Cancelled.")) } else { Ok(()) }
}

pub(super) fn endpoint(name: &str) -> Result<String, CoreError> {
    let url = match name {
        "Anthropic" => "https://api.anthropic.com/v1",
        "OpenAI" => "https://api.openai.com/v1",
        "Google" => "https://generativelanguage.googleapis.com/v1beta/openai",
        "OpenRouter" => "https://openrouter.ai/api/v1",
        other => other.trim().trim_end_matches('/'),
    };
    let invalid = || {
        CoreError::invalid(
            "Use an HTTPS API address without credentials, query or fragment. HTTP only works on localhost or a private IP address.",
        )
    };
    if url.len() > 1024 || url.contains(['@', '?', '#', '\\']) || url.bytes().any(|b| !b.is_ascii_graphic()) {
        return Err(invalid());
    }
    let uri = url.parse::<Uri>().map_err(|_| invalid())?;
    let host = uri.host().filter(|s| !s.is_empty()).ok_or_else(invalid)?;
    let local = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(v)) => v.is_loopback() || v.is_private(),
        Ok(IpAddr::V6(v)) => v.is_loopback() || v.is_unique_local(),
        _ => host == "localhost",
    };
    if !(url.starts_with("https://") || local && url.starts_with("http://")) {
        return Err(invalid());
    }
    // Do not rely on a resolver for a cleartext exception.
    Ok(if host == "localhost" { url.replacen("http://localhost", "http://127.0.0.1", 1) } else { url.to_owned() })
}

pub struct Client {
    pub(super) url: String,
    pub(super) anthropic: bool,
    pub(super) key: Zeroizing<String>,
    pub(super) model: String,
    used: Cell<Option<Used>>,
}
impl Client {
    pub(super) fn new(name: &str, key: String, model: String) -> Result<Self, CoreError> {
        let key = Zeroizing::new(key);
        let url = endpoint(name)?;
        if key.len() > 1200
            || !key.bytes().all(|b| b.is_ascii_graphic())
            || (!key.is_empty() && (url.contains(key.as_str()) || model.contains(key.as_str())))
        {
            return Err(CoreError::invalid("Check the key. Keep it separate from the address and model."));
        }
        Ok(Self { url, anthropic: name == "Anthropic", key, model, used: Cell::default() })
    }

    fn request(&self, path: &str, body: Option<Value>, stop: &AtomicBool) -> Result<ureq::Body, CoreError> {
        self.ask(path, body, stop)?.map_err(refused)
    }
    /// The answer, or the status that came instead.
    fn ask(&self, path: &str, body: Option<Value>, stop: &AtomicBool) -> Result<Result<ureq::Body, u16>, CoreError> {
        stopped(stop)?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .https_only(!self.url.starts_with("http://"))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(90)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .tls_config(crate::github::http::tls())
            .build()
            .new_agent();
        let mut req = ureq::http::Request::builder().uri(format!("{}/{path}", self.url));
        if self.anthropic {
            req = req.header("anthropic-version", "2023-06-01")
        }
        if !self.key.is_empty() {
            let (field, mut value) = if self.anthropic {
                ("x-api-key", HeaderValue::from_str(&self.key).map_err(bad)?)
            } else {
                ("authorization", HeaderValue::from_str(&format!("Bearer {}", self.key.as_str())).map_err(bad)?)
            };
            value.set_sensitive(true);
            req = req.header(field, value);
        }
        let res = if let Some(body) = body {
            agent.run(
                req.method("POST").header("content-type", "application/json").body(body.to_string()).map_err(bad)?,
            )
        } else {
            agent.run(req.body(()).map_err(bad)?)
        }
        .map_err(|_| CoreError::invalid("Couldn't reach the provider. Check the address and connection."))?;
        if !res.status().is_success() {
            return Ok(Err(res.status().as_u16()));
        }
        stopped(stop)?;
        Ok(Ok(res.into_body()))
    }
    pub(super) fn models(&self, stop: &AtomicBool) -> Result<Vec<String>, CoreError> {
        let mut path = "models".to_owned();
        let mut models = Vec::new();
        for _ in 0..20 {
            let page: Value = self.request(&path, None, stop)?.with_config().limit(LIMIT).read_json().map_err(bad)?;
            for item in page["data"].as_array().ok_or_else(|| bad(()))? {
                let id = item["id"].as_str().ok_or_else(|| bad(()))?;
                if id.is_empty()
                    || id.len() > 256
                    || id.chars().any(char::is_control)
                    || models.len() >= 10000
                    || (!self.key.is_empty() && id.contains(self.key.as_str()))
                {
                    return Err(bad(()));
                }
                models.push(id.to_owned());
            }
            if !self.anthropic || page["has_more"] != true {
                if models.is_empty() {
                    return Err(CoreError::invalid("The provider listed no models."));
                }
                models.sort();
                models.dedup();
                return Ok(models);
            }
            let cursor = page["last_id"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 256
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
                })
                .ok_or_else(|| bad(()))?;
            path = format!("models?after_id={cursor}");
        }
        Err(bad(()))
    }
}

impl Client {
    /// Anthropic counts the input as it begins and the output as it goes. The others say both once, in
    /// a part near the end that may or may not have text in it.
    fn count(&self, used: &mut Used, event: &Value) {
        let of = |usage: &Value, name: &str| usage[name].as_i64();
        if self.anthropic {
            let usage = if event["type"] == "message_start" { &event["message"]["usage"] } else { &event["usage"] };
            let cached = ["cache_creation_input_tokens", "cache_read_input_tokens"];
            let input = of(usage, "input_tokens")
                .map(|fresh| cached.iter().filter_map(|name| of(usage, name)).fold(fresh, i64::saturating_add));
            used.hear(input, of(usage, "output_tokens"));
        } else {
            used.hear(of(&event["usage"], "prompt_tokens"), of(&event["usage"], "completion_tokens"));
        }
        self.used.set(Some(*used));
    }
}

impl Provider for Client {
    fn used(&self) -> Option<Used> {
        self.used.get()
    }
    fn stream(&self, m: Messages<'_>, stop: &AtomicBool, part: &mut dyn FnMut(&str)) -> Result<(), CoreError> {
        let user = json!({"role":"user","content":m.user});
        let (path, payload) = if self.anthropic {
            (
                "messages",
                json!({"model":self.model,"system":m.system,"messages":[user],"max_tokens":4096,"stream":true}),
            )
        } else {
            (
                "chat/completions",
                json!({"model":self.model,"messages":[{"role":"system","content":m.system},user],"stream":true}),
            )
        };
        self.used.set(None);
        let body = if self.anthropic {
            self.request(path, Some(payload), stop)?
        } else {
            let mut counted = payload.clone();
            counted["stream_options"] = json!({"include_usage":true});
            match self.ask(path, Some(counted), stop)? {
                Ok(body) => body,
                // Some servers refuse a field they don't know. Nothing was answered, so ask without it.
                Err(400 | 422) => self.request(path, Some(payload), stop)?,
                Err(status) => return Err(refused(status)),
            }
        };
        let mut used = Used::default();
        self.used.set(Some(used));
        let mut reply = String::new();
        for line in BufReader::new(body.into_reader().take(LIMIT)).lines() {
            stopped(stop)?;
            let line = line.map_err(bad)?;
            let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
            if !self.anthropic && data == "[DONE]" {
                return Ok(());
            }
            let event: Value = serde_json::from_str(data).map_err(bad)?;
            self.count(&mut used, &event);
            if event.get("error").is_some() || event["type"] == "error" {
                return Err(bad(()));
            }
            if self.anthropic && event["type"] == "message_stop" {
                return Ok(());
            }
            let text = if self.anthropic { &event["delta"]["text"] } else { &event["choices"][0]["delta"]["content"] };
            if let Some(s) = text.as_str() {
                reply.push_str(s);
                if !self.key.is_empty()
                    && reply.as_bytes()[reply.len().saturating_sub(s.len() + self.key.len())..]
                        .windows(self.key.len())
                        .any(|w| w == self.key.as_bytes())
                {
                    return Err(bad(()));
                }
                part(s);
            }
        }
        Err(bad(()))
    }
}
