// SPDX-License-Identifier: MPL-2.0

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_OPENCODE_ZEN_BASE_URL: &str = "https://opencode.ai/zen/v1";
pub const DEFAULT_OPENCODE_GO_BASE_URL: &str = "https://opencode.ai/zen/go/v1";
pub const DEFAULT_MODEL: &str = "google/gemini-helium";
pub const DEFAULT_SWARM_MODEL: &str = "mistralai/mistral-5-nano";

fn default_base_url() -> String {
    DEFAULT_BASE_URL.to_string()
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn default_swarm_model() -> String {
    DEFAULT_SWARM_MODEL.to_string()
}

fn default_true() -> bool {
    true
}

/// Selectable AI provider backend persisted in `~/.hive/ai_config.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    OpenRouter,
    OpenAiCompatible,
    #[serde(rename = "opencode_zen")]
    OpencodeZen,
    #[serde(rename = "opencode_go")]
    OpencodeGo,
    CliBridge,
}

impl AiProvider {
    pub const ALL: [Self; 5] = [
        Self::OpenRouter,
        Self::OpenAiCompatible,
        Self::OpencodeZen,
        Self::OpencodeGo,
        Self::CliBridge,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::OpenAiCompatible => "OpenAI-Compatible",
            Self::OpencodeZen => "OpenCode Zen",
            Self::OpencodeGo => "OpenCode Go",
            Self::CliBridge => "Antigravity CLI (agy)",
        }
    }
}

/// Persistent user configuration for Hive AI stored at `~/.hive/ai_config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiConfig {
    /// Active provider backend (missing field in legacy configs defaults to `openrouter`).
    #[serde(default)]
    pub provider: AiProvider,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    /// Optional API key override for OpenCode Zen / Go (falls back to `api_key`, then `OPENCODE_API_KEY`).
    #[serde(default)]
    pub opencode_api_key: String,
    /// Optional base URL override for OpenCode Zen / Go.
    #[serde(default)]
    pub opencode_base_url: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_swarm_model")]
    pub swarm_model: String,
    /// OpenRouter model ID used by the `generate_image` agent tool.
    #[serde(default)]
    pub image_model: String,
    /// Allows agents in Single/Swarm mode to invoke `generate_image`.
    #[serde(default = "default_true")]
    pub allow_image_generation: bool,
    /// Optional binary path override for `cli_bridge` (`agy`). Empty = auto-detect.
    #[serde(default)]
    pub cli_binary_path: String,
    /// Optional `--model` override for `cli_bridge` (`agy`).
    #[serde(default)]
    pub cli_model: String,
    /// Optional extra whitespace-delimited CLI arguments for `cli_bridge`.
    #[serde(default)]
    pub cli_extra_args: String,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub attach_active_file: bool,
    /// When enabled, agents bypass confirmation prompts for `delete_file` and risky `run_command`.
    #[serde(default)]
    pub turbo_mode: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::OpenRouter,
            api_key: String::new(),
            base_url: default_base_url(),
            opencode_api_key: String::new(),
            opencode_base_url: String::new(),
            model: default_model(),
            swarm_model: default_swarm_model(),
            image_model: String::new(),
            allow_image_generation: true,
            cli_binary_path: String::new(),
            cli_model: String::new(),
            cli_extra_args: String::new(),
            system_prompt: None,
            temperature: None,
            attach_active_file: false,
            turbo_mode: false,
        }
    }
}

impl AiConfig {
    /// Returns `true` when `generate_image` is enabled and an image model is configured.
    pub fn image_generation_enabled(&self) -> bool {
        self.allow_image_generation && !self.image_model.trim().is_empty()
    }

    /// Returns the configured Swarm/Drone model, falling back to `model` if empty.
    pub fn effective_swarm_model(&self) -> &str {
        let trimmed = self.swarm_model.trim();
        if trimmed.is_empty() {
            self.model.trim()
        } else {
            trimmed
        }
    }
    /// Returns a display-safe masked representation of the API key.
    pub fn masked_api_key(&self) -> String {
        let key = self.api_key.trim();
        if key.is_empty() {
            return String::new();
        }
        let chars: Vec<char> = key.chars().collect();
        if chars.len() <= 8 {
            return "••••".to_string();
        }
        let prefix: String = chars[..4].iter().collect();
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        format!("{prefix}…{suffix}")
    }

    /// Returns `base_url` without trailing slashes.
    pub fn trimmed_base_url(&self) -> &str {
        self.base_url.trim().trim_end_matches('/')
    }

    /// Resolves the active API key for the selected provider.
    ///
    /// For `OpencodeZen` and `OpencodeGo`, checks `opencode_api_key`, then `api_key`,
    /// and finally the `OPENCODE_API_KEY` environment variable.
    pub fn effective_api_key(&self) -> String {
        let env_key = match self.provider {
            AiProvider::OpencodeZen | AiProvider::OpencodeGo => {
                std::env::var("OPENCODE_API_KEY").ok()
            }
            _ => None,
        };
        self.effective_api_key_with_env(env_key.as_deref())
    }

    pub(crate) fn effective_api_key_with_env(&self, env_key: Option<&str>) -> String {
        match self.provider {
            AiProvider::OpencodeZen | AiProvider::OpencodeGo => {
                let opencode_key = self.opencode_api_key.trim();
                if !opencode_key.is_empty() {
                    return opencode_key.to_string();
                }
                let fallback_key = self.api_key.trim();
                if !fallback_key.is_empty() {
                    return fallback_key.to_string();
                }
                env_key.map(str::trim).unwrap_or_default().to_string()
            }
            AiProvider::OpenRouter | AiProvider::OpenAiCompatible | AiProvider::CliBridge => {
                self.api_key.trim().to_string()
            }
        }
    }

    /// Resolves the active base URL (without trailing slashes) for the selected provider.
    pub fn effective_base_url(&self) -> String {
        match self.provider {
            AiProvider::OpencodeZen => {
                let trimmed = self.opencode_base_url.trim().trim_end_matches('/');
                if trimmed.is_empty() {
                    DEFAULT_OPENCODE_ZEN_BASE_URL.to_string()
                } else {
                    trimmed.to_string()
                }
            }
            AiProvider::OpencodeGo => {
                let trimmed = self.opencode_base_url.trim().trim_end_matches('/');
                if trimmed.is_empty() {
                    DEFAULT_OPENCODE_GO_BASE_URL.to_string()
                } else {
                    trimmed.to_string()
                }
            }
            AiProvider::OpenRouter | AiProvider::OpenAiCompatible | AiProvider::CliBridge => {
                self.trimmed_base_url().to_string()
            }
        }
    }
}

/// Resolves `~/.hive/ai_config.json` using `HOME` or `USERPROFILE`.
pub fn config_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".hive").join("ai_config.json")
}

/// Loads [`AiConfig`] from [`config_path`], returning [`AiConfig::default`] if missing or invalid.
pub fn load_config() -> AiConfig {
    let path = config_path();
    load_config_from(&path).unwrap_or_default()
}

/// Loads [`AiConfig`] from an explicit file path.
pub fn load_config_from(path: &Path) -> Result<AiConfig> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read AI config from {}", path.display()))?;
    let mut cfg: AiConfig = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse AI config JSON at {}", path.display()))?;
    if cfg.base_url.trim().is_empty() {
        cfg.base_url = default_base_url();
    }
    if cfg.model.trim().is_empty() {
        cfg.model = default_model();
    }
    Ok(cfg)
}

/// Saves [`AiConfig`] as pretty JSON to [`config_path`], creating `~/.hive` if needed.
pub fn save_config(config: &AiConfig) -> Result<PathBuf> {
    let path = config_path();
    save_config_to(&path, config)?;
    Ok(path)
}

/// Saves [`AiConfig`] as pretty JSON to an explicit file path, creating parent directories if needed.
pub fn save_config_to(path: &Path, config: &AiConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create config dir {}", parent.display()))?;
        }
    }
    let json = serde_json::to_string_pretty(config).context("failed to serialize AI config")?;
    fs::write(path, format!("{json}\n"))
        .with_context(|| format!("failed to write AI config to {}", path.display()))?;
    Ok(())
}
