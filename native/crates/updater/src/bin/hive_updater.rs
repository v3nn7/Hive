// SPDX-License-Identifier: MPL-2.0
//! The update watchdog: started by the app just before it quits (`update/install.rs::spawn_patch_helper`), it
//! waits for the app's process to exit, verifies and applies the downloaded patch to the install folder, starts the
//! app again with its arguments, and on any failure puts the install back and records the failure so the app falls
//! back to the full installer next time.
//!
//!   hive-updater --pid <pid> --install-dir <dir> --patch <file> [--sha256 <hex>] [--exe <app exe>]
//!                [--log <file>] [--failed <marker>] [--cwd <dir>] [--relaunch <args>...]

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context as _, bail};
use updater::format::Patch;

const WAIT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const USAGE: &str = "usage: hive-updater --pid <pid> --install-dir <dir> --patch <file> [--sha256 <hex>] [--exe <exe>] [--log <file>] [--failed <marker>] [--cwd <dir>] [--relaunch <args>...]";

struct Args {
    pid: u32,
    install_dir: PathBuf,
    patch: PathBuf,
    sha256: Option<String>,
    exe: Option<PathBuf>,
    log: Option<PathBuf>,
    failed: Option<PathBuf>,
    cwd: Option<PathBuf>,
    relaunch: Vec<OsString>,
}

fn parse_args() -> anyhow::Result<Args> {
    let mut options = Args {
        pid: 0,
        install_dir: PathBuf::new(),
        patch: PathBuf::new(),
        sha256: None,
        exe: None,
        log: None,
        failed: None,
        cwd: None,
        relaunch: Vec::new(),
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        let mut value = |name: &str| args.next().with_context(|| format!("{name} needs a value"));
        match text.as_str() {
            "--pid" => options.pid = value("--pid")?.to_string_lossy().parse().context("--pid is not a process id")?,
            "--install-dir" => options.install_dir = PathBuf::from(value("--install-dir")?),
            "--patch" => options.patch = PathBuf::from(value("--patch")?),
            "--sha256" => options.sha256 = Some(value("--sha256")?.to_string_lossy().into_owned()),
            "--exe" => options.exe = Some(PathBuf::from(value("--exe")?)),
            "--log" => options.log = Some(PathBuf::from(value("--log")?)),
            "--failed" => options.failed = Some(PathBuf::from(value("--failed")?)),
            "--cwd" => options.cwd = Some(PathBuf::from(value("--cwd")?)),
            "--relaunch" => {
                options.relaunch = args.collect();
                break;
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    if options.pid == 0 || options.install_dir.as_os_str().is_empty() || options.patch.as_os_str().is_empty() {
        bail!("{USAGE}");
    }
    Ok(options)
}

struct Log {
    file: Option<Mutex<std::fs::File>>,
}

impl Log {
    fn open(path: Option<&Path>) -> Log {
        let file = path.and_then(|path| {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            OpenOptions::new().create(true).append(true).open(path).ok()
        });
        Log { file: file.map(Mutex::new) }
    }

    fn line(&self, message: &str) {
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let line = format!("{stamp} [updater] {message}\n");
        match &self.file {
            Some(file) => {
                if let Ok(mut file) = file.lock() {
                    let _ = file.write_all(line.as_bytes());
                }
            }
            None => eprint!("{line}"),
        }
    }
}

fn main() {
    let args = match parse_args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("hive-updater: {error:#}");
            std::process::exit(2);
        }
    };
    let log = Log::open(args.log.as_deref());
    if let Some(failed) = &args.failed {
        let _ = std::fs::remove_file(failed);
    }
    let executable = args.exe.clone().unwrap_or_else(|| args.install_dir.join("hive.exe"));
    if !updater::wait::wait_for_exit(args.pid, &executable, WAIT_TIMEOUT) {
        log.line(&format!("the app (pid {}) did not exit within 5 minutes; the update was not installed", args.pid));
        std::process::exit(1);
    }
    match updater::apply(&args.patch, &args.install_dir, args.sha256.as_deref()) {
        Ok(report) => {
            log.line(&format!(
                "installed {} into {} ({} changed, {} added, {} deleted)",
                args.patch.display(),
                args.install_dir.display(),
                report.changed,
                report.added,
                report.deleted
            ));
            if let Some(failed) = &args.failed {
                let _ = std::fs::remove_file(failed);
            }
            relaunch(&args, &executable, &log);
            std::process::exit(0);
        }
        Err(error) => {
            log.line(&format!("update not installed: {error:#}"));
            if let Some(marker) = &args.failed {
                write_failure(marker, &args.patch, &format!("{error:#}"), &log);
            }
            relaunch(&args, &executable, &log);
            std::process::exit(1);
        }
    }
}

fn write_failure(marker: &Path, patch: &Path, error: &str, log: &Log) {
    let target = Patch::open(patch).ok().map(|patch| patch.manifest.to);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as u64).unwrap_or(0);
    let body = serde_json::json!({
        "to": target.as_ref().map(|build| build.commit.as_str()),
        "version": target.as_ref().map(|build| build.version.as_str()),
        "error": error,
        "at": now,
    });
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(write_error) = std::fs::write(marker, body.to_string()) {
        log.line(&format!("could not write {}: {write_error}", marker.display()));
    }
}

fn relaunch(args: &Args, executable: &Path, log: &Log) {
    let mut command = Command::new(executable);
    command.args(&args.relaunch).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.current_dir(args.cwd.as_deref().unwrap_or(&args.install_dir));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    match command.spawn() {
        Ok(_) => log.line(&format!("relaunched {}", executable.display())),
        Err(error) => log.line(&format!("could not relaunch {}: {error}", executable.display())),
    }
}
