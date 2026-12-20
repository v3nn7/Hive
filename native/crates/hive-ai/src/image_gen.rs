// SPDX-License-Identifier: MPL-2.0
//! OpenRouter image generation support for Hive's `generate_image` tool.
//!
//! Supports OpenRouter's `chat/completions` response format (`modalities: ["image", "text"]`,
//! extracting base64 data URLs from `message.images` or `message.content` parts) as well as
//! standard `/images/generations` payloads (`data[0].b64_json`). Saves decoded bytes atomically
//! inside `workspace_root` using the existing OpenRouter API key and Base URL.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::{HTTP_REFERER, X_TITLE};
use crate::config::AiConfig;
use crate::tools::resolve_workspace_path;
use crate::types::TokenUsage;

/// Parameters for the `generate_image` agent tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageGenRequest {
    pub prompt: String,
    pub output_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
}

/// Concise result returned to the model and UI after writing an image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageGenResult {
    pub path: String,
    pub bytes_written: usize,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

/// Extracts base64 image data from an OpenRouter chat/completions or images/generations JSON body.
pub fn extract_image_base64(payload: &Value) -> Result<String, String> {
    // 1. OpenRouter chat/completions: choices[0].message.images[*].image_url.url
    if let Some(images) = payload
        .pointer("/choices/0/message/images")
        .and_then(Value::as_array)
    {
        for img in images {
            if let Some(url) = img
                .pointer("/image_url/url")
                .or_else(|| img.get("url"))
                .and_then(Value::as_str)
                && let Some(b64) = strip_data_url(url)
            {
                return Ok(b64.to_string());
            }
        }
    }

    // 2. OpenRouter chat/completions multipart content array
    if let Some(parts) = payload
        .pointer("/choices/0/message/content")
        .and_then(Value::as_array)
    {
        for part in parts {
            if let Some(url) = part
                .pointer("/image_url/url")
                .or_else(|| part.get("url"))
                .and_then(Value::as_str)
                && let Some(b64) = strip_data_url(url)
            {
                return Ok(b64.to_string());
            }
        }
    }

    // 3. Standard /images/generations: data[0].b64_json
    if let Some(b64) = payload
        .pointer("/data/0/b64_json")
        .and_then(Value::as_str)
        && !b64.trim().is_empty()
    {
        return Ok(b64.trim().to_string());
    }

    Err("No base64 image data found in OpenRouter response".to_string())
}

fn strip_data_url(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("data:")
        && let Some((_, data)) = rest.split_once(";base64,")
    {
        return Some(data.trim());
    }
    None
}

/// Decodes standard Base64 (ignoring ASCII whitespace) without adding extra crate dependencies.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("Invalid base64 byte: 0x{b:02x}")),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Validates `output_path` within `workspace_root` and writes image bytes atomically.
pub fn write_image_atomic(workspace_root: &Path, output_path: &str, bytes: &[u8]) -> Result<usize, String> {
    let dest = resolve_workspace_path(workspace_root, output_path)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create parent directory for '{output_path}': {e}"))?;
    }
    let tmp = dest.with_extension("hive-img.tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("Failed to write temp image file: {e}"))?;
    if let Err(e) = fs::rename(&tmp, &dest) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to finalize image file '{output_path}': {e}"));
    }
    Ok(bytes.len())
}

/// Calls OpenRouter's `chat/completions` endpoint with `modalities: ["image", "text"]`
/// and saves the generated image atomically to `req.output_path`.
pub async fn generate_image_async(
    config: &AiConfig,
    workspace_root: &Path,
    req: &ImageGenRequest,
) -> Result<ImageGenResult, String> {
    if !config.allow_image_generation {
        return Err("Image generation is disabled in Hive Settings".to_string());
    }
    let api_key = config.api_key.trim();
    if api_key.is_empty() {
        return Err("Missing OpenRouter API key".to_string());
    }
    let model = config.image_model.trim();
    if model.is_empty() {
        return Err("Missing Image Model ID in Settings -> AI & OpenRouter".to_string());
    }
    // Validate workspace boundary before spending API credits.
    let _ = resolve_workspace_path(workspace_root, &req.output_path)?;

    let mut prompt = req.prompt.clone();
    if let Some(ar) = &req.aspect_ratio {
        prompt.push_str(&format!("\nAspect ratio: {ar}"));
    }
    if let Some(sz) = &req.size {
        prompt.push_str(&format!("\nSize: {sz}"));
    }

    let url = format!("{}/chat/completions", config.trimmed_base_url());
    let mut body = json!({
        "model": model,
        "modalities": ["image", "text"],
        "messages": [
            { "role": "user", "content": prompt }
        ]
    });
    if let Some(ar) = &req.aspect_ratio {
        body["image_config"] = json!({ "aspect_ratio": ar });
    }

    let client = reqwest::Client::new();
    let resp = client
        .post(&url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("HTTP-Referer", HTTP_REFERER)
        .header("X-Title", X_TITLE)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Image generation request failed: {e}"))?;

    let status = resp.status();
    let json_body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid image generation JSON response: {e}"))?;
    if !status.is_success() {
        let msg = json_body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("OpenRouter returned an error");
        return Err(format!("HTTP {status}: {msg}"));
    }

    let usage = json_body.get("usage").and_then(|u| {
        serde_json::from_value::<TokenUsage>(u.clone()).ok()
    });
    let b64 = extract_image_base64(&json_body)?;
    let bytes = decode_base64(&b64)?;
    let bytes_written = write_image_atomic(workspace_root, &req.output_path, &bytes)?;

    Ok(ImageGenResult {
        path: req.output_path.clone(),
        bytes_written,
        model: model.to_string(),
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_image_output_path_traversal() {
        let root = Path::new("/tmp/hive-ws");
        assert!(write_image_atomic(root, "../evil.png", b"png").is_err());
        assert!(write_image_atomic(root, "/etc/passwd.png", b"png").is_err());
    }

    #[test]
    fn extracts_base64_from_openrouter_chat_and_images_payloads() {
        // OpenRouter chat/completions format with message.images data URL
        let chat_payload = json!({
            "choices": [{
                "message": {
                    "images": [{
                        "image_url": {
                            "url": "data:image/png;base64,aGVsbG8="
                        }
                    }]
                }
            }]
        });
        let b64 = extract_image_base64(&chat_payload).unwrap();
        assert_eq!(b64, "aGVsbG8=");
        assert_eq!(decode_base64(&b64).unwrap(), b"hello");

        // Standard /images/generations format
        let std_payload = json!({
            "data": [{ "b64_json": "d29ybGQ=" }]
        });
        let b64_std = extract_image_base64(&std_payload).unwrap();
        assert_eq!(decode_base64(&b64_std).unwrap(), b"world");
    }
}
