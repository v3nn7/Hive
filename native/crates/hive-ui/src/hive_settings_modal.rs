// SPDX-License-Identifier: MPL-2.0
//! Centered obsidian + amber Hive Settings Modal.
//!
//! Security note: the OpenRouter API key is masked with `•` by default and is
//! never logged, printed, or emitted in `Debug` output.

use std::rc::Rc;

use gpui::{
    App, Div, FocusHandle, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px,
    rgb, rgba,
};
use hive_ai::{
    DEFAULT_BASE_URL, DEFAULT_MODEL, DEFAULT_OPENCODE_GO_BASE_URL, DEFAULT_OPENCODE_ZEN_BASE_URL,
};

use crate::hive_ai::{HiveAiState, MAX_SWARM_DRONES};

use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_AMBER_TINT, BG_CARD, BG_EDITOR, BG_HOVER, BG_INPUT,
    BG_SIDEBAR, BORDER, GREEN, GREEN_DIFF_BG, RED, RED_DIFF_BG, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// Default location shown in the modal footer for persisted AI settings.
const DEFAULT_SAVE_STATUS: &str = "Saved to ~/.hive/ai_config.json";
/// Placeholder 6-digit PIN shown when LAN collaboration hosting is inactive.
const PLACEHOLDER_PIN_IDLE: &str = "------";
/// Placeholder 6-digit PIN shown when LAN collaboration hosting is active.
const PLACEHOLDER_PIN_ACTIVE: &str = "482910";
/// Minimum allowed concurrent swarm drones.
const MIN_DRONES: u8 = 1;
/// Maximum allowed concurrent swarm drones.
const MAX_DRONES: u8 = MAX_SWARM_DRONES as u8;

/// Navigation section inside the centered Hive Settings Modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    AiOpenRouter,
    SwarmMemory,
    LanCollab,
    Keybindings,
}

impl SettingsSection {
    /// All sections in left-rail display order.
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::AiOpenRouter,
        Self::SwarmMemory,
        Self::LanCollab,
        Self::Keybindings,
    ];

    /// Display label for the navigation rail and section header.
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General & Theme",
            Self::AiOpenRouter => "AI Providers",
            Self::SwarmMemory => "Swarm & Memory",
            Self::LanCollab => "LAN Collab",
            Self::Keybindings => "Keybindings & Shortcuts",
        }
    }

    /// Short description shown under the active section heading.
    pub fn subtitle(self) -> &'static str {
        match self {
            Self::General => "Appearance, typography, density, and workspace startup preferences.",
            Self::AiOpenRouter => "AI provider credentials, endpoint, model, and prompt defaults.",
            Self::SwarmMemory => "Concurrent drone limits, .hive/memory storage, and diff safety guards.",
            Self::LanCollab => "Peer-to-peer LAN session hooks, join link, permissions, and rate limits.",
            Self::Keybindings => "Searchable reference of Hive keyboard shortcuts.",
        }
    }

    /// Stable element ID suffix for the navigation rail item.
    fn id_suffix(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::AiOpenRouter => "ai-openrouter",
            Self::SwarmMemory => "swarm-memory",
            Self::LanCollab => "lan-collab",
            Self::Keybindings => "keybindings",
        }
    }
}

/// Editable text input fields inside the `AI & OpenRouter` settings section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiInputField {
    ApiKey,
    BaseUrl,
    OpencodeApiKey,
    OpencodeBaseUrl,
    Model,
    SwarmModel,
    ImageModel,
    CliBinaryPath,
    CliModel,
    Temperature,
    SystemPrompt,
}

impl AiInputField {
    fn next(self) -> Self {
        match self {
            Self::ApiKey => Self::BaseUrl,
            Self::BaseUrl => Self::OpencodeApiKey,
            Self::OpencodeApiKey => Self::OpencodeBaseUrl,
            Self::OpencodeBaseUrl => Self::Model,
            Self::Model => Self::SwarmModel,
            Self::SwarmModel => Self::ImageModel,
            Self::ImageModel => Self::CliBinaryPath,
            Self::CliBinaryPath => Self::CliModel,
            Self::CliModel => Self::Temperature,
            Self::Temperature => Self::SystemPrompt,
            Self::SystemPrompt => Self::ApiKey,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::ApiKey => Self::SystemPrompt,
            Self::BaseUrl => Self::ApiKey,
            Self::OpencodeApiKey => Self::BaseUrl,
            Self::OpencodeBaseUrl => Self::OpencodeApiKey,
            Self::Model => Self::OpencodeBaseUrl,
            Self::SwarmModel => Self::Model,
            Self::ImageModel => Self::SwarmModel,
            Self::CliBinaryPath => Self::ImageModel,
            Self::CliModel => Self::CliBinaryPath,
            Self::Temperature => Self::CliModel,
            Self::SystemPrompt => Self::Temperature,
        }
    }
}

/// Interactive events emitted by `render_hive_settings_modal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsModalEvent {
    SelectSection(SettingsSection),
    Close,
    ResetDefaults,
    ToggleShowApiKey,
    ClearApiKey,
    ClearOpencodeApiKey,
    ClearOpencodeBaseUrl,
    SaveAi,
    TestConnection,
    ToggleAutoSync,
    ToggleConflictGuard,
    ToggleLanHost,
    CopyJoinLink,
    CopyJoinLinkValue(String),
    JoinLanFromClipboard,
    DisconnectLan,
    SearchKeybindings(String),
    SetAccentPreset(String),
    AdjustFontSize(i8),
    SetUiDensity(String),
    ToggleShowWelcome,
    ToggleAllowImageGen,
    ToggleTurboMode,
    SelectProvider(hive_ai::AiProvider),
    CheckAgyAuth,
    SignInAgy,
    FocusField(AiInputField),
    KeyInput {
        key: String,
        text: Option<String>,
        paste: Option<String>,
        shift: bool,
        ctrl: bool,
    },
}

/// UI state for the centered Hive Settings Modal.
#[derive(Clone, Debug)]
pub struct HiveSettingsModalState {
    pub open: bool,
    pub section: SettingsSection,
    pub active_field: Option<AiInputField>,
    pub api_key_visible: bool,
    pub max_drones: u8,
    pub memory_path: String,
    pub auto_sync_memory: bool,
    pub conflict_guard: bool,
    pub accent_preset: String,
    pub font_size: u8,
    pub ui_density: String,
    pub show_welcome: bool,
    pub lan_rate_limit: u32,
    pub shortcut_query: String,
    pub status_message: String,
    temp_draft: String,
    cursor: usize,
    sel_anchor: Option<usize>,
    clipboard_out: Option<String>,
    lan_hosting: bool,
    lan_pin: String,
    lan_runtime: std::sync::Arc<std::sync::Mutex<crate::hive_collab_runtime::LanCollabRuntime>>,
    focus_handle: Option<FocusHandle>,
    cli_status: std::sync::Arc<std::sync::Mutex<Option<hive_ai::CliStatus>>>,
    cli_probe_in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Default for HiveSettingsModalState {
    fn default() -> Self {
        Self {
            open: false,
            section: SettingsSection::General,
            active_field: Some(AiInputField::ApiKey),
            api_key_visible: false,
            max_drones: MAX_DRONES,
            memory_path: ".hive/memory".to_string(),
            auto_sync_memory: true,
            conflict_guard: true,
            accent_preset: "Amber".to_string(),
            font_size: 13,
            ui_density: "Compact".to_string(),
            show_welcome: true,
            temp_draft: String::new(),
            cursor: 0,
            sel_anchor: None,
            clipboard_out: None,
            lan_rate_limit: 30,
            shortcut_query: String::new(),
            status_message: DEFAULT_SAVE_STATUS.to_string(),
            lan_hosting: false,
            lan_pin: PLACEHOLDER_PIN_IDLE.to_string(),
            lan_runtime: std::sync::Arc::new(std::sync::Mutex::new(crate::hive_collab_runtime::LanCollabRuntime::default())),
            focus_handle: None,
            cli_status: std::sync::Arc::new(std::sync::Mutex::new(None)),
            cli_probe_in_flight: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

impl HiveSettingsModalState {
    /// Opens the modal directly on `section`.
    pub fn open_section(&mut self, section: SettingsSection) {
        self.open = true;
        self.section = section;
    }

    /// Closes the modal and re-masks the API key for safety.
    pub fn close(&mut self) {
        self.open = false;
        self.api_key_visible = false;
    }

    /// Attaches a GPUI `FocusHandle` so the modal can claim keyboard focus.
    pub fn set_focus_handle(&mut self, focus_handle: FocusHandle) {
        self.focus_handle = Some(focus_handle);
    }

    /// Focuses the modal's `FocusHandle` if one has been attached.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(handle) = &self.focus_handle {
            handle.focus(window, cx);
        }
    }

    /// Probes `agy` status on a background thread so switching providers or clicking
    /// `Check Auth` never blocks the GPUI UI thread.
    pub fn spawn_cli_probe(&self, binary_path: String) {
        use std::sync::atomic::Ordering;
        if self
            .cli_probe_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let status_slot = self.cli_status.clone();
        let in_flight = self.cli_probe_in_flight.clone();
        std::thread::spawn(move || {
            let status = hive_ai::probe_agy_status(&binary_path);
            if let Ok(mut guard) = status_slot.lock() {
                *guard = Some(status);
            }
            in_flight.store(false, Ordering::Release);
        });
    }

    /// Returns the active LAN join URI when hosting, or `None` when idle.
    pub fn join_link(&self) -> Option<String> {
        self.lan_runtime.lock().ok().and_then(|rt| rt.join_link.clone())
    }

    /// Consumes text produced by Ctrl+C / Ctrl+X inside a Settings text field.
    pub fn take_clipboard_write(&mut self) -> Option<String> {
        self.clipboard_out.take()
    }

    fn field_value<'a>(&'a self, field: AiInputField, hive_ai: &'a HiveAiState) -> &'a str {
        match field {
            AiInputField::ApiKey => &hive_ai.config.api_key,
            AiInputField::BaseUrl => &hive_ai.config.base_url,
            AiInputField::OpencodeApiKey => &hive_ai.config.opencode_api_key,
            AiInputField::OpencodeBaseUrl => &hive_ai.config.opencode_base_url,
            AiInputField::Model => &hive_ai.config.model,
            AiInputField::SwarmModel => &hive_ai.config.swarm_model,
            AiInputField::ImageModel => &hive_ai.config.image_model,
            AiInputField::CliBinaryPath => &hive_ai.config.cli_binary_path,
            AiInputField::CliModel => &hive_ai.config.cli_model,
            AiInputField::Temperature => &self.temp_draft,
            AiInputField::SystemPrompt => hive_ai::HIVE_SYSTEM_PROMPT,
        }
    }

    fn selection_range(&self, len: usize) -> Option<(usize, usize)> {
        let anchor = self.sel_anchor?.min(len);
        let cur = self.cursor.min(len);
        (anchor != cur).then(|| (anchor.min(cur), anchor.max(cur)))
    }

    /// Returns `true` when the LAN runtime is hosting or actively connecting/receiving events.
    pub fn is_lan_active(&self) -> bool {
        self.lan_runtime.lock().ok().is_some_and(|rt| rt.is_active())
    }

    /// Consumes a newly synced LAN workspace folder so the workbench can open it in Explorer.
    pub fn take_synced_workspace(&self) -> Option<(String, std::path::PathBuf, usize)> {
        self.lan_runtime
            .lock()
            .ok()
            .and_then(|mut rt| rt.synced_workspace.take())
    }

    /// Returns the number of currently authenticated LAN peers.
    pub fn lan_peer_count(&self) -> usize {
        self.lan_runtime.lock().ok().map_or(0, |rt| rt.peer_count())
    }

    /// Returns all remote peers' live presence snapshots (cursor line/column, active file, dimmed flag).
    pub fn all_remote_presences(&self) -> Vec<(hive_collab::PresenceUpdate, bool)> {
        self.lan_runtime
            .lock()
            .ok()
            .map(|rt| rt.all_remote_presences())
            .unwrap_or_default()
    }

    /// Returns the connected workspace label when this window is a LAN client.
    pub fn lan_connected_label(&self) -> Option<String> {
        self.lan_runtime
            .lock()
            .ok()
            .and_then(|rt| rt.connected_label().map(str::to_owned))
    }

    /// Returns `(hosting, connected_label, peer_count)` for status-bar display.
    pub fn lan_status_summary(&self) -> (bool, Option<String>, usize) {
        let Ok(rt) = self.lan_runtime.lock() else {
            return (false, None, 0);
        };
        (
            rt.is_hosting(),
            rt.connected_label().map(str::to_owned),
            rt.peer_count(),
        )
    }

    /// Broadcasts the active editor's live buffer text if it changed since the last send.
    pub fn sync_local_live_buffer(&self, relative_path: &str, content: &str) {
        if let Ok(mut rt) = self.lan_runtime.lock() {
            rt.broadcast_live_buffer_if_changed(relative_path, content);
        }
    }

    /// Broadcasts the active editor's cursor, selection, and viewport position (~25 Hz throttled).
    pub fn sync_local_presence(
        &self,
        relative_path: String,
        cursor_line: u32,
        cursor_col: u32,
        selections: Vec<hive_collab::SelectionRange>,
        viewport_top_line: u32,
    ) {
        if let Ok(mut rt) = self.lan_runtime.lock() {
            rt.broadcast_local_presence(
                relative_path,
                cursor_line,
                cursor_col,
                selections,
                viewport_top_line,
            );
        }
    }

    /// Drains remote live buffer edits waiting to be applied to open editor tabs.
    pub fn take_pending_live_edits(&self) -> Vec<(String, String)> {
        self.lan_runtime
            .lock()
            .ok()
            .map(|mut rt| rt.take_pending_live_edits())
            .unwrap_or_default()
    }

    /// Returns and clears whether Explorer needs a refresh after remote file/folder changes.
    pub fn take_explorer_dirty(&self) -> bool {
        self.lan_runtime
            .lock()
            .ok()
            .is_some_and(|mut rt| rt.take_explorer_dirty())
    }

    /// Returns owned snapshots of remote peer cursors/selections in `relative_path`.
    pub fn remote_presences_in_file(
        &self,
        relative_path: &str,
    ) -> Vec<(hive_collab::PresenceUpdate, bool)> {
        let Ok(rt) = self.lan_runtime.lock() else {
            return Vec::new();
        };
        let now = std::time::Instant::now();
        rt.remote_presences_in_file(relative_path)
            .into_iter()
            .map(|entry| (entry.update.clone(), entry.is_dimmed(now)))
            .collect()
    }

    /// Returns the latest unsaved remote live buffer text cached for `relative_path`, if any.
    pub fn remote_live_buffer(&self, relative_path: &str) -> Option<String> {
        self.lan_runtime
            .lock()
            .ok()
            .and_then(|rt| rt.live_buffer(relative_path).map(str::to_string))
    }

    /// Returns the real LAN status string when hosting or connected.
    pub fn poll_lan_events(&mut self) -> bool {
        let Ok(mut rt) = self.lan_runtime.lock() else {
            return false;
        };
        if self.open && self.section == SettingsSection::LanCollab {
            rt.ensure_discovery_running();
        }
        let changed = rt.poll_events();
        if changed {
            if let Some(msg) = &rt.last_status {
                self.status_message = msg.clone();
            }
            self.lan_hosting = rt.is_hosting();
            if let Some(pin) = &rt.pin {
                self.lan_pin = pin.clone();
            }
        }
        changed
    }

    /// Connects to a remote Hive LAN host using a `hive://<ip>:<port>?pin=<6-digit>` URI.
    pub fn join_lan_link(&mut self, link: String) {
        let display_name = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "Collaborator".to_string());
        let Ok(mut rt) = self.lan_runtime.lock() else {
            return;
        };
        match rt.join_host(link, display_name) {
            Ok(()) => {
                self.lan_hosting = false;
                self.status_message = rt
                    .last_status
                    .clone()
                    .unwrap_or_else(|| "Connecting to LAN host...".to_string());
            }
            Err(err) => {
                self.status_message = err;
            }
        }
    }

    /// Applies an event to modal and Hive AI state.
    ///
    /// Returns `true` when state changed and the workbench should repaint.
    pub fn apply_event(&mut self, event: SettingsModalEvent, hive_ai: &mut HiveAiState) -> bool {
        match event {
            SettingsModalEvent::SelectSection(section) => {
                if self.section == section {
                    return false;
                }
                self.section = section;
                true
            }
            SettingsModalEvent::Close => {
                if !self.open {
                    return false;
                }
                self.close();
                true
            }
            SettingsModalEvent::ResetDefaults => {
                let was_open = self.open;
                let current_section = self.section;
                let focus_handle = self.focus_handle.clone();
                *self = Self::default();
                self.open = was_open;
                self.section = current_section;
                self.focus_handle = focus_handle;
                self.max_drones = self.max_drones.clamp(MIN_DRONES, MAX_DRONES);
                self.status_message = "Reset to defaults".to_string();
                true
            }
            SettingsModalEvent::ToggleShowApiKey => {
                self.api_key_visible = !self.api_key_visible;
                true
            }
            SettingsModalEvent::ClearApiKey => {
                hive_ai.config.api_key.clear();
                hive_ai.test_status = None;
                self.api_key_visible = false;
                self.status_message = "API key cleared (click Save to persist)".to_string();
                true
            }
            SettingsModalEvent::ClearOpencodeApiKey => {
                hive_ai.config.opencode_api_key.clear();
                hive_ai.test_status = None;
                self.api_key_visible = false;
                self.status_message = "OpenCode API key cleared (click Save to persist)".to_string();
                true
            }
            SettingsModalEvent::ClearOpencodeBaseUrl => {
                hive_ai.config.opencode_base_url.clear();
                hive_ai.test_status = None;
                if self.active_field == Some(AiInputField::OpencodeBaseUrl) {
                    self.cursor = 0;
                    self.sel_anchor = None;
                }
                self.status_message =
                    "OpenCode Base URL reset to default (click Save to persist)".to_string();
                true
            }
            SettingsModalEvent::SaveAi => {
                self.max_drones = self.max_drones.clamp(MIN_DRONES, MAX_DRONES);
                let config = hive_ai.config.clone();
                match hive_ai.save_config(config) {
                    Ok(()) => {
                        self.status_message = DEFAULT_SAVE_STATUS.to_string();
                    }
                    Err(err) => {
                        self.status_message = err;
                    }
                }
                true
            }
            SettingsModalEvent::TestConnection => {
                hive_ai.start_test_connection(None);
                self.status_message =
                    format!("Testing {} connection...", hive_ai.config.provider.label());
                true
            }
            SettingsModalEvent::ToggleAutoSync => {
                self.auto_sync_memory = !self.auto_sync_memory;
                self.status_message = if self.auto_sync_memory {
                    "Memory auto-sync enabled".to_string()
                } else {
                    "Memory auto-sync paused".to_string()
                };
                true
            }
            SettingsModalEvent::ToggleConflictGuard => {
                self.conflict_guard = !self.conflict_guard;
                self.status_message = if self.conflict_guard {
                    "Diff conflict guard enabled".to_string()
                } else {
                    "Diff conflict guard disabled".to_string()
                };
                true
            }
            SettingsModalEvent::ToggleLanHost => {
                let Ok(mut rt) = self.lan_runtime.lock() else {
                    return false;
                };
                if rt.is_hosting() {
                    rt.stop();
                    self.lan_hosting = false;
                    self.lan_pin = PLACEHOLDER_PIN_IDLE.to_string();
                    self.status_message = "LAN Collab host stopped".to_string();
                } else {
                    let ws_root = hive_ai.workspace_root.clone();
                    let ws_name = ws_root
                        .as_deref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "hive-workspace".to_string());
                    match rt.start_host(ws_name, ws_root) {
                        Ok(link) => {
                            self.lan_hosting = true;
                            self.lan_pin = rt
                                .pin
                                .clone()
                                .unwrap_or_else(|| PLACEHOLDER_PIN_ACTIVE.to_string());
                            self.status_message = format!("Hosting LAN session: {link}");
                        }
                        Err(err) => {
                            self.lan_hosting = false;
                            self.status_message = err;
                        }
                    }
                }
                true
            }
            SettingsModalEvent::JoinLanFromClipboard => {
                // Handled with OS clipboard in workbench.rs
                true
            }
            SettingsModalEvent::DisconnectLan => {
                if let Ok(mut rt) = self.lan_runtime.lock() {
                    rt.stop();
                }
                self.lan_hosting = false;
                self.lan_pin = PLACEHOLDER_PIN_IDLE.to_string();
                self.status_message = "LAN Collab disconnected".to_string();
                true
            }
            SettingsModalEvent::CopyJoinLink => {
                self.status_message = if let Some(link) = self.join_link() {
                    format!("Copied to clipboard: {link}")
                } else {
                    "Start LAN host to generate a join link".to_string()
                };
                true
            }
            SettingsModalEvent::CopyJoinLinkValue(link) => {
                self.status_message = format!("Copied to clipboard: {link}");
                true
            }
            SettingsModalEvent::SearchKeybindings(query) => {
                if self.shortcut_query == query {
                    return false;
                }
                self.shortcut_query = query;
                true
            }
            SettingsModalEvent::SetAccentPreset(preset) => {
                self.accent_preset = preset.clone();
                self.status_message = format!("Accent preset set to {preset}");
                true
            }
            SettingsModalEvent::AdjustFontSize(delta) => {
                let next = (self.font_size as i16 + delta as i16).clamp(10, 24) as u8;
                self.font_size = next;
                self.status_message = format!("Editor font size set to {next}px");
                true
            }
            SettingsModalEvent::SetUiDensity(density) => {
                self.ui_density = density.clone();
                self.status_message = format!("UI density set to {density}");
                true
            }
            SettingsModalEvent::ToggleShowWelcome => {
                self.show_welcome = !self.show_welcome;
                self.status_message = if self.show_welcome {
                    "Welcome screen enabled".to_string()
                } else {
                    "Welcome screen disabled".to_string()
                };
                true
            }
            SettingsModalEvent::ToggleAllowImageGen => {
                hive_ai.config.allow_image_generation = !hive_ai.config.allow_image_generation;
                self.status_message = if hive_ai.config.allow_image_generation {
                    "Image generation tool enabled".to_string()
                } else {
                    "Image generation tool disabled".to_string()
                };
                true
            }
            SettingsModalEvent::ToggleTurboMode => {
                hive_ai.config.turbo_mode = !hive_ai.config.turbo_mode;
                let _ = hive_ai.save_config(hive_ai.config.clone());
                self.status_message = if hive_ai.config.turbo_mode {
                    "Turbo Mode ON (auto-approve delete_file & commands)".to_string()
                } else {
                    "Turbo Mode OFF (confirm destructive actions)".to_string()
                };
                true
            }
            SettingsModalEvent::SelectProvider(provider) => {
                hive_ai.config.provider = provider;
                let _ = hive_ai.save_config(hive_ai.config.clone());
                if provider == hive_ai::AiProvider::CliBridge {
                    let cached = self.cli_status.lock().ok().and_then(|g| g.clone());
                    if cached.is_none() {
                        self.spawn_cli_probe(hive_ai.config.cli_binary_path.clone());
                        self.status_message = "Checking Antigravity CLI (agy)...".to_string();
                        return true;
                    }
                }
                self.status_message = format!("Active AI provider: {}", provider.label());
                true
            }
            SettingsModalEvent::CheckAgyAuth => {
                self.spawn_cli_probe(hive_ai.config.cli_binary_path.clone());
                self.status_message = "Checking Antigravity CLI (agy)...".to_string();
                true
            }
            SettingsModalEvent::SignInAgy => {
                match hive_ai::launch_agy_login(&hive_ai.config.cli_binary_path) {
                    Ok(()) => self.status_message = "Launched agy login in a terminal window".to_string(),
                    Err(err) => self.status_message = err,
                }
                true
            }
            SettingsModalEvent::FocusField(field) => {
                self.active_field = Some(field);
                let len = self.field_value(field, hive_ai).chars().count();
                self.cursor = len;
                self.sel_anchor = None;
                true
            }
            SettingsModalEvent::KeyInput {
                key,
                text,
                paste,
                shift,
                ctrl,
            } => {
                let Some(field) = self.active_field else {
                    return false;
                };
                if key == "tab" {
                    let next = if shift { field.prev() } else { field.next() };
                    self.active_field = Some(next);
                    self.cursor = self.field_value(next, hive_ai).chars().count();
                    self.sel_anchor = None;
                    return true;
                }
                if key == "enter" && field != AiInputField::SystemPrompt {
                    let config = hive_ai.config.clone();
                    match hive_ai.save_config(config) {
                        Ok(()) => self.status_message = DEFAULT_SAVE_STATUS.to_string(),
                        Err(err) => self.status_message = err,
                    }
                    return true;
                }
                if field == AiInputField::SystemPrompt {
                    self.status_message = "System Prompt is locked and cannot be edited".to_string();
                    return true;
                }

                let mut cursor = self.cursor;
                let mut sel_anchor = self.sel_anchor;
                let mut clipboard_out: Option<String> = None;
                let mut changed = false;

                let char_to_byte = |s: &str, ci: usize| -> usize {
                    s.char_indices().nth(ci).map_or(s.len(), |(b, _)| b)
                };
                let delete_sel = |s: &mut String, cur: &mut usize, anc: &mut Option<usize>| -> bool {
                    if let Some(a) = *anc {
                        let len = s.chars().count();
                        let (lo, hi) = (a.min(*cur).min(len), a.max(*cur).min(len));
                        if lo != hi {
                            let lo_b = char_to_byte(s, lo);
                            let hi_b = char_to_byte(s, hi);
                            s.replace_range(lo_b..hi_b, "");
                            *cur = lo;
                            *anc = None;
                            return true;
                        }
                        *anc = None;
                    }
                    false
                };

                {
                    let target: &mut String = match field {
                        AiInputField::ApiKey => &mut hive_ai.config.api_key,
                        AiInputField::BaseUrl => &mut hive_ai.config.base_url,
                        AiInputField::OpencodeApiKey => &mut hive_ai.config.opencode_api_key,
                        AiInputField::OpencodeBaseUrl => &mut hive_ai.config.opencode_base_url,
                        AiInputField::Model => &mut hive_ai.config.model,
                        AiInputField::SwarmModel => &mut hive_ai.config.swarm_model,
                        AiInputField::ImageModel => &mut hive_ai.config.image_model,
                        AiInputField::CliBinaryPath => &mut hive_ai.config.cli_binary_path,
                        AiInputField::CliModel => &mut hive_ai.config.cli_model,
                        AiInputField::Temperature => &mut self.temp_draft,
                        AiInputField::SystemPrompt => unreachable!(),
                    };
                    let len = target.chars().count();
                    cursor = cursor.min(len);
                    if let Some(a) = sel_anchor {
                        sel_anchor = Some(a.min(len));
                    }

                    if ctrl && key == "a" {
                        sel_anchor = Some(0);
                        cursor = len;
                    } else if ctrl && key == "c" {
                        if let Some(a) = sel_anchor {
                            let (lo, hi) = (a.min(cursor), a.max(cursor));
                            if lo != hi {
                                clipboard_out = Some(target[char_to_byte(target, lo)..char_to_byte(target, hi)].to_string());
                            }
                        } else if !target.is_empty() {
                            clipboard_out = Some(target.clone());
                        }
                    } else if ctrl && key == "x" {
                        if let Some(a) = sel_anchor {
                            let (lo, hi) = (a.min(cursor), a.max(cursor));
                            if lo != hi {
                                let lo_b = char_to_byte(target, lo);
                                let hi_b = char_to_byte(target, hi);
                                clipboard_out = Some(target[lo_b..hi_b].to_string());
                                target.replace_range(lo_b..hi_b, "");
                                cursor = lo;
                                sel_anchor = None;
                                changed = true;
                            }
                        } else if !target.is_empty() {
                            clipboard_out = Some(std::mem::take(target));
                            cursor = 0;
                            sel_anchor = None;
                            changed = true;
                        }
                    } else if let Some(pasted) = paste {
                        let clean: String = pasted.lines().collect::<Vec<_>>().join("");
                        let clean = clean.trim_matches('\r');
                        if !clean.is_empty() {
                            delete_sel(target, &mut cursor, &mut sel_anchor);
                            let ins_b = char_to_byte(target, cursor);
                            target.insert_str(ins_b, clean);
                            cursor += clean.chars().count();
                            changed = true;
                        }
                    } else if key == "left" {
                        if shift && sel_anchor.is_none() {
                            sel_anchor = Some(cursor);
                        }
                        if !shift && sel_anchor.is_some() {
                            let a = sel_anchor.take().unwrap_or(cursor);
                            cursor = a.min(cursor);
                        } else if cursor > 0 {
                            cursor -= 1;
                        }
                    } else if key == "right" {
                        if shift && sel_anchor.is_none() {
                            sel_anchor = Some(cursor);
                        }
                        if !shift && sel_anchor.is_some() {
                            let a = sel_anchor.take().unwrap_or(cursor);
                            cursor = a.max(cursor);
                        } else if cursor < len {
                            cursor += 1;
                        }
                    } else if key == "home" {
                        if shift && sel_anchor.is_none() {
                            sel_anchor = Some(cursor);
                        } else if !shift {
                            sel_anchor = None;
                        }
                        cursor = 0;
                    } else if key == "end" {
                        if shift && sel_anchor.is_none() {
                            sel_anchor = Some(cursor);
                        } else if !shift {
                            sel_anchor = None;
                        }
                        cursor = len;
                    } else if key == "backspace" {
                        if delete_sel(target, &mut cursor, &mut sel_anchor) {
                            changed = true;
                        } else if cursor > 0 {
                            let next_cur = if ctrl {
                                let chars: Vec<char> = target.chars().collect();
                                let mut i = cursor;
                                while i > 0 && chars[i - 1].is_whitespace() {
                                    i -= 1;
                                }
                                while i > 0 && !chars[i - 1].is_whitespace() && chars[i - 1] != '/' && chars[i - 1] != '-' {
                                    i -= 1;
                                }
                                if i == cursor { cursor - 1 } else { i }
                            } else {
                                cursor - 1
                            };
                            let lo_b = char_to_byte(target, next_cur);
                            let hi_b = char_to_byte(target, cursor);
                            target.replace_range(lo_b..hi_b, "");
                            cursor = next_cur;
                            changed = true;
                        }
                    } else if key == "delete" {
                        if delete_sel(target, &mut cursor, &mut sel_anchor) {
                            changed = true;
                        } else if cursor < len {
                            let lo_b = char_to_byte(target, cursor);
                            let hi_b = char_to_byte(target, cursor + 1);
                            target.replace_range(lo_b..hi_b, "");
                            changed = true;
                        }
                    } else if let Some(ch) = text
                        && !ch.is_empty()
                        && !ch.chars().all(|c| c.is_control())
                    {
                        delete_sel(target, &mut cursor, &mut sel_anchor);
                        let ins_b = char_to_byte(target, cursor);
                        target.insert_str(ins_b, &ch);
                        cursor += ch.chars().count();
                        changed = true;
                    }
                }

                self.cursor = cursor;
                self.sel_anchor = sel_anchor;
                if let Some(out) = clipboard_out {
                    self.clipboard_out = Some(out);
                }

                if changed && field == AiInputField::Temperature {
                    let t = self.temp_draft.trim();
                    hive_ai.config.temperature = if t.is_empty() {
                        None
                    } else {
                        t.parse::<f32>().ok().map(|v| v.clamp(0.0, 2.0))
                    };
                }
                if changed {
                    self.status_message = "Unsaved changes (click Save AI Config or press Enter)".to_string();
                }
                changed
            }
        }
    }
}

type EventHandler = Rc<dyn Fn(SettingsModalEvent, &mut Window, &mut App) + 'static>;

/// Renders the centered obsidian + amber Hive Settings Modal overlay.
///
/// Clicking the dark backdrop outside the modal emits `SettingsModalEvent::Close`.
pub fn render_hive_settings_modal(
    modal: &HiveSettingsModalState,
    hive_ai: &HiveAiState,
    on_event: impl Fn(SettingsModalEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    if !modal.open {
        return div();
    }

    let handler: EventHandler = Rc::new(on_event);
    let close_backdrop = handler.clone();
    let focus_handle = modal.focus_handle.clone();
    let key_handler = handler.clone();

    let mut modal_card = div()
        .id("hive-settings-modal-dialog")
        .w(px(860.))
        .h(px(560.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(rgb(BG_SIDEBAR))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(10.))
        .shadow_lg()
        .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
            let ks = &event.keystroke;
            let key = ks.key.to_lowercase();
            let mods = ks.modifiers;
            if key == "escape" && !mods.control && !mods.platform && !mods.alt {
                cx.stop_propagation();
                key_handler(SettingsModalEvent::Close, window, cx);
                return;
            }
            let is_paste = (mods.control || mods.platform) && !mods.alt && key == "v";
            let paste = if is_paste {
                cx.read_from_clipboard().and_then(|item| item.text())
            } else {
                None
            };
            if is_paste || key == "backspace" || key == "enter" || key == "tab" || (ks.key_char.is_some() && !mods.control && !mods.platform && !mods.alt) {
                cx.stop_propagation();
                key_handler(
                    SettingsModalEvent::KeyInput {
                        key,
                        text: ks.key_char.clone(),
                        paste,
                        shift: mods.shift,
                        ctrl: mods.control || mods.platform,
                    },
                    window,
                    cx,
                );
            }
        });
    if let Some(handle) = &focus_handle {
        modal_card = modal_card.track_focus(handle);
    }
    let modal_card = modal_card
        .on_any_mouse_down(move |_, window, cx| {
            if let Some(handle) = &focus_handle {
                handle.focus(window, cx);
            }
            cx.stop_propagation();
        })
        .child(render_header(modal.section, &handler))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .child(render_nav_rail(modal.section, &handler))
                .child(render_content_pane(modal, hive_ai, &handler)),
        )
        .child(render_footer(modal, &handler));

    let backdrop = div()
        .id("hive-settings-modal-backdrop")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x0000008c))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            close_backdrop(SettingsModalEvent::Close, window, cx);
        })
        .child(modal_card);

    div().absolute().inset_0().child(backdrop)
}

fn render_header(active: SettingsSection, on_event: &EventHandler) -> Div {
    let close_cb = on_event.clone();
    div()
        .h(px(52.))
        .px(px(18.))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .bg(rgb(BG_SIDEBAR))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(rgb(AMBER)))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child("Hive Settings"),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_DIM))
                        .child(format!("· {}", active.label())),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(rgb(BG_CARD))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(10.))
                        .text_color(rgb(TEXT_DIM))
                        .child("Esc"),
                )
                .child(
                    div()
                        .id("hive-settings-modal-close")
                        .w(px(26.))
                        .h(px(26.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(16.))
                        .text_color(rgb(TEXT_MUTED))
                        .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            close_cb(SettingsModalEvent::Close, window, cx);
                        })
                        .child("×"),
                ),
        )
}

fn render_nav_rail(active: SettingsSection, on_event: &EventHandler) -> Div {
    let mut rail = div()
        .w(px(216.))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .py(px(10.))
        .bg(rgb(BG_SIDEBAR))
        .border_r_1()
        .border_color(rgb(BORDER));

    for section in SettingsSection::ALL {
        let is_active = section == active;
        let select_cb = on_event.clone();
        let item_id = SharedString::from(format!("hive-settings-nav-{}", section.id_suffix()));

        let indicator = div()
            .w(px(2.))
            .h(px(20.))
            .rounded(px(1.))
            .bg(if is_active { rgb(AMBER) } else { rgba(0x00000000) });

        let item = div()
            .id(item_id)
            .w_full()
            .h(px(34.))
            .pr(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .bg(if is_active { rgb(BG_AMBER_TINT) } else { rgb(BG_SIDEBAR) })
            .hover(|s| s.bg(if is_active { rgb(BG_AMBER_TINT) } else { rgb(BG_HOVER) }))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                select_cb(SettingsModalEvent::SelectSection(section), window, cx);
            })
            .child(indicator)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(if is_active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if is_active { rgb(TEXT_PRIMARY) } else { rgb(TEXT_MUTED) })
                    .child(section.label()),
            );

        rail = rail.child(item);
    }

    rail
}

fn render_content_pane(
    modal: &HiveSettingsModalState,
    hive_ai: &HiveAiState,
    on_event: &EventHandler,
) -> gpui::Stateful<Div> {
    let body = match modal.section {
        SettingsSection::General => render_general_section(modal, on_event),
        SettingsSection::AiOpenRouter => render_ai_section(modal, hive_ai, on_event),
        SettingsSection::SwarmMemory => render_swarm_section(modal, hive_ai, on_event),
        SettingsSection::LanCollab => render_lan_section(modal, on_event),
        SettingsSection::Keybindings => render_keybindings_section(modal, on_event),
    };

    div()
        .id("hive-settings-modal-content")
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_y_scroll()
        .bg(rgb(BG_SIDEBAR))
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .pb(px(8.))
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(modal.section.label()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT_MUTED))
                        .child(modal.section.subtitle()),
                ),
        )
        .child(body)
}

fn render_general_section(modal: &HiveSettingsModalState, on_event: &EventHandler) -> Div {
    let presets = [
        ("Amber", AMBER),
        ("Emerald", GREEN),
        ("Sky", 0x38bdf8),
        ("Violet", 0xa78bfa),
    ];
    let mut preset_row = div().flex().flex_row().flex_wrap().gap(px(6.));
    for (name, color) in presets {
        let active = modal.accent_preset == name;
        let cb = on_event.clone();
        let label = name.to_string();
        preset_row = preset_row.child(
            div()
                .id(SharedString::from(format!("hive-settings-accent-{}", name.to_lowercase())))
                .px(px(9.))
                .py(px(4.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if active { color } else { BORDER }))
                .bg(rgb(if active { BG_AMBER_TINT } else { BG_INPUT }))
                .hover(|s| s.bg(rgb(BG_HOVER)))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .text_size(px(11.5))
                .text_color(rgb(if active { TEXT_PRIMARY } else { TEXT_MUTED }))
                .on_mouse_down(MouseButton::Left, move |_, w, c| {
                    cb(SettingsModalEvent::SetAccentPreset(label.clone()), w, c);
                })
                .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(rgb(color)))
                .child(name),
        );
    }

    let theme_card = settings_card("Theme & Accent")
        .child(kv_row("Surface Palette", "Obsidian (#0d0e11 / #111317 / #16191f)", true))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(px(11.)).text_color(rgb(TEXT_MUTED)).child("Accent Preset"))
                .child(preset_row),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .pt(px(4.))
                .child(swatch_chip("Editor", BG_EDITOR))
                .child(swatch_chip("Sidebar", BG_SIDEBAR))
                .child(swatch_chip("Card", BG_CARD))
                .child(swatch_chip("Border", BORDER))
                .child(swatch_chip("Amber", AMBER)),
        );

    let dec_cb = on_event.clone();
    let inc_cb = on_event.clone();
    let font_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(div().text_size(px(11.5)).text_color(rgb(TEXT_MUTED)).child("Editor Font Size"))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(action_button("hive-settings-font-dec", "−", false, move |w, c| {
                    dec_cb(SettingsModalEvent::AdjustFontSize(-1), w, c);
                }))
                .child(
                    div()
                        .min_w(px(44.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(format!("{}px", modal.font_size)),
                )
                .child(action_button("hive-settings-font-inc", "+", false, move |w, c| {
                    inc_cb(SettingsModalEvent::AdjustFontSize(1), w, c);
                })),
        );

    let mut density_pills = div().flex().flex_row().gap(px(6.));
    for density in ["Compact", "Default", "Comfortable"] {
        let active = modal.ui_density == density;
        let cb = on_event.clone();
        let label = density.to_string();
        density_pills = density_pills.child(
            div()
                .id(SharedString::from(format!("hive-settings-density-{}", density.to_lowercase())))
                .px(px(8.))
                .py(px(3.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if active { AMBER } else { BORDER }))
                .bg(rgb(if active { BG_AMBER_TINT } else { BG_INPUT }))
                .hover(|s| s.bg(rgb(BG_HOVER)))
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(rgb(if active { AMBER_BRIGHT } else { TEXT_MUTED }))
                .on_mouse_down(MouseButton::Left, move |_, w, c| {
                    cb(SettingsModalEvent::SetUiDensity(label.clone()), w, c);
                })
                .child(density),
        );
    }
    let density_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(div().text_size(px(11.5)).text_color(rgb(TEXT_MUTED)).child("UI Density"))
        .child(density_pills);

    let welcome_cb = on_event.clone();
    let welcome_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(div().text_size(px(11.5)).text_color(rgb(TEXT_MUTED)).child("Show Welcome Screen"))
        .child(action_button(
            "hive-settings-welcome-toggle",
            if modal.show_welcome { "Enabled" } else { "Disabled" },
            modal.show_welcome,
            move |w, c| welcome_cb(SettingsModalEvent::ToggleShowWelcome, w, c),
        ));

    let typography_card = settings_card("Typography & Layout")
        .child(font_row)
        .child(density_row)
        .child(welcome_row);

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(theme_card)
        .child(typography_card)
}

fn render_ai_section(
    modal: &HiveSettingsModalState,
    hive_ai: &HiveAiState,
    on_event: &EventHandler,
) -> Div {
    let api_key = hive_ai.config.api_key.trim();
    let fingerprint = hive_collab::key_fingerprint(api_key);
    let has_key = !api_key.is_empty();

    let displayed_key = if !has_key {
        "Not configured".to_string()
    } else if modal.api_key_visible {
        api_key.to_string()
    } else {
        "•".repeat(api_key.chars().count().clamp(12, 36))
    };

    let fingerprint_badge = div()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(999.))
        .border_1()
        .border_color(if has_key { rgb(GREEN) } else { rgb(BORDER) })
        .bg(if has_key { rgb(GREEN_DIFF_BG) } else { rgb(BG_INPUT) })
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if has_key { rgb(GREEN) } else { rgb(TEXT_DIM) })
        .child(fingerprint);

    let paste_cb = on_event.clone();
    let toggle_key_cb = on_event.clone();
    let clear_key_cb = on_event.clone();
    let save_cb = on_event.clone();
    let test_cb = on_event.clone();

    let focus_api_cb = on_event.clone();
    let api_focused = modal.active_field == Some(AiInputField::ApiKey);
    let key_card = settings_card("OpenRouter API Key")
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .child("Key Fingerprint"),
                )
                .child(fingerprint_badge),
        )
        .child(
            div()
                .id("hive-settings-ai-key-input")
                .w_full()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .bg(rgb(BG_INPUT))
                .border_1()
                .border_color(rgb(if api_focused { AMBER } else { BORDER }))
                .hover(|s| s.border_color(rgb(if api_focused { AMBER_BRIGHT } else { TEXT_DIM })))
                .cursor_text()
                .text_size(px(12.))
                .text_color(if has_key { rgb(TEXT_PRIMARY) } else { rgb(TEXT_DIM) })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    focus_api_cb(SettingsModalEvent::FocusField(AiInputField::ApiKey), window, cx);
                })
                .child(if !has_key && api_focused {
                    "Paste or type sk-or-v1-... (Ctrl+V)".to_string()
                } else {
                    displayed_key
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(action_button(
                    "hive-settings-ai-paste-key",
                    "Paste",
                    false,
                    move |window, cx| {
                        let paste = cx.read_from_clipboard().and_then(|item| item.text());
                        paste_cb(
                            SettingsModalEvent::KeyInput {
                                key: "v".to_string(),
                                text: None,
                                paste,
                                shift: false,
                                ctrl: false,
                            },
                            window,
                            cx,
                        );
                    },
                ))
                .child(action_button(
                    "hive-settings-ai-toggle-key",
                    if modal.api_key_visible { "Hide Key" } else { "Show Key" },
                    false,
                    move |window, cx| toggle_key_cb(SettingsModalEvent::ToggleShowApiKey, window, cx),
                ))
                .child(action_button(
                    "hive-settings-ai-clear-key",
                    "Clear Key",
                    false,
                    move |window, cx| clear_key_cb(SettingsModalEvent::ClearApiKey, window, cx),
                ))
                .child(action_button(
                    "hive-settings-ai-save",
                    "Save AI Config",
                    true,
                    move |window, cx| save_cb(SettingsModalEvent::SaveAi, window, cx),
                ))
                .child(action_button(
                    "hive-settings-ai-test",
                    "Test Connection",
                    false,
                    move |window, cx| test_cb(SettingsModalEvent::TestConnection, window, cx),
                )),
        );

    let endpoint_input = |id: &'static str, label: &'static str, value: String, placeholder: &'static str, field: AiInputField, multiline: bool| {
        let focused = modal.active_field == Some(field);
        let is_empty = value.is_empty();
        let cb = on_event.clone();
        let mut box_el = div()
            .id(id)
            .w_full()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(rgb(BG_INPUT))
            .border_1()
            .border_color(rgb(if focused { AMBER } else { BORDER }))
            .hover(|s| s.border_color(rgb(if focused { AMBER_BRIGHT } else { TEXT_DIM })))
            .cursor_text()
            .text_size(px(12.))
            .text_color(rgb(if is_empty { TEXT_DIM } else { TEXT_PRIMARY }))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cb(SettingsModalEvent::FocusField(field), window, cx);
            });
        if is_empty {
            box_el = box_el.child(if focused {
                format!("|{placeholder}")
            } else {
                placeholder.to_string()
            });
        } else if focused {
            let chars: Vec<char> = value.chars().collect();
            let len = chars.len();
            let cur = modal.cursor.min(len);
            if let Some((lo, hi)) = modal.selection_range(len) {
                let before: String = chars[..lo].iter().collect();
                let selected: String = chars[lo..hi].iter().collect();
                let after: String = chars[hi..].iter().collect();
                box_el = box_el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(before)
                        .child(
                            div()
                                .bg(rgb(BG_AMBER_TINT))
                                .text_color(rgb(AMBER_BRIGHT))
                                .child(selected),
                        )
                        .child(after),
                );
            } else {
                let before: String = chars[..cur].iter().collect();
                let after: String = chars[cur..].iter().collect();
                box_el = box_el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(before)
                        .child(div().w(px(1.5)).h(px(14.)).bg(rgb(AMBER_BRIGHT)))
                        .child(after),
                );
            }
        } else {
            box_el = box_el.child(value);
        }
        if multiline {
            box_el = box_el.min_h(px(48.));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().text_size(px(11.)).text_color(rgb(TEXT_MUTED)).child(label))
            .child(box_el)
    };

    let endpoint_card = settings_card("Endpoint & Model")
        .child(endpoint_input(
            "hive-settings-ai-base-url",
            "Base URL",
            hive_ai.config.base_url.clone(),
            DEFAULT_BASE_URL,
            AiInputField::BaseUrl,
            false,
        ))
        .child(endpoint_input(
            "hive-settings-ai-model",
            "Single / Orchestrator Model ID",
            hive_ai.config.model.clone(),
            DEFAULT_MODEL,
            AiInputField::Model,
            false,
        ))
        .child(endpoint_input(
            "hive-settings-ai-swarm-model",
            "Swarm / Drone Model ID",
            hive_ai.config.swarm_model.clone(),
            hive_ai::DEFAULT_SWARM_MODEL,
            AiInputField::SwarmModel,
            false,
        ))
        .child(endpoint_input(
            "hive-settings-ai-image-model",
            "Image Model ID (OpenRouter)",
            hive_ai.config.image_model.clone(),
            "e.g. google/gemini-2.5-flash-image-preview",
            AiInputField::ImageModel,
            false,
        ))
        .child({
            let toggle_img_cb = on_event.clone();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT_MUTED))
                        .child("Allow agent to generate images"),
                )
                .child(action_button(
                    "hive-settings-allow-image-gen",
                    if hive_ai.config.allow_image_generation { "Enabled" } else { "Disabled" },
                    hive_ai.config.allow_image_generation,
                    move |w, c| toggle_img_cb(SettingsModalEvent::ToggleAllowImageGen, w, c),
                ))
        })
        .child({
            let toggle_turbo_cb = on_event.clone();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT_MUTED))
                        .child("Turbo Mode (auto-approve delete_file & commands)"),
                )
                .child(action_button(
                    "hive-settings-turbo-mode",
                    if hive_ai.config.turbo_mode { "ON" } else { "OFF" },
                    hive_ai.config.turbo_mode,
                    move |w, c| toggle_turbo_cb(SettingsModalEvent::ToggleTurboMode, w, c),
                ))
        })
        .child(endpoint_input(
            "hive-settings-ai-temp",
            "Temperature (0.0 – 2.0, empty = model default)",
            if modal.active_field == Some(AiInputField::Temperature) || !modal.temp_draft.is_empty() {
                modal.temp_draft.clone()
            } else {
                hive_ai.config.temperature.map(|t| format!("{t:.2}")).unwrap_or_default()
            },
            "Model default",
            AiInputField::Temperature,
            false,
        ))
        .child(
            div()
                .id("hive-settings-ai-system-prompt")
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(TEXT_MUTED))
                                .child("System Prompt"),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(rgb(BG_AMBER_TINT))
                                .border_1()
                                .border_color(rgb(AMBER_BRIGHT))
                                .text_size(px(10.))
                                .text_color(rgb(AMBER_BRIGHT))
                                .child("Locked"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(6.))
                        .bg(rgb(BG_EDITOR))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_DIM))
                        .child(hive_ai::HIVE_SYSTEM_PROMPT),
                ),
        );

    let mut provider_row = div().flex().flex_row().flex_wrap().gap(px(6.));
    for provider in hive_ai::AiProvider::ALL {
        let active = hive_ai.config.provider == provider;
        let cb = on_event.clone();
        provider_row = provider_row.child(
            div()
                .id(SharedString::from(format!("hive-settings-provider-{}", provider.label())))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(if active { AMBER } else { BORDER }))
                .bg(rgb(if active { AMBER } else { BG_INPUT }))
                .text_size(px(11.5))
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(rgb(if active { AMBER_INK } else { TEXT_MUTED }))
                .cursor_pointer()
                .hover(|s| {
                    if active {
                        s.bg(rgb(AMBER_BRIGHT))
                    } else {
                        s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY))
                    }
                })
                .on_mouse_down(MouseButton::Left, move |_, w, c| {
                    cb(SettingsModalEvent::SelectProvider(provider), w, c);
                })
                .child(provider.label()),
        );
    }
    let provider_card = settings_card("AI Provider").child(provider_row);

    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(provider_card);

    if hive_ai.config.provider == hive_ai::AiProvider::CliBridge {
        let probing = modal
            .cli_probe_in_flight
            .load(std::sync::atomic::Ordering::Acquire);
        let cli_status = modal.cli_status.lock().ok().and_then(|g| g.clone());
        let (badge_color, badge_bg) = if probing && cli_status.is_none() {
            (AMBER_BRIGHT, BG_AMBER_TINT)
        } else {
            match cli_status.as_ref().unwrap_or(&hive_ai::CliStatus::NotInstalled) {
                hive_ai::CliStatus::InstalledSignedIn { .. } => (GREEN, GREEN_DIFF_BG),
                hive_ai::CliStatus::InstalledNeedsLogin { .. } => (AMBER_BRIGHT, BG_AMBER_TINT),
                hive_ai::CliStatus::NotInstalled => (RED, RED_DIFF_BG),
            }
        };
        let cli_badge_label = if probing && cli_status.is_none() {
            "Checking...".to_string()
        } else {
            cli_status
                .as_ref()
                .map(hive_ai::CliStatus::badge_label)
                .unwrap_or_else(|| "Click Check Auth".to_string())
        };
        let check_cb = on_event.clone();
        let login_cb = on_event.clone();
        let save_cli_cb = on_event.clone();
        let cli_card = settings_card("Antigravity CLI (agy)")
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(px(11.)).text_color(rgb(TEXT_MUTED)).child("CLI Status"))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(999.))
                            .border_1()
                            .border_color(rgb(badge_color))
                            .bg(rgb(badge_bg))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(badge_color))
                            .child(cli_badge_label),
                    ),
            )
            .child(endpoint_input(
                "hive-settings-cli-bin",
                "Binary Path Override (blank = auto-detect agy / %LOCALAPPDATA%\\agy\\bin\\agy.exe)",
                hive_ai.config.cli_binary_path.clone(),
                "agy",
                AiInputField::CliBinaryPath,
                false,
            ))
            .child(endpoint_input(
                "hive-settings-cli-model",
                "Model Override (--model, blank = agy default)",
                hive_ai.config.cli_model.clone(),
                "Default agy model",
                AiInputField::CliModel,
                false,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(action_button("hive-settings-cli-check", "Check Auth", false, move |w, c| {
                        check_cb(SettingsModalEvent::CheckAgyAuth, w, c);
                    }))
                    .child(action_button("hive-settings-cli-login", "Sign In (agy login)", true, move |w, c| {
                        login_cb(SettingsModalEvent::SignInAgy, w, c);
                    }))
                    .child(action_button("hive-settings-cli-save", "Save", false, move |w, c| {
                        save_cli_cb(SettingsModalEvent::SaveAi, w, c);
                    })),
            );
        column = column.child(cli_card);
    } else if matches!(
        hive_ai.config.provider,
        hive_ai::AiProvider::OpencodeZen | hive_ai::AiProvider::OpencodeGo
    ) {
        let is_go = hive_ai.config.provider == hive_ai::AiProvider::OpencodeGo;
        let default_url = if is_go {
            DEFAULT_OPENCODE_GO_BASE_URL
        } else {
            DEFAULT_OPENCODE_ZEN_BASE_URL
        };
        let effective_url = hive_ai.config.effective_base_url();
        let status_prefix = if is_go {
            "OpenCode Go Plan"
        } else {
            "OpenCode Zen API"
        };
        let raw_oc_key = hive_ai.config.opencode_api_key.trim();
        let has_effective_key = !hive_ai.config.effective_api_key().trim().is_empty();
        let key_badge_label = if has_effective_key {
            "Key set"
        } else {
            "Missing key"
        };
        let (key_badge_color, key_badge_bg) = if has_effective_key {
            (GREEN, GREEN_DIFF_BG)
        } else {
            (AMBER_BRIGHT, BG_AMBER_TINT)
        };

        let oc_key_focused = modal.active_field == Some(AiInputField::OpencodeApiKey);
        let oc_display_value = if raw_oc_key.is_empty() {
            String::new()
        } else if modal.api_key_visible {
            raw_oc_key.to_string()
        } else {
            "•".repeat(raw_oc_key.chars().count())
        };
        let focus_oc_key_cb = on_event.clone();
        let mut oc_key_box = div()
            .id("hive-settings-opencode-key-input")
            .w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(6.))
            .bg(rgb(BG_INPUT))
            .border_1()
            .border_color(rgb(if oc_key_focused { AMBER } else { BORDER }))
            .hover(|s| s.border_color(rgb(if oc_key_focused { AMBER_BRIGHT } else { TEXT_DIM })))
            .cursor_text()
            .text_size(px(12.))
            .text_color(rgb(if oc_display_value.is_empty() {
                TEXT_DIM
            } else {
                TEXT_PRIMARY
            }))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_oc_key_cb(
                    SettingsModalEvent::FocusField(AiInputField::OpencodeApiKey),
                    window,
                    cx,
                );
            });
        if oc_display_value.is_empty() {
            oc_key_box = oc_key_box.child(if oc_key_focused {
                "|Paste or type OpenCode API key (Ctrl+V)"
            } else {
                "Not configured (or set OPENCODE_API_KEY)"
            });
        } else if oc_key_focused {
            let chars: Vec<char> = oc_display_value.chars().collect();
            let len = chars.len();
            let cur = modal.cursor.min(len);
            if let Some((lo, hi)) = modal.selection_range(len) {
                let before: String = chars[..lo].iter().collect();
                let selected: String = chars[lo..hi].iter().collect();
                let after: String = chars[hi..].iter().collect();
                oc_key_box = oc_key_box.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(before)
                        .child(
                            div()
                                .bg(rgb(BG_AMBER_TINT))
                                .text_color(rgb(AMBER_BRIGHT))
                                .child(selected),
                        )
                        .child(after),
                );
            } else {
                let before: String = chars[..cur].iter().collect();
                let after: String = chars[cur..].iter().collect();
                oc_key_box = oc_key_box.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(before)
                        .child(div().w(px(1.5)).h(px(14.)).bg(rgb(AMBER_BRIGHT)))
                        .child(after),
                );
            }
        } else {
            oc_key_box = oc_key_box.child(oc_display_value);
        }

        let oc_paste_cb = on_event.clone();
        let oc_toggle_key_cb = on_event.clone();
        let oc_clear_key_cb = on_event.clone();
        let oc_save_cb = on_event.clone();
        let oc_test_cb = on_event.clone();
        let oc_default_url_cb = on_event.clone();
        let oc_card_title = if is_go { "OpenCode Go" } else { "OpenCode Zen" };

        let opencode_card = settings_card(oc_card_title)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(999.))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(BG_INPUT))
                            .text_size(px(10.5))
                            .text_color(rgb(TEXT_MUTED))
                            .child(format!("{status_prefix} · {effective_url}")),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(999.))
                            .border_1()
                            .border_color(rgb(key_badge_color))
                            .bg(rgb(key_badge_bg))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(key_badge_color))
                            .child(key_badge_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(TEXT_MUTED))
                            .child("OpenCode API Key"),
                    )
                    .child(oc_key_box),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(rgb(TEXT_DIM))
                    .child(
                        "If left blank, Hive falls back to the OPENCODE_API_KEY environment variable.",
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(action_button(
                        "hive-settings-opencode-paste-key",
                        "Paste",
                        false,
                        move |window, cx| {
                            let paste = cx.read_from_clipboard().and_then(|item| item.text());
                            oc_paste_cb(
                                SettingsModalEvent::KeyInput {
                                    key: "v".to_string(),
                                    text: None,
                                    paste,
                                    shift: false,
                                    ctrl: false,
                                },
                                window,
                                cx,
                            );
                        },
                    ))
                    .child(action_button(
                        "hive-settings-opencode-toggle-key",
                        if modal.api_key_visible {
                            "Hide Key"
                        } else {
                            "Show Key"
                        },
                        false,
                        move |window, cx| {
                            oc_toggle_key_cb(SettingsModalEvent::ToggleShowApiKey, window, cx)
                        },
                    ))
                    .child(action_button(
                        "hive-settings-opencode-clear-key",
                        "Clear Key",
                        false,
                        move |window, cx| {
                            oc_clear_key_cb(SettingsModalEvent::ClearOpencodeApiKey, window, cx)
                        },
                    ))
                    .child(action_button(
                        "hive-settings-opencode-save",
                        "Save AI Config",
                        true,
                        move |window, cx| oc_save_cb(SettingsModalEvent::SaveAi, window, cx),
                    ))
                    .child(action_button(
                        "hive-settings-opencode-test",
                        "Test Connection",
                        false,
                        move |window, cx| {
                            oc_test_cb(SettingsModalEvent::TestConnection, window, cx)
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(endpoint_input(
                        "hive-settings-opencode-base-url",
                        "Base URL Override (blank = default)",
                        hive_ai.config.opencode_base_url.clone(),
                        default_url,
                        AiInputField::OpencodeBaseUrl,
                        false,
                    ))
                    .child(
                        div().flex().flex_row().justify_end().child(action_button(
                            "hive-settings-opencode-default-url",
                            "Use Default",
                            false,
                            move |window, cx| {
                                oc_default_url_cb(
                                    SettingsModalEvent::ClearOpencodeBaseUrl,
                                    window,
                                    cx,
                                )
                            },
                        )),
                    ),
            )
            .child(endpoint_input(
                "hive-settings-opencode-model",
                "Single / Orchestrator Model ID",
                hive_ai.config.model.clone(),
                DEFAULT_MODEL,
                AiInputField::Model,
                false,
            ))
            .child(endpoint_input(
                "hive-settings-opencode-swarm-model",
                "Swarm / Drone Model ID",
                hive_ai.config.swarm_model.clone(),
                hive_ai::DEFAULT_SWARM_MODEL,
                AiInputField::SwarmModel,
                false,
            ));
        column = column.child(opencode_card);
    } else {
        column = column.child(key_card).child(endpoint_card);
    }

    if let Some(result) = &hive_ai.test_status {
        let (ok, text) = match result {
            Ok(msg) => (true, format!("Connection verified: {msg}")),
            Err(err) => (false, format!("Connection failed: {err}")),
        };
        column = column.child(
            div()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(if ok { rgb(GREEN) } else { rgb(RED) })
                .bg(if ok { rgb(GREEN_DIFF_BG) } else { rgb(RED_DIFF_BG) })
                .text_size(px(11.5))
                .text_color(if ok { rgb(GREEN) } else { rgb(RED) })
                .child(text),
        );
    }

    column
}

fn render_swarm_section(
    modal: &HiveSettingsModalState,
    hive_ai: &HiveAiState,
    on_event: &EventHandler,
) -> Div {
    let clamped_drones = modal.max_drones.clamp(MIN_DRONES, MAX_DRONES);
    let fill_ratio = f32::from(clamped_drones) / f32::from(MAX_DRONES);
    let sync_cb = on_event.clone();
    let guard_cb = on_event.clone();

    let drones_card = settings_card("Swarm Concurrency")
        .child(kv_row(
            "Max Concurrent Drones",
            &format!("{clamped_drones} / {MAX_DRONES}"),
            true,
        ))
        .child(
            div()
                .w_full()
                .h(px(6.))
                .rounded_full()
                .bg(rgb(BG_INPUT))
                .border_1()
                .border_color(rgb(BORDER))
                .overflow_hidden()
                .child(div().h_full().w(px(360. * fill_ratio)).bg(rgb(AMBER))),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(TEXT_DIM))
                .child("Range: 1–60 parallel drone slots in the Hive Swarm coordinator."),
        );

    let memory_card = settings_card("Memory Graph & Safety")
        .child(kv_row("Memory Directory", &modal.memory_path, false))
        .child(kv_row("Discovered Notes", &format!("{} markdown files", hive_ai.memory_nodes.len()), false))
        .child(toggle_row(
            "hive-settings-toggle-autosync",
            "Auto-Sync Memory",
            "Automatically reload .hive/memory/*.md nodes on workspace change.",
            modal.auto_sync_memory,
            move |window, cx| sync_cb(SettingsModalEvent::ToggleAutoSync, window, cx),
        ))
        .child(toggle_row(
            "hive-settings-toggle-conflict-guard",
            "Diff Conflict Guard",
            "Warn before applying overlapping inline drone diffs to the same file.",
            modal.conflict_guard,
            move |window, cx| guard_cb(SettingsModalEvent::ToggleConflictGuard, window, cx),
        ));

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(drones_card)
        .child(memory_card)
}

fn render_lan_section(modal: &HiveSettingsModalState, on_event: &EventHandler) -> Div {
    let host_cb = on_event.clone();
    let copy_cb = on_event.clone();

    let (join_links, discovered_hosts) = modal
        .lan_runtime
        .lock()
        .ok()
        .map(|rt| (rt.join_links.clone(), rt.discovered_hosts.clone()))
        .unwrap_or_default();
    let mut status_card = settings_card("Host / Join Status")
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(8.))
                                .h(px(8.))
                                .rounded_full()
                                .bg(if modal.lan_hosting { rgb(GREEN) } else { rgb(TEXT_DIM) }),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .child(if modal.lan_hosting {
                                    "Hosting LAN Session"
                                } else {
                                    "Offline — Not Hosting"
                                }),
                        ),
                )
                .child(action_button(
                    "hive-settings-lan-toggle",
                    if modal.lan_hosting { "Stop Host" } else { "Start Host" },
                    !modal.lan_hosting,
                    move |window, cx| host_cb(SettingsModalEvent::ToggleLanHost, window, cx),
                )),
        )
        .child(kv_row("6-Digit Session PIN", &modal.lan_pin, modal.lan_hosting));

    if join_links.is_empty() {
        status_card = status_card.child(kv_row("Join Link", "Start host to generate", false));
    } else {
        for (idx, (label, url)) in join_links.iter().enumerate() {
            let copy_val_cb = on_event.clone();
            let url_clone = url.clone();
            let is_vpn = label.contains("VPN") || label == "Tailscale" || label == "Hamachi";
            status_card = status_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(rgb(if is_vpn { AMBER_BRIGHT } else { TEXT_MUTED }))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{label}: {url}")),
                    )
                    .child(action_button(
                        SharedString::from(format!("hive-settings-lan-copy-{idx}")),
                        "Copy",
                        is_vpn,
                        move |window, cx| {
                            copy_val_cb(SettingsModalEvent::CopyJoinLinkValue(url_clone.clone()), window, cx);
                        },
                    )),
            );
        }
    }

    let status_card = status_card.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pt(px(4.))
            .child({
                let join_cb = on_event.clone();
                action_button(
                    "hive-settings-lan-join",
                    "Join from Clipboard",
                    false,
                    move |window, cx| join_cb(SettingsModalEvent::JoinLanFromClipboard, window, cx),
                )
            })
            .child(action_button(
                "hive-settings-lan-copy",
                "Copy Join Link",
                false,
                move |window, cx| copy_cb(SettingsModalEvent::CopyJoinLink, window, cx),
            )),
    );

    let mut hosts_card = settings_card("Discovered Active Hosts");
    if discovered_hosts.is_empty() {
        hosts_card = hosts_card.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(TEXT_DIM))
                .child("Scanning LAN / VPN via mDNS (_hive-collab._udp.local.)..."),
        );
    } else {
        for (idx, host) in discovered_hosts.iter().enumerate() {
            let copy_addr_cb = on_event.clone();
            let addr_text = format!("hive://{}:{}?pin=", host.addr.ip(), host.addr.port());
            hosts_card = hosts_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(rgb(TEXT_PRIMARY))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{} · {}", host.workspace_name, host.addr)),
                    )
                    .child(action_button(
                        SharedString::from(format!("hive-settings-lan-host-{idx}")),
                        "Copy URI",
                        false,
                        move |window, cx| {
                            copy_addr_cb(SettingsModalEvent::CopyJoinLinkValue(addr_text.clone()), window, cx);
                        },
                    )),
            );
        }
    }

    let mut peers_card = settings_card("Connected Peers");
    if let Some(status) = modal.lan_runtime.lock().ok().and_then(|rt| rt.last_status.clone()) {
        peers_card = peers_card.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(TEXT_MUTED))
                .child(status),
        );
    }
    let peers_list = modal
        .lan_runtime
        .lock()
        .ok()
        .map(|rt| rt.peers.clone())
        .unwrap_or_default();
    if peers_list.is_empty() {
        peers_card = peers_card.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(TEXT_DIM))
                .child("No peers connected yet."),
        );
    } else {
        for peer in &peers_list {
            peers_card = peers_card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(rgb(peer.color_rgb)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(format!("{} ({})", peer.display_name, peer.peer_id)),
                    ),
            );
        }
    }

    let policy_card = settings_card("Per-Peer Permissions & Rate Limit")
        .child(kv_row("Default Permissions", "Read · Presence · Diff Review", false))
        .child(kv_row("AI Proxy Key Isolation", "Host-only (API key never sent to peers)", true))
        .child(kv_row("Rate Limit", &format!("{} req/min per peer", modal.lan_rate_limit), false));

    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(status_card)
        .child(hosts_card)
        .child(peers_card)
        .child(policy_card)
}

fn render_keybindings_section(modal: &HiveSettingsModalState, on_event: &EventHandler) -> Div {
    const SHORTCUTS: &[(&str, &str)] = &[
        ("Open Hive Settings", "Ctrl+,"),
        ("Toggle Hive AI Sidebar", "Ctrl+Shift+A"),
        ("Open Swarm Coordinator", "Ctrl+Shift+S"),
        ("Toggle Memory Graph Panel", "Ctrl+Shift+M"),
        ("Send Prompt / Dispatch Swarm", "Ctrl+Enter"),
        ("Close Modal / Cancel Stream", "Esc"),
        ("Open Keyboard Shortcuts", "Ctrl+K Ctrl+S"),
        ("Quick Open File", "Ctrl+P"),
    ];

    let query = modal.shortcut_query.trim().to_lowercase();
    let clear_cb = on_event.clone();

    let search_bar = div()
        .w_full()
        .px(px(10.))
        .py(px(7.))
        .rounded(px(6.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(if query.is_empty() { rgb(BORDER) } else { rgb(AMBER) })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.))
                .text_color(if query.is_empty() { rgb(TEXT_DIM) } else { rgb(TEXT_PRIMARY) })
                .child(if query.is_empty() {
                    "Filter Hive shortcuts...".to_string()
                } else {
                    modal.shortcut_query.clone()
                }),
        )
        .when(!query.is_empty(), |el| {
            el.child(action_button(
                "hive-settings-kb-clear",
                "Clear",
                false,
                move |window, cx| {
                    clear_cb(SettingsModalEvent::SearchKeybindings(String::new()), window, cx);
                },
            ))
        });

    let mut list = settings_card("Hive Shortcuts");
    let mut matched = 0usize;
    for (command, keys) in SHORTCUTS {
        if !query.is_empty()
            && !command.to_lowercase().contains(&query)
            && !keys.to_lowercase().contains(&query)
        {
            continue;
        }
        matched += 1;
        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(div().text_size(px(12.)).text_color(rgb(TEXT_PRIMARY)).child(*command))
                .child(
                    div()
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(rgb(BG_INPUT))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(AMBER_BRIGHT))
                        .child(*keys),
                ),
        );
    }

    if matched == 0 {
        list = list.child(
            div()
                .py(px(8.))
                .text_size(px(12.))
                .text_color(rgb(TEXT_DIM))
                .child(format!("No shortcuts match \"{}\"", modal.shortcut_query)),
        );
    }

    div().flex().flex_col().gap(px(12.)).child(search_bar).child(list)
}

fn render_footer(modal: &HiveSettingsModalState, on_event: &EventHandler) -> Div {
    let reset_cb = on_event.clone();
    let done_cb = on_event.clone();

    div()
        .h(px(48.))
        .px(px(18.))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .bg(rgb(BG_CARD))
        .border_t_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(GREEN)))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT_MUTED))
                        .child(modal.status_message.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(action_button(
                    "hive-settings-reset-defaults",
                    "Reset Defaults",
                    false,
                    move |window, cx| reset_cb(SettingsModalEvent::ResetDefaults, window, cx),
                ))
                .child(
                    div()
                        .id("hive-settings-done")
                        .px(px(14.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .bg(rgb(AMBER))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(AMBER_INK))
                        .hover(|s| s.bg(rgb(AMBER_BRIGHT)))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            done_cb(SettingsModalEvent::Close, window, cx);
                        })
                        .child("Done"),
                ),
        )
}

fn settings_card(title: &'static str) -> Div {
    div()
        .w_full()
        .p(px(14.))
        .rounded(px(8.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_PRIMARY))
                .child(title),
        )
}

fn kv_row(label: &str, value: &str, accent: bool) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(rgb(TEXT_MUTED))
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(if accent { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(if accent { rgb(AMBER_BRIGHT) } else { rgb(TEXT_PRIMARY) })
                .child(value.to_string()),
        )
}

fn swatch_chip(label: &'static str, color: u32) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(4.))
        .rounded(px(5.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .w(px(10.))
                .h(px(10.))
                .rounded(px(3.))
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(color)),
        )
        .child(div().text_size(px(10.5)).text_color(rgb(TEXT_MUTED)).child(label))
}

fn action_button(
    id: impl Into<SharedString>,
    label: &'static str,
    primary_tint: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id.into())
        .px(px(10.))
        .py(px(5.))
        .rounded(px(6.))
        .cursor_pointer()
        .border_1()
        .border_color(if primary_tint { rgb(AMBER) } else { rgb(BORDER) })
        .bg(if primary_tint { rgb(BG_AMBER_TINT) } else { rgb(BG_INPUT) })
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if primary_tint { rgb(AMBER_BRIGHT) } else { rgb(TEXT_PRIMARY) })
        .hover(|s| s.bg(rgb(BG_HOVER)))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(label)
}

fn toggle_row(
    id: &'static str,
    label: &'static str,
    description: &'static str,
    enabled: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(4.))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.)).text_color(rgb(TEXT_PRIMARY)).child(label))
                .child(div().text_size(px(11.)).text_color(rgb(TEXT_DIM)).child(description)),
        )
        .child(
            div()
                .w(px(34.))
                .h(px(18.))
                .rounded_full()
                .p(px(2.))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .when(!enabled, |el| el.justify_start())
                .bg(if enabled { rgb(AMBER) } else { rgb(BG_INPUT) })
                .border_1()
                .border_color(if enabled { rgb(AMBER) } else { rgb(BORDER) })
                .child(
                    div()
                        .w(px(12.))
                        .h(px(12.))
                        .rounded_full()
                        .bg(if enabled { rgb(AMBER_INK) } else { rgb(TEXT_MUTED) }),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_section_and_close_update_visibility_and_masking() {
        let mut modal = HiveSettingsModalState::default();
        assert!(!modal.open);

        modal.open_section(SettingsSection::AiOpenRouter);
        assert!(modal.open);
        assert_eq!(modal.section, SettingsSection::AiOpenRouter);

        modal.api_key_visible = true;
        modal.close();
        assert!(!modal.open);
        assert!(!modal.api_key_visible);
    }

    #[test]
    fn apply_event_handles_toggles_search_and_reset() {
        let mut modal = HiveSettingsModalState::default();
        let mut hive_ai = HiveAiState::default();

        modal.open_section(SettingsSection::SwarmMemory);
        assert!(modal.apply_event(SettingsModalEvent::ToggleAutoSync, &mut hive_ai));
        assert!(!modal.auto_sync_memory);

        assert!(modal.apply_event(SettingsModalEvent::ToggleConflictGuard, &mut hive_ai));
        assert!(!modal.conflict_guard);

        assert!(modal.apply_event(SettingsModalEvent::ToggleLanHost, &mut hive_ai));
        assert!(modal.lan_hosting);

        assert!(modal.apply_event(SettingsModalEvent::SearchKeybindings("swarm".to_string()), &mut hive_ai));
        assert_eq!(modal.shortcut_query, "swarm");

        assert!(modal.apply_event(SettingsModalEvent::ResetDefaults, &mut hive_ai));
        assert!(modal.open);
        assert_eq!(modal.section, SettingsSection::SwarmMemory);
        assert!(modal.auto_sync_memory);
        assert!(modal.conflict_guard);
        assert!(!modal.lan_hosting);
        assert_eq!(modal.max_drones, MAX_DRONES);
    }
}
