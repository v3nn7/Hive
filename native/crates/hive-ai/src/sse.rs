// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;

use crate::types::{StreamEvent, TokenUsage};

/// Incremental Server-Sent Events (SSE) parser for OpenRouter / OpenAI chat streams.
///
/// Handles arbitrary byte chunk boundaries, multi-line UTF-8 sequences buffered
/// until newline, `: keepalive` comments, `data: [DONE]`, delta content, usage
/// payloads, and inline JSON error objects.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    done: bool,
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

    /// Flushes any remaining partial line at EOF.
    pub fn finish(&mut self) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        if !self.done && !self.buffer.is_empty() {
            let tail = std::mem::take(&mut self.buffer);
            let line = String::from_utf8_lossy(&tail);
            self.process_line(&line, &mut events);
        }
        events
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
}

#[derive(Debug, Deserialize)]
struct SseDelta {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SseError {
    message: String,
}
