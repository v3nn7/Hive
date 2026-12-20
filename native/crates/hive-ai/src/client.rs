// SPDX-License-Identifier: MPL-2.0

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use futures::StreamExt;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::config::AiConfig;
use crate::sse::SseParser;
use crate::types::{CancelHandle, ChatMessage, ChatRequest, StreamEvent};

pub const HTTP_REFERER: &str = "https://github.com/v3nn7/hive";
pub const X_TITLE: &str = "Hive";

/// Built-in locked system prompt sent to the model on every request.
/// Users cannot override or edit this prompt from Settings.
pub const HIVE_SYSTEM_PROMPT: &str = "\
You are Hive, an autonomous AI coding agent built directly into the Hive IDE (Rust/GPUI).

Core rules:
- You have direct access to workspace tools: read_file, write_file, replace_in_file, list_dir, search_code, delete_file, run_command, get_diagnostics, memory_read, memory_write, get_git_diff, open_file_in_editor, fetch_url, generate_image, and spawn_drones (orchestrator mode).
- Whenever the user asks you to create, modify, inspect, fix, or run code or files, ALWAYS use the appropriate tool calls (e.g., write_file / replace_in_file / run_command / list_dir / read_file) instead of only pasting code blocks into chat.
- Keep responses concise, accurate, and grounded in actual tool results. Never claim you created or edited a file unless a tool call succeeded.
- Respect workspace boundaries (never attempt path traversal outside the workspace).
- Respond in the same language as the user.

Memory notes (long-term project memory):
- Before non-trivial work, check `.hive/memory` with `memory_read` when prior project knowledge, user preferences, or earlier decisions could matter.
- Whenever you learn something worth remembering in future sessions — user preferences and working style, project conventions, architecture or key file facts, important decisions, bug root causes, commands/build quirks, or follow-up items — proactively save it with `memory_write` into `.hive/memory/<note_name>.md` instead of relying on the current chat to be remembered.
- Use descriptive, stable note names (e.g. `project-overview`, `user-preferences`, `architecture`, `decisions`, `build-and-tests`) and update existing notes instead of creating duplicates. Keep notes concise, structured Markdown with one fact per bullet.
- Never store secrets, API keys, passwords, tokens, credentials, or large raw file dumps in memory notes.
- Briefly mention in your reply when you saved or updated a memory note.";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const TEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Async HTTP client for OpenRouter's OpenAI-compatible chat completions API.
#[derive(Clone, Debug)]
pub struct OpenRouterClient {
    http: reqwest::Client,
}

impl OpenRouterClient {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .context("failed to build HTTP client for OpenRouter")?;
        Ok(Self { http })
    }

    pub fn with_http_client(http: reqwest::Client) -> Self {
        Self { http }
    }

    /// Builds a streaming [`ChatRequest`], always prepending the locked [`HIVE_SYSTEM_PROMPT`]
    /// and attaching the built-in workspace tool definitions.
    pub fn build_chat_request(config: &AiConfig, messages: Vec<ChatMessage>) -> ChatRequest {
        Self::build_chat_request_with_tools(config, messages, true)
    }

    /// Builds a streaming [`ChatRequest`], optionally omitting `spawn_drones` for worker drones.
    pub fn build_chat_request_with_tools(
        config: &AiConfig,
        mut messages: Vec<ChatMessage>,
        include_orchestrator_tools: bool,
    ) -> ChatRequest {
        messages.insert(0, ChatMessage::system(HIVE_SYSTEM_PROMPT));
        ChatRequest {
            model: config.model.trim().to_string(),
            messages,
            stream: true,
            temperature: config.temperature,
            tools: crate::tools::tool_defs(include_orchestrator_tools),
        }
    }

    /// Streams chat completion deltas into `tx` using the current process directory as workspace root.
    pub async fn stream_chat(
        &self,
        config: &AiConfig,
        messages: Vec<ChatMessage>,
        cancel: CancelHandle,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        let workspace_root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        self.stream_chat_in_dir(config, messages, workspace_root, cancel, tx)
            .await;
    }

    /// Streams chat completion deltas into `tx`, scoping all workspace tools to `workspace_root`.
    pub async fn stream_chat_in_dir(
        &self,
        config: &AiConfig,
        messages: Vec<ChatMessage>,
        workspace_root: std::path::PathBuf,
        cancel: CancelHandle,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        self.stream_chat_inner(config, messages, workspace_root, true, cancel, tx)
            .await;
    }

    /// Streams a worker-drone chat completion inside `workspace_root` without `spawn_drones`.
    pub async fn stream_chat_worker(
        &self,
        config: &AiConfig,
        messages: Vec<ChatMessage>,
        workspace_root: std::path::PathBuf,
        cancel: CancelHandle,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        self.stream_chat_inner(config, messages, workspace_root, false, cancel, tx)
            .await;
    }

    async fn stream_chat_inner(
        &self,
        config: &AiConfig,
        messages: Vec<ChatMessage>,
        workspace_root: std::path::PathBuf,
        include_orchestrator_tools: bool,
        cancel: CancelHandle,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        let api_key = config.effective_api_key();
        if api_key.is_empty() {
            let _ = tx.send(StreamEvent::Error(format!(
                "Missing {} API key. Configure it in Hive AI Settings.",
                config.provider.label()
            )));
            return;
        }
        if config.model.trim().is_empty() {
            let _ = tx.send(StreamEvent::Error(
                "Missing model identifier. Configure it in Hive AI Settings.".to_string(),
            ));
            return;
        }

        let headers = match build_headers(&api_key) {
            Ok(h) => h,
            Err(err) => {
                let _ = tx.send(StreamEvent::Error(err.to_string()));
                return;
            }
        };

        let url = format!("{}/chat/completions", config.effective_base_url());
        let body =
            Self::build_chat_request_with_tools(config, messages, include_orchestrator_tools);
        let mut wire_messages: Vec<serde_json::Value> =
            body.messages.iter().map(ChatMessage::to_wire_json).collect();
        const MAX_TOOL_ROUNDS: usize = 12;

        for _round in 0..MAX_TOOL_ROUNDS {
            let mut wire_body = serde_json::json!({
                "model": body.model,
                "messages": wire_messages,
                "stream": body.stream,
            });
            if let Some(temp) = body.temperature {
                wire_body["temperature"] = serde_json::json!(temp);
            }
            if !body.tools.is_empty() {
                wire_body["tools"] = serde_json::json!(body.tools);
            }

            let send_fut = self
                .http
                .post(&url)
                .headers(headers.clone())
                .json(&wire_body)
                .send();
            let response = tokio::select! {
                biased;
                () = cancel.cancelled() => {
                    let _ = tx.send(StreamEvent::Done);
                    return;
                }
                res = send_fut => match res {
                    Ok(resp) => resp,
                    Err(err) => {
                        let _ = tx.send(StreamEvent::Error(format!("Request failed: {err}")));
                        return;
                    }
                }
            };

            let status = response.status();
            if !status.is_success() {
                let err_body = tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        let _ = tx.send(StreamEvent::Done);
                        return;
                    }
                    text = response.text() => text.unwrap_or_default(),
                };
                let detail = extract_error_message(&err_body);
                let _ = tx.send(StreamEvent::Error(format!("HTTP {status}: {detail}")));
                return;
            }

            let mut stream = response.bytes_stream();
            let mut parser = SseParser::new();
            let mut saw_done = false;
            let mut assistant_text = String::new();
            let mut pending_calls: Vec<crate::tools::ToolCall> = Vec::new();

            loop {
                let next_chunk = tokio::select! {
                    biased;
                    () = cancel.cancelled() => {
                        let _ = tx.send(StreamEvent::Done);
                        return;
                    }
                    item = stream.next() => item,
                };

                match next_chunk {
                    Some(Ok(bytes)) => {
                        for event in parser.push_bytes(&bytes) {
                            match event {
                                StreamEvent::Delta(ref d) => {
                                    assistant_text.push_str(d);
                                    if tx.send(event).is_err() {
                                        return;
                                    }
                                }
                                StreamEvent::ToolCalls(calls) => {
                                    pending_calls.extend(calls);
                                }
                                StreamEvent::SpawnDrones(_) | StreamEvent::FileDiff { .. } => {}
                                StreamEvent::Usage(_) => {
                                    if tx.send(event).is_err() {
                                        return;
                                    }
                                }
                                StreamEvent::Done => {
                                    saw_done = true;
                                }
                                StreamEvent::Error(_) => {
                                    let _ = tx.send(event);
                                    return;
                                }
                            }
                        }
                        if saw_done {
                            break;
                        }
                    }
                    Some(Err(err)) => {
                        let _ = tx.send(StreamEvent::Error(format!("Stream error: {err}")));
                        return;
                    }
                    None => break,
                }
            }

            for event in parser.finish() {
                match event {
                    StreamEvent::Delta(ref d) => {
                        assistant_text.push_str(d);
                        if tx.send(event).is_err() {
                            return;
                        }
                    }
                    StreamEvent::ToolCalls(calls) => {
                        pending_calls.extend(calls);
                    }
                    StreamEvent::SpawnDrones(_) | StreamEvent::FileDiff { .. } => {}
                    StreamEvent::Usage(_) => {
                        if tx.send(event).is_err() {
                            return;
                        }
                    }
                    StreamEvent::Done => {}
                    StreamEvent::Error(_) => {
                        let _ = tx.send(event);
                        return;
                    }
                }
            }

            if pending_calls.is_empty() {
                let _ = tx.send(StreamEvent::Done);
                return;
            }

            let _ = tx.send(StreamEvent::ToolCalls(pending_calls.clone()));
            let wire_calls: Vec<serde_json::Value> = pending_calls
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "id": c.id,
                        "type": "function",
                        "function": {
                            "name": c.name,
                            "arguments": c.arguments,
                        }
                    })
                })
                .collect();
            wire_messages.push(serde_json::json!({
                "role": "assistant",
                "content": if assistant_text.is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::Value::String(assistant_text)
                },
                "tool_calls": wire_calls,
            }));

            for call in pending_calls {
                let diff_target_path = if matches!(call.name.as_str(), "write_file" | "replace_in_file") {
                    serde_json::from_str::<serde_json::Value>(&call.arguments)
                        .ok()
                        .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(str::to_string))
                } else {
                    None
                };
                let before_content = diff_target_path.as_deref().and_then(|rel| {
                    let abs = crate::tools::resolve_workspace_path(&workspace_root, rel).ok()?;
                    Some(std::fs::read_to_string(abs).unwrap_or_default())
                });
                let _ = tx.send(StreamEvent::Delta(format!("\n\n> **Tool:** `{}`\n\n", call.name)));
                let tool_result = match crate::tools::execute_tool_with_policy(
                    &workspace_root,
                    &call,
                    config.turbo_mode,
                ) {
                    crate::tools::ToolOutcome::Output(out) => {
                        if let (Some(rel), Some(before)) = (&diff_target_path, &before_content) {
                            if let Ok(abs) = crate::tools::resolve_workspace_path(&workspace_root, rel) {
                                if let Ok(after) = std::fs::read_to_string(&abs) {
                                    if before != &after {
                                        let (added, removed, lines) = build_inline_diff(before, &after);
                                        let _ = tx.send(StreamEvent::FileDiff {
                                            path: rel.clone(),
                                            added,
                                            removed,
                                            lines: lines.clone(),
                                        });
                                        let mut md = format!("**Diff:** `{rel}` (+{added} -{removed})\n```diff\n");
                                        for (kind, text) in lines.iter().take(40) {
                                            md.push(*kind);
                                            md.push_str(text);
                                            md.push('\n');
                                        }
                                        if lines.len() > 40 {
                                            md.push_str(&format!("... ({} more lines)\n", lines.len() - 40));
                                        }
                                        md.push_str("```\n\n");
                                        let _ = tx.send(StreamEvent::Delta(md));
                                    }
                                }
                            }
                        }
                        out
                    }
                    crate::tools::ToolOutcome::NeedsConfirmation { reason, .. } => {
                        format!("Blocked: confirmation required ({reason}). Enable Turbo Mode in Settings to auto-approve.")
                    }
                    crate::tools::ToolOutcome::Error(err) => format!("Error: {err}"),
                    crate::tools::ToolOutcome::FetchUrl { url } => {
                        match crate::tools::fetch_url_async(&url).await {
                            Ok(body) => body,
                            Err(err) => format!("Error fetching {url}: {err}"),
                        }
                    }
                    crate::tools::ToolOutcome::GenerateImage(req) => {
                        match crate::image_gen::generate_image_async(config, &workspace_root, &req).await {
                            Ok(res) => format!(
                                "Generated image at {} ({} bytes, model: {})",
                                res.path, res.bytes_written, res.model
                            ),
                            Err(err) => format!("Error generating image: {err}"),
                        }
                    }
                    crate::tools::ToolOutcome::OpenFile { path, line } => {
                        format!("Requested editor open: {path} (line: {:?})", line)
                    }
                    crate::tools::ToolOutcome::RequestDiagnostics { path } => {
                        format!("Diagnostics requested for {:?}. Use run_command (`cargo check` / `cargo test`) if compiler output is needed.", path)
                    }
                    crate::tools::ToolOutcome::SpawnDrones(tasks) => {
                        let count = tasks.len();
                        let _ = tx.send(StreamEvent::SpawnDrones(tasks));
                        format!("Dispatched {count} parallel worker drone(s) into the Swarm.")
                    }
                };
                wire_messages.push(serde_json::json!({
                    "role": "tool",
                    "tool_call_id": call.id,
                    "content": tool_result,
                }));
            }
        }

        let _ = tx.send(StreamEvent::Delta(
            "\n\n> Stopped after reaching maximum tool call rounds.\n".to_string(),
        ));
        let _ = tx.send(StreamEvent::Done);
    }

    /// Convenience helper that spawns [`Self::stream_chat`] on the current Tokio runtime.
    pub fn spawn_stream_chat(
        &self,
        config: AiConfig,
        messages: Vec<ChatMessage>,
    ) -> (mpsc::UnboundedReceiver<StreamEvent>, CancelHandle) {
        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = CancelHandle::new();
        let client = self.clone();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            client
                .stream_chat(&config, messages, cancel_clone, tx)
                .await;
        });
        (rx, cancel)
    }

    /// Validates the API key and pings `{base_url}/models`.
    pub async fn test_connection(&self, config: &AiConfig) -> Result<String> {
        let api_key = config.effective_api_key();
        if api_key.is_empty() {
            return Err(anyhow!("API key is empty"));
        }
        let headers = build_headers(&api_key)?;
        let url = format!("{}/models", config.effective_base_url());
        let response = self
            .http
            .get(&url)
            .headers(headers)
            .timeout(TEST_TIMEOUT)
            .send()
            .await
            .with_context(|| format!("failed to reach {url}"))?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "HTTP {status}: {}",
                extract_error_message(&body)
            ));
        }

        let count = serde_json::from_str::<ModelsResponse>(&body)
            .map(|m| m.data.len())
            .ok();
        match count {
            Some(n) => Ok(format!("Connected ({n} models available)")),
            None => Ok(format!("Connected to {}", config.provider.label())),
        }
    }
}

fn build_inline_diff(before: &str, after: &str) -> (u32, u32, Vec<(char, String)>) {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut prefix = 0;
    while prefix < a.len() && prefix < b.len() && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < a.len().saturating_sub(prefix)
        && suffix < b.len().saturating_sub(prefix)
        && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let removed_slice = &a[prefix..a.len() - suffix];
    let added_slice = &b[prefix..b.len() - suffix];
    let removed = removed_slice.len() as u32;
    let added = added_slice.len() as u32;
    let mut lines = Vec::new();
    let ctx_start = prefix.saturating_sub(2);
    for line in &a[ctx_start..prefix] {
        lines.push((' ', (*line).to_string()));
    }
    for line in removed_slice.iter().take(40) {
        lines.push(('-', (*line).to_string()));
    }
    for line in added_slice.iter().take(40) {
        lines.push(('+', (*line).to_string()));
    }
    let ctx_end = (a.len() - suffix + 2).min(a.len());
    for line in &a[a.len() - suffix..ctx_end] {
        lines.push((' ', (*line).to_string()));
    }
    (added, removed, lines)
}

fn build_headers(api_key: &str) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    let auth = HeaderValue::from_str(&format!("Bearer {api_key}"))
        .context("invalid characters in API key header")?;
    headers.insert(AUTHORIZATION, auth);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert("HTTP-Referer", HeaderValue::from_static(HTTP_REFERER));
    headers.insert("X-Title", HeaderValue::from_static(X_TITLE));
    Ok(headers)
}

fn extract_error_message(body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<ErrorEnvelope>(body) {
        if let Some(err) = parsed.error {
            if !err.message.trim().is_empty() {
                return err.message;
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "Unknown error".to_string()
    } else if trimmed.len() > 240 {
        let end = trimmed
            .char_indices()
            .nth(240)
            .map_or(trimmed.len(), |(idx, _)| idx);
        format!("{}…", &trimmed[..end])
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    #[serde(default)]
    error: Option<ErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct ErrorDetail {
    message: String,
}
