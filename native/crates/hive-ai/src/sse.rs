// SPDX-License-Identifier: MPL-2.0

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::tools::ToolCall;
use crate::types::{StreamEvent, TokenUsage};

#[derive(Debug, Default)]
struct ToolCallAccum {
    id: String,
    name: String,
    arguments: String,
}

/// Incremental Server-Sent Events (SSE) parser for OpenRouter / OpenAI chat streams.
///
/// Handles arbitrary byte chunk boundaries, multi-line UTF-8 sequences buffered
/// until newline, `: keepalive` comments, `data: [DONE]`, delta content, streamed
/// `delta.tool_calls`, usage payloads, and inline JSON error objects.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    done: bool,
    tool_calls: BTreeMap<usize, ToolCallAccum>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds raw bytes from the HTTP response body and returns any complete events.
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<StreamEvent> {
        if self.done {
            return Vec::new();
        }
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();

        while let Some(newline_pos) = self.buffer.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.buffer.drain(..=newline_pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            self.process_line(&line, &mut events);
            if self.done {
                self.buffer.clear();
                break;
            }
        }

        events
    }

    /// Feeds UTF-8 text and returns any complete events.
    pub fn push_str(&mut self, chunk: &str) -> Vec<StreamEvent> {
        self.push_bytes(chunk.as_bytes())
    }

    /// Flushes any remaining partial line at EOF and emits pending accumulated tool calls.
    pub fn finish(&mut self) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        if !self.done && !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            let line = String::from_utf8_lossy(&tail);
            self.process_line(&line, &mut events);
        }
        self.flush_tool_calls(&mut events);
        events
    }

    fn flush_tool_calls(&mut self, events: &mut Vec<StreamEvent>) {
        if self.tool_calls.is_empty() {
            return;
        }
        let calls: Vec<ToolCall> = std::mem::take(&mut self.tool_calls)
            .into_values()
            .filter(|c| !c.name.trim().is_empty())
            .enumerate()
            .map(|(i, c)| ToolCall {
                id: if c.id.trim().is_empty() {
                    format!("call_{i}")
                } else {
                    c.id
                },
                name: c.name,
                arguments: if c.arguments.trim().is_empty() {
                    "{}".to_string()
                } else {
                    c.arguments
                },
            })
            .collect();
        if !calls.is_empty() {
            events.push(StreamEvent::ToolCalls(calls));
        }
    }

    fn process_line(&mut self, raw_line: &str, events: &mut Vec<StreamEvent>) {
        let line = raw_line.trim_end_matches(&['\r', '\n'][..]);
        if line.is_empty() || line.starts_with(':') {
            // Blank line event separator or SSE comment (e.g. `: OPENROUTER PROCESSING` / `: keepalive`).
            return;
        }

        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let payload = data.trim_start();
        if payload.is_empty() {
            return;
        }
        if payload == "[DONE]" {
            self.done = true;
            self.flush_tool_calls(events);
            events.push(StreamEvent::Done);
            return;
        }

        match serde_json::from_str::<SseChunk>(payload) {
            Ok(chunk) => {
                if let Some(err) = chunk.error {
                    events.push(StreamEvent::Error(err.message));
                    return;
                }
                if let Some(choices) = chunk.choices {
                    for choice in choices {
                        if let Some(delta) = choice.delta {
                            if let Some(content) = delta.content {
                                if !content.is_empty() {
                                    events.push(StreamEvent::Delta(content));
                                }
                            }
                            if let Some(tcs) = delta.tool_calls {
                                for tc in tcs {
                                    let entry = self.tool_calls.entry(tc.index).or_default();
                                    if let Some(id) = tc.id {
                                        if !id.is_empty() {
                                            entry.id = id;
                                        }
                                    }
                                    if let Some(func) = tc.function {
                                        if let Some(name) = func.name {
                                            entry.name.push_str(&name);
                                        }
                                        if let Some(args) = func.arguments {
                                            entry.arguments.push_str(&args);
                                        }
                                    }
                                }
                            }
                        }
                        if choice.finish_reason.as_deref() == Some("tool_calls") {
                            self.flush_tool_calls(events);
                        }
                    }
                }
                if let Some(usage) = chunk.usage {
                    events.push(StreamEvent::Usage(usage));
                }
            }
            Err(err) => {
                events.push(StreamEvent::Error(format!(
                    "failed to parse SSE chunk: {err}"
                )));
            }
        }
    }
}

#[derive(Debug, Deserialize)]
struct SseChunk {
    #[serde(default)]
    choices: Option<Vec<SseChoice>>,
    #[serde(default)]
    usage: Option<TokenUsage>,
    #[serde(default)]
    error: Option<SseError>,
}

#[derive(Debug, Deserialize)]
struct SseChoice {
    #[serde(default)]
    delta: Option<SseDelta>,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SseDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<SseToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct SseToolCallDelta {
    #[serde(default)]
    index: usize,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<SseToolCallFunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct SseToolCallFunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SseError {
    message: String,
}
