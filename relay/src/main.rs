//! `mugen-relay`: starts the relay. Everything about it is set in the environment; README.md has the list.

use std::io::{IsTerminal, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use mugen_relay::{Limits, Relay};

const USAGE: &str = "mugen-relay               start it
mugen-relay projects      what it stores: number, size, days since the last change
mugen-relay remove NUMBER delete a project from it, for good
mugen-relay backup > FILE write a copy of all data, also while it runs
mugen-relay restore < FILE put such a copy back, while it's stopped
mugen-relay health        whether the one on this computer answers";

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

fn count(name: &str, usual: u64) -> Result<u64, String> {
    set(name).map_or(Ok(usual), |value| {
        value.parse().ok().filter(|count| *count > 0).ok_or(format!("{name} has to be a whole number above 0."))
    })
}

fn limits() -> Result<Limits, String> {
    const MB: u64 = 1024 * 1024;
    let usual = Limits::default();
    Ok(Limits {
        projects: count("MUGEN_RELAY_PROJECTS", usual.projects)?,
        project: count("MUGEN_RELAY_PROJECT_MB", usual.project / MB)?.saturating_mul(MB),
        total: count("MUGEN_RELAY_TOTAL_MB", usual.total / MB)?.saturating_mul(MB),
        connections: count("MUGEN_RELAY_CONNECTIONS", usual.connections as u64)? as usize,
        ..usual
    })
}

fn listen() -> String {
    set("MUGEN_RELAY_LISTEN").unwrap_or_else(|| "127.0.0.1:8787".into())
}

fn data() -> PathBuf {
    PathBuf::from(set("MUGEN_RELAY_DATA").unwrap_or_else(|| ".".into())).join("relay.sqlite")
}

fn open(password: Option<&str>) -> Result<Relay, String> {
    Relay::open(&data(), password, limits()?)
}

/// Through a file beside the data: there may be no other place to write to.
fn backup() -> Result<(), String> {
    let copy = data().with_extension(format!("backup-{}", std::process::id()));
    let _ = std::fs::remove_file(&copy);
    let done = open(None)?.back_up(&copy).and_then(|()| {
        let sent = std::fs::File::open(&copy).and_then(|mut file| std::io::copy(&mut file, &mut std::io::stdout()));
        sent.and_then(|_| std::io::stdout().flush()).map_err(|error| error.to_string())
    });
    let _ = std::fs::remove_file(&copy);
    done
}

fn start() -> Result<(), String> {
    let password = set("MUGEN_RELAY_PASSWORD").unwrap_or_default();
    if password.len() < 16 {
        return Err("Set MUGEN_RELAY_PASSWORD to a random password of 16 characters or more. Whoever has it can \
                    make projects here."
            .into());
    }
    let relay = Arc::new(open(Some(&password))?);
    let listener = TcpListener::bind(listen()).map_err(|error| format!("{}: {error}", listen()))?;
    println!("mugen-relay {} listens on {}", env!("CARGO_PKG_VERSION"), listen());
    relay.serve(&listener);
    Ok(())
}

/// For the container's own check: there is no other program in it.
fn health() -> Result<(), String> {
    let port = listen().rsplit(':').next().unwrap_or_default().to_string();
    let ask = || -> std::io::Result<String> {
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}"))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        let mut said = String::new();
        stream.read_to_string(&mut said)?;
        Ok(said)
    };
    match ask() {
        Ok(said) if said.starts_with("HTTP/1.1 200") => Ok(()),
        Ok(said) => Err(said),
        Err(error) => Err(error.to_string()),
    }
}

fn run() -> Result<(), String> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => start(),
        ["health"] => health(),
        ["projects"] => {
            for one in open(None)?.projects()? {
                println!("{}\t{:.1} MB\t{} days", one.number, one.bytes as f64 / 1_048_576.0, one.idle);
            }
            Ok(())
        }
        ["remove", number] => {
            if !open(None)?.remove(number)? {
                return Err("There is no project with this number.".into());
            }
            println!("Removed.");
            Ok(())
        }
        ["backup"] if std::io::stdout().is_terminal() => {
            Err("Add a file to write to: mugen-relay backup > FILE".into())
        }
        ["backup"] => backup(),
        ["restore"] if std::io::stdin().is_terminal() => Err("Add the backup: mugen-relay restore < FILE".into()),
        ["restore"] => {
            Relay::restore(&data(), &mut std::io::stdin())?;
            eprintln!("Restored. What was there before is beside it, as relay.before-restore.sqlite.");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    run().map_or_else(
        |error| {
            eprintln!("{error}");
            ExitCode::FAILURE
        },
        |()| ExitCode::SUCCESS,
    )
}
