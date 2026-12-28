//! Whether this computer can take more work now. What can't be found out counts as fine.

use std::path::Path;

/// Less than this is nearly full: a build of a middling project takes a gigabyte or two.
const LEAST_FREE: u64 = 2 * 1024 * 1024 * 1024;
/// Without a charger, nothing new starts at or below this, in percent.
const LOW: u8 = 20;

/// Why nothing new should start. `folders` are where agents would write.
pub(super) fn trouble(folders: &[String]) -> Option<String> {
    let free = folders.iter().filter_map(|folder| free_space(Path::new(folder))).min();
    said(free, battery())
}

/// `battery` is its charge while it isn't charging.
fn said(free: Option<u64>, battery: Option<u8>) -> Option<String> {
    if free.is_some_and(|free| free < LEAST_FREE) {
        return Some("The disk is nearly full.".into());
    }
    battery.filter(|left| *left <= LOW).map(|left| format!("The battery is at {left} % and not charging."))
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast, reason = "the fields have other sizes on a Mac")]
fn free_space(folder: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(folder.to_str()?).ok()?;
    let mut space = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: a path that ends in zero, and room for the answer, which is read only when it was given.
    let space = unsafe {
        if libc::statvfs(path.as_ptr(), space.as_mut_ptr()) != 0 {
            return None;
        }
        space.assume_init()
    };
    Some((space.f_bavail as u64).saturating_mul(space.f_frsize as u64))
}

#[cfg(windows)]
fn free_space(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: a path that ends in zero, a place for one number, and two answers that aren't asked for.
    let done = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &raw mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (done != 0).then_some(free)
}

#[cfg(target_os = "linux")]
fn battery() -> Option<u8> {
    let read =
        |folder: &Path, name: &str| std::fs::read_to_string(folder.join(name)).ok().map(|text| text.trim().to_string());
    let mut left = None;
    for entry in std::fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let folder = entry.path();
        // A mouse has a battery too; its scope says "Device".
        if read(&folder, "type").as_deref() != Some("Battery") || read(&folder, "scope").as_deref() == Some("Device") {
            continue;
        }
        if read(&folder, "status").as_deref() != Some("Discharging") {
            return None;
        }
        left = left.max(read(&folder, "capacity").and_then(|text| text.parse().ok()));
    }
    left
}

#[cfg(target_os = "macos")]
fn battery() -> Option<u8> {
    let answer = std::process::Command::new("/usr/bin/pmset").args(["-g", "batt"]).output().ok()?;
    discharging(&String::from_utf8_lossy(&answer.stdout))
}

/// From what `pmset -g batt` prints: ` -InternalBattery-0 (id=1) 18%; discharging; 1:02 remaining`.
#[cfg(any(target_os = "macos", test))]
fn discharging(said: &str) -> Option<u8> {
    let line = said.lines().find(|line| line.contains("InternalBattery") && line.contains("; discharging"))?;
    let before = line.split('%').next()?;
    before.rsplit(|letter: char| !letter.is_ascii_digit()).next()?.parse().ok()
}

#[cfg(windows)]
fn battery() -> Option<u8> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: room for the answer, which is read only when it was given.
    let known = unsafe { GetSystemPowerStatus(&raw mut status) } != 0;
    // 0 is "not on mains", and 255 a charge nobody knows.
    (known && status.ACLineStatus == 0 && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn battery() -> Option<u8> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_or_a_low_battery_holds_new_work_back() {
        assert_eq!(said(Some(LEAST_FREE), Some(LOW + 1)), None);
        assert_eq!(said(None, None), None, "what can't be found out is fine");
        assert!(said(Some(LEAST_FREE - 1), None).unwrap().contains("disk"));
        assert_eq!(said(Some(LEAST_FREE), Some(18)).unwrap(), "The battery is at 18 % and not charging.");
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        assert_eq!(free_space(Path::new("/no/such/folder")), None);
    }

    #[test]
    fn a_macs_battery_is_read_only_while_it_drains() {
        let line = |state: &str| {
            format!("Now drawing from 'Battery Power'\n -InternalBattery-0 (id=4653155)\t18%; {state}; 1:02 remaining")
        };
        assert_eq!(discharging(&line("discharging")), Some(18));
        assert_eq!(discharging(&line("charging")), None);
        assert_eq!(discharging("Now drawing from 'AC Power'"), None);
    }
}
