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

    /// Builds a streaming [`ChatRequest`], prepending `config.system_prompt` when non-empty.
    pub fn build_chat_request(config: &AiConfig, mut messages: Vec<ChatMessage>) -> ChatRequest {
        if let Some(prompt) = config.system_prompt.as_deref() {
            let trimmed = prompt.trim();
            if !trimmed.is_empty() {
                messages.insert(0, ChatMessage::system(trimmed));
            }
        }
        ChatRequest {
            model: config.model.trim().to_string(),
            messages,
            stream: true,
            temperature: config.temperature,
            tools: Vec::new(),
        }
    }

    /// Streams chat completion deltas into `tx`, aborting immediately when `cancel` fires.
    pub async fn stream_chat(
        &self,
        config: &AiConfig,
        messages: Vec<ChatMessage>,
        cancel: CancelHandle,
        tx: mpsc::UnboundedSender<StreamEvent>,
    ) {
        let api_key = config.api_key.trim();
        if api_key.is_empty() {
            let _ = tx.send(StreamEvent::Error(
                "Missing OpenRouter API key. Configure it in Hive AI Settings.".to_string(),
            ));
            return;
        }
        if config.model.trim().is_empty() {
            let _ = tx.send(StreamEvent::Error(
                "Missing model identifier. Configure it in Hive AI Settings.".to_string(),
            ));
            return;
        }

        let headers = match build_headers(api_key) {
            Ok(h) => h,
            Err(err) => {
                let _ = tx.send(StreamEvent::Error(err.to_string()));
                return;
            }
        };

        let url = format!("{}/chat/completions", config.trimmed_base_url());
        let body = Self::build_chat_request(config, messages);
        let wire_messages: Vec<serde_json::Value> =
            body.messages.iter().map(ChatMessage::to_wire_json).collect();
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

        let send_fut = self.http.post(&url).headers(headers).json(&wire_body).send();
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
                        if matches!(event, StreamEvent::Done) {
                            saw_done = true;
                        }
                        if tx.send(event).is_err() {
                            return;
                        }
                        if saw_done {
                            return;
                        }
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
            if matches!(event, StreamEvent::Done) {
                saw_done = true;
            }
            if tx.send(event).is_err() {
                return;
            }
        }
        if !saw_done {
            let _ = tx.send(StreamEvent::Done);
        }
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
        let api_key = config.api_key.trim();
        if api_key.is_empty() {
            return Err(anyhow!("API key is empty"));
        }
        let headers = build_headers(api_key)?;
        let url = format!("{}/models", config.trimmed_base_url());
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
            None => Ok("Connected to OpenRouter".to_string()),
        }
    }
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
