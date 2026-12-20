// SPDX-License-Identifier: MPL-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

/// An image/screenshot attachment encoded as base64 for vision-capable OpenRouter models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    pub label: String,
    pub mime_type: String,
    pub base64_data: String,
}

impl ImageAttachment {
    pub fn png(label: impl Into<String>, base64_data: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            mime_type: "image/png".to_string(),
            base64_data: base64_data.into(),
        }
    }

    /// Returns a data URL suitable for OpenAI/OpenRouter `image_url.url`.
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime_type, self.base64_data)
    }
}

/// Role of a message in an OpenRouter / OpenAI-compatible chat request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

/// A single chat message sent to or received from the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageAttachment>,
}

impl ChatMessage {
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            images: Vec::new(),
        }
    }

    pub fn with_images(mut self, images: Vec<ImageAttachment>) -> Self {
        self.images = images;
        self
    }

    /// Serializes this message into OpenAI/OpenRouter JSON, using a multimodal
    /// content array when images are attached and a plain string otherwise.
    pub fn to_wire_json(&self) -> serde_json::Value {
        if self.images.is_empty() {
            serde_json::json!({
                "role": self.role,
                "content": self.content,
            })
        } else {
            let mut parts = vec![serde_json::json!({
                "type": "text",
                "text": self.content,
            })];
            for img in &self.images {
                parts.push(serde_json::json!({
                    "type": "image_url",
                    "image_url": { "url": img.data_url() }
                }));
            }
            serde_json::json!({
                "role": self.role,
                "content": parts,
            })
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::new(ChatRole::System, content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::new(ChatRole::User, content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::new(ChatRole::Assistant, content)
    }
}

/// Payload sent to `POST {base_url}/chat/completions`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Optional OpenAI/OpenRouter JSON Schema tool definitions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<serde_json::Value>,
}

/// Token consumption reported by the provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

/// Incremental event emitted during a streaming chat completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Delta(String),
    ToolCalls(Vec<crate::tools::ToolCall>),
    SpawnDrones(Vec<crate::tools::DroneTaskSpec>),
    FileDiff {
        path: String,
        added: u32,
        removed: u32,
        /// `(kind, line)` where `kind` is `' '`, `'+'`, or `'-'`.
        lines: Vec<(char, String)>,
    },
    Usage(TokenUsage),
    Done,
    Error(String),
}

/// Cloneable cancellation token pairing an atomic flag with a [`Notify`].
///
/// Calling [`CancelHandle::cancel`] immediately wakes any task awaiting
/// [`CancelHandle::cancelled`], allowing active HTTP streams to abort promptly.
#[derive(Clone, Debug, Default)]
pub struct CancelHandle {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancelHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        // Re-check after registering the future to avoid losing a race.
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}
