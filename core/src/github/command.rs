//! `openboard github …`: connect GitHub from a shell.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Account, GitHub, Poll};
use crate::error::CoreError;

const USAGE: &str = "openboard github login [--gh] | status | logout";

/// Runs `openboard github …` and returns what to print.
pub fn run(store_path: &str, args: &[String]) -> Result<Value, CoreError> {
    let github = GitHub::for_store(store_path);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["login"] => Ok(connected(&login(&github)?)),
        ["login", "--gh"] => Ok(connected(&github.sign_in_with_gh()?)),
        ["status"] => match github.account()? {
            Some(account) => {
                github.check()?;
                Ok(connected(&account))
            }
            None => Ok(json!({ "connected": false })),
        },
        ["logout"] => {
            github.sign_out()?;
            Ok(json!({ "connected": false }))
        }
        _ => Err(CoreError::invalid(format!("Usage: {USAGE}"))),
    }
}

fn connected(account: &Account) -> Value {
    json!({ "connected": true, "login": account.login, "sign_in": account.sign_in })
}

/// Shows the code on stderr, so stdout stays JSON, and waits until it is confirmed or expires.
fn login(github: &GitHub) -> Result<Account, CoreError> {
    let code = github.begin()?;
    eprintln!("Open {} and enter this code: {}", code.url, code.code);
    let end = Instant::now() + Duration::from_secs(code.expires_in);
    let mut wait = code.interval;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_secs(wait));
        match github.poll(&code)? {
            Poll::Waiting(seconds) => wait = seconds,
            Poll::SignedIn(account) => return Ok(account),
        }
    }
    Err(CoreError::invalid("The code expired. Run `openboard github login` again to get a new one."))
}
