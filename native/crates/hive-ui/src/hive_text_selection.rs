// SPDX-License-Identifier: MPL-2.0
//! Selectable chat text for the Hive AI panel.
//!
//! GPUI's `StyledText` does not provide text selection, so the panel registers every drawn text
//! with a shared [`HiveChatSelection`]. A transparent canvas painted behind each text draws the
//! selection highlight, while the message list root hit-tests presses, tracks drags through window
//! mouse listeners and copies the selected slices with their block separators.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, SharedString, Styled, StyledText, TextLayout, Window, canvas,
    div, point, px, rgba,
};

/// Amber-tinted selection highlight (`#f59e0b` at ~40% opacity) for the obsidian + amber UI.
fn selection_color() -> gpui::Rgba {
    rgba(0xf59e0b66)
}

/// Shared selection state for all AI chat messages.
#[derive(Clone, Default)]
pub struct HiveChatSelection {
    inner: Rc<RefCell<SelectionState>>,
}

struct SelectableText {
    layout: TextLayout,
    text: SharedString,
    /// Its bounds as last drawn; none for a text not drawn yet.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Text inserted before this text when the selection spans multiple texts.
    separator: &'static str,
}

#[derive(Default)]
struct SelectionState {
    texts: Vec<SelectableText>,
    anchor: (usize, usize),
    head: (usize, usize),
    selecting: bool,
    focused: bool,
    fingerprint: Vec<(u64, usize)>,
}

impl SelectionState {
    fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }

    fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

impl HiveChatSelection {
    /// Starts drawing a new list of texts. The previous selection stays unless
    /// [`Self::begin_messages`] detects changed messages.
    pub fn begin(&self) {
        self.inner.borrow_mut().texts.clear();
    }

    /// Starts drawing the chat message list and collapses the selection when messages changed.
    pub fn begin_messages(&self, fingerprint: &[(u64, usize)]) {
        let mut state = self.inner.borrow_mut();
        if state.fingerprint != fingerprint {
            state.fingerprint.clear();
            state.fingerprint.extend_from_slice(fingerprint);
            state.anchor = (0, 0);
            state.head = (0, 0);
            state.selecting = false;
        }
        state.texts.clear();
    }

    pub fn is_selecting(&self) -> bool {
        self.inner.borrow().selecting
    }

    pub fn has_focus(&self) -> bool {
        self.inner.borrow().focused
    }

    /// Registers one laid-out text and returns the highlight canvas that paints behind it.
    pub fn register(
        &self,
        layout: &TextLayout,
        text: SharedString,
        separator: &'static str,
    ) -> gpui::Canvas<()> {
        let bounds = Rc::new(Cell::new(None));
        let mut state = self.inner.borrow_mut();
        let index = state.texts.len();
        state.texts.push(SelectableText {
            layout: layout.clone(),
            text: text.clone(),
            bounds: bounds.clone(),
            separator,
        });
        let (start, end) = state.ordered();
        let painted = state.focused
            && !state.is_collapsed()
            && !state.texts.is_empty()
            && (start.0..=end.0).contains(&index);
        let (from, to) = if painted {
            let raw_from = if index == start.0 { start.1 } else { 0 };
            let raw_to = if index == end.0 { end.1 } else { text.len() };
            let from = clamp_boundary(&text, raw_from);
            let to = clamp_boundary(&text, raw_to).max(from);
            (from, to)
        } else {
            (0, 0)
        };
        drop(state);

        let color = selection_color();
        let layout = layout.clone();
        canvas(
            move |drawn, _, _| bounds.set(Some(drawn)),
            move |_, _, window, _| {
                if !painted || from >= to {
                    return;
                }
                for row in text_rows(&layout, from..to) {
                    window.paint_quad(gpui::fill(row, color));
                }
            },
        )
        .absolute()
        .inset_0()
    }

    /// Handles a left press: places the caret, selects a word on double click, and the whole text
    /// on triple click; a shift press extends the previous selection.
    pub fn press(&self, position: Point<Pixels>, click_count: usize, shift: bool) -> bool {
        let mut state = self.inner.borrow_mut();
        let Some(at) = text_at(&state.texts, position) else {
            return false;
        };
        let (anchor, head) = {
            let text = &state.texts[at.0].text;
            match click_count {
                1 if shift => (state.anchor, at),
                1 => (at, at),
                2 => {
                    let word = word_at(text, at.1);
                    ((at.0, word.start), (at.0, word.end))
                }
                _ => ((at.0, 0), (at.0, text.len())),
            }
        };
        state.anchor = anchor;
        state.head = head;
        state.selecting = true;
        state.focused = true;
        true
    }

    /// Extends the selection head to `position` while dragging.
    pub fn update_head(&self, position: Point<Pixels>) -> bool {
        let mut state = self.inner.borrow_mut();
        if !state.selecting {
            return false;
        }
        let Some(at) = text_at(&state.texts, position) else {
            return false;
        };
        if state.head == at {
            return false;
        }
        state.head = at;
        true
    }

    /// Ends an active drag.
    pub fn release(&self) -> bool {
        let mut state = self.inner.borrow_mut();
        if state.selecting {
            state.selecting = false;
            true
        } else {
            false
        }
    }

    /// Collapses the selection and clears chat focus.
    pub fn blur(&self) -> bool {
        let mut state = self.inner.borrow_mut();
        let changed = !state.is_collapsed() || state.selecting || state.focused;
        state.head = state.anchor;
        state.selecting = false;
        state.focused = false;
        changed
    }

    /// Collapses the selection when a press lands outside the chat.
    pub fn collapse_if_active(&self) -> bool {
        self.blur()
    }

    /// Selects every registered text in the chat.
    pub fn select_all(&self) -> bool {
        let mut state = self.inner.borrow_mut();
        let Some(last_index) = state.texts.len().checked_sub(1) else {
            return false;
        };
        let last_len = state.texts[last_index].text.len();
        let target_anchor = (0, 0);
        let target_head = (last_index, last_len);
        let changed = state.anchor != target_anchor || state.head != target_head || !state.focused;
        state.anchor = target_anchor;
        state.head = target_head;
        state.selecting = false;
        state.focused = true;
        changed
    }

    /// Returns the selected text, or an empty string when nothing is selected.
    pub fn text(&self) -> String {
        let state = self.inner.borrow();
        if !state.focused || state.is_collapsed() || state.texts.is_empty() {
            return String::new();
        }
        let (start, end) = state.ordered();
        compose_selected_text(&state.texts, start, end)
    }
}

fn compose_selected_text(
    texts: &[SelectableText],
    start: (usize, usize),
    end: (usize, usize),
) -> String {
    let mut selected = String::new();
    let last_index = texts.len().saturating_sub(1);
    let start_index = start.0.min(last_index);
    let end_index = end.0.min(last_index);
    if start_index > last_index || end_index < start_index {
        return selected;
    }
    for index in start_index..=end_index {
        let entry = &texts[index];
        let from = if index == start.0 {
            clamp_boundary(&entry.text, start.1)
        } else {
            0
        };
        let to = if index == end.0 {
            clamp_boundary(&entry.text, end.1).max(from)
        } else {
            entry.text.len()
        };
        if index > start_index {
            selected.push_str(entry.separator);
        }
        selected.push_str(&entry.text[from..to]);
    }
    selected
}

impl std::fmt::Debug for HiveChatSelection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.inner.borrow();
        f.debug_struct("HiveChatSelection")
            .field("texts", &state.texts.len())
            .field("anchor", &state.anchor)
            .field("head", &state.head)
            .field("selecting", &state.selecting)
            .field("focused", &state.focused)
            .finish()
    }
}

/// Wraps `styled` with a selection highlight canvas behind it.
pub fn selectable_styled(
    selection: &HiveChatSelection,
    text: SharedString,
    styled: StyledText,
    separator: &'static str,
) -> Div {
    let layout = styled.layout().clone();
    let highlight = selection.register(&layout, text, separator);
    div()
        .relative()
        .w_full()
        .child(highlight)
        .child(styled)
}

/// Plain single-style selectable text (used for user/system messages).
pub fn selectable_text(
    selection: &HiveChatSelection,
    text: impl Into<SharedString>,
    separator: &'static str,
) -> Div {
    let text: SharedString = text.into();
    let styled = StyledText::new(text.clone());
    selectable_styled(selection, text, styled, separator)
}

/// Registers window mouse listeners for an active drag and release.
pub fn drag_listener(selection: &HiveChatSelection) -> gpui::Canvas<()> {
    let selecting = selection.is_selecting();
    let selection = selection.clone();
    canvas(|_, _, _| (), move |_, _, window, _| {
        if !selecting {
            return;
        }
        let moved = selection.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _cx| {
            if phase == DispatchPhase::Capture
                && event.pressed_button == Some(MouseButton::Left)
                && moved.update_head(event.position)
            {
                window.refresh();
            }
        });
        let released = selection;
        window.on_mouse_event(move |_event: &MouseUpEvent, phase, window, _cx| {
            if phase == DispatchPhase::Capture && released.release() {
                window.refresh();
            }
        });
    })
    .absolute()
    .size_0()
}

/// Press handler used by the message list root.
pub fn handle_mouse_down(
    selection: &HiveChatSelection,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if !selection.press(event.position, event.click_count, event.modifiers.shift) {
        return false;
    }
    window.refresh();
    cx.stop_propagation();
    true
}

fn clamp_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The text and character boundary nearest to `position`: nearest text vertically first.
fn text_at(texts: &[SelectableText], position: Point<Pixels>) -> Option<(usize, usize)> {
    let distance = |bounds: Bounds<Pixels>| {
        let away = |low: Pixels, high: Pixels, at: Pixels| (low - at).max(at - high).max(px(0.));
        (
            away(bounds.top(), bounds.bottom(), position.y),
            away(bounds.left(), bounds.right(), position.x),
        )
    };
    let mut nearest: Option<(usize, (Pixels, Pixels))> = None;
    for (index, text) in texts.iter().enumerate() {
        let Some(bounds) = text.bounds.get() else {
            continue;
        };
        if nearest.is_none_or(|(_, best)| distance(bounds) < best) {
            nearest = Some((index, distance(bounds)));
        }
    }
    let (index, _) = nearest?;
    Some((index, closest_index(&texts[index].layout, position)))
}

/// The box of `range` on each row of the laid out text.
fn text_rows(layout: &TextLayout, range: Range<usize>) -> Vec<Bounds<Pixels>> {
    let line_height = layout.line_height();
    let left = layout.bounds().origin.x;
    let text = layout.text();
    let indices = text[range.clone()]
        .char_indices()
        .map(|(index, _)| range.start + index)
        .chain([range.end]);
    let mut rows = Vec::new();
    let mut row: Option<(Point<Pixels>, Pixels)> = None;
    for index in indices {
        let Some(position) = layout.position_for_index(index) else {
            continue;
        };
        row = match row {
            Some((start, _)) if start.y == position.y => Some((start, position.x)),
            Some((start, right)) => {
                rows.push(Bounds::from_corners(
                    start,
                    point(right, start.y + line_height),
                ));
                Some((point(left, position.y), position.x))
            }
            None => Some((position, position.x)),
        };
    }
    rows.extend(
        row.map(|(start, right)| Bounds::from_corners(start, point(right, start.y + line_height))),
    );
    rows.retain(|bounds| bounds.size.width > px(0.));
    rows
}

/// The character boundary of the drawn text nearest to `position`: on its row, or the row it is
/// level with.
fn closest_index(layout: &TextLayout, position: Point<Pixels>) -> usize {
    let line_height = layout.line_height();
    let mut origin = layout.bounds().origin;
    let mut start = 0;
    for line in layout.line_layouts() {
        let bottom = origin.y + line.size(line_height).height;
        if position.y < bottom {
            let within = point(position.x - origin.x, (position.y - origin.y).max(px(0.)));
            return start
                + line
                    .closest_index_for_position(within, line_height)
                    .unwrap_or_else(|index| index);
        }
        origin.y = bottom;
        start += line.len() + 1;
    }
    layout.len()
}

/// The word around boundary `at` for double click: a run of letters, digits and `_`, else the
/// character there.
fn word_at(text: &str, at: usize) -> Range<usize> {
    let at = clamp_boundary(text, at);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let Some(here) = text[at..].chars().next().or_else(|| text[..at].chars().next_back()) else {
        return at..at;
    };
    if !is_word(here) {
        let start = if at == text.len() {
            at - here.len_utf8()
        } else {
            at
        };
        return start..start + here.len_utf8();
    }
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(index, _)| index);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(index, _)| at + index);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str, separator: &'static str) -> SelectableText {
        SelectableText {
            layout: TextLayout::default(),
            text: SharedString::from(text.to_string()),
            bounds: Rc::new(Cell::new(None)),
            separator,
        }
    }

    #[test]
    fn composes_selection_across_texts_with_separators() {
        let texts = vec![
            entry("Nowa wiadomość", "\n\n"),
            entry("Druga wiadomość", "\n\n"),
            entry("trzecia", "\n\n"),
        ];
        let selected = compose_selected_text(&texts, (0, 5), (2, 4));
        assert_eq!(selected, "wiadomość\n\nDruga wiadomość\n\ntrze");
    }

    #[test]
    fn collapses_and_clamps_ranges_safely() {
        let texts = vec![entry("alpha", "\n"), entry("beta", "\n")];
        let selected = compose_selected_text(&texts, (0, 100), (5, 50));
        assert_eq!(selected, "\nbeta");
        let unicode = vec![entry("zażółć", "\n")];
        let clamped = compose_selected_text(&unicode, (0, 4), (0, 99));
        assert_eq!(clamped, "ółć");
    }

    #[test]
    fn word_at_handles_words_punctuation_and_unicode() {
        assert_eq!(word_at("hello world_2!", 8), 6..13);
        assert_eq!(word_at("hello world", 21), 6..11);
        assert_eq!(word_at("a, b", 1), 1..2);
        assert_eq!(word_at("zażółć gęślą", 3), 0..10);
    }

    #[test]
    fn blur_collapses_and_select_all_spans_full_text() {
        let selection = HiveChatSelection::default();
        assert!(selection.text().is_empty());
        assert!(!selection.select_all());
        assert!(!selection.blur());
    }
}
