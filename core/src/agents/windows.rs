//! What Windows needs around an agent: one job that holds all it starts, and Ctrl-C left to it.

use std::io::{Error, Result};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

/// Start the program with this flag and hand it to `Job::take`, which lets it run: then it can't start
/// anything before it's in the job.
pub(super) const SUSPENDED: u32 = 0x4;

/// The agent and everything it starts, however deep. Windows ends them all when the last handle
/// closes, so they go too when the terminal's window is closed.
pub(super) struct Job(OwnedHandle);

impl Job {
    pub fn new() -> Result<Job> {
        // SAFETY: no name and no attributes; the handle is owned from here on.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(Error::last_os_error());
        }
        // SAFETY: a new handle nobody else has.
        let job = Job(unsafe { OwnedHandle::from_raw_handle(handle) });
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    fn limit(&self, flags: u32) -> Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        // SAFETY: the pointer and the size are those of `limits`, which outlives the call.
        done(unsafe {
            SetInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        })
    }

    /// Takes in a program started with `SUSPENDED` and lets it run.
    pub fn take(&self, child: &Child) -> Result<()> {
        // SAFETY: both handles are open.
        done(unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) })?;
        resume(child.id())
    }

    /// Ends all of it now.
    pub fn end(&self) {
        // SAFETY: the handle is open.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }

    /// The agent ended by itself: what it left open, such as a browser, may stay.
    pub fn let_go(&self) {
        let _ = self.limit(0);
    }
}

fn done(answer: i32) -> Result<()> {
    if answer == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

/// Lets the one thread of a program run that was started suspended.
fn resume(process: u32) -> Result<()> {
    // SAFETY: plain calls; `entry` says its own size, and each handle is owned as soon as it's checked.
    unsafe {
        let threads = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if threads == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        let threads = OwnedHandle::from_raw_handle(threads);
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(threads.as_raw_handle(), &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if thread.is_null() {
                    return Err(Error::last_os_error());
                }
                let thread = OwnedHandle::from_raw_handle(thread);
                return if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    Err(Error::last_os_error())
                } else {
                    Ok(())
                };
            }
            more = Thread32Next(threads.as_raw_handle(), &mut entry);
        }
    }
    Err(Error::other("it has no thread to run"))
}

/// While it lives, Ctrl-C and Ctrl-Break don't end Mugen. The agent, in the same console, still gets
/// them: a handler, unlike "ignore", isn't passed on to it.
pub(super) struct Keys;

impl Keys {
    pub fn for_child() -> Keys {
        // SAFETY: `heard` is a plain function that stays valid.
        unsafe { SetConsoleCtrlHandler(Some(heard), 1) };
        Keys
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: takes back the handler added above.
        unsafe { SetConsoleCtrlHandler(Some(heard), 0) };
    }
}

unsafe extern "system" fn heard(event: u32) -> i32 {
    i32::from(event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT)
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    fn in_job(job: &Job) -> Child {
        let mut command = Command::new("ping");
        command.args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).creation_flags(SUSPENDED);
        let child = command.spawn().unwrap();
        job.take(&child).unwrap();
        child
    }

    fn ends(child: &mut Child, within: Duration) -> bool {
        let until = Instant::now() + within;
        while Instant::now() < until {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn a_closed_job_ends_its_programs_and_one_let_go_leaves_them() {
        let job = Job::new().unwrap();
        let mut child = in_job(&job);
        assert!(!ends(&mut child, Duration::from_millis(500)), "it runs");
        drop(job);
        assert!(ends(&mut child, Duration::from_secs(5)));

        let job = Job::new().unwrap();
        let mut child = in_job(&job);
        job.let_go();
        drop(job);
        assert!(!ends(&mut child, Duration::from_millis(500)), "it goes on");
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
