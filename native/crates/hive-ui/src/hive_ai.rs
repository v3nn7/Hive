// SPDX-License-Identifier: MPL-2.0
//! Workbench state and background runtime bridge for the Hive AI panel.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use hive_ai::{
    AiConfig, CancelHandle, ChatMessage, ChatRole, OpenRouterClient, StreamEvent, TokenUsage,
    load_config, save_config,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::oneshot;

/// Maximum number of concurrent swarm drone slots shown in the Hive UI.
pub const MAX_SWARM_DRONES: usize = 60;

/// Active mode tab in the Hive AI right sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HiveAiTab {
    #[default]
    Single,
    Swarm,
    MemoryGraph,
}

/// Sub-tab inside the Hive AI Swarm view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwarmSection {
    #[default]
    Overview,
    Board,
    Members,
    Graph,
}

/// Lifecycle state for a single drone slot in the 60-slot swarm grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DroneStatus {
    #[default]
    Idle,
    Running,
    Editing,
    Done,
    Failed,
}

/// One drone slot inside the Hive Swarm coordinator view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroneSlot {
    pub id: u8,
    pub role: String,
    pub file: Option<String>,
    pub added: u32,
    pub removed: u32,
    pub progress: u8,
    pub status: DroneStatus,
}

/// Status badge kind for a swarm activity line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Pass,
    Ok,
    Progress,
    Fail,
    Info,
}

/// A compact activity entry displayed inside the Swarm view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwarmActivityLine {
    pub drone_id: Option<u8>,
    pub tag: String,
    pub text: String,
    pub kind: ActivityKind,
}

/// Line classification inside an inline drone diff overlay card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

/// Inline proposed change card shown above/inside the center editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineDroneDiff {
    pub drone_id: u8,
    pub role: String,
    pub relative_time: String,
    pub file_path: String,
    pub lines: Vec<(DiffLineKind, String)>,
}

/// A Markdown memory note discovered under `.hive/memory/*.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryNode {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub links: Vec<String>,
}

/// A message rendered in the Hive AI conversation view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayMessage {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    pub streaming: bool,
    pub tokens: Option<TokenUsage>,
}

/// Optional snapshot of the active editor file attached to a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveFileContext {
    pub path: String,
    pub content: String,
    pub selection: Option<String>,
}

/// Shared lazy multi-threaded Tokio runtime so HTTP SSE streaming never blocks GPUI's main thread.
fn ai_runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("hive-ai-rt")
            .enable_all()
            .build()
            .expect("failed to initialize Hive AI background tokio runtime")
    })
}

/// Persistent UI state for the Hive AI right sidebar panel.
pub struct HiveAiState {
    pub config: AiConfig,
    pub active_tab: HiveAiTab,
    pub settings_open: bool,
    pub messages: Vec<DisplayMessage>,
    pub draft: String,
    pub is_streaming: bool,
    pub status_text: String,
    pub last_usage: Option<TokenUsage>,
    pub attach_active_file: bool,
    pub attach_memory_context: bool,
    pub memory_graph_open: bool,
    pub memory_graph_maximized: bool,
    pub drones_expanded: bool,
    pub swarm_section: SwarmSection,
    pub swarm_dispatch_id: u32,
    pub swarm_task: String,
    pub drones: Vec<DroneSlot>,
    pub swarm_activity: Vec<SwarmActivityLine>,
    pub inline_diff: Option<InlineDroneDiff>,
    pub memory_nodes: Vec<MemoryNode>,
    pub improve_loop: crate::hive_loop::LoopState,
    pub cancel_handle: Option<CancelHandle>,
    pub workspace_root: Option<PathBuf>,
    pub current_chat_id: Option<String>,
    pub chat_history: Vec<crate::hive_chat_history::ChatSessionSummary>,
    pub history_open: bool,
    pub test_status: Option<Result<String, String>>,
    next_message_id: u64,
    active_message_id: Option<u64>,
    active_stream_rx: Option<UnboundedReceiver<StreamEvent>>,
    active_drone_streams: Vec<(u8, CancelHandle, UnboundedReceiver<StreamEvent>)>,
    test_rx: Option<oneshot::Receiver<Result<String, String>>>,
    client: Option<OpenRouterClient>,
}

impl Default for HiveAiState {
    fn default() -> Self {
        Self::new()
    }
}

impl HiveAiState {
    /// Creates a new `HiveAiState`, loading `~/.hive/ai_config.json` (or defaults if missing).
    pub fn new() -> Self {
        let config = load_config();
        let attach_active_file = config.attach_active_file;
        let (client, status_text) = match OpenRouterClient::new() {
            Ok(client) => (Some(client), "Ready".to_string()),
            Err(err) => (None, format!("HTTP client error: {err}")),
        };
        let drones = (1..=MAX_SWARM_DRONES as u8)
            .map(|id| DroneSlot {
                id,
                role: format!("Worker #{id:02}"),
                file: None,
                added: 0,
                removed: 0,
                progress: 0,
                status: DroneStatus::Idle,
            })
            .collect();
        let memory_nodes = std::env::current_dir()
            .ok()
            .map(|cwd| scan_memory_nodes(&cwd))
            .unwrap_or_default();
        let chat_history = crate::hive_chat_history::chats_dir()
            .map(|dir| crate::hive_chat_history::list_sessions_from(&dir))
            .unwrap_or_default();
        Self {
            config,
            active_tab: HiveAiTab::Single,
            settings_open: false,
            messages: Vec::new(),
            draft: String::new(),
            is_streaming: false,
            status_text,
            last_usage: None,
            attach_active_file,
            attach_memory_context: false,
            memory_graph_open: false,
            memory_graph_maximized: false,
            drones_expanded: false,
            swarm_section: SwarmSection::Overview,
            swarm_dispatch_id: 0,
            swarm_task: String::new(),
            drones,
            swarm_activity: Vec::new(),
            inline_diff: None,
            memory_nodes,
            improve_loop: crate::hive_loop::LoopState::new(),
            cancel_handle: None,
            workspace_root: None,
            current_chat_id: None,
            chat_history,
            history_open: false,
            test_status: None,
            next_message_id: 1,
            active_message_id: None,
            active_stream_rx: None,
            active_drone_streams: Vec::new(),
            test_rx: None,
            client,
        }
    }

    /// Returns true when the active provider has an API key configured.
    pub fn is_openrouter_connected(&self) -> bool {
        !self.config.effective_api_key().trim().is_empty()
            && matches!(self.test_status, None | Some(Ok(_)))
    }

    /// Returns `(running_or_editing, done, failed)` counts across all 60 drone slots.
    pub fn swarm_counts(&self) -> (usize, usize, usize) {
        let mut running = 0;
        let mut done = 0;
        let mut failed = 0;
        for slot in &self.drones {
            match slot.status {
                DroneStatus::Running | DroneStatus::Editing => running += 1,
                DroneStatus::Done => done += 1,
                DroneStatus::Failed => failed += 1,
                DroneStatus::Idle => {}
            }
        }
        (running, done, failed)
    }

    /// Total count of active (running/editing) drones.
    pub fn active_drone_count(&self) -> usize {
        self.swarm_counts().0
    }

    /// Returns the highest-priority non-idle drone slot associated with `path`, for Explorer inline badges.
    pub fn drone_badge_for_path(&self, path: &str) -> Option<&DroneSlot> {
        let needle = normalize_path_key(path);
        if needle.is_empty() {
            return None;
        }
        let mut best: Option<(&DroneSlot, u8)> = None;
        for slot in &self.drones {
            let priority = match slot.status {
                DroneStatus::Editing => 4,
                DroneStatus::Running => 3,
                DroneStatus::Failed => 2,
                DroneStatus::Done => 1,
                DroneStatus::Idle => continue,
            };
            let Some(file) = slot.file.as_deref() else {
                continue;
            };
            let candidate = normalize_path_key(file);
            if candidate.is_empty() || !paths_match(&needle, &candidate) {
                continue;
            }
            if best.is_none_or(|(_, best_prio)| priority > best_prio) {
                best = Some((slot, priority));
            }
        }
        best.map(|(slot, _)| slot)
    }

    /// Toggles attaching `.hive/memory` notes to outgoing prompts.
    pub fn toggle_memory_context(&mut self) {
        self.attach_memory_context = !self.attach_memory_context;
    }

    /// Toggles the bottom Memory Graph & Swarm Visualizer panel.
    pub fn toggle_memory_graph_panel(&mut self) {
        self.memory_graph_open = !self.memory_graph_open;
    }

    /// Toggles maximize state for the bottom Memory Graph panel.
    pub fn toggle_memory_graph_maximized(&mut self) {
        self.memory_graph_maximized = !self.memory_graph_maximized;
    }

    /// Refreshes `.hive/memory/*.md` nodes from `workspace_root`.
    pub fn refresh_memory_nodes(&mut self, workspace_root: Option<&Path>) {
        if let Some(root) = workspace_root {
            self.memory_nodes = scan_memory_nodes(root);
        }
    }

    /// Stops active swarm slots and resets running status cleanly.
    pub fn stop_swarm(&mut self) {
        self.stop_streaming();
        for slot in &mut self.drones {
            if matches!(slot.status, DroneStatus::Running | DroneStatus::Editing) {
                slot.status = DroneStatus::Idle;
                slot.progress = 0;
            }
        }
        self.status_text = "Swarm stopped".to_string();
    }

    /// Dispatches a prompt from the Swarm composer (routes through the real OpenRouter client).
    pub fn dispatch_swarm(&mut self, active_file: Option<ActiveFileContext>) -> bool {
        let task = self.draft.trim().to_string();
        if task.is_empty() {
            return false;
        }
        let swarm_model = self.config.effective_swarm_model().to_string();
        self.swarm_dispatch_id = self.swarm_dispatch_id.saturating_add(1);
        self.swarm_task = task.clone();
        self.swarm_activity.push(SwarmActivityLine {
            drone_id: Some(1),
            tag: "[OK]".to_string(),
            text: format!("Dispatched task to OpenRouter ({swarm_model})"),
            kind: ActivityKind::Ok,
        });
        if let Some(slot) = self.drones.first_mut() {
            slot.status = DroneStatus::Running;
            slot.progress = 15;
            slot.role = "Coordinator".to_string();
        }
        self.send_message_with_model(active_file, Some(swarm_model))
    }

    /// Allocates the next idle drone slot (1..=60) for a task dispatched from the Single orchestrator.
    pub fn spawn_drone_task(&mut self, role: String, task: String) -> Option<u8> {
        let trimmed_task = task.trim();
        if trimmed_task.is_empty() {
            return None;
        }
        let slot = self.drones.iter_mut().find(|s| s.status == DroneStatus::Idle)?;
        let drone_id = slot.id;
        slot.role = if role.trim().is_empty() {
            format!("Worker #{drone_id:02}")
        } else {
            role.trim().to_string()
        };
        slot.status = DroneStatus::Running;
        slot.progress = 10;
        let model = self.config.effective_swarm_model().to_string();
        self.swarm_dispatch_id = self.swarm_dispatch_id.saturating_add(1);
        if self.swarm_task.trim().is_empty() {
            self.swarm_task = trimmed_task.to_string();
        }
        self.swarm_activity.push(SwarmActivityLine {
            drone_id: Some(drone_id),
            tag: "[OK]".to_string(),
            text: format!("Spawned {} ({}) -> {}", slot.role, model, trimmed_task),
            kind: ActivityKind::Ok,
        });
        self.status_text = format!("Spawned Drone #{drone_id:02} ({model})");
        Some(drone_id)
    }

    /// Accepts and clears the active inline drone diff card.
    pub fn accept_inline_diff(&mut self) {
        if let Some(diff) = self.inline_diff.take() {
            self.status_text = format!("Accepted diff from Drone #{:02}", diff.drone_id);
        }
    }

    /// Rejects and clears the active inline drone diff card.
    pub fn reject_inline_diff(&mut self) {
        if let Some(diff) = self.inline_diff.take() {
            self.status_text = format!("Rejected diff from Drone #{:02}", diff.drone_id);
        }
    }

    /// Switches between `Single`, `Swarm`, and `MemoryGraph` tabs.
    pub fn set_tab(&mut self, tab: HiveAiTab) {
        self.active_tab = tab;
    }

    /// Switches between Swarm sub-tabs.
    pub fn set_swarm_section(&mut self, section: SwarmSection) {
        self.swarm_section = section;
    }

    /// Updates the Single/Orchestrator model ID and persists `~/.hive/ai_config.json`.
    pub fn set_model(&mut self, model: String) {
        self.config.model = model;
        let _ = save_config(&self.config);
    }

    /// Updates the Swarm/Drone worker model ID and persists `~/.hive/ai_config.json`.
    pub fn set_swarm_model(&mut self, model: String) {
        self.config.swarm_model = model;
        let _ = save_config(&self.config);
    }

    /// Toggles the settings panel inside the Hive AI sidebar.
    pub fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
    }

    /// Toggles whether the active file context is attached to outgoing prompts.
    pub fn toggle_attach_active_file(&mut self) {
        self.attach_active_file = !self.attach_active_file;
        self.config.attach_active_file = self.attach_active_file;
    }

    /// Persists the current conversation into `~/.hive/chats/<id>.json`.
    pub fn save_current_chat(&mut self) {
        if self.messages.is_empty() {
            return;
        }
        let Some(dir) = crate::hive_chat_history::chats_dir() else {
            return;
        };
        let id = self
            .current_chat_id
            .get_or_insert_with(crate::hive_chat_history::new_session_id)
            .clone();
        let session = crate::hive_chat_history::SavedChatSession {
            id,
            title: crate::hive_chat_history::derive_title(&self.messages),
            updated_at_secs: crate::hive_chat_history::now_unix_secs(),
            messages: self
                .messages
                .iter()
                .map(crate::hive_chat_history::SavedMessage::from)
                .collect(),
        };
        if crate::hive_chat_history::save_session_to(&dir, &session).is_ok() {
            self.chat_history = crate::hive_chat_history::list_sessions_from(&dir);
        }
    }

    /// Saves the active chat (if non-empty) and starts a brand-new empty session.
    pub fn start_new_chat(&mut self) {
        if self.is_streaming {
            self.stop_streaming();
        }
        self.save_current_chat();
        self.messages.clear();
        self.current_chat_id = None;
        self.last_usage = None;
        self.active_message_id = None;
        self.history_open = false;
        self.status_text = "New chat".to_string();
    }

    /// Restores a saved chat session from `~/.hive/chats/<id>.json`.
    pub fn load_chat_session(&mut self, id: &str) {
        if self.is_streaming {
            self.stop_streaming();
        }
        self.save_current_chat();
        let Some(dir) = crate::hive_chat_history::chats_dir() else {
            return;
        };
        if let Ok(session) = crate::hive_chat_history::load_session_from(&dir, id) {
            self.messages = session.messages.into_iter().map(DisplayMessage::from).collect();
            self.next_message_id = self
                .messages
                .iter()
                .map(|m| m.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            self.current_chat_id = Some(session.id);
            self.history_open = false;
            self.status_text = format!("Loaded: {}", session.title);
        }
    }

    /// Deletes a saved chat session from `~/.hive/chats/<id>.json`.
    pub fn delete_chat_session(&mut self, id: &str) {
        let Some(dir) = crate::hive_chat_history::chats_dir() else {
            return;
        };
        let _ = crate::hive_chat_history::delete_session_from(&dir, id);
        if self.current_chat_id.as_deref() == Some(id) {
            self.current_chat_id = None;
        }
        self.chat_history = crate::hive_chat_history::list_sessions_from(&dir);
    }

    /// Clears conversation history, stopping any active stream first.
    pub fn clear_messages(&mut self) {
        if self.is_streaming {
            self.stop_streaming();
        }
        self.save_current_chat();
        self.messages.clear();
        self.current_chat_id = None;
        self.last_usage = None;
        self.active_message_id = None;
        self.status_text.clear();
    }

    /// Stops the active AFK Improve Loop and records its summary card.
    pub fn stop_improve_loop(&mut self) {
        if self.is_streaming {
            self.stop_streaming();
        }
        let summary = self.improve_loop.stop_manual();
        self.status_text = format!(
            "Loop stopped · {} iterations · {} errors fixed · {} files touched",
            summary.iterations_completed, summary.errors_fixed, summary.files_touched
        );
    }

    /// Cancels an active streaming request immediately if one is running.
    pub fn stop_streaming(&mut self) {
        if let Some(cancel) = self.cancel_handle.take() {
            cancel.cancel();
        }
        for (_, cancel, _) in self.active_drone_streams.drain(..) {
            cancel.cancel();
        }
        self.active_stream_rx = None;
        self.is_streaming = false;
        if let Some(msg_id) = self.active_message_id.take()
            && let Some(msg) = self.messages.iter_mut().find(|m| m.id == msg_id)
        {
            msg.streaming = false;
        }
        self.status_text = "Stopped".to_string();
    }

    /// Sends the current `draft` to OpenRouter on the background Tokio runtime.
    ///
    /// Returns `true` if a request was dispatched.
    pub fn send_message(&mut self, active_file: Option<ActiveFileContext>) -> bool {
        self.send_message_with_model(active_file, None)
    }

    fn send_message_with_model(
        &mut self,
        active_file: Option<ActiveFileContext>,
        model_override: Option<String>,
    ) -> bool {
        if self.is_streaming {
            return false;
        }
        let prompt = self.draft.trim().to_string();
        if prompt.is_empty() {
            return false;
        }
        if self.config.provider != hive_ai::AiProvider::CliBridge
            && self.config.effective_api_key().trim().is_empty()
        {
            self.status_text = match self.config.provider {
                hive_ai::AiProvider::OpencodeZen | hive_ai::AiProvider::OpencodeGo => {
                    "Set your OpenCode API key in Settings (or OPENCODE_API_KEY)".to_string()
                }
                _ => "Set your OpenRouter API key in Settings".to_string(),
            };
            return false;
        }
        let client = match self.ensure_client() {
            Ok(client) => client,
            Err(err) => {
                self.status_text = err;
                return false;
            }
        };

        let user_content = if self.attach_active_file {
            match active_file {
                Some(file) => format_prompt_with_file(&prompt, &file),
                None => prompt.clone(),
            }
        } else {
            prompt.clone()
        };

        let mut request_messages = Vec::with_capacity(self.messages.len() + 2);
        if let Some(system_prompt) = self
            .config
            .system_prompt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            request_messages.push(ChatMessage::system(system_prompt));
        }
        for msg in &self.messages {
            request_messages.push(ChatMessage::new(msg.role, msg.content.clone()));
        }
        request_messages.push(ChatMessage::user(&user_content));

        if self.improve_loop.config.enabled && !self.improve_loop.running {
            self.improve_loop.start(prompt.clone());
        }
        self.draft.clear();

        let user_id = self.alloc_id();
        self.messages.push(DisplayMessage {
            id: user_id,
            role: ChatRole::User,
            content: prompt,
            streaming: false,
            tokens: None,
        });

        let assistant_id = self.alloc_id();
        self.messages.push(DisplayMessage {
            id: assistant_id,
            role: ChatRole::Assistant,
            content: String::new(),
            streaming: true,
            tokens: None,
        });

        if self.config.provider == hive_ai::AiProvider::CliBridge {
            let cwd = self
                .workspace_root
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let config = self.config.clone();
            let cli_prompt = user_content;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let cancel = CancelHandle::new();
            let task_cancel = cancel.clone();
            ai_runtime().spawn(async move {
                hive_ai::stream_cli_prompt(&config, &cli_prompt, &cwd, task_cancel, tx).await;
            });
            self.active_message_id = Some(assistant_id);
            self.active_stream_rx = Some(rx);
            self.cancel_handle = Some(cancel);
            self.is_streaming = true;
            self.status_text = "Streaming via Antigravity CLI (agy)...".to_string();
            return true;
        }

        let mut config = self.config.clone();
        if let Some(model) = model_override.filter(|m| !m.trim().is_empty()) {
            config.model = model;
        }
        let streaming_model = config.model.clone();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancelHandle::new();
        let task_cancel = cancel.clone();

        let workspace_root = self
            .workspace_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        ai_runtime().spawn(async move {
            client
                .stream_chat_in_dir(&config, request_messages, workspace_root, task_cancel, tx)
                .await;
        });

        self.active_message_id = Some(assistant_id);
        self.active_stream_rx = Some(rx);
        self.cancel_handle = Some(cancel);
        self.is_streaming = true;
        self.status_text = format!("Streaming ({streaming_model})...");
        true
    }

    /// Saves `config` to `~/.hive/ai_config.json` and updates in-memory state.
    pub fn save_config(&mut self, config: AiConfig) -> Result<(), String> {
        let path = save_config(&config).map_err(|err| format!("Failed to save config: {err}"))?;
        self.attach_active_file = config.attach_active_file;
        self.config = config;
        self.status_text = format!("Saved settings to {}", path.display());
        Ok(())
    }

    /// Starts a non-blocking OpenRouter connection test on the background Tokio runtime.
    ///
    /// Pass `Some(config)` to test unsaved form edits, or `None` to test `self.config`.
    pub fn start_test_connection(&mut self, config: Option<AiConfig>) {
        let target_config = config.unwrap_or_else(|| self.config.clone());
        let client = match self.ensure_client() {
            Ok(client) => client,
            Err(err) => {
                self.test_status = Some(Err(err.clone()));
                self.status_text = err;
                return;
            }
        };

        let (tx, rx) = oneshot::channel();
        ai_runtime().spawn(async move {
            let result = client
                .test_connection(&target_config)
                .await
                .map_err(|err| err.to_string());
            let _ = tx.send(result);
        });

        self.test_rx = Some(rx);
        self.test_status = None;
        self.status_text = "Testing connection...".to_string();
    }

    /// Drains non-blocking background events (SSE chunks and connection test results).
    ///
    /// Returns `true` if any state changed and the view should repaint.
    pub fn poll_events(&mut self) -> bool {
        let mut changed = false;
        changed |= self.poll_stream_events();
        changed |= self.poll_drone_streams();
        changed |= self.poll_test_result();
        changed
    }

    /// Spawns real parallel worker drones on the background Tokio runtime using `swarm_model`.
    pub fn spawn_worker_drones(&mut self, tasks: Vec<hive_ai::DroneTaskSpec>) {
        if tasks.is_empty() {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let workspace_root = self
            .workspace_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let mut base_config = self.config.clone();
        if !base_config.swarm_model.trim().is_empty() {
            base_config.model = base_config.swarm_model.trim().to_string();
        }
        self.swarm_dispatch_id = self.swarm_dispatch_id.saturating_add(1);
        self.swarm_task = format!("Orchestrator dispatched {} drone(s)", tasks.len());

        for spec in tasks.into_iter().take(MAX_SWARM_DRONES) {
            let slot_idx = self
                .drones
                .iter()
                .position(|d| d.status == DroneStatus::Idle)
                .or_else(|| self.drones.iter().position(|d| d.status == DroneStatus::Done))
                .unwrap_or(0);
            let drone_id = self.drones[slot_idx].id;
            let role = if spec.role.trim().is_empty() {
                format!("Worker #{drone_id:02}")
            } else {
                spec.role.trim().to_string()
            };
            self.drones[slot_idx].role = role.clone();
            self.drones[slot_idx].status = DroneStatus::Running;
            self.drones[slot_idx].progress = 10;
            self.drones[slot_idx].file = None;
            self.swarm_activity.push(SwarmActivityLine {
                drone_id: Some(drone_id),
                tag: "[START]".to_string(),
                text: format!("{role}: {}", spec.task.chars().take(100).collect::<String>()),
                kind: ActivityKind::Info,
            });

            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let cancel = CancelHandle::new();
            let task_cancel = cancel.clone();
            let worker_client = client.clone();
            let worker_cfg = base_config.clone();
            let worker_root = workspace_root.clone();
            let prompt = format!(
                "You are Swarm Drone #{drone_id:02} ({role}). Execute this task directly inside the workspace using tools (write_file, replace_in_file, run_command, etc.) and keep your final reply concise:\n\n{}",
                spec.task
            );
            ai_runtime().spawn(async move {
                worker_client
                    .stream_chat_worker(
                        &worker_cfg,
                        vec![ChatMessage::user(prompt)],
                        worker_root,
                        task_cancel,
                        tx,
                    )
                    .await;
            });
            self.active_drone_streams.push((drone_id, cancel, rx));
        }
        self.is_streaming = true;
    }

    fn poll_drone_streams(&mut self) -> bool {
        if self.active_drone_streams.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut remaining = Vec::with_capacity(self.active_drone_streams.len());
        let streams = std::mem::take(&mut self.active_drone_streams);
        for (drone_id, cancel, mut rx) in streams {
            let mut finished = false;
            let mut last_err: Option<String> = None;
            loop {
                match rx.try_recv() {
                    Ok(StreamEvent::ToolCalls(calls)) => {
                        changed = true;
                        let names = calls
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        if let Some(slot) = self.drones.iter_mut().find(|d| d.id == drone_id) {
                            slot.status = DroneStatus::Editing;
                            slot.progress = slot.progress.saturating_add(15).min(90);
                        }
                        self.swarm_activity.push(SwarmActivityLine {
                            drone_id: Some(drone_id),
                            tag: "[TOOL]".to_string(),
                            text: format!("Drone #{drone_id:02} running: {names}"),
                            kind: ActivityKind::Progress,
                        });
                    }
                    Ok(StreamEvent::Done) => {
                        finished = true;
                        changed = true;
                        if let Some(slot) = self.drones.iter_mut().find(|d| d.id == drone_id) {
                            slot.status = DroneStatus::Done;
                            slot.progress = 100;
                        }
                        self.swarm_activity.push(SwarmActivityLine {
                            drone_id: Some(drone_id),
                            tag: "[PASS]".to_string(),
                            text: format!("Drone #{drone_id:02} completed"),
                            kind: ActivityKind::Pass,
                        });
                        break;
                    }
                    Ok(StreamEvent::Error(err)) => {
                        finished = true;
                        changed = true;
                        last_err = Some(err.clone());
                        if let Some(slot) = self.drones.iter_mut().find(|d| d.id == drone_id) {
                            slot.status = DroneStatus::Failed;
                        }
                        self.swarm_activity.push(SwarmActivityLine {
                            drone_id: Some(drone_id),
                            tag: "[FAIL]".to_string(),
                            text: format!("Drone #{drone_id:02}: {err}"),
                            kind: ActivityKind::Fail,
                        });
                        break;
                    }
                    Ok(StreamEvent::Delta(_) | StreamEvent::Usage(_) | StreamEvent::SpawnDrones(_) | StreamEvent::FileDiff { .. }) => {}
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                        finished = true;
                        changed = true;
                        if last_err.is_none() {
                            if let Some(slot) = self.drones.iter_mut().find(|d| d.id == drone_id) {
                                if matches!(slot.status, DroneStatus::Running | DroneStatus::Editing) {
                                    slot.status = DroneStatus::Done;
                                    slot.progress = 100;
                                }
                            }
                        }
                        break;
                    }
                }
            }
            if !finished {
                remaining.push((drone_id, cancel, rx));
            }
        }
        self.active_drone_streams = remaining;
        if self.active_drone_streams.is_empty() && self.active_stream_rx.is_none() {
            self.is_streaming = false;
        }
        changed
    }

    fn poll_stream_events(&mut self) -> bool {
        let Some(mut rx) = self.active_stream_rx.take() else {
            return false;
        };

        let mut changed = false;
        let mut finished = false;
        let mut disconnected = false;

        loop {
            match rx.try_recv() {
                Ok(StreamEvent::Delta(chunk)) => {
                    if let Some(msg) = self.active_assistant_message_mut() {
                        msg.content.push_str(&chunk);
                    }
                    changed = true;
                }
                Ok(StreamEvent::ToolCalls(calls)) => {
                    self.status_text = format!("Running {} tool(s)...", calls.len());
                    changed = true;
                }
                Ok(StreamEvent::SpawnDrones(tasks)) => {
                    let count = tasks.len();
                    self.spawn_worker_drones(tasks);
                    self.status_text = format!("Spawned {count} Swarm drone(s)");
                    changed = true;
                }
                Ok(StreamEvent::FileDiff {
                    path,
                    added,
                    removed,
                    lines,
                }) => {
                    let mapped = lines
                        .into_iter()
                        .map(|(k, text)| {
                            let kind = match k {
                                '+' => DiffLineKind::Added,
                                '-' => DiffLineKind::Removed,
                                _ => DiffLineKind::Context,
                            };
                            (kind, text)
                        })
                        .collect();
                    self.inline_diff = Some(InlineDroneDiff {
                        drone_id: 0,
                        role: format!("+{added} -{removed}"),
                        relative_time: "just now".to_string(),
                        file_path: path,
                        lines: mapped,
                    });
                    changed = true;
                }
                Ok(StreamEvent::Usage(usage)) => {
                    self.last_usage = Some(usage);
                    if let Some(msg) = self.active_assistant_message_mut() {
                        msg.tokens = Some(usage);
                    }
                    changed = true;
                }
                Ok(StreamEvent::Done) => {
                    finished = true;
                    changed = true;
                    self.status_text = match self.last_usage {
                        Some(usage) => format!("Done · {} tokens", usage.total_tokens),
                        None => "Done".to_string(),
                    };
                    self.save_current_chat();
                    if self.active_drone_streams.is_empty() {
                        let mut completed_drone: Option<u8> = None;
                        for slot in &mut self.drones {
                            if slot.status == DroneStatus::Running {
                                slot.status = DroneStatus::Done;
                                slot.progress = 100;
                                if completed_drone.is_none() {
                                    completed_drone = Some(slot.id);
                                }
                            }
                        }
                        if self.swarm_dispatch_id > 0 && completed_drone.is_some() {
                            self.swarm_activity.push(SwarmActivityLine {
                                drone_id: completed_drone,
                                tag: "[PASS]".to_string(),
                                text: self.status_text.clone(),
                                kind: ActivityKind::Pass,
                            });
                        }
                    }
                    break;
                }
                Ok(StreamEvent::Error(err)) => {
                    finished = true;
                    changed = true;
                    self.status_text = err.clone();
                    if let Some(msg) = self.active_assistant_message_mut()
                        && msg.content.is_empty()
                    {
                        msg.content = format!("Error: {err}");
                    }
                    let mut failed_drone: Option<u8> = None;
                    for slot in &mut self.drones {
                        if slot.status == DroneStatus::Running {
                            slot.status = DroneStatus::Failed;
                            if failed_drone.is_none() {
                                failed_drone = Some(slot.id);
                            }
                        }
                    }
                    if self.swarm_dispatch_id > 0 || failed_drone.is_some() {
                        self.swarm_activity.push(SwarmActivityLine {
                            drone_id: failed_drone,
                            tag: "[FAIL]".to_string(),
                            text: err,
                            kind: ActivityKind::Fail,
                        });
                    }
                    break;
                }
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }

        if finished || disconnected {
            self.finish_stream(disconnected && !finished);
            changed = true;
        } else {
            self.active_stream_rx = Some(rx);
        }

        changed
    }

    fn poll_test_result(&mut self) -> bool {
        let Some(mut rx) = self.test_rx.take() else {
            return false;
        };

        match rx.try_recv() {
            Ok(result) => {
                self.status_text = match &result {
                    Ok(msg) => msg.clone(),
                    Err(err) => format!("Connection test failed: {err}"),
                };
                self.test_status = Some(result);
                true
            }
            Err(oneshot::error::TryRecvError::Empty) => {
                self.test_rx = Some(rx);
                false
            }
            Err(oneshot::error::TryRecvError::Closed) => {
                let err = "Connection test task terminated unexpectedly".to_string();
                self.status_text = err.clone();
                self.test_status = Some(Err(err));
                true
            }
        }
    }

    fn finish_stream(&mut self, unexpected_disconnect: bool) {
        self.is_streaming = false;
        self.cancel_handle = None;
        if let Some(msg_id) = self.active_message_id.take()
            && let Some(msg) = self.messages.iter_mut().find(|m| m.id == msg_id)
        {
            msg.streaming = false;
        }
        if unexpected_disconnect && self.status_text.starts_with("Streaming") {
            self.status_text = "Stream ended".to_string();
        }
    }

    fn active_assistant_message_mut(&mut self) -> Option<&mut DisplayMessage> {
        let msg_id = self.active_message_id?;
        self.messages.iter_mut().find(|m| m.id == msg_id)
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_message_id;
        self.next_message_id += 1;
        id
    }

    fn ensure_client(&mut self) -> Result<OpenRouterClient, String> {
        if let Some(client) = &self.client {
            return Ok(client.clone());
        }
        let client = OpenRouterClient::new().map_err(|err| format!("HTTP client error: {err}"))?;
        self.client = Some(client.clone());
        Ok(client)
    }
}

/// Scans `<root>/.hive/memory/*.md` and extracts `[[wiki-link]]` and `[text](note.md)` link targets.
pub fn scan_memory_nodes(root: &Path) -> Vec<MemoryNode> {
    let memory_dir = root.join(".hive").join("memory");
    let Ok(entries) = std::fs::read_dir(&memory_dir) else {
        return Vec::new();
    };

    let mut nodes = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_md = path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
        if !is_md {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
            continue;
        };
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        let label = extract_memory_label(&content).unwrap_or_else(|| id.clone());
        let links = extract_memory_links(&content, &id);
        nodes.push(MemoryNode {
            id,
            label,
            path,
            links,
        });
    }

    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    nodes
}

fn extract_memory_label(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# ") {
            let heading = rest.trim();
            if !heading.is_empty() {
                return Some(heading.to_string());
            }
        }
    }
    None
}

fn extract_memory_links(content: &str, self_id: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut push_unique = |raw: &str| {
        let target = normalize_link_target(raw);
        if !target.is_empty() && target != self_id && !links.contains(&target) {
            links.push(target);
        }
    };

    // Extract [[wiki-link]], [[target|alias]], and [[target#heading]].
    let mut rest = content;
    while let Some(start) = rest.find("[[") {
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("]]") else {
            break;
        };
        let inner = &after_open[..end];
        let target = inner
            .split('|')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("");
        push_unique(target);
        rest = &after_open[end + 2..];
    }

    // Extract Markdown links [text](note.md) and [text](./dir/note.md#section).
    let mut md_rest = content;
    while let Some(open) = md_rest.find("](") {
        let after_open = &md_rest[open + 2..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let raw_url = after_open[..close].trim();
        md_rest = &after_open[close + 1..];

        if raw_url.contains("://") || raw_url.starts_with("mailto:") {
            continue;
        }
        let path_part = raw_url.split('#').next().unwrap_or("").trim();
        if !has_md_extension(path_part) {
            continue;
        }
        push_unique(path_part);
    }

    links
}

fn has_md_extension(path: &str) -> bool {
    path.len() > 3 && path[path.len() - 3..].eq_ignore_ascii_case(".md")
}

fn normalize_link_target(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    let trimmed = trimmed.trim_start_matches("./");
    let without_ext = if has_md_extension(trimmed) {
        &trimmed[..trimmed.len() - 3]
    } else {
        trimmed
    };
    without_ext
        .rsplit('/')
        .next()
        .unwrap_or(without_ext)
        .trim()
        .to_string()
}

fn normalize_path_key(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_string()
}

fn paths_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"))
}

fn format_prompt_with_file(prompt: &str, file: &ActiveFileContext) -> String {
    let mut out = String::new();
    out.push_str("Active file: `");
    out.push_str(&file.path);
    out.push_str("`\n");
    if let Some(selection) = file.selection.as_deref().filter(|s| !s.is_empty()) {
        out.push_str("Selection:\n```\n");
        out.push_str(selection);
        out.push_str("\n```\n");
    }
    if !file.content.is_empty() {
        out.push_str("File content:\n```\n");
        out.push_str(&file.content);
        out.push_str("\n```\n");
    }
    out.push('\n');
    out.push_str(prompt);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swarm_section_defaults_to_overview() {
        assert_eq!(SwarmSection::default(), SwarmSection::Overview);
        assert_eq!(HiveAiState::new().swarm_section, SwarmSection::Overview);
        assert_eq!(HiveAiState::default().swarm_section, SwarmSection::Overview);
    }

    #[test]
    fn set_swarm_section_switches_between_sections() {
        let mut state = HiveAiState::new();
        for section in [
            SwarmSection::Board,
            SwarmSection::Members,
            SwarmSection::Graph,
            SwarmSection::Overview,
        ] {
            state.set_swarm_section(section);
            assert_eq!(state.swarm_section, section);
        }
    }

    #[test]
    fn poll_events_applies_deltas_usage_and_done() {
        let mut state = HiveAiState::new();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        state.messages.push(DisplayMessage {
            id: 1,
            role: ChatRole::Assistant,
            content: String::new(),
            streaming: true,
            tokens: None,
        });
        state.active_message_id = Some(1);
        state.active_stream_rx = Some(rx);
        state.is_streaming = true;

        tx.send(StreamEvent::Delta("Hello ".to_string())).unwrap();
        tx.send(StreamEvent::Delta("world".to_string())).unwrap();
        tx.send(StreamEvent::Usage(TokenUsage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
        }))
        .unwrap();
        tx.send(StreamEvent::Done).unwrap();

        assert!(state.poll_events());
        assert!(!state.is_streaming);
        assert_eq!(state.messages[0].content, "Hello world");
        assert!(!state.messages[0].streaming);
        assert_eq!(state.messages[0].tokens.unwrap().total_tokens, 15);
        assert_eq!(state.last_usage.unwrap().total_tokens, 15);
        assert!(!state.poll_events());
    }

    #[test]
    fn stop_streaming_cancels_handle_and_marks_message_stopped() {
        let mut state = HiveAiState::new();
        let cancel = CancelHandle::new();
        state.messages.push(DisplayMessage {
            id: 1,
            role: ChatRole::Assistant,
            content: "partial".to_string(),
            streaming: true,
            tokens: None,
        });
        state.active_message_id = Some(1);
        state.cancel_handle = Some(cancel.clone());
        state.is_streaming = true;

        state.stop_streaming();
        assert!(cancel.is_cancelled());
        assert!(!state.is_streaming);
        assert!(!state.messages[0].streaming);
        assert_eq!(state.status_text, "Stopped");
    }

    #[test]
    fn clear_messages_resets_history_and_usage() {
        let mut state = HiveAiState::new();
        state.messages.push(DisplayMessage {
            id: 1,
            role: ChatRole::User,
            content: "hi".to_string(),
            streaming: false,
            tokens: None,
        });
        state.last_usage = Some(TokenUsage {
            prompt_tokens: 1,
            completion_tokens: 2,
            total_tokens: 3,
        });
        state.clear_messages();
        assert!(state.messages.is_empty());
        assert!(state.last_usage.is_none());
    }

    #[test]
    fn format_prompt_with_file_includes_selection_and_content() {
        let file = ActiveFileContext {
            path: "src/main.rs".to_string(),
            content: "fn main() {}".to_string(),
            selection: Some("main".to_string()),
        };
        let formatted = format_prompt_with_file("Explain this", &file);
        assert!(formatted.contains("src/main.rs"));
        assert!(formatted.contains("Selection:\n```\nmain\n```"));
        assert!(formatted.contains("File content:\n```\nfn main() {}\n```"));
        assert!(formatted.ends_with("Explain this"));
    }

    #[test]
    fn scan_memory_nodes_extracts_wiki_and_markdown_links() {
        let root = std::env::temp_dir().join(format!(
            "hive_memory_scan_test_{}",
            std::process::id()
        ));
        let mem_dir = root.join(".hive").join("memory");
        std::fs::create_dir_all(&mem_dir).unwrap();
        std::fs::write(
            mem_dir.join("alpha.md"),
            "# Alpha Note\nSee [[beta]] and [[gamma|Gamma]] and [[alpha]].\nAlso [Delta](./delta.md#top) and [Web](https://example.com/x.md) and [Dup](beta.md).\n",
        )
        .unwrap();
        std::fs::write(mem_dir.join("beta.md"), "No heading here, links to [[alpha]].\n").unwrap();
        std::fs::write(mem_dir.join("ignore.txt"), "not markdown").unwrap();

        let nodes = scan_memory_nodes(&root);
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, "alpha");
        assert_eq!(nodes[0].label, "Alpha Note");
        assert_eq!(nodes[0].links, vec!["beta", "gamma", "delta"]);
        assert_eq!(nodes[1].id, "beta");
        assert_eq!(nodes[1].label, "beta");
        assert_eq!(nodes[1].links, vec!["alpha"]);
    }

    #[test]
    fn poll_events_transitions_swarm_slots_on_done_and_error() {
        let mut state = HiveAiState::new();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        state.swarm_dispatch_id = 1;
        state.drones[0].status = DroneStatus::Running;
        state.drones[0].progress = 15;
        state.active_stream_rx = Some(rx);
        state.is_streaming = true;

        tx.send(StreamEvent::Done).unwrap();
        assert!(state.poll_events());
        assert_eq!(state.drones[0].status, DroneStatus::Done);
        assert_eq!(state.drones[0].progress, 100);
        assert!(state
            .swarm_activity
            .iter()
            .any(|line| line.tag == "[PASS]" && line.kind == ActivityKind::Pass));

        let (tx2, rx2) = tokio::sync::mpsc::unbounded_channel();
        state.drones[1].status = DroneStatus::Running;
        state.active_stream_rx = Some(rx2);
        state.is_streaming = true;

        tx2.send(StreamEvent::Error("boom".to_string())).unwrap();
        assert!(state.poll_events());
        assert_eq!(state.drones[1].status, DroneStatus::Failed);
        assert!(state
            .swarm_activity
            .iter()
            .any(|line| line.tag == "[FAIL]" && line.kind == ActivityKind::Fail));
    }

    #[test]
    fn drone_badge_for_path_matches_normalized_suffix_and_priority() {
        let mut state = HiveAiState::new();
        state.drones[0].file = Some("src/app.rs".to_string());
        state.drones[0].status = DroneStatus::Done;
        state.drones[1].file = Some(r"src\app.rs".to_string());
        state.drones[1].status = DroneStatus::Editing;
        state.drones[2].file = Some("src/idle.rs".to_string());
        state.drones[2].status = DroneStatus::Idle;

        let badge = state.drone_badge_for_path("/repo/src/app.rs").unwrap();
        assert_eq!(badge.id, 2);
        assert_eq!(badge.status, DroneStatus::Editing);
        assert!(state.drone_badge_for_path("src/idle.rs").is_none());
        assert!(state.drone_badge_for_path("src/other.rs").is_none());
    }
}
