// SPDX-License-Identifier: MPL-2.0
//! Persistent right-sidebar **Hive** AI panel.
//!
//! Renders the obsidian + amber/gold Single / Swarm / Memory Graph workspace:
//! - Top 3-way tab bar (`Single` | `Swarm (active/60)` | `Memory Graph`) with solid amber active pill.
//! - Compact model row with OpenRouter connection dot, inline model ID editor, and settings gear.
//! - Scrollable Single chat view using [`crate::hive_ai_markdown`].
//! - Swarm view with compact `Swarm Dispatch` card, `Running · Done · Failed` counters, 60-dot grid,
//!   and scrollable activity/chat stream.
//! - Embedded native GPUI Memory Graph tab via [`crate::hive_memory_graph::render_memory_graph_panel`].
//! - Bottom composer with multiline input, `+ Active File`, `+ Memory Context`, `Stop`/`Stop Swarm`,
//!   and solid amber `Send`/`Dispatch Swarm`.
//! - Settings view delegated to [`crate::hive_ai_settings_view`].

use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use hive_ai::ChatRole;

use crate::hive_ai::{
    ActiveFileContext, ActivityKind, DroneStatus, HiveAiState, HiveAiTab, MAX_SWARM_DRONES,
};
use crate::hive_loop::{LoopGoalMode, LoopStopCondition};

use crate::hive_ai_markdown::render_markdown;
use crate::hive_ai_settings_view::{
    HiveAiSettingsEvent, HiveAiSettingsState, render_hive_ai_settings,
};
use crate::hive_memory_graph::{MemoryGraphEvent, MemoryGraphState, render_memory_graph_panel};
use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_AMBER_TINT, BG_CARD, BG_EDITOR, BG_HOVER, BG_INPUT,
    BG_SIDEBAR, BORDER, GREEN, RED, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// UI events emitted by [`render_hive_ai_panel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HiveAiPanelEvent {
    SelectTab(HiveAiTab),
    ToggleSettings,
    StartModelEdit,
    ModelKeyDown {
        key: String,
        text: Option<String>,
        paste: bool,
    },
    CommitModel,
    ToggleAttachActiveFile,
    ToggleAttachMemoryContext,
    ClearMessages,
    NewChat,
    ToggleHistory,
    LoadChat(String),
    DeleteChat(String),
    FocusComposer,
    ComposerKeyDown {
        key: String,
        text: Option<String>,
        shift: bool,
        paste: bool,
    },
    Send,
    Stop,
    DispatchSwarm,
    StopSwarm,
    ToggleLoop,
    ToggleLoopPopover,
    SetLoopMax(Option<u32>),
    SetLoopGoal(LoopGoalMode),
    SetLoopStop(LoopStopCondition),
    StopLoop,
    SpawnDrone { role: String, task: String },
    MemoryGraph(MemoryGraphEvent),
    Settings(HiveAiSettingsEvent),
}

/// Companion UI-only state for [`render_hive_ai_panel`].
#[derive(Default)]
pub struct HiveAiPanelState {
    pub settings: HiveAiSettingsState,
    pub memory_graph: MemoryGraphState,
    pub model_editing: bool,
    pub model_draft: String,
    pub composer_focused: bool,
    pub composer_focus_handle: Option<gpui::FocusHandle>,
}

impl HiveAiPanelState {
    pub fn new(state: &HiveAiState) -> Self {
        let mut memory_graph = MemoryGraphState::default();
        memory_graph.sync_nodes(&state.memory_nodes);
        Self {
            settings: HiveAiSettingsState::from_config(&state.config),
            memory_graph,
            model_editing: false,
            model_draft: state.config.model.clone(),
            composer_focused: false,
            composer_focus_handle: None,
        }
    }

    /// Stores the GPUI focus handle used to focus the composer input.
    pub fn set_composer_focus_handle(&mut self, handle: gpui::FocusHandle) {
        self.composer_focus_handle = Some(handle);
    }

    /// Moves GPUI keyboard focus into the composer input.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        if let Some(handle) = &self.composer_focus_handle {
            handle.focus(window, cx);
        }
    }

    /// Applies a [`HiveAiPanelEvent`] against `state` without blocking the UI thread.
    ///
    /// Returns `true` when the view should redraw.
    pub fn apply_event(
        &mut self,
        event: HiveAiPanelEvent,
        state: &mut HiveAiState,
        active_file: Option<ActiveFileContext>,
        clipboard_text: Option<String>,
    ) -> bool {
        match event {
            HiveAiPanelEvent::SelectTab(tab) => {
                if state.active_tab != tab {
                    state.set_tab(tab);
                    if tab == HiveAiTab::MemoryGraph {
                        self.memory_graph.sync_nodes(&state.memory_nodes);
                    }
                    return true;
                }
                false
            }
            HiveAiPanelEvent::ToggleSettings => {
                state.toggle_settings();
                if state.settings_open {
                    self.settings.sync_from(&state.config);
                }
                true
            }
            HiveAiPanelEvent::StartModelEdit => {
                self.model_editing = true;
                self.model_draft = state.config.model.clone();
                true
            }
            HiveAiPanelEvent::ModelKeyDown { key, text, paste } => {
                if !self.model_editing {
                    return false;
                }
                if paste {
                    if let Some(pasted) = clipboard_text {
                        self.model_draft.push_str(pasted.trim());
                        return true;
                    }
                    return false;
                }
                match key.as_str() {
                    "enter" => {
                        let trimmed = self.model_draft.trim().to_string();
                        if !trimmed.is_empty() {
                            state.set_model(trimmed);
                        }
                        self.model_editing = false;
                        true
                    }
                    "escape" => {
                        self.model_editing = false;
                        self.model_draft = state.config.model.clone();
                        true
                    }
                    "backspace" => self.model_draft.pop().is_some(),
                    _ => {
                        if let Some(ch) =
                            text.filter(|t| !t.is_empty() && !t.chars().any(|c| c.is_control()))
                        {
                            self.model_draft.push_str(&ch);
                            true
                        } else {
                            false
                        }
                    }
                }
            }
            HiveAiPanelEvent::CommitModel => {
                let trimmed = self.model_draft.trim().to_string();
                if !trimmed.is_empty() {
                    if state.active_tab == HiveAiTab::Swarm {
                        state.set_swarm_model(trimmed);
                    } else {
                        state.set_model(trimmed);
                    }
                }
                self.model_editing = false;
                true
            }
            HiveAiPanelEvent::ToggleAttachActiveFile => {
                state.toggle_attach_active_file();
                true
            }
            HiveAiPanelEvent::ToggleAttachMemoryContext => {
                state.toggle_memory_context();
                true
            }
            HiveAiPanelEvent::FocusComposer => {
                self.composer_focused = true;
                self.model_editing = false;
                true
            }
            HiveAiPanelEvent::ClearMessages => {
                state.clear_messages();
                true
            }
            HiveAiPanelEvent::NewChat => {
                state.start_new_chat();
                true
            }
            HiveAiPanelEvent::ToggleHistory => {
                state.history_open = !state.history_open;
                if state.history_open {
                    if let Some(dir) = crate::hive_chat_history::chats_dir() {
                        state.chat_history = crate::hive_chat_history::list_sessions_from(&dir);
                    }
                }
                true
            }
            HiveAiPanelEvent::LoadChat(id) => {
                state.load_chat_session(&id);
                true
            }
            HiveAiPanelEvent::DeleteChat(id) => {
                state.delete_chat_session(&id);
                true
            }
            HiveAiPanelEvent::ComposerKeyDown {
                key,
                text,
                shift,
                paste,
            } => {
                if paste {
                    if let Some(pasted) = clipboard_text {
                        state.draft.push_str(&pasted);
                        return true;
                    }
                    return false;
                }
                match key.as_str() {
                    "enter" if shift => {
                        state.draft.push('\n');
                        true
                    }
                    "enter" => {
                        if state.is_streaming {
                            false
                        } else {
                            let file = if state.attach_active_file {
                                active_file
                            } else {
                                None
                            };
                            if state.active_tab == HiveAiTab::Swarm {
                                state.dispatch_swarm(file)
                            } else {
                                state.send_message(file)
                            }
                        }
                    }
                    "backspace" => state.draft.pop().is_some(),
                    "space" => {
                        state.draft.push(' ');
                        true
                    }
                    other => {
                        if let Some(ch) =
                            text.filter(|t| !t.is_empty() && !t.chars().any(|c| c.is_control()))
                        {
                            state.draft.push_str(&ch);
                            true
                        } else if other.chars().count() == 1 {
                            let s = if shift {
                                other.to_uppercase()
                            } else {
                                other.to_string()
                            };
                            state.draft.push_str(&s);
                            true
                        } else {
                            false
                        }
                    }
                }
            }
            HiveAiPanelEvent::Send => {
                if state.is_streaming {
                    false
                } else {
                    let file = if state.attach_active_file {
                        active_file
                    } else {
                        None
                    };
                    state.send_message(file)
                }
            }
            HiveAiPanelEvent::Stop => {
                state.stop_streaming();
                true
            }
            HiveAiPanelEvent::DispatchSwarm => {
                if state.is_streaming {
                    false
                } else {
                    let file = if state.attach_active_file {
                        active_file
                    } else {
                        None
                    };
                    state.dispatch_swarm(file)
                }
            }
            HiveAiPanelEvent::StopSwarm => {
                state.stop_swarm();
                true
            }
            HiveAiPanelEvent::ToggleLoop => {
                state.improve_loop.toggle_enabled();
                true
            }
            HiveAiPanelEvent::ToggleLoopPopover => {
                state.improve_loop.toggle_popover();
                true
            }
            HiveAiPanelEvent::SetLoopMax(max) => {
                state.improve_loop.set_max_iterations(max);
                true
            }
            HiveAiPanelEvent::SetLoopGoal(goal) => {
                state.improve_loop.set_goal_mode(goal);
                true
            }
            HiveAiPanelEvent::SetLoopStop(cond) => {
                state.improve_loop.set_stop_condition(cond);
                true
            }
            HiveAiPanelEvent::StopLoop => {
                state.stop_improve_loop();
                true
            }
            HiveAiPanelEvent::SpawnDrone { role, task } => {
                state.spawn_drone_task(role, task);
                true
            }
            HiveAiPanelEvent::MemoryGraph(ev) => match ev {
                MemoryGraphEvent::ZoomIn => {
                    self.memory_graph.adjust_zoom(0.15);
                    true
                }
                MemoryGraphEvent::ZoomOut => {
                    self.memory_graph.adjust_zoom(-0.15);
                    true
                }
                MemoryGraphEvent::ResetView => {
                    self.memory_graph.reset_view();
                    true
                }
                MemoryGraphEvent::ToggleMaximize => {
                    state.toggle_memory_graph_maximized();
                    true
                }
                MemoryGraphEvent::Close => {
                    if state.active_tab == HiveAiTab::MemoryGraph {
                        state.set_tab(HiveAiTab::Single);
                    } else {
                        state.memory_graph_open = false;
                    }
                    true
                }
                MemoryGraphEvent::JumpToMemoryFolder => false,
            },
            HiveAiPanelEvent::Settings(ev) => {
                let changed = self.settings.apply_event(ev, state);
                if changed {
                    self.model_draft = state.config.model.clone();
                }
                changed
            }
        }
    }
}

/// Renders the persistent right-sidebar **Hive** AI panel.
///
/// Calls `state.poll_events()` non-blockingly so streaming SSE deltas appear immediately
/// without ever blocking GPUI's main thread.
pub fn render_hive_ai_panel(
    state: &mut HiveAiState,
    ui: &mut HiveAiPanelState,
    active_file_name: Option<&str>,
    window: &mut Window,
    cx: &mut App,
    on_event: impl Fn(HiveAiPanelEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    // Non-blocking drain of active SSE stream / connection test events.
    let _ = state.poll_events();

    let header = render_header(state, ui, on_event.clone());

    let body: AnyElement = if state.settings_open {
        let on_settings = on_event.clone();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(render_hive_ai_settings(
                state,
                &mut ui.settings,
                window,
                cx,
                move |ev, w, c| on_settings(HiveAiPanelEvent::Settings(ev), w, c),
            ))
            .into_any_element()
    } else {
        match state.active_tab {
            HiveAiTab::Single => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(render_messages(state))
                .child(render_composer(state, ui.composer_focused, ui.composer_focus_handle.clone(), active_file_name, on_event))
                .into_any_element(),
            HiveAiTab::Swarm => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(render_swarm_view(state))
                .child(render_composer(state, ui.composer_focused, ui.composer_focus_handle.clone(), active_file_name, on_event))
                .into_any_element(),
            HiveAiTab::MemoryGraph => {
                let on_graph = on_event.clone();
                let active_drones = state.active_drone_count();
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(render_memory_graph_panel(
                        &mut ui.memory_graph,
                        &state.memory_nodes,
                        active_drones,
                        false,
                        true,
                        move |ev, w, c| on_graph(HiveAiPanelEvent::MemoryGraph(ev), w, c),
                    ))
                    .into_any_element()
            }
        }
    };

    div()
        .size_full()
        .bg(rgb(BG_SIDEBAR))
        .flex()
        .flex_col()
        .text_color(rgb(TEXT_PRIMARY))
        .overflow_hidden()
        .child(header)
        .child(body)
}

fn render_header(
    state: &HiveAiState,
    ui: &HiveAiPanelState,
    on_event: impl Fn(HiveAiPanelEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let active_drones = state.active_drone_count();
    let is_single = state.active_tab == HiveAiTab::Single;
    let is_swarm = state.active_tab == HiveAiTab::Swarm;
    let is_graph = state.active_tab == HiveAiTab::MemoryGraph;

    let on_single = on_event.clone();
    let on_swarm = on_event.clone();
    let on_graph = on_event.clone();
    let on_model_click = on_event.clone();
    let on_model_key = on_event.clone();
    let on_new_chat = on_event.clone();
    let on_history = on_event.clone();
    let on_history_list = on_event.clone();
    let on_gear = on_event;

    let swarm_label = format!("Swarm ({active_drones}/{MAX_SWARM_DRONES})");

    let tab_bar = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .id("hive-ai-tab-single")
                .flex_1()
                .flex()
                .justify_center()
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(11.))
                .font_weight(if is_single {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(rgb(if is_single { AMBER } else { BG_INPUT }))
                .text_color(rgb(if is_single { AMBER_INK } else { TEXT_MUTED }))
                .cursor_pointer()
                .hover(|s| {
                    if is_single {
                        s.bg(rgb(AMBER_BRIGHT))
                    } else {
                        s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY))
                    }
                })
                .on_click(move |_, w, c| {
                    on_single(HiveAiPanelEvent::SelectTab(HiveAiTab::Single), w, c)
                })
                .child("Single"),
        )
        .child(
            div()
                .id("hive-ai-tab-swarm")
                .flex_1()
                .flex()
                .justify_center()
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(11.))
                .whitespace_nowrap()
                .font_weight(if is_swarm {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(rgb(if is_swarm { AMBER } else { BG_INPUT }))
                .text_color(rgb(if is_swarm { AMBER_INK } else { TEXT_MUTED }))
                .cursor_pointer()
                .hover(|s| {
                    if is_swarm {
                        s.bg(rgb(AMBER_BRIGHT))
                    } else {
                        s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY))
                    }
                })
                .on_click(move |_, w, c| {
                    on_swarm(HiveAiPanelEvent::SelectTab(HiveAiTab::Swarm), w, c)
                })
                .child(swarm_label),
        )
        .child(
            div()
                .id("hive-ai-tab-memory-graph")
                .flex_1()
                .flex()
                .justify_center()
                .px(px(6.))
                .py(px(4.))
                .rounded(px(4.))
                .text_size(px(11.))
                .whitespace_nowrap()
                .font_weight(if is_graph {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(rgb(if is_graph { AMBER } else { BG_INPUT }))
                .text_color(rgb(if is_graph { AMBER_INK } else { TEXT_MUTED }))
                .cursor_pointer()
                .hover(|s| {
                    if is_graph {
                        s.bg(rgb(AMBER_BRIGHT))
                    } else {
                        s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY))
                    }
                })
                .on_click(move |_, w, c| {
                    on_graph(HiveAiPanelEvent::SelectTab(HiveAiTab::MemoryGraph), w, c)
                })
                .child("Memory Graph"),
        );

    let connected = state.is_openrouter_connected();
    let dot_color = if connected { GREEN } else { TEXT_DIM };

    let model_label = if ui.model_editing {
        if ui.model_draft.is_empty() {
            "model/id|".to_string()
        } else {
            format!("{}|", ui.model_draft)
        }
    } else if state.config.model.trim().is_empty() {
        "google/gemini-helium".to_string()
    } else {
        state.config.model.clone()
    };

    let model_pill = div()
        .id("hive-ai-model-selector")
        .flex_1()
        .min_w_0()
        .px(px(8.))
        .py(px(4.))
        .rounded(px(5.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(if ui.model_editing { AMBER } else { BORDER }))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(AMBER)).text_color(rgb(TEXT_PRIMARY)))
        .on_click(move |_, w, c| on_model_click(HiveAiPanelEvent::StartModelEdit, w, c))
        .on_key_down(move |ev: &KeyDownEvent, w, c| {
            let ks = &ev.keystroke;
            let paste = (ks.modifiers.control || ks.modifiers.platform)
                && ks.key.eq_ignore_ascii_case("v");
            on_model_key(
                HiveAiPanelEvent::ModelKeyDown {
                    key: ks.key.clone(),
                    text: ks.key_char.clone(),
                    paste,
                },
                w,
                c,
            );
        })
        .child(
            div()
                .flex_none()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(rgb(dot_color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(11.))
                .text_color(rgb(if ui.model_editing {
                    TEXT_PRIMARY
                } else {
                    TEXT_MUTED
                }))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(model_label),
        );

    let gear_btn = div()
        .id("hive-ai-settings-gear")
        .flex_none()
        .px(px(7.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(rgb(if state.settings_open {
            BG_AMBER_TINT
        } else {
            BG_INPUT
        }))
        .border_1()
        .border_color(rgb(if state.settings_open { AMBER } else { BORDER }))
        .text_size(px(12.))
        .text_color(rgb(if state.settings_open {
            AMBER_BRIGHT
        } else {
            TEXT_MUTED
        }))
        .cursor_pointer()
        .hover(|s| {
            s.bg(rgb(BG_HOVER))
                .text_color(rgb(TEXT_PRIMARY))
                .border_color(rgb(AMBER))
        })
        .on_click(move |_, w, c| on_gear(HiveAiPanelEvent::ToggleSettings, w, c))
        .child("⚙");

    let new_chat_btn = div()
        .id("hive-ai-new-chat")
        .flex_none()
        .px(px(6.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(11.))
        .text_color(rgb(TEXT_MUTED))
        .cursor_pointer()
        .hover(|s| {
            s.bg(rgb(BG_HOVER))
                .text_color(rgb(TEXT_PRIMARY))
                .border_color(rgb(AMBER))
        })
        .on_click(move |_, w, c| on_new_chat(HiveAiPanelEvent::NewChat, w, c))
        .child("+");

    let hist_count = state.chat_history.len();
    let history_btn = div()
        .id("hive-ai-history-toggle")
        .flex_none()
        .px(px(6.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(rgb(if state.history_open {
            BG_AMBER_TINT
        } else {
            BG_INPUT
        }))
        .border_1()
        .border_color(rgb(if state.history_open { AMBER } else { BORDER }))
        .text_size(px(11.))
        .text_color(rgb(if state.history_open {
            AMBER_BRIGHT
        } else {
            TEXT_MUTED
        }))
        .cursor_pointer()
        .hover(|s| {
            s.bg(rgb(BG_HOVER))
                .text_color(rgb(TEXT_PRIMARY))
                .border_color(rgb(AMBER))
        })
        .on_click(move |_, w, c| on_history(HiveAiPanelEvent::ToggleHistory, w, c))
        .child(if hist_count > 0 {
            format!("History ({hist_count})")
        } else {
            "History".to_string()
        });

    let model_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .child(model_pill)
        .child(new_chat_btn)
        .child(history_btn)
        .child(gear_btn);

    let mut header = div()
        .w_full()
        .flex_none()
        .px(px(10.))
        .py(px(8.))
        .bg(rgb(BG_CARD))
        .border_b_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(tab_bar)
        .child(model_row);

    if state.history_open {
        let mut list = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(3.))
            .p(px(6.))
            .rounded(px(6.))
            .bg(rgb(BG_INPUT))
            .border_1()
            .border_color(rgb(BORDER));
        if state.chat_history.is_empty() {
            list = list.child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .text_size(px(11.))
                    .text_color(rgb(TEXT_DIM))
                    .child("No saved chats yet."),
            );
        } else {
            for entry in state.chat_history.iter().take(12) {
                let active = state.current_chat_id.as_deref() == Some(entry.id.as_str());
                let load_id = entry.id.clone();
                let del_id = entry.id.clone();
                let on_load = on_history_list.clone();
                let on_del = on_history_list.clone();
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .px(px(6.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .bg(rgb(if active { BG_AMBER_TINT } else { BG_CARD }))
                        .border_1()
                        .border_color(rgb(if active { AMBER } else { BORDER }))
                        .child(
                            div()
                                .id(SharedString::from(format!("hive-chat-load-{}", entry.id)))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(if active {
                                    AMBER_BRIGHT
                                } else {
                                    TEXT_PRIMARY
                                }))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(move |_, w, c| {
                                    on_load(HiveAiPanelEvent::LoadChat(load_id.clone()), w, c)
                                })
                                .child(format!("{} ({})", entry.title, entry.message_count)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("hive-chat-del-{}", entry.id)))
                                .flex_none()
                                .px(px(4.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(rgb(TEXT_DIM))
                                .hover(|s| s.text_color(rgb(RED)))
                                .on_click(move |_, w, c| {
                                    on_del(HiveAiPanelEvent::DeleteChat(del_id.clone()), w, c)
                                })
                                .child("×"),
                        ),
                );
            }
        }
        header = header.child(list);
    }

    header
}

fn render_messages(state: &HiveAiState) -> Stateful<Div> {
    let mut list = div()
        .id("hive-ai-message-list")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(10.))
        .py(px(10.))
        .flex()
        .flex_col()
        .gap(px(10.));

    if state.messages.is_empty() {
        let missing_key = state.config.api_key.trim().is_empty();
        let hint = if missing_key {
            "Click the gear icon to add your OpenRouter API key."
        } else {
            "Ask a question or toggle + Active File / + Memory Context."
        };

        return list.child(
            div()
                .w_full()
                .mt(px(20.))
                .px(px(14.))
                .py(px(16.))
                .rounded(px(8.))
                .bg(rgb(BG_CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child("Hive AI"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(AMBER_BRIGHT))
                        .child(SharedString::from(state.config.model.clone())),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(17.5))
                        .text_color(rgb(TEXT_MUTED))
                        .child(hint),
                ),
        );
    }

    for msg in &state.messages {
        list = list.child(render_chat_message(msg));
    }

    list
}

fn render_chat_message(msg: &crate::hive_ai::DisplayMessage) -> Div {
    match msg.role {
        ChatRole::User => div()
            .w_full()
            .px(px(10.))
            .py(px(8.))
            .rounded(px(7.))
            .bg(rgb(BG_CARD))
            .border_l_2()
            .border_color(rgb(AMBER))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(AMBER_BRIGHT))
                    .child("You"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .line_height(px(18.5))
                    .text_color(rgb(TEXT_PRIMARY))
                    .child(SharedString::from(msg.content.clone())),
            ),
        ChatRole::Assistant => {
            let mut meta = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_MUTED))
                        .child("Hive"),
                );

            if msg.streaming {
                meta = meta.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(AMBER_BRIGHT))
                        .child("Streaming…"),
                );
            } else if let Some(usage) = msg.tokens {
                meta = meta.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(TEXT_DIM))
                        .child(format!("{} tok", usage.total_tokens)),
                );
            }

            let id_prefix = format!("hive-msg-{}", msg.id);
            let body_el = if msg.content.is_empty() && msg.streaming {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("Thinking…")
                    .into_any_element()
            } else {
                render_markdown(&msg.content, &id_prefix)
            };

            div()
                .w_full()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(7.))
                .bg(rgb(BG_CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(meta)
                .child(body_el)
        }
        ChatRole::System => div()
            .w_full()
            .px(px(8.))
            .py(px(4.))
            .text_size(px(11.))
            .text_color(rgb(TEXT_DIM))
            .child(SharedString::from(msg.content.clone())),
    }
}

fn render_swarm_view(state: &HiveAiState) -> Stateful<Div> {
    let (running, done, failed) = state.swarm_counts();

    let mut dots = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(4.))
        .pt(px(2.));

    for slot in &state.drones {
        let dot_color = match slot.status {
            DroneStatus::Idle => BORDER,
            DroneStatus::Running => AMBER,
            DroneStatus::Editing => AMBER_BRIGHT,
            DroneStatus::Done => GREEN,
            DroneStatus::Failed => RED,
        };
        dots = dots.child(
            div()
                .w(px(8.))
                .h(px(8.))
                .rounded(px(2.))
                .bg(rgb(dot_color)),
        );
    }

    let task_label = if state.swarm_task.trim().is_empty() {
        "No active swarm task. Enter a prompt below and click Dispatch Swarm.".to_string()
    } else {
        state.swarm_task.clone()
    };

    let summary_card = div()
        .w_full()
        .p(px(10.))
        .rounded(px(8.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child("Swarm Dispatch"),
                )
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(BG_AMBER_TINT))
                        .border_1()
                        .border_color(rgb(AMBER))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(AMBER_BRIGHT))
                        .child(format!("{}/{MAX_SWARM_DRONES}", state.drones.len())),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .line_height(px(16.))
                .text_color(if state.swarm_task.trim().is_empty() {
                    rgb(TEXT_DIM)
                } else {
                    rgb(TEXT_MUTED)
                })
                .child(task_label),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .text_color(rgb(AMBER_BRIGHT))
                        .child(format!("● {running} Running")),
                )
                .child(
                    div()
                        .text_color(rgb(GREEN))
                        .child(format!("● {done} Done")),
                )
                .child(
                    div()
                        .text_color(rgb(RED))
                        .child(format!("● {failed} Failed")),
                ),
        )
        .child(dots);

    let mut list = div()
        .id("hive-ai-swarm-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(10.))
        .py(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(summary_card);

    if !state.swarm_activity.is_empty() {
        let mut feed = div()
            .w_full()
            .p(px(8.))
            .rounded(px(6.))
            .bg(rgb(BG_EDITOR))
            .border_1()
            .border_color(rgb(BORDER))
            .flex()
            .flex_col()
            .gap(px(4.));

        for line in &state.swarm_activity {
            let tag_color = match line.kind {
                ActivityKind::Pass => GREEN,
                ActivityKind::Ok => AMBER_BRIGHT,
                ActivityKind::Progress => AMBER,
                ActivityKind::Fail => RED,
                ActivityKind::Info => TEXT_MUTED,
            };
            let prefix = match line.drone_id {
                Some(id) => format!("#{id:02} "),
                None => String::new(),
            };
            feed = feed.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(tag_color))
                            .child(SharedString::from(line.tag.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(SharedString::from(format!("{prefix}{}", line.text))),
                    ),
            );
        }

        list = list.child(feed);
    }

    for msg in &state.messages {
        list = list.child(render_chat_message(msg));
    }

    list
}

fn render_composer(
    state: &HiveAiState,
    composer_focused: bool,
    composer_focus_handle: Option<gpui::FocusHandle>,
    active_file_name: Option<&str>,
    on_event: impl Fn(HiveAiPanelEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let is_swarm = state.active_tab == HiveAiTab::Swarm;
    let is_streaming = state.is_streaming;

    let on_focus = on_event.clone();
    let on_key = on_event.clone();
    let on_attach_file = on_event.clone();
    let on_attach_memory = on_event.clone();
    let on_clear = on_event.clone();
    let on_stop = on_event.clone();
    let on_loop_toggle = on_event.clone();
    let on_loop_pop = on_event.clone();
    let on_loop_pop_rc = on_event.clone();
    let on_loop_max = on_event.clone();
    let on_loop_goal = on_event.clone();
    let on_loop_stop_cond = on_event.clone();
    let on_stop_loop = on_event.clone();
    let on_primary = on_event;

    let attach_label = if let Some(name) = active_file_name {
        if state.attach_active_file {
            format!("✓ {name}")
        } else {
            format!("+ {name}")
        }
    } else if state.attach_active_file {
        "✓ Active File".to_string()
    } else {
        "+ Active File".to_string()
    };

    let memory_label = if state.attach_memory_context {
        "✓ Memory Context"
    } else {
        "+ Memory Context"
    };

    let draft_text = if state.draft.is_empty() {
        if composer_focused {
            "|".to_string()
        } else {
            "Ask Hive or dispatch swarm...".to_string()
        }
    } else if composer_focused {
        format!("{}|", state.draft)
    } else {
        state.draft.clone()
    };
    let draft_color = if state.draft.is_empty() && !composer_focused {
        TEXT_DIM
    } else if state.draft.is_empty() {
        AMBER_BRIGHT
    } else {
        TEXT_PRIMARY
    };

    let mut input_box = div()
        .id("hive-ai-composer-input")
        .w_full()
        .min_h(px(64.))
        .max_h(px(160.))
        .p(px(8.))
        .rounded(px(6.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(if composer_focused { AMBER } else { BORDER }))
        .overflow_y_scroll()
        .text_size(px(12.))
        .line_height(px(17.5))
        .text_color(rgb(draft_color))
        .cursor_text()
        .hover(|s| s.border_color(rgb(if composer_focused { AMBER_BRIGHT } else { 0x3b4252 })))
        .on_mouse_down(gpui::MouseButton::Left, move |_, w, c| {
            c.stop_propagation();
            on_focus(HiveAiPanelEvent::FocusComposer, w, c);
        });
    if let Some(handle) = &composer_focus_handle {
        input_box = input_box.track_focus(handle);
    }
    let input_box = input_box
        .on_key_down(move |ev: &KeyDownEvent, w, c| {
            let ks = &ev.keystroke;
            let paste = (ks.modifiers.control || ks.modifiers.platform)
                && ks.key.eq_ignore_ascii_case("v");
            on_key(
                HiveAiPanelEvent::ComposerKeyDown {
                    key: ks.key.clone(),
                    text: ks.key_char.clone(),
                    shift: ks.modifiers.shift,
                    paste,
                },
                w,
                c,
            );
        })
        .child(SharedString::from(draft_text));

    let attach_file_pill = div()
        .id("hive-ai-attach-file")
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if state.attach_active_file {
            AMBER
        } else {
            BORDER
        }))
        .bg(rgb(if state.attach_active_file {
            BG_AMBER_TINT
        } else {
            BG_INPUT
        }))
        .text_size(px(10.5))
        .text_color(rgb(if state.attach_active_file {
            AMBER_BRIGHT
        } else {
            TEXT_MUTED
        }))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(AMBER)).text_color(rgb(TEXT_PRIMARY)))
        .on_click(move |_, w, c| on_attach_file(HiveAiPanelEvent::ToggleAttachActiveFile, w, c))
        .child(attach_label);

    let attach_memory_pill = div()
        .id("hive-ai-attach-memory")
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if state.attach_memory_context {
            AMBER
        } else {
            BORDER
        }))
        .bg(rgb(if state.attach_memory_context {
            BG_AMBER_TINT
        } else {
            BG_INPUT
        }))
        .text_size(px(10.5))
        .text_color(rgb(if state.attach_memory_context {
            AMBER_BRIGHT
        } else {
            TEXT_MUTED
        }))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(AMBER)).text_color(rgb(TEXT_PRIMARY)))
        .on_click(move |_, w, c| {
            on_attach_memory(HiveAiPanelEvent::ToggleAttachMemoryContext, w, c)
        })
        .child(memory_label);

    let clear_btn = div()
        .id("hive-ai-clear-messages")
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(10.5))
        .text_color(rgb(TEXT_DIM))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
        .on_click(move |_, w, c| on_clear(HiveAiPanelEvent::ClearMessages, w, c))
        .child("Clear");

    let context_row = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.))
        .child(attach_file_pill)
        .child(attach_memory_pill)
        .child(clear_btn);

    let mut action_buttons = div().flex().flex_row().items_center().gap(px(6.));

    let loop_on = state.improve_loop.config.enabled;
    let loop_running = state.improve_loop.running;
    let loop_pill = div()
        .flex()
        .flex_row()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if loop_on || loop_running { AMBER } else { BORDER }))
        .bg(rgb(if loop_on || loop_running { BG_AMBER_TINT } else { BG_CARD }))
        .overflow_hidden()
        .child(
            div()
                .id("hive-ai-loop-toggle")
                .px(px(7.))
                .py(px(4.))
                .text_size(px(11.))
                .font_weight(if loop_on || loop_running { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(rgb(if loop_on || loop_running { AMBER_BRIGHT } else { TEXT_MUTED }))
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(TEXT_PRIMARY)))
                .on_click(move |_, w, c| on_loop_toggle(HiveAiPanelEvent::ToggleLoop, w, c))
                .on_mouse_down(gpui::MouseButton::Right, move |_, w, c| {
                    on_loop_pop_rc(HiveAiPanelEvent::ToggleLoopPopover, w, c);
                })
                .child(format!("Loop {}", state.improve_loop.config.max_iterations_label())),
        )
        .child(
            div()
                .id("hive-ai-loop-chevron")
                .px(px(4.))
                .py(px(4.))
                .border_l_1()
                .border_color(rgb(BORDER))
                .text_size(px(10.))
                .text_color(rgb(if loop_on { AMBER_BRIGHT } else { TEXT_DIM }))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                .on_click(move |_, w, c| on_loop_pop(HiveAiPanelEvent::ToggleLoopPopover, w, c))
                .child("▾"),
        );
    action_buttons = action_buttons.child(loop_pill);

    if loop_running {
        action_buttons = action_buttons.child(
            div()
                .id("hive-ai-stop-loop-btn")
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(RED))
                .bg(rgb(BG_INPUT))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(RED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BG_HOVER)))
                .on_click(move |_, w, c| on_stop_loop(HiveAiPanelEvent::StopLoop, w, c))
                .child("Stop Loop"),
        );
    }

    if is_swarm || is_streaming {
        let stop_label = if is_swarm { "Stop Swarm" } else { "Stop" };
        action_buttons = action_buttons.child(
            div()
                .id("hive-ai-stop-btn")
                .px(px(9.))
                .py(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(RED))
                .bg(rgb(BG_INPUT))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(RED))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BG_HOVER)))
                .on_click(move |_, w, c| {
                    let ev = if is_swarm {
                        HiveAiPanelEvent::StopSwarm
                    } else {
                        HiveAiPanelEvent::Stop
                    };
                    on_stop(ev, w, c);
                })
                .child(stop_label),
        );
    }

    let primary_label = if is_swarm { "Dispatch Swarm" } else { "Send" };
    action_buttons = action_buttons.child(
        div()
            .id("hive-ai-send-dispatch")
            .px(px(11.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(rgb(AMBER))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(AMBER_INK))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(AMBER_BRIGHT)))
            .on_click(move |_, w, c| {
                let ev = if is_swarm {
                    HiveAiPanelEvent::DispatchSwarm
                } else {
                    HiveAiPanelEvent::Send
                };
                on_primary(ev, w, c);
            })
            .child(primary_label),
    );

    let status_text = if state.improve_loop.running {
        format!("Loop #{} · {}", state.improve_loop.iteration, state.improve_loop.phase)
    } else if !state.status_text.is_empty() {
        state.status_text.clone()
    } else if let Some(usage) = state.last_usage {
        format!(
            "{} in · {} out · {} total",
            usage.prompt_tokens, usage.completion_tokens, usage.total_tokens
        )
    } else {
        "Ready".to_string()
    };

    let footer_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(10.))
                .text_color(rgb(if state.improve_loop.running { AMBER_BRIGHT } else { TEXT_DIM }))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(SharedString::from(status_text)),
        )
        .child(action_buttons);

    let mut container = div()
        .w_full()
        .flex_none()
        .p(px(10.))
        .bg(rgb(BG_CARD))
        .border_t_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(6.));

    if state.improve_loop.popover_open {
        let mut max_row = div().flex().flex_row().items_center().gap(px(4.));
        for (label, val) in [("3", Some(3)), ("5", Some(5)), ("10", Some(10)), ("∞", None)] {
            let active = state.improve_loop.config.max_iterations == val;
            let cb = on_loop_max.clone();
            max_row = max_row.child(
                div()
                    .id(SharedString::from(format!("loop-max-{label}")))
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if active { AMBER } else { BORDER }))
                    .bg(rgb(if active { BG_AMBER_TINT } else { BG_INPUT }))
                    .text_size(px(10.5))
                    .text_color(rgb(if active { AMBER_BRIGHT } else { TEXT_MUTED }))
                    .cursor_pointer()
                    .on_click(move |_, w, c| cb(HiveAiPanelEvent::SetLoopMax(val), w, c))
                    .child(label),
            );
        }

        let mut goal_row = div().flex().flex_row().items_center().gap(px(4.));
        for mode in [LoopGoalMode::Stabilize, LoopGoalMode::ExpandAndPolish] {
            let active = state.improve_loop.config.goal_mode == mode;
            let cb = on_loop_goal.clone();
            goal_row = goal_row.child(
                div()
                    .id(SharedString::from(format!("loop-goal-{}", mode.label())))
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if active { AMBER } else { BORDER }))
                    .bg(rgb(if active { BG_AMBER_TINT } else { BG_INPUT }))
                    .text_size(px(10.5))
                    .text_color(rgb(if active { AMBER_BRIGHT } else { TEXT_MUTED }))
                    .cursor_pointer()
                    .on_click(move |_, w, c| cb(HiveAiPanelEvent::SetLoopGoal(mode), w, c))
                    .child(mode.label()),
            );
        }

        let mut stop_row = div().flex().flex_row().flex_wrap().items_center().gap(px(4.));
        for cond in [LoopStopCondition::ManualStop, LoopStopCondition::StopOnClean] {
            let active = state.improve_loop.config.stop_condition == cond;
            let cb = on_loop_stop_cond.clone();
            stop_row = stop_row.child(
                div()
                    .id(SharedString::from(format!("loop-stop-{}", cond.label())))
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(if active { AMBER } else { BORDER }))
                    .bg(rgb(if active { BG_AMBER_TINT } else { BG_INPUT }))
                    .text_size(px(10.5))
                    .text_color(rgb(if active { AMBER_BRIGHT } else { TEXT_MUTED }))
                    .cursor_pointer()
                    .on_click(move |_, w, c| cb(HiveAiPanelEvent::SetLoopStop(cond), w, c))
                    .child(cond.label()),
            );
        }

        container = container.child(
            div()
                .w_full()
                .p(px(8.))
                .rounded(px(6.))
                .bg(rgb(BG_SIDEBAR))
                .border_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(10.5)).text_color(rgb(TEXT_MUTED)).child("Max iterations"))
                        .child(max_row),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(div().text_size(px(10.5)).text_color(rgb(TEXT_MUTED)).child("Goal mode"))
                        .child(goal_row),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(div().text_size(px(10.5)).text_color(rgb(TEXT_MUTED)).child("Stop condition"))
                        .child(stop_row),
                ),
        );
    }

    if let Some(summary) = &state.improve_loop.summary {
        container = container.child(
            div()
                .w_full()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(5.))
                .bg(rgb(BG_SIDEBAR))
                .border_1()
                .border_color(rgb(BORDER))
                .text_size(px(10.5))
                .text_color(rgb(TEXT_MUTED))
                .child(format!(
                    "Completed {} iterations · {} errors fixed · {} files touched ({})",
                    summary.iterations_completed,
                    summary.errors_fixed,
                    summary.files_touched,
                    summary.stopped_reason
                )),
        );
    }

    container
        .child(input_box)
        .child(context_row)
        .child(footer_row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_tabs_and_toggles_settings() {
        let mut state = HiveAiState::new();
        let mut ui = HiveAiPanelState::new(&state);

        assert_eq!(state.active_tab, HiveAiTab::Single);
        assert!(ui.apply_event(
            HiveAiPanelEvent::SelectTab(HiveAiTab::Swarm),
            &mut state,
            None,
            None
        ));
        assert_eq!(state.active_tab, HiveAiTab::Swarm);
        assert!(!ui.apply_event(
            HiveAiPanelEvent::SelectTab(HiveAiTab::Swarm),
            &mut state,
            None,
            None
        ));
        assert!(ui.apply_event(
            HiveAiPanelEvent::SelectTab(HiveAiTab::MemoryGraph),
            &mut state,
            None,
            None
        ));
        assert_eq!(state.active_tab, HiveAiTab::MemoryGraph);

        assert!(!state.settings_open);
        assert!(ui.apply_event(HiveAiPanelEvent::ToggleSettings, &mut state, None, None));
        assert!(state.settings_open);
    }

    #[test]
    fn edits_composer_and_model_selector() {
        let mut state = HiveAiState::new();
        let mut ui = HiveAiPanelState::new(&state);

        ui.apply_event(
            HiveAiPanelEvent::ComposerKeyDown {
                key: "h".into(),
                text: Some("hi".into()),
                shift: false,
                paste: false,
            },
            &mut state,
            None,
            None,
        );
        ui.apply_event(
            HiveAiPanelEvent::ComposerKeyDown {
                key: "enter".into(),
                text: None,
                shift: true,
                paste: false,
            },
            &mut state,
            None,
            None,
        );
        assert_eq!(state.draft, "hi\n");

        ui.apply_event(
            HiveAiPanelEvent::ComposerKeyDown {
                key: "backspace".into(),
                text: None,
                shift: false,
                paste: false,
            },
            &mut state,
            None,
            None,
        );
        assert_eq!(state.draft, "hi");

        ui.apply_event(HiveAiPanelEvent::StartModelEdit, &mut state, None, None);
        assert!(ui.model_editing);
        ui.model_draft = "anthropic/claude-4".into();
        ui.apply_event(HiveAiPanelEvent::CommitModel, &mut state, None, None);
        assert!(!ui.model_editing);
        assert_eq!(state.config.model, "anthropic/claude-4");
    }

    #[test]
    fn toggles_active_file_and_memory_context() {
        let mut state = HiveAiState::new();
        let mut ui = HiveAiPanelState::new(&state);
        let initial_file = state.attach_active_file;
        let initial_mem = state.attach_memory_context;
        ui.apply_event(
            HiveAiPanelEvent::ToggleAttachActiveFile,
            &mut state,
            None,
            None,
        );
        ui.apply_event(
            HiveAiPanelEvent::ToggleAttachMemoryContext,
            &mut state,
            None,
            None,
        );
        assert_eq!(state.attach_active_file, !initial_file);
        assert_eq!(state.attach_memory_context, !initial_mem);
    }

    #[test]
    fn forwards_memory_graph_events() {
        let mut state = HiveAiState::new();
        let mut ui = HiveAiPanelState::new(&state);
        state.set_tab(HiveAiTab::MemoryGraph);

        assert!(ui.apply_event(
            HiveAiPanelEvent::MemoryGraph(MemoryGraphEvent::ZoomIn),
            &mut state,
            None,
            None
        ));
        assert!(ui.apply_event(
            HiveAiPanelEvent::MemoryGraph(MemoryGraphEvent::Close),
            &mut state,
            None,
            None
        ));
        assert_eq!(state.active_tab, HiveAiTab::Single);
    }
}
