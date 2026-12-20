// SPDX-License-Identifier: MPL-2.0
//! Minimal OpenRouter settings form rendered inside the right Hive AI panel.
//!
//! Security note: the OpenRouter API key is masked with `•` by default and is
//! never logged, printed, or emitted in `Debug` output.

use std::fmt;
use std::rc::Rc;

use gpui::{
    App, Div, FocusHandle, FontWeight, KeyDownEvent, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};
use hive_ai::{AiConfig, DEFAULT_BASE_URL, DEFAULT_MODEL};

use crate::hive_ai::HiveAiState;

use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_CARD, BG_HOVER, BG_INPUT, BG_SIDEBAR, BORDER, GREEN, RED,
    TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// Which input field currently has keyboard focus in the Hive AI settings form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HiveAiSettingsField {
    ApiKey,
    BaseUrl,
    Model,
    SystemPrompt,
    Temperature,
}

impl HiveAiSettingsField {
    fn next(self) -> Self {
        match self {
            Self::ApiKey => Self::BaseUrl,
            Self::BaseUrl => Self::Model,
            Self::Model => Self::SystemPrompt,
            Self::SystemPrompt => Self::Temperature,
            Self::Temperature => Self::ApiKey,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::ApiKey => Self::Temperature,
            Self::BaseUrl => Self::ApiKey,
            Self::Model => Self::BaseUrl,
            Self::SystemPrompt => Self::Model,
            Self::Temperature => Self::SystemPrompt,
        }
    }
}

/// Interactive events emitted by `render_hive_ai_settings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HiveAiSettingsEvent {
    FocusField(HiveAiSettingsField),
    ToggleShowApiKey,
    KeyDown { field: HiveAiSettingsField, key: String, text: Option<String>, paste: bool, shift: bool },
    Save,
    TestConnection,
    Close,
}

/// Editable draft state for the Hive AI settings form.
///
/// Kept separately from `HiveAiState::config` so edits can be validated before
/// persisting to `~/.hive/ai_config.json`.
#[derive(Clone, Default)]
pub struct HiveAiSettingsState {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub system_prompt: String,
    pub temperature: String,
    pub show_api_key: bool,
    pub active_field: Option<HiveAiSettingsField>,
    pub validation_error: Option<String>,
    pub save_feedback: Option<Result<String, String>>,
    pub initialized: bool,
    focus_handle: Option<FocusHandle>,
}

// Redact `api_key` so it is never accidentally logged or printed via `{:?}`.
impl fmt::Debug for HiveAiSettingsState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HiveAiSettingsState")
            .field("api_key", &if self.api_key.is_empty() { "<empty>" } else { "<redacted>" })
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("system_prompt_len", &self.system_prompt.len())
            .field("temperature", &self.temperature)
            .field("show_api_key", &self.show_api_key)
            .field("active_field", &self.active_field)
            .field("validation_error", &self.validation_error)
            .field("save_feedback", &self.save_feedback)
            .field("initialized", &self.initialized)
            .finish()
    }
}

impl HiveAiSettingsState {
    /// Creates a draft populated from `config`.
    pub fn from_config(config: &AiConfig) -> Self {
        let mut state = Self::default();
        state.sync_from(config);
        state
    }

    /// Populates all form fields from `config` and clears transient feedback.
    pub fn sync_from(&mut self, config: &AiConfig) {
        self.api_key = config.api_key.clone();
        self.base_url = if config.base_url.trim().is_empty() { DEFAULT_BASE_URL.to_owned() } else { config.base_url.clone() };
        self.model = if config.model.trim().is_empty() { DEFAULT_MODEL.to_owned() } else { config.model.clone() };
        self.system_prompt = config.system_prompt.clone().unwrap_or_default();
        self.temperature = config.temperature.map(|t| format!("{t}")).unwrap_or_default();
        self.validation_error = None;
        self.save_feedback = None;
        self.initialized = true;
    }

    /// Returns the API key masked with `•` characters unless `show_api_key` is enabled.
    pub fn displayed_api_key(&self) -> String {
        if self.show_api_key { self.api_key.clone() } else { "•".repeat(self.api_key.chars().count()) }
    }

    /// Validates draft fields and builds an `AiConfig`, preserving non-form fields from `existing`.
    pub fn to_config(&self, existing: &AiConfig) -> Result<AiConfig, String> {
        let base_url = self.base_url.trim();
        let base_url = if base_url.is_empty() { DEFAULT_BASE_URL } else { base_url };
        if !base_url.starts_with("https://") && !base_url.starts_with("http://") {
            return Err("Base URL must start with https:// or http://".to_owned());
        }

        let model = self.model.trim();
        let model = if model.is_empty() { DEFAULT_MODEL } else { model };

        let temp_raw = self.temperature.trim();
        let temperature = if temp_raw.is_empty() {
            None
        } else {
            let parsed: f32 = temp_raw.parse().map_err(|_| "Temperature must be a number between 0.0 and 2.0".to_owned())?;
            if !parsed.is_finite() || !(0.0..=2.0).contains(&parsed) {
                return Err("Temperature must be between 0.0 and 2.0".to_owned());
            }
            Some(parsed)
        };

        let system_prompt = {
            let trimmed = self.system_prompt.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        };

        Ok(AiConfig {
            provider: existing.provider,
            api_key: self.api_key.trim().to_owned(),
            base_url: base_url.to_owned(),
            opencode_api_key: existing.opencode_api_key.clone(),
            opencode_base_url: existing.opencode_base_url.clone(),
            model: model.to_owned(),
            swarm_model: existing.swarm_model.clone(),
            image_model: existing.image_model.clone(),
            allow_image_generation: existing.allow_image_generation,
            cli_binary_path: existing.cli_binary_path.clone(),
            cli_model: existing.cli_model.clone(),
            cli_extra_args: existing.cli_extra_args.clone(),
            system_prompt,
            temperature,
            attach_active_file: existing.attach_active_file,
            turbo_mode: existing.turbo_mode,
        })
    }

    /// Returns a mutable reference to the text buffer for `field`.
    fn field_mut(&mut self, field: HiveAiSettingsField) -> &mut String {
        match field {
            HiveAiSettingsField::ApiKey => &mut self.api_key,
            HiveAiSettingsField::BaseUrl => &mut self.base_url,
            HiveAiSettingsField::Model => &mut self.model,
            HiveAiSettingsField::SystemPrompt => &mut self.system_prompt,
            HiveAiSettingsField::Temperature => &mut self.temperature,
        }
    }

    /// Applies a `HiveAiSettingsEvent` directly against `ai_state` and `self`.
    ///
    /// Returns `true` when any state changed and the panel should re-render.
    pub fn apply_event(&mut self, event: HiveAiSettingsEvent, ai_state: &mut HiveAiState) -> bool {
        match event {
            HiveAiSettingsEvent::FocusField(field) => {
                let changed = self.active_field != Some(field);
                self.active_field = Some(field);
                changed
            }
            HiveAiSettingsEvent::ToggleShowApiKey => {
                self.show_api_key = !self.show_api_key;
                true
            }
            HiveAiSettingsEvent::KeyDown { field, key, text, paste, shift } => {
                self.validation_error = None;
                self.save_feedback = None;
                if field == HiveAiSettingsField::SystemPrompt && key != "tab" && key != "escape" {
                    self.validation_error =
                        Some("System Prompt is locked and cannot be edited.".to_string());
                    return true;
                }
                match key.as_str() {
                    "tab" => {
                        self.active_field = Some(if shift { field.prev() } else { field.next() });
                        true
                    }
                    "escape" => {
                        self.active_field = None;
                        true
                    }
                    "backspace" => {
                        let buf = self.field_mut(field);
                        if buf.pop().is_some() {
                            true
                        } else {
                            false
                        }
                    }
                    "enter" => {
                        if field == HiveAiSettingsField::SystemPrompt {
                            self.system_prompt.push('\n');
                            true
                        } else {
                            self.active_field = Some(field.next());
                            true
                        }
                    }
                    _ if paste => {
                        if let Some(pasted) = text {
                            let cleaned = if field == HiveAiSettingsField::SystemPrompt {
                                pasted
                            } else {
                                pasted.replace(['\r', '\n'], "")
                            };
                            if !cleaned.is_empty() {
                                self.field_mut(field).push_str(&cleaned);
                                return true;
                            }
                        }
                        false
                    }
                    _ => {
                        if let Some(ch) = text {
                            if !ch.is_empty() && !ch.chars().all(char::is_control) {
                                self.field_mut(field).push_str(&ch);
                                return true;
                            }
                        }
                        false
                    }
                }
            }
            HiveAiSettingsEvent::Save => match self.to_config(&ai_state.config) {
                Ok(config) => match ai_state.save_config(config) {
                    Ok(()) => {
                        self.validation_error = None;
                        self.save_feedback = Some(Ok("Saved to ~/.hive/ai_config.json".to_owned()));
                        true
                    }
                    Err(err) => {
                        self.validation_error = Some(err.clone());
                        self.save_feedback = Some(Err(err));
                        true
                    }
                },
                Err(err) => {
                    self.validation_error = Some(err.clone());
                    self.save_feedback = Some(Err(err));
                    true
                }
            },
            HiveAiSettingsEvent::TestConnection => match self.to_config(&ai_state.config) {
                Ok(config) => {
                    if config.api_key.is_empty() {
                        self.validation_error = Some("Enter an OpenRouter API key before testing".to_owned());
                        true
                    } else {
                        self.validation_error = None;
                        ai_state.start_test_connection(Some(config));
                        true
                    }
                }
                Err(err) => {
                    self.validation_error = Some(err);
                    true
                }
            },
            HiveAiSettingsEvent::Close => {
                self.active_field = None;
                self.show_api_key = false;
                ai_state.settings_open = false;
                true
            }
        }
    }

    fn ensure_focus_handle(&mut self, cx: &mut App) -> FocusHandle {
        match &self.focus_handle {
            Some(handle) => handle.clone(),
            None => {
                let handle = cx.focus_handle();
                self.focus_handle = Some(handle.clone());
                handle
            }
        }
    }
}

/// Renders the Hive AI OpenRouter settings view inside the right sidebar panel.
///
/// The caller owns `state` and `draft` and passes an `on_event` callback that
/// typically delegates to `draft.apply_event(event, &mut state)` and calls
/// `cx.notify()`.
pub fn render_hive_ai_settings(
    state: &HiveAiState,
    draft: &mut HiveAiSettingsState,
    _window: &mut Window,
    cx: &mut App,
    on_event: impl Fn(HiveAiSettingsEvent, &mut Window, &mut App) + 'static,
) -> Div {
    if !draft.initialized {
        draft.sync_from(&state.config);
    }
    let focus_handle = draft.ensure_focus_handle(cx);
    let on_event: Rc<dyn Fn(HiveAiSettingsEvent, &mut Window, &mut App)> = Rc::new(on_event);
    let active_field = draft.active_field;

    let key_display = draft.displayed_api_key();
    let show_key = draft.show_api_key;
    let base_url = draft.base_url.clone();
    let model = draft.model.clone();
    let system_prompt = draft.system_prompt.clone();
    let temperature = draft.temperature.clone();
    let validation_error = draft.validation_error.clone();
    let save_feedback = draft.save_feedback.clone();
    let test_status = state.test_status.clone();

    let on_close = on_event.clone();
    let on_toggle_key = on_event.clone();
    let on_save = on_event.clone();
    let on_test = on_event.clone();
    let on_key = on_event.clone();

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(rgb(BORDER))
        .bg(rgb(BG_CARD))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_PRIMARY)).child("Hive AI Settings"))
                .child(div().text_size(px(11.)).text_color(rgb(TEXT_MUTED)).child("OpenRouter configuration (~/.hive/ai_config.json)")),
        )
        .child(
            div()
                .id("hive-ai-settings-close")
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(BG_SIDEBAR))
                .hover(|s| s.bg(rgb(BG_HOVER)).border_color(rgb(AMBER)))
                .cursor_pointer()
                .text_size(px(11.))
                .text_color(rgb(TEXT_PRIMARY))
                .child("Back")
                .on_click(move |_, window, cx| on_close(HiveAiSettingsEvent::Close, window, cx)),
        );

    let api_key_toggle = div()
        .id("hive-ai-settings-toggle-key")
        .px(px(6.))
        .py(px(2.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(BG_SIDEBAR))
        .hover(|s| s.bg(rgb(BG_HOVER)).border_color(rgb(AMBER)))
        .cursor_pointer()
        .text_size(px(10.))
        .text_color(rgb(if show_key { AMBER_BRIGHT } else { TEXT_MUTED }))
        .child(if show_key { "Hide" } else { "Show" })
        .on_click(move |_, window, cx| on_toggle_key(HiveAiSettingsEvent::ToggleShowApiKey, window, cx));

    let api_key_field = field_block(
        "hive-ai-field-api-key",
        "OpenRouter API Key",
        Some(api_key_toggle),
        key_display,
        "sk-or-v1-...",
        active_field == Some(HiveAiSettingsField::ApiKey),
        HiveAiSettingsField::ApiKey,
        false,
        &on_event,
        &focus_handle,
    );

    let base_url_field = field_block(
        "hive-ai-field-base-url",
        "Base URL",
        None,
        base_url,
        DEFAULT_BASE_URL,
        active_field == Some(HiveAiSettingsField::BaseUrl),
        HiveAiSettingsField::BaseUrl,
        false,
        &on_event,
        &focus_handle,
    );

    let model_field = field_block(
        "hive-ai-field-model",
        "Model ID",
        None,
        model,
        DEFAULT_MODEL,
        active_field == Some(HiveAiSettingsField::Model),
        HiveAiSettingsField::Model,
        false,
        &on_event,
        &focus_handle,
    );

    let system_prompt_field = field_block(
        "hive-ai-field-system-prompt",
        "System Prompt (optional)",
        None,
        system_prompt,
        "Optional instructions prepended to each chat...",
        active_field == Some(HiveAiSettingsField::SystemPrompt),
        HiveAiSettingsField::SystemPrompt,
        true,
        &on_event,
        &focus_handle,
    );

    let temperature_field = field_block(
        "hive-ai-field-temperature",
        "Temperature (optional, 0.0–2.0)",
        None,
        temperature,
        "Model default",
        active_field == Some(HiveAiSettingsField::Temperature),
        HiveAiSettingsField::Temperature,
        false,
        &on_event,
        &focus_handle,
    );

    let mut form = div()
        .id("hive-ai-settings-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(12.))
        .child(api_key_field)
        .child(base_url_field)
        .child(model_field)
        .child(system_prompt_field)
        .child(temperature_field);

    if let Some(err) = validation_error {
        form = form.child(status_banner(err, false));
    } else if let Some(feedback) = save_feedback {
        match feedback {
            Ok(msg) => form = form.child(status_banner(msg, true)),
            Err(err) => form = form.child(status_banner(err, false)),
        }
    }

    if let Some(status) = test_status {
        match status {
            Ok(msg) => form = form.child(status_banner(msg, true)),
            Err(err) => form = form.child(status_banner(err, false)),
        }
    }

    let footer = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(rgb(BORDER))
        .bg(rgb(BG_CARD))
        .child(
            div()
                .id("hive-ai-settings-test")
                .px(px(10.))
                .py(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(AMBER))
                .bg(rgb(BG_SIDEBAR))
                .hover(|s| s.bg(rgb(BG_HOVER)).border_color(rgb(AMBER_BRIGHT)))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(AMBER_BRIGHT))
                .child("Test Connection")
                .on_click(move |_, window, cx| on_test(HiveAiSettingsEvent::TestConnection, window, cx)),
        )
        .child(
            div()
                .id("hive-ai-settings-save")
                .px(px(14.))
                .py(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(AMBER))
                .bg(rgb(AMBER))
                .hover(|s| s.bg(rgb(AMBER_BRIGHT)).border_color(rgb(AMBER_BRIGHT)))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(AMBER_INK))
                .child("Save")
                .on_click(move |_, window, cx| on_save(HiveAiSettingsEvent::Save, window, cx)),
        );

    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(rgb(BG_SIDEBAR))
        .text_color(rgb(TEXT_PRIMARY))
        .track_focus(&focus_handle)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let Some(field) = active_field else { return };
            let modifiers = event.keystroke.modifiers;
            let is_paste = event.keystroke.key == "v" && (modifiers.control || modifiers.platform);
            let text = if is_paste {
                cx.read_from_clipboard().and_then(|item| item.text())
            } else {
                event.keystroke.key_char.clone()
            };
            on_key(
                HiveAiSettingsEvent::KeyDown {
                    field,
                    key: event.keystroke.key.clone(),
                    text,
                    paste: is_paste,
                    shift: modifiers.shift,
                },
                window,
                cx,
            );
            cx.stop_propagation();
        })
        .child(header)
        .child(form)
        .child(footer)
}

#[allow(clippy::too_many_arguments)]
fn field_block(
    id: &'static str,
    label: &'static str,
    label_action: Option<Stateful<Div>>,
    value: String,
    placeholder: &'static str,
    focused: bool,
    field: HiveAiSettingsField,
    multiline: bool,
    on_event: &Rc<dyn Fn(HiveAiSettingsEvent, &mut Window, &mut App)>,
    focus_handle: &FocusHandle,
) -> Div {
    let is_empty = value.is_empty();
    let display: SharedString = if is_empty { placeholder.into() } else { value.into() };
    let on_focus = on_event.clone();
    let focus_handle = focus_handle.clone();

    let mut header = div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(TEXT_MUTED)).child(label));
    if let Some(action) = label_action {
        header = header.child(action);
    }

    let mut input = div()
        .id(id)
        .w_full()
        .px(px(8.))
        .py(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if focused { AMBER } else { BORDER }))
        .bg(rgb(BG_INPUT))
        .hover(|s| s.border_color(rgb(if focused { AMBER_BRIGHT } else { TEXT_DIM })))
        .cursor_text()
        .text_size(px(12.))
        .text_color(rgb(if is_empty { TEXT_DIM } else { TEXT_PRIMARY }))
        .overflow_hidden()
        .on_click(move |_, window, cx| {
            focus_handle.focus(window, cx);
            on_focus(HiveAiSettingsEvent::FocusField(field), window, cx);
        });

    if multiline {
        input = input.min_h(px(64.)).child(display);
    } else {
        input = input.whitespace_nowrap().child(display);
    }

    div().flex().flex_col().gap(px(4.)).child(header).child(input)
}

fn status_banner(message: String, ok: bool) -> Div {
    let color = if ok { GREEN } else { RED };
    div()
        .w_full()
        .px(px(8.))
        .py(px(6.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(color))
        .bg(rgb(BG_CARD))
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_api_key_by_default_and_redacts_debug() {
        let secret = "sk-or-v1-supersecret";
        let draft = HiveAiSettingsState::from_config(&AiConfig { api_key: secret.to_owned(), ..AiConfig::default() });
        assert_eq!(draft.displayed_api_key(), "•".repeat(secret.chars().count()));
        let debug_str = format!("{draft:?}");
        assert!(!debug_str.contains(secret));
        assert!(debug_str.contains("<redacted>"));
    }

    #[test]
    fn validates_base_url_and_temperature() {
        let existing = AiConfig::default();
        let mut draft = HiveAiSettingsState::from_config(&existing);
        draft.base_url = "ftp://invalid.example".to_owned();
        assert!(draft.to_config(&existing).is_err());

        draft.base_url = DEFAULT_BASE_URL.to_owned();
        draft.temperature = "2.5".to_owned();
        assert!(draft.to_config(&existing).is_err());

        draft.temperature = "0.7".to_owned();
        let cfg = draft.to_config(&existing).expect("valid config");
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(cfg.temperature, Some(0.7));
    }

    #[test]
    fn empty_fields_fall_back_to_defaults_and_preserve_attach_flag() {
        let existing = AiConfig { attach_active_file: true, ..AiConfig::default() };
        let draft = HiveAiSettingsState {
            base_url: "   ".to_owned(),
            model: "   ".to_owned(),
            system_prompt: "  ".to_owned(),
            temperature: String::new(),
            ..HiveAiSettingsState::default()
        };
        let cfg = draft.to_config(&existing).expect("defaults valid");
        assert_eq!(cfg.base_url, DEFAULT_BASE_URL);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(cfg.system_prompt, None);
        assert_eq!(cfg.temperature, None);
        assert!(cfg.attach_active_file);
    }

    #[test]
    fn apply_event_edits_and_closes() {
        let mut ai_state = HiveAiState::new();
        ai_state.settings_open = true;
        let mut draft = HiveAiSettingsState::from_config(&ai_state.config);

        assert!(draft.apply_event(
            HiveAiSettingsEvent::KeyDown {
                field: HiveAiSettingsField::Model,
                key: "a".to_owned(),
                text: Some("x".to_owned()),
                paste: false,
                shift: false,
            },
            &mut ai_state
        ));
        assert!(draft.model.ends_with('x'));

        assert!(draft.apply_event(HiveAiSettingsEvent::ToggleShowApiKey, &mut ai_state));
        assert!(draft.show_api_key);

        assert!(draft.apply_event(HiveAiSettingsEvent::Close, &mut ai_state));
        assert!(!ai_state.settings_open);
        assert!(!draft.show_api_key);
    }
}
