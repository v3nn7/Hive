// SPDX-License-Identifier: MPL-2.0
//! Host-only OpenRouter AI proxy with strict API key isolation.
//!
//! Peers NEVER receive the host's OpenRouter API key (not encrypted, not hashed,
//! not in headers, not in any config sync). The UI receives only a non-reversible
//! fingerprint such as `or-...abcd · verified`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_ai::{AiConfig, CancelHandle, ChatMessage, ChatRole, OpenRouterClient, StreamEvent};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore, mpsc::UnboundedSender};

use crate::protocol::{AiProxyRequest, AiProxyResponse, PeerPermissions};

/// Host-side policy for the shared AI proxy.
#[derive(Clone, Debug)]
pub struct AiProxyPolicy {
    /// Maximum requests per peer per sliding window.
    pub max_requests_per_window: usize,
    /// Sliding window length for per-peer rate limiting.
    pub rate_window: Duration,
    /// Maximum concurrent OpenRouter streams across all peers.
    pub max_concurrent_streams: usize,
    /// Optional model allowlist (`None` allows any model requested by an authorized peer).
    pub model_allowlist: Option<HashSet<String>>,
}

impl Default for AiProxyPolicy {
    fn default() -> Self {
        Self {
            max_requests_per_window: 20,
            rate_window: Duration::from_secs(60),
            max_concurrent_streams: 4,
            model_allowlist: None,
        }
    }
}

/// Host-side audit record emitted without logging prompt bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiAuditEvent {
    pub peer_id: String,
    pub model: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub status: String,
}

/// Non-reversible display fingerprint for the host's OpenRouter API key.
///
/// Format: `or-...abcd · verified` (or `not configured` when empty).
pub fn key_fingerprint(api_key: &str) -> String {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return "not configured".to_string();
    }
    let digest = Sha256::digest(trimmed.as_bytes());
    let tail = format!("{:02x}{:02x}", digest[30], digest[31]);
    format!("or-...{tail} · verified")
}

/// Host-only OpenRouter proxy enforcing permissions, rate limits, allowlists,
/// concurrency caps, and strict key isolation.
pub struct AiProxy {
    host_config: AiConfig,
    policy: AiProxyPolicy,
    client: OpenRouterClient,
    concurrency: Arc<Semaphore>,
    rate_buckets: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl AiProxy {
    /// Creates a new host-only AI proxy using the host's `AiConfig`.
    pub fn new(host_config: AiConfig, policy: AiProxyPolicy) -> anyhow::Result<Self> {
        let client = OpenRouterClient::new()?;
        let permits = policy.max_concurrent_streams.max(1);
        Ok(Self {
            host_config,
            policy,
            client,
            concurrency: Arc::new(Semaphore::new(permits)),
            rate_buckets: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Returns a non-reversible fingerprint safe to show in the host UI.
    pub fn host_key_fingerprint(&self) -> String {
        key_fingerprint(&self.host_config.api_key)
    }

    /// Validates a peer request against permissions, allowlist, and rate limits.
    pub async fn authorize_request(
        &self,
        req: &AiProxyRequest,
        permissions: PeerPermissions,
        now: Instant,
    ) -> Result<(), String> {
        if !permissions.may_use_ai() {
            return Err("Permission denied: AI access is disabled for this peer".to_string());
        }
        if let Some(allowlist) = &self.policy.model_allowlist
            && !allowlist.contains(&req.model)
        {
            return Err(format!("Model '{}' is not allowed by host policy", req.model));
        }
        if self.host_config.api_key.trim().is_empty() {
            return Err("Host OpenRouter API key is not configured".to_string());
        }

        let mut buckets = self.rate_buckets.lock().await;
        let bucket = buckets.entry(req.peer_id.clone()).or_default();
        while let Some(front) = bucket.front().copied() {
            if now.saturating_duration_since(front) >= self.policy.rate_window {
                bucket.pop_front();
            } else {
                break;
            }
        }
        if bucket.len() >= self.policy.max_requests_per_window {
            return Err("Rate limit exceeded for peer".to_string());
        }
        bucket.push_back(now);
        Ok(())
    }

    /// Executes a peer's `AiProxyRequest` using ONLY the host's key inside the
    /// outgoing HTTPS request and streams sanitized `AiProxyResponse` frames back.
    pub async fn handle_request(
        &self,
        req: AiProxyRequest,
        permissions: PeerPermissions,
        cancel: CancelHandle,
        out_tx: UnboundedSender<AiProxyResponse>,
        audit_tx: UnboundedSender<AiAuditEvent>,
    ) {
        if let Err(reason) = self.authorize_request(&req, permissions, Instant::now()).await {
            let _ = out_tx.send(AiProxyResponse::Error {
                request_id: req.request_id,
                message: reason.clone(),
            });
            let _ = audit_tx.send(AiAuditEvent {
                peer_id: req.peer_id,
                model: req.model,
                prompt_tokens: 0,
                completion_tokens: 0,
                status: format!("rejected: {reason}"),
            });
            return;
        }

        let Ok(_permit) = self.concurrency.clone().try_acquire_owned() else {
            let msg = "Host AI concurrency limit reached; try again shortly".to_string();
            let _ = out_tx.send(AiProxyResponse::Error {
                request_id: req.request_id,
                message: msg.clone(),
            });
            let _ = audit_tx.send(AiAuditEvent {
                peer_id: req.peer_id,
                model: req.model,
                prompt_tokens: 0,
                completion_tokens: 0,
                status: "rejected: concurrency".to_string(),
            });
            return;
        };

        let mut cfg = self.host_config.clone();
        if !req.model.trim().is_empty() {
            cfg.model = req.model.clone();
        }
        let messages: Vec<ChatMessage> = req
            .messages
            .iter()
            .map(|m| {
                let role = match m.role.as_str() {
                    "system" => ChatRole::System,
                    "assistant" => ChatRole::Assistant,
                    _ => ChatRole::User,
                };
                ChatMessage::new(role, m.content.clone())
            })
            .collect();

        let (stream_tx, mut stream_rx) = tokio::sync::mpsc::unbounded_channel();
        let client = self.client.clone();
        tokio::spawn(async move {
            client.stream_chat(&cfg, messages, cancel, stream_tx).await;
        });

        let mut prompt_tokens = 0u64;
        let mut completion_tokens = 0u64;
        let mut total_tokens = 0u64;
        let mut status = "ok".to_string();

        while let Some(ev) = stream_rx.recv().await {
            match ev {
                StreamEvent::Delta(delta) => {
                    let _ = out_tx.send(AiProxyResponse::Chunk {
                        request_id: req.request_id,
                        delta,
                    });
                }
                StreamEvent::ToolCalls(_) | StreamEvent::SpawnDrones(_) | StreamEvent::FileDiff { .. } => {}
                StreamEvent::Usage(usage) => {
                    prompt_tokens = usage.prompt_tokens;
                    completion_tokens = usage.completion_tokens;
                    total_tokens = usage.total_tokens;
                }
                StreamEvent::Done => {
                    let _ = out_tx.send(AiProxyResponse::Done {
                        request_id: req.request_id,
                        prompt_tokens,
                        completion_tokens,
                        total_tokens,
                    });
                    break;
                }
                StreamEvent::Error(err) => {
                    // Scrub the host key defensively before sending any error text to a peer.
                    let safe_err = scrub_secret(&err, &self.host_config.api_key);
                    status = format!("error: {safe_err}");
                    let _ = out_tx.send(AiProxyResponse::Error {
                        request_id: req.request_id,
                        message: safe_err,
                    });
                    break;
                }
            }
        }

        let _ = audit_tx.send(AiAuditEvent {
            peer_id: req.peer_id,
            model: req.model,
            prompt_tokens,
            completion_tokens,
            status,
        });
    }
}

/// Replaces any accidental occurrence of `secret` with `[REDACTED]`.
pub fn scrub_secret(text: &str, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return text.to_string();
    }
    text.replace(trimmed, "[REDACTED]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AiProxyMessage, AiProxyMode};

    #[test]
    fn key_isolation_request_response_and_fingerprint_never_contain_secret() {
        let secret = "sk-or-v1-SUPER-SECRET-TEST-KEY-987654321";
        let fp = key_fingerprint(secret);
        assert!(fp.starts_with("or-..."));
        assert!(fp.ends_with(" · verified"));
        assert!(!fp.contains(secret));

        let req = AiProxyRequest {
            request_id: 1,
            peer_id: "peer-a".to_string(),
            model: "google/gemini-4-helium".to_string(),
            mode: AiProxyMode::Single,
            messages: vec![AiProxyMessage {
                role: "user".to_string(),
                content: "hello".to_string(),
            }],
            context_refs: Vec::new(),
            max_tokens: None,
        };
        let req_json = serde_json::to_string(&req).unwrap();
        assert!(!req_json.contains(secret));
        assert!(!req_json.contains("api_key"));

        let scrubbed = scrub_secret(&format!("upstream rejected {secret}"), secret);
        let resp = AiProxyResponse::Error {
            request_id: 1,
            message: scrubbed,
        };
        let resp_json = serde_json::to_string(&resp).unwrap();
        assert!(!resp_json.contains(secret));
        assert!(resp_json.contains("[REDACTED]"));
    }

    #[tokio::test]
    async fn enforces_permissions_allowlist_and_rate_limit() {
        let mut cfg = AiConfig::default();
        cfg.api_key = "sk-or-test-key".to_string();
        let mut allow = HashSet::new();
        allow.insert("google/gemini-4-helium".to_string());
        let policy = AiProxyPolicy {
            max_requests_per_window: 1,
            rate_window: Duration::from_secs(60),
            max_concurrent_streams: 2,
            model_allowlist: Some(allow),
        };
        let proxy = AiProxy::new(cfg, policy).unwrap();
        let req = AiProxyRequest {
            request_id: 1,
            peer_id: "p1".to_string(),
            model: "google/gemini-4-helium".to_string(),
            mode: AiProxyMode::Single,
            messages: Vec::new(),
            context_refs: Vec::new(),
            max_tokens: None,
        };
        let now = Instant::now();
        assert!(
            proxy
                .authorize_request(&req, PeerPermissions::read_only_preset(), now)
                .await
                .is_err()
        );
        assert!(
            proxy
                .authorize_request(&req, PeerPermissions::default_collaborator(), now)
                .await
                .is_ok()
        );
        assert!(
            proxy
                .authorize_request(&req, PeerPermissions::default_collaborator(), now)
                .await
                .is_err()
        );
    }
}
