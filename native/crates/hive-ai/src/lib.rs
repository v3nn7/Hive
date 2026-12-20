// SPDX-License-Identifier: MPL-2.0

//! Headless OpenRouter API client for Hive AI.
//!
//! This crate intentionally has zero GPUI dependencies so it can be tested and
//! reused independently from the desktop UI layer.

pub mod cli_bridge;
pub mod client;
pub mod config;
pub mod image_gen;
pub mod sse;
pub mod tools;
pub mod types;

pub use cli_bridge::{
    AGY_INSTALL_PS1_URL, CliStatus, WINDOWS_AGY_REL, detect_agy_binary, launch_agy_login,
    probe_agy_status, resolve_agy_binary, stream_cli_prompt,
};
pub use client::{HIVE_SYSTEM_PROMPT, HTTP_REFERER, OpenRouterClient, X_TITLE};
pub use config::{
    AiConfig, AiProvider, DEFAULT_BASE_URL, DEFAULT_MODEL, DEFAULT_SWARM_MODEL, config_path,
    load_config, load_config_from, save_config, save_config_to,
};
pub use image_gen::{
    ImageGenRequest, ImageGenResult, decode_base64, extract_image_base64, generate_image_async,
    write_image_atomic,
};
pub use sse::SseParser;
pub use tools::{
    DroneTaskSpec, ToolCall, ToolOutcome, confirmation_reason, default_tool_defs, execute_tool,
    execute_tool_with_policy, fetch_url_async, is_risky_command, resolve_workspace_path, tool_defs,
};
pub use types::{
    CancelHandle, ChatMessage, ChatRequest, ChatRole, ImageAttachment, StreamEvent, TokenUsage,
};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_config_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir()
            .join(format!("hive-ai-test-{name}-{nanos}"))
            .join(".hive")
            .join("ai_config.json")
    }

    #[test]
    fn config_roundtrip_and_defaults() {
        let path = temp_config_path("roundtrip");
        let cfg = AiConfig {
            provider: AiProvider::OpenRouter,
            api_key: "sk-or-v1-1234567890abcdef".to_string(),
            base_url: "https://openrouter.ai/api/v1".to_string(),
            model: "google/gemini-4-helium".to_string(),
            swarm_model: DEFAULT_SWARM_MODEL.to_string(),
            image_model: "google/gemini-2.5-flash-image-preview".to_string(),
            allow_image_generation: true,
            cli_binary_path: String::new(),
            cli_model: String::new(),
            cli_extra_args: String::new(),
            system_prompt: Some("Be concise.".to_string()),
            temperature: Some(0.25),
            attach_active_file: true,
            turbo_mode: false,
        };

        save_config_to(&path, &cfg).expect("save config should succeed");
        let loaded = load_config_from(&path).expect("load config should succeed");
        assert_eq!(loaded, cfg);

        // Legacy config without `provider` defaults to `openrouter`.
        let legacy_json = r#"{"api_key":"sk-legacy","model":"google/gemini-4-helium"}"#;
        let legacy: AiConfig = serde_json::from_str(legacy_json).expect("legacy parse ok");
        assert_eq!(legacy.provider, AiProvider::OpenRouter);
        assert_eq!(legacy.api_key, "sk-legacy");

        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn config_masks_api_key() {
        let empty = AiConfig::default();
        assert_eq!(empty.masked_api_key(), "");

        let short = AiConfig {
            api_key: "abcd1234".to_string(),
            ..Default::default()
        };
        assert_eq!(short.masked_api_key(), "••••");

        let long = AiConfig {
            api_key: "sk-or-v1-1234567890abcdef".to_string(),
            ..Default::default()
        };
        assert_eq!(long.masked_api_key(), "sk-o…cdef");
    }

    #[test]
    fn sse_parser_handles_split_chunks_comments_usage_and_done() {
        let mut parser = SseParser::new();

        let ev1 = parser.push_str(": OPENROUTER PROCESSING\n\n");
        assert!(ev1.is_empty());

        let ev2 = parser.push_str("data: {\"choices\":[{\"delta\":{\"con");
        assert!(ev2.is_empty());

        let ev3 = parser.push_str("tent\":\"Hello\"}}]}\r\n");
        assert_eq!(ev3, vec![StreamEvent::Delta("Hello".to_string())]);

        let ev4 = parser.push_str(
            "data: {\"choices\":[{\"delta\":{\"content\":\" world\"}}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2,\"total_tokens\":12}}\n",
        );
        assert_eq!(
            ev4,
            vec![
                StreamEvent::Delta(" world".to_string()),
                StreamEvent::Usage(TokenUsage {
                    prompt_tokens: 10,
                    completion_tokens: 2,
                    total_tokens: 12,
                }),
            ]
        );

        let ev5 = parser.push_str("data: [DONE]\n");
        assert_eq!(ev5, vec![StreamEvent::Done]);

        // Trailing data after [DONE] is ignored.
        let ev6 = parser.push_str("data: {\"choices\":[{\"delta\":{\"content\":\"ignored\"}}]}\n");
        assert!(ev6.is_empty());
    }

    #[test]
    fn sse_parser_reports_inline_error_and_finishes_tail() {
        let mut parser = SseParser::new();
        let ev = parser.push_str("data: {\"error\":{\"message\":\"rate limited\"}}");
        assert!(ev.is_empty());
        let tail = parser.finish();
        assert_eq!(tail, vec![StreamEvent::Error("rate limited".to_string())]);
    }

    #[test]
    fn build_chat_request_prepends_system_prompt() {
        let cfg = AiConfig {
            system_prompt: Some("Attempted user override.".to_string()),
            temperature: Some(0.5),
            ..Default::default()
        };
        let req = OpenRouterClient::build_chat_request(&cfg, vec![ChatMessage::user("hi")]);
        assert_eq!(req.model, DEFAULT_MODEL);
        assert!(req.stream);
        assert_eq!(req.temperature, Some(0.5));
        assert_eq!(req.messages.len(), 2);
        assert_eq!(req.messages[0].role, ChatRole::System);
        assert_eq!(req.messages[0].content, HIVE_SYSTEM_PROMPT);
        assert_eq!(req.messages[1].role, ChatRole::User);
        assert!(!req.tools.is_empty(), "tool definitions must be attached");
    }

    #[tokio::test]
    async fn cancel_handle_wakes_immediately() {
        let handle = CancelHandle::new();
        assert!(!handle.is_cancelled());
        let waiter = handle.clone();
        let task = tokio::spawn(async move {
            waiter.cancelled().await;
            true
        });
        tokio::task::yield_now().await;
        handle.cancel();
        assert!(handle.is_cancelled());
        let done = tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .expect("cancel should wake promptly")
            .expect("task should join");
        assert!(done);
    }
}
