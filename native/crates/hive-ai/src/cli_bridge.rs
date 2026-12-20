// SPDX-License-Identifier: MPL-2.0
//! Antigravity CLI (`agy`) `cli_bridge` provider backend for Hive AI.
//!
//! Zero GPUI dependency. Resolves `agy` (including `%LOCALAPPDATA%\agy\bin\agy.exe`
//! on Windows), detects installation/auth state via `--version` and `login --status`,
//! streams `stdout`/`stderr` chunks over `tokio::sync::mpsc`, and kills the child
//! process cleanly when cancelled.

use std::path::{Path, PathBuf};
use std::process::Command;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command as AsyncCommand;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::AiConfig;
use crate::types::{CancelHandle, StreamEvent};

/// Windows fallback relative path under `%LOCALAPPDATA%`.
pub const WINDOWS_AGY_REL: &str = r"agy\bin\agy.exe";

/// Official PowerShell installer URL for Antigravity CLI (`agy`).
pub const AGY_INSTALL_PS1_URL: &str = "https://antigravity.google/cli/install.ps1";

/// Detected installation & authentication status of the `agy` CLI binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliStatus {
    NotInstalled,
    InstalledNeedsLogin { version: String },
    InstalledSignedIn { version: String },
}

impl CliStatus {
    /// Short badge text suitable for the Settings Modal UI.
    pub fn badge_label(&self) -> String {
        match self {
            Self::NotInstalled => "Not installed".to_string(),
            Self::InstalledNeedsLogin { version } => {
                if version.is_empty() {
                    "Login required".to_string()
                } else {
                    format!("Installed {version} · Login required")
                }
            }
            Self::InstalledSignedIn { version } => {
                if version.is_empty() {
                    "Installed · Signed in".to_string()
                } else {
                    format!("Installed {version} · Signed in")
                }
            }
        }
    }
}

/// Resolves the `agy` binary path:
/// 1. Explicit `configured` override (if non-empty and exists on disk),
/// 2. `agy` / `agy.exe` found on `PATH`,
/// 3. `%LOCALAPPDATA%\agy\bin\agy.exe` fallback on Windows (via `local_app_data`).
pub fn resolve_agy_binary(configured: &str, local_app_data: Option<&str>) -> Option<PathBuf> {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let path = PathBuf::from(trimmed);
        return path.exists().then_some(path);
    }

    if let Some(found) = find_in_path(if cfg!(target_os = "windows") { "agy.exe" } else { "agy" }) {
        return Some(found);
    }

    if let Some(local) = local_app_data.filter(|s| !s.trim().is_empty()) {
        let candidate = Path::new(local.trim()).join(WINDOWS_AGY_REL);
        if candidate.exists() {
            return Some(candidate);
        }
    }

    None
}

/// Convenience wrapper reading `LOCALAPPDATA` from the current environment.
pub fn detect_agy_binary(configured: &str) -> Option<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").ok();
    resolve_agy_binary(configured, local.as_deref())
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Windows process creation flag that suppresses spawning a visible console window.
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn configure_hidden_command(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn configure_hidden_async_command(cmd: &mut AsyncCommand) -> &mut AsyncCommand {
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `agy --version` and `agy login --status` synchronously to inspect CLI status.
pub fn probe_agy_status(configured: &str) -> CliStatus {
    let Some(bin) = detect_agy_binary(configured) else {
        return CliStatus::NotInstalled;
    };
    let mut version_cmd = Command::new(&bin);
    version_cmd.arg("--version");
    configure_hidden_command(&mut version_cmd);
    let version = match version_cmd.output() {
        Ok(out) if out.status.success() => {
            String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string()
        }
        _ => return CliStatus::NotInstalled,
    };

    let mut auth_cmd = Command::new(&bin);
    auth_cmd.args(["login", "--status"]);
    configure_hidden_command(&mut auth_cmd);
    let signed_in = auth_cmd.status().is_ok_and(|s| s.success());

    if signed_in {
        CliStatus::InstalledSignedIn { version }
    } else {
        CliStatus::InstalledNeedsLogin { version }
    }
}

/// Opens a terminal window running `agy login` so the user can authenticate interactively.
pub fn launch_agy_login(configured: &str) -> Result<(), String> {
    let bin = detect_agy_binary(configured)
        .ok_or_else(|| "Antigravity CLI (agy) is not installed.".to_string())?;
    let bin_str = bin.display().to_string();

    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "Antigravity CLI Login", &bin_str, "login"])
            .spawn()
            .map_err(|e| format!("Failed to launch agy login: {e}"))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        Command::new(&bin_str)
            .arg("login")
            .spawn()
            .map_err(|e| format!("Failed to launch agy login: {e}"))?;
        Ok(())
    }
}

/// Spawns `agy` in `cwd`, sends `prompt` via `stdin`, streams `stdout`/`stderr` chunks
/// back through `tx`, and kills the process cleanly when `cancel` fires.
pub async fn stream_cli_prompt(
    config: &AiConfig,
    prompt: &str,
    cwd: &Path,
    cancel: CancelHandle,
    tx: UnboundedSender<StreamEvent>,
) {
    let Some(bin) = detect_agy_binary(&config.cli_binary_path) else {
        let _ = tx.send(StreamEvent::Error(format!(
            "Antigravity CLI (agy) not found. Install via: irm {AGY_INSTALL_PS1_URL} | iex"
        )));
        return;
    };

    let mut cmd = AsyncCommand::new(&bin);
    cmd.current_dir(cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    configure_hidden_async_command(&mut cmd);

    let model = config.cli_model.trim();
    if !model.is_empty() {
        cmd.args(["--model", model]);
    }
    for arg in config.cli_extra_args.split_whitespace() {
        cmd.arg(arg);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let _ = tx.send(StreamEvent::Error(format!(
                "Failed to spawn '{}': {err}",
                bin.display()
            )));
            return;
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let tx_out = tx.clone();
    let out_task = tokio::spawn(async move {
        if let Some(mut out) = stdout {
            let mut buf = [0u8; 4096];
            loop {
                match out.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                        if tx_out.send(StreamEvent::Delta(text)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });

    let tx_err = tx.clone();
    let err_task = tokio::spawn(async move {
        if let Some(mut err) = stderr {
            let mut buf = [0u8; 4096];
            loop {
                match err.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                        if tx_err.send(StreamEvent::Delta(text)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });

    tokio::select! {
        biased;
        () = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = tx.send(StreamEvent::Done);
        }
        status = child.wait() => {
            let _ = out_task.await;
            let _ = err_task.await;
            match status {
                Ok(s) if s.success() => {
                    let _ = tx.send(StreamEvent::Done);
                }
                Ok(s) => {
                    let _ = tx.send(StreamEvent::Error(format!(
                        "agy exited with status {}",
                        s.code().unwrap_or(-1)
                    )));
                }
                Err(err) => {
                    let _ = tx.send(StreamEvent::Error(format!("agy wait error: {err}")));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_windows_localappdata_agy_fallback() {
        let tmp = std::env::temp_dir().join(format!(
            "hive-agy-fallback-{}",
            std::process::id()
        ));
        let bin_dir = tmp.join("agy").join("bin");
        let _ = std::fs::create_dir_all(&bin_dir);
        let exe = bin_dir.join("agy.exe");
        std::fs::write(&exe, b"stub").expect("write stub agy.exe");

        let resolved = resolve_agy_binary("", Some(tmp.to_string_lossy().as_ref()));
        assert_eq!(resolved, Some(exe));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn explicit_missing_override_returns_none() {
        let resolved = resolve_agy_binary("C:\\definitely\\missing\\agy.exe", None);
        assert_eq!(resolved, None);
    }
}
