// SPDX-License-Identifier: MPL-2.0
//! Built-in Hive workspace tools for OpenRouter tool calling.
//!
//! File operations are strictly scoped inside `workspace_root` to prevent
//! path traversal outside the opened repository. `spawn_drones` is exposed
//! ONLY to the Single/Orchestrator model (`tool_defs(true)`).

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// OpenAI/OpenRouter-compatible tool call emitted by an assistant model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON string arguments from the model.
    pub arguments: String,
}

/// A single drone task requested by the Single orchestrator via `spawn_drones`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroneTaskSpec {
    #[serde(default)]
    pub role: String,
    pub task: String,
}

/// Outcome of executing a single [`ToolCall`] locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    Output(String),
    SpawnDrones(Vec<DroneTaskSpec>),
    OpenFile { path: String, line: Option<u32> },
    RequestDiagnostics { path: Option<String> },
    FetchUrl { url: String },
    GenerateImage(crate::image_gen::ImageGenRequest),
    NeedsConfirmation { call: ToolCall, reason: String },
    Error(String),
}

/// Returns OpenAI/OpenRouter JSON Schema tool definitions.
///
/// When `include_orchestrator_tools` is `false` (worker drones in Swarm mode),
/// `spawn_drones` is omitted so workers cannot recursively spawn more drones.
pub fn tool_defs(include_orchestrator_tools: bool) -> Vec<Value> {
    let mut defs = vec![
        // 1. Core (6 tools — available to every model)
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a UTF-8 text file inside the workspace, optionally sliced by 1-based line numbers.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative file path" },
                        "start_line": { "type": "integer", "description": "Optional 1-based inclusive start line" },
                        "end_line": { "type": "integer", "description": "Optional 1-based inclusive end line" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a UTF-8 text file inside the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative file path" },
                        "content": { "type": "string", "description": "Full file contents" }
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "replace_in_file",
                "description": "Replace an exact string occurrence inside a workspace file (safer than unified diffs).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative file path" },
                        "old_str": { "type": "string", "description": "Exact text to match and replace" },
                        "new_str": { "type": "string", "description": "Replacement text" }
                    },
                    "required": ["path", "old_str", "new_str"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List entries inside a workspace directory up to an optional depth.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative directory path (default '.')" },
                        "depth": { "type": "integer", "description": "Optional max recursion depth (default 1)" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_code",
                "description": "Search repository text using ripgrep (rg).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search pattern" },
                        "glob": { "type": "string", "description": "Optional glob filter (e.g. '*.rs')" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "delete_file",
                "description": "Delete a file inside the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative file path" }
                    },
                    "required": ["path"]
                }
            }
        }),
        // 2. Terminal & diagnostics (2 tools)
        json!({
            "type": "function",
            "function": {
                "name": "run_command",
                "description": "Run a shell command (e.g. cargo build, cargo test, git) inside the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "cmd": { "type": "string", "description": "Shell command to execute" },
                        "cwd": { "type": "string", "description": "Optional workspace-relative working directory" },
                        "timeout": { "type": "integer", "description": "Optional timeout in seconds" }
                    },
                    "required": ["cmd"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_diagnostics",
                "description": "Fetch current compiler/LSP diagnostics directly from the editor without re-running cargo.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Optional workspace-relative file path filter" }
                    }
                }
            }
        }),
        // 3. Hive-specific memory & git diff
        json!({
            "type": "function",
            "function": {
                "name": "memory_read",
                "description": "Read a Markdown note from .hive/memory/<note_name>.md.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "note_name": { "type": "string", "description": "Note filename or stem inside .hive/memory" }
                    },
                    "required": ["note_name"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_write",
                "description": "Write or update a Markdown note in .hive/memory/<note_name>.md. Use proactively to persist important durable facts, user preferences, project conventions, decisions, and fixes for future sessions. Never store secrets or credentials.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "note_name": { "type": "string", "description": "Note filename or stem inside .hive/memory" },
                        "content": { "type": "string", "description": "Markdown content to write" }
                    },
                    "required": ["note_name", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_git_diff",
                "description": "Return the current git diff (unstaged or staged).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "staged": { "type": "boolean", "description": "If true, inspect staged changes (--cached)" }
                    }
                }
            }
        }),
        // 4. Optional autonomous IDE/web helpers
        json!({
            "type": "function",
            "function": {
                "name": "open_file_in_editor",
                "description": "Open a workspace file directly in the Hive editor UI, optionally jumping to a line.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Workspace-relative file path" },
                        "line": { "type": "integer", "description": "Optional 1-based line number" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "fetch_url",
                "description": "Fetch plain text or HTML from an HTTP(S) URL (e.g. crate documentation).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "HTTP or HTTPS URL to fetch" }
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "generate_image",
                "description": "Generate an image via OpenRouter using the configured Image Model ID and save it inside the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string", "description": "Detailed image description" },
                        "output_path": { "type": "string", "description": "Workspace-relative output file path (e.g. assets/hero.png)" },
                        "aspect_ratio": { "type": "string", "description": "Optional aspect ratio (e.g. 1:1, 16:9, 9:16, 4:3)" },
                        "size": { "type": "string", "description": "Optional size (e.g. 512x512, 1024x1024)" }
                    },
                    "required": ["prompt", "output_path"]
                }
            }
        }),
    ];

    if include_orchestrator_tools {
        defs.push(json!({
            "type": "function",
            "function": {
                "name": "spawn_drones",
                "description": "Spawn one or more worker drones on the configured Swarm model (Single orchestrator only).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tasks": {
                            "type": "array",
                            "description": "List of focused subtasks for parallel worker drones",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "role": { "type": "string", "description": "Short drone role name" },
                                    "task": { "type": "string", "description": "Concrete task instructions" }
                                },
                                "required": ["task"]
                            }
                        }
                    },
                    "required": ["tasks"]
                }
            }
        }));
    }

    defs
}

/// Backwards-compatible default returning the full orchestrator toolset.
pub fn default_tool_defs() -> Vec<Value> {
    tool_defs(true)
}

/// Resolves a workspace-relative path safely, rejecting `..` escapes and absolute roots.
pub fn resolve_workspace_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(rel);
    if candidate.is_absolute() {
        return Err("Absolute paths are not allowed; pass a workspace-relative path".to_string());
    }
    for comp in candidate.components() {
        if matches!(comp, Component::ParentDir | Component::Prefix(_) | Component::RootDir) {
            return Err(format!("Path escapes workspace root: '{rel}'"));
        }
    }
    Ok(root.join(candidate))
}

fn memory_note_path(root: &Path, note_name: &str) -> Result<PathBuf, String> {
    let trimmed = note_name.trim().trim_end_matches(".md");
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        return Err(format!("Invalid memory note name: '{note_name}'"));
    }
    Ok(root.join(".hive").join("memory").join(format!("{trimmed}.md")))
}

fn collect_dir(dir: &Path, rel_prefix: &str, depth_left: usize, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = entries.filter_map(Result::ok).collect();
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == "target" || name == "node_modules" {
            continue;
        }
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        let label = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        if is_dir {
            out.push(format!("{label}/"));
            if depth_left > 1 {
                collect_dir(&entry.path(), &label, depth_left - 1, out);
            }
        } else {
            out.push(label);
        }
    }
}

/// Returns `true` for destructive or high-risk shell commands when Turbo Mode is off.
pub fn is_risky_command(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "rm ",
        "rm -",
        "del ",
        "erase ",
        "rd /s",
        "rmdir /s",
        "remove-item",
        "git reset --hard",
        "git clean",
        "git push --force",
        "git push -f",
        "format-",
        "drop table",
        "drop database",
        "shutdown",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

/// Checks whether `call` needs explicit user confirmation given `turbo_mode`.
pub fn confirmation_reason(call: &ToolCall, turbo_mode: bool) -> Option<String> {
    if turbo_mode {
        return None;
    }
    match call.name.as_str() {
        "delete_file" => Some("Deleting a file requires confirmation (enable Turbo Mode to skip)".to_string()),
        "run_command" => {
            let args: Value = serde_json::from_str(&call.arguments).ok()?;
            let cmd = args.get("cmd").or_else(|| args.get("command"))?.as_str()?;
            is_risky_command(cmd)
                .then(|| format!("Risky command requires confirmation: '{cmd}' (enable Turbo Mode to skip)"))
        }
        _ => None,
    }
}

/// Executes a single [`ToolCall`] inside `workspace_root`, checking `turbo_mode`
/// for destructive actions (`delete_file` and risky `run_command`).
pub fn execute_tool_with_policy(
    workspace_root: &Path,
    call: &ToolCall,
    turbo_mode: bool,
) -> ToolOutcome {
    if let Some(reason) = confirmation_reason(call, turbo_mode) {
        return ToolOutcome::NeedsConfirmation {
            call: call.clone(),
            reason,
        };
    }
    execute_tool(workspace_root, call)
}

fn configure_hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Executes a single [`ToolCall`] inside `workspace_root`.
pub fn execute_tool(workspace_root: &Path, call: &ToolCall) -> ToolOutcome {
    let args: Value = match serde_json::from_str(&call.arguments) {
        Ok(v) => v,
        Err(err) => return ToolOutcome::Error(format!("Invalid tool arguments JSON: {err}")),
    };

    match call.name.as_str() {
        "read_file" => {
            let Some(rel) = args.get("path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'path' argument".to_string());
            };
            let path = match resolve_workspace_path(workspace_root, rel) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(err) => return ToolOutcome::Error(format!("Failed to read '{rel}': {err}")),
            };
            let start = args.get("start_line").and_then(Value::as_u64).map(|n| n.max(1) as usize);
            let end = args.get("end_line").and_then(Value::as_u64).map(|n| n as usize);
            if start.is_none() && end.is_none() {
                return ToolOutcome::Output(text);
            }
            let s = start.unwrap_or(1) - 1;
            let lines: Vec<&str> = text.lines().collect();
            let e = end.unwrap_or(lines.len()).min(lines.len());
            if s >= lines.len() || s >= e {
                return ToolOutcome::Output(String::new());
            }
            ToolOutcome::Output(lines[s..e].join("\n"))
        }
        "write_file" => {
            let Some(rel) = args.get("path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'path' argument".to_string());
            };
            let Some(content) = args.get("content").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'content' argument".to_string());
            };
            let path = match resolve_workspace_path(workspace_root, rel) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            if let Some(parent) = path.parent()
                && let Err(err) = fs::create_dir_all(parent)
            {
                return ToolOutcome::Error(format!("Failed to create directories for '{rel}': {err}"));
            }
            match fs::write(&path, content) {
                Ok(()) => ToolOutcome::Output(format!("Wrote {} bytes to {rel}", content.len())),
                Err(err) => ToolOutcome::Error(format!("Failed to write '{rel}': {err}")),
            }
        }
        "replace_in_file" => {
            let Some(rel) = args.get("path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'path' argument".to_string());
            };
            let Some(old_str) = args.get("old_str").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'old_str' argument".to_string());
            };
            let Some(new_str) = args.get("new_str").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'new_str' argument".to_string());
            };
            let path = match resolve_workspace_path(workspace_root, rel) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            let content = match fs::read_to_string(&path) {
                Ok(c) => c,
                Err(err) => return ToolOutcome::Error(format!("Failed to read '{rel}': {err}")),
            };
            if !content.contains(old_str) {
                return ToolOutcome::Error(format!("old_str not found in '{rel}'"));
            }
            let updated = content.replace(old_str, new_str);
            match fs::write(&path, updated) {
                Ok(()) => ToolOutcome::Output(format!("Replaced occurrences in {rel}")),
                Err(err) => ToolOutcome::Error(format!("Failed to write '{rel}': {err}")),
            }
        }
        "list_dir" => {
            let rel = args.get("path").and_then(Value::as_str).unwrap_or(".");
            let depth = args.get("depth").and_then(Value::as_u64).unwrap_or(1).clamp(1, 5) as usize;
            let path = match resolve_workspace_path(workspace_root, rel) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            let mut out = Vec::new();
            collect_dir(&path, "", depth, &mut out);
            ToolOutcome::Output(out.join("\n"))
        }
        "search_code" => {
            let Some(query) = args.get("query").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'query' argument".to_string());
            };
            let mut cmd = Command::new("rg");
            cmd.args(["-n", "--max-count", "50"]);
            if let Some(glob) = args.get("glob").and_then(Value::as_str) {
                cmd.args(["--glob", glob]);
            }
            cmd.arg(query).current_dir(workspace_root);
            configure_hidden(&mut cmd);
            match cmd.output() {
                Ok(out) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if stdout.trim().is_empty() && !stderr.trim().is_empty() {
                        ToolOutcome::Error(stderr.to_string())
                    } else {
                        ToolOutcome::Output(stdout.to_string())
                    }
                }
                Err(err) => ToolOutcome::Error(format!("ripgrep (rg) failed: {err}")),
            }
        }
        "delete_file" => {
            let Some(rel) = args.get("path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'path' argument".to_string());
            };
            let path = match resolve_workspace_path(workspace_root, rel) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            match fs::remove_file(&path) {
                Ok(()) => ToolOutcome::Output(format!("Deleted {rel}")),
                Err(err) => ToolOutcome::Error(format!("Failed to delete '{rel}': {err}")),
            }
        }
        "run_command" => {
            let Some(cmd_str) = args
                .get("cmd")
                .or_else(|| args.get("command"))
                .and_then(Value::as_str)
            else {
                return ToolOutcome::Error("Missing 'cmd' argument".to_string());
            };
            let cwd = match args.get("cwd").and_then(Value::as_str) {
                Some(rel) => match resolve_workspace_path(workspace_root, rel) {
                    Ok(p) => p,
                    Err(e) => return ToolOutcome::Error(e),
                },
                None => workspace_root.to_path_buf(),
            };
            let output = if cfg!(target_os = "windows") {
                let mut cmd = Command::new("powershell");
                cmd.args(["-NoProfile", "-Command", cmd_str])
                    .current_dir(cwd);
                configure_hidden(&mut cmd);
                cmd.output()
            } else {
                Command::new("sh")
                    .args(["-c", cmd_str])
                    .current_dir(cwd)
                    .output()
            };
            match output {
                Ok(out) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let code = out.status.code().unwrap_or(-1);
                    ToolOutcome::Output(format!("exit={code}\nstdout:\n{stdout}\nstderr:\n{stderr}"))
                }
                Err(err) => ToolOutcome::Error(format!("Failed to run command: {err}")),
            }
        }
        "get_diagnostics" => {
            let path = args.get("path").and_then(Value::as_str).map(str::to_string);
            ToolOutcome::RequestDiagnostics { path }
        }
        "memory_read" => {
            let Some(note) = args.get("note_name").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'note_name' argument".to_string());
            };
            let path = match memory_note_path(workspace_root, note) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            match fs::read_to_string(&path) {
                Ok(text) => ToolOutcome::Output(text),
                Err(err) => ToolOutcome::Error(format!("Failed to read memory note '{note}': {err}")),
            }
        }
        "memory_write" => {
            let Some(note) = args.get("note_name").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'note_name' argument".to_string());
            };
            let Some(content) = args.get("content").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'content' argument".to_string());
            };
            let path = match memory_note_path(workspace_root, note) {
                Ok(p) => p,
                Err(e) => return ToolOutcome::Error(e),
            };
            if let Some(parent) = path.parent()
                && let Err(err) = fs::create_dir_all(parent)
            {
                return ToolOutcome::Error(format!("Failed to create .hive/memory dir: {err}"));
            }
            match fs::write(&path, content) {
                Ok(()) => ToolOutcome::Output(format!("Saved memory note '{note}.md' ({} bytes)", content.len())),
                Err(err) => ToolOutcome::Error(format!("Failed to write memory note '{note}': {err}")),
            }
        }
        "spawn_drones" => {
            let Some(tasks_val) = args.get("tasks") else {
                return ToolOutcome::Error("Missing 'tasks' array argument".to_string());
            };
            match serde_json::from_value::<Vec<DroneTaskSpec>>(tasks_val.clone()) {
                Ok(tasks) if !tasks.is_empty() => ToolOutcome::SpawnDrones(tasks),
                Ok(_) => ToolOutcome::Error("'tasks' array must not be empty".to_string()),
                Err(err) => ToolOutcome::Error(format!("Invalid 'tasks' format: {err}")),
            }
        }
        "get_git_diff" => {
            let staged = args.get("staged").and_then(Value::as_bool).unwrap_or(false);
            let mut cmd = Command::new("git");
            cmd.arg("diff");
            if staged {
                cmd.arg("--cached");
            }
            cmd.current_dir(workspace_root);
            configure_hidden(&mut cmd);
            match cmd.output() {
                Ok(out) => ToolOutcome::Output(String::from_utf8_lossy(&out.stdout).to_string()),
                Err(err) => ToolOutcome::Error(format!("git diff failed: {err}")),
            }
        }
        "open_file_in_editor" => {
            let Some(rel) = args.get("path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'path' argument".to_string());
            };
            let line = args.get("line").and_then(Value::as_u64).map(|n| n as u32);
            ToolOutcome::OpenFile {
                path: rel.to_string(),
                line,
            }
        }
        "fetch_url" => {
            let Some(url) = args.get("url").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'url' argument".to_string());
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                return ToolOutcome::Error("Only http:// and https:// URLs are allowed".to_string());
            }
            ToolOutcome::FetchUrl {
                url: url.to_string(),
            }
        }
        "generate_image" => {
            let Some(prompt) = args.get("prompt").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'prompt' argument".to_string());
            };
            let Some(output_path) = args.get("output_path").and_then(Value::as_str) else {
                return ToolOutcome::Error("Missing 'output_path' argument".to_string());
            };
            if let Err(err) = resolve_workspace_path(workspace_root, output_path) {
                return ToolOutcome::Error(err);
            }
            ToolOutcome::GenerateImage(crate::image_gen::ImageGenRequest {
                prompt: prompt.to_string(),
                output_path: output_path.to_string(),
                aspect_ratio: args.get("aspect_ratio").and_then(Value::as_str).map(str::to_string),
                size: args.get("size").and_then(Value::as_str).map(str::to_string),
            })
        }
        other => ToolOutcome::Error(format!("Unknown tool: '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_defs_gate_spawn_drones_to_orchestrator() {
        let orch = tool_defs(true);
        let worker = tool_defs(false);
        assert_eq!(orch.len(), 15);
        assert_eq!(worker.len(), 14);
        assert!(orch.iter().any(|t| t["function"]["name"] == "spawn_drones"));
        assert!(!worker.iter().any(|t| t["function"]["name"] == "spawn_drones"));
    }

    #[test]
    fn rejects_path_traversal_and_bad_memory_names() {
        let root = Path::new("/tmp/workspace");
        assert!(resolve_workspace_path(root, "../secret.txt").is_err());
        assert!(resolve_workspace_path(root, "src/main.rs").is_ok());
        assert!(memory_note_path(root, "../escape").is_err());
        assert!(memory_note_path(root, "architecture").is_ok());
    }

    #[test]
    fn spawn_drones_tool_parses_tasks() {
        let call = ToolCall {
            id: "c1".to_string(),
            name: "spawn_drones".to_string(),
            arguments: r#"{"tasks":[{"role":"Tester","task":"Run cargo test"}]}"#.to_string(),
        };
        assert_eq!(
            execute_tool(Path::new("."), &call),
            ToolOutcome::SpawnDrones(vec![DroneTaskSpec {
                role: "Tester".to_string(),
                task: "Run cargo test".to_string(),
            }])
        );
    }

    #[test]
    fn turbo_mode_bypasses_confirmation_for_destructive_calls() {
        let del_call = ToolCall {
            id: "d1".to_string(),
            name: "delete_file".to_string(),
            arguments: r#"{"path":"foo.txt"}"#.to_string(),
        };
        let risky_cmd = ToolCall {
            id: "r1".to_string(),
            name: "run_command".to_string(),
            arguments: r#"{"cmd":"rm -rf build"}"#.to_string(),
        };
        assert!(confirmation_reason(&del_call, false).is_some());
        assert!(confirmation_reason(&risky_cmd, false).is_some());
        assert!(confirmation_reason(&del_call, true).is_none());
        assert!(confirmation_reason(&risky_cmd, true).is_none());
    }
}

/// Fetches plain text/HTML from an HTTP(S) URL asynchronously (capped at 16,000 chars).
pub async fn fetch_url_async(url: &str) -> Result<String, String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Only http:// and https:// URLs are allowed".to_string());
    }
    let client = reqwest::Client::new();
    let text = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("fetch_url failed: {e}"))?
        .text()
        .await
        .map_err(|e| format!("fetch_url body error: {e}"))?;
    Ok(text.chars().take(16_000).collect())
}
