// SPDX-License-Identifier: MPL-2.0
//! Waits for the running app to exit before its files are replaced. On Windows a running executable cannot be
//! opened for writing, so opening it with no sharing allowed succeeds exactly once the app quit — a safe check, with
//! no process handle to close. On Linux the process's `/proc` entry is polled; macOS runs the updater only after
//! ShipIt's own wait.

use std::path::Path;
use std::time::{Duration, Instant};

/// Polls until the app with `pid` is gone (and `executable` can be opened exclusively). Answers false when `timeout`
/// passed and the app still runs.
pub fn wait_for_exit(pid: u32, executable: &Path, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        if is_free(pid, executable) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn is_free(_pid: u32, executable: &Path) -> bool {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    // ERROR_ACCESS_DENIED (5): the executable image is in use; ERROR_SHARING_VIOLATION (32) and
    // ERROR_LOCK_VIOLATION (33): another handle (the updater's own probe, the indexer) holds it.
    match OpenOptions::new().read(true).write(true).share_mode(0).open(executable) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33)) => false,
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
fn is_free(pid: u32, _executable: &Path) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat.rsplit_once(')').and_then(|(_, rest)| rest.trim_start().chars().next()).is_some_and(|state| state == 'Z'),
        Err(_) => true,
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn is_free(_pid: u32, _executable: &Path) -> bool {
    true
}
