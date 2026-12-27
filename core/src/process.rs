//! Ending programs the core started.

use std::process::Child;

/// Ends a program that hasn't been waited for yet, so its id is still its own. On Windows, what it
/// started goes too: a script there is `cmd` waiting on other programs, which would go on without it
/// and keep its folder in use.
pub(crate) fn kill(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let _ = std::process::Command::new(std::path::Path::new(&system).join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // no console window
            .status();
    }
    let _ = child.kill();
}
