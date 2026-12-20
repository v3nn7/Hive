// SPDX-License-Identifier: MPL-2.0
//! Inline proposed drone diff overlay card rendered above/inside the center editor.
//!
//! Styled with Hive's shared obsidian + amber/gold palette (`crate::hive_theme`):
//! - Obsidian card with `1px` border, rounded corners, and top amber accent strip.
//! - Header showing the amber drone badge (`Drone #14 · <role> · <relative_time>`),
//!   file path pill, +/- line counters, and close button.
//! - Recessed monospace diff block with syntax-colored text and subtle green/red line highlighting.
//! - Compact action bar: `Accept Diff (Enter)`, `Reject`, `Review Code`, `Diff View`.

use std::ops::Range;

use gpui::{
    App, Div, FontWeight, HighlightStyle, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Window, div, px, rgb,
};

use crate::hive_ai::{DiffLineKind, InlineDroneDiff};
use crate::hive_diff_syntax::{syntax_color, tokenize_diff_line};

use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_AMBER_TINT, BG_CARD, BG_HOVER, BG_INPUT, BORDER, GREEN,
    GREEN_DIFF_BG, RED, RED_DIFF_BG, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// Action events emitted by [`render_inline_drone_diff`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DroneDiffEvent {
    Accept,
    Reject,
    ReviewCode,
    DiffView,
    Close,
}

/// Counts `(added, removed)` lines in an [`InlineDroneDiff`].
fn diff_counts(diff: &InlineDroneDiff) -> (usize, usize) {
    let mut added = 0;
    let mut removed = 0;
    for (kind, _) in &diff.lines {
        match kind {
            DiffLineKind::Added => added += 1,
            DiffLineKind::Removed => removed += 1,
            DiffLineKind::Context => {}
        }
    }
    (added, removed)
}

/// Builds syntax highlights for a diff line's content, excluding its display prefix.
fn diff_line_highlights(
    prefix: &str,
    text: &str,
    file_path: &str,
    muted: bool,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let diff_line = format!("{prefix}{text}");
    let tokens = tokenize_diff_line(&diff_line, file_path);
    let tokenized: String = tokens.iter().map(|token| token.text.as_str()).collect();
    // Some tokenizers retain the leading diff marker; the UI renders it separately.
    let prefix_bytes = if tokenized == diff_line { prefix.len() } else { 0 };
    let mut highlights = Vec::with_capacity(tokens.len());
    let mut offset = 0;

    for token in tokens {
        let start = offset;
        offset += token.text.len();
        if offset <= prefix_bytes {
            continue;
        }
        let mut style = HighlightStyle::default();
        style.color = Some(rgb(syntax_color(token.kind)).into());
        if muted {
            // Fade the whole run toward the row background without losing its syntax hue.
            style.fade_out = Some(0.45);
        }
        highlights.push((start.saturating_sub(prefix_bytes)..offset - prefix_bytes, style));
    }

    highlights
}

/// Renders an obsidian + amber inline drone diff overlay card.
pub fn render_inline_drone_diff(
    diff: &InlineDroneDiff,
    on_event: impl Fn(DroneDiffEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let (added, removed) = diff_counts(diff);

    let on_close = on_event.clone();
    let on_accept = on_event.clone();
    let on_reject = on_event.clone();
    let on_review = on_event.clone();
    let on_diff_view = on_event;

    let accent_strip = div().w_full().h(px(2.)).bg(rgb(AMBER));

    let badge_label = SharedString::from(format!(
        "Drone #{:02} · {} · {}",
        diff.drone_id, diff.role, diff.relative_time
    ));

    let drone_badge = div()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(rgb(BG_AMBER_TINT))
        .border_1()
        .border_color(rgb(AMBER))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(AMBER)))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(AMBER))
                .whitespace_nowrap()
                .child(badge_label),
        );

    let file_pill = div()
        .min_w_0()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .font_family("monospace")
        .text_size(px(11.))
        .text_color(rgb(TEXT_PRIMARY))
        .truncate()
        .child(SharedString::from(diff.file_path.clone()));

    let stats = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .font_family("monospace")
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(div().text_color(rgb(GREEN)).child(format!("+{added}")))
        .child(div().text_color(rgb(RED)).child(format!("-{removed}")));

    let close_btn = div()
        .id("hive-drone-diff-close")
        .w(px(20.))
        .h(px(20.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .text_color(rgb(TEXT_DIM))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
        .on_click(move |_, window, cx| on_close(DroneDiffEvent::Close, window, cx))
        .child("×");

    let header = div()
        .w_full()
        .px(px(10.))
        .py(px(7.))
        .border_b_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(drone_badge)
                .child(file_pill),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(stats)
                .child(close_btn),
        );

    let mut diff_block = div()
        .w_full()
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(5.))
        .py(px(4.))
        .overflow_hidden()
        .flex()
        .flex_col()
        .font_family("monospace")
        .text_size(px(11.5))
        .line_height(px(17.));

    if diff.lines.is_empty() {
        diff_block = diff_block.child(
            div()
                .px(px(10.))
                .py(px(6.))
                .text_color(rgb(TEXT_DIM))
                .child("No diff lines reported."),
        );
    } else {
        for (kind, text) in &diff.lines {
            let (row_bg, prefix, prefix_color, text_color) = match kind {
                DiffLineKind::Added => (GREEN_DIFF_BG, "+", GREEN, TEXT_PRIMARY),
                DiffLineKind::Removed => (RED_DIFF_BG, "-", RED, TEXT_PRIMARY),
                DiffLineKind::Context => (BG_INPUT, " ", TEXT_DIM, TEXT_MUTED),
            };
            diff_block = diff_block.child(
                div()
                    .w_full()
                    .px(px(8.))
                    .bg(rgb(row_bg))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(10.))
                            .flex_shrink_0()
                            .text_color(rgb(prefix_color))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(prefix),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(text_color))
                            .overflow_x_hidden()
                            .child(
                                StyledText::new(SharedString::from(text.clone())).with_highlights(
                                    diff_line_highlights(
                                        prefix,
                                        text,
                                        &diff.file_path,
                                        matches!(kind, DiffLineKind::Context),
                                    ),
                                ),
                            ),
                    ),
            );
        }
    }

    let diff_wrapper = div().w_full().px(px(10.)).pt(px(8.)).pb(px(6.)).child(diff_block);

    let accept_btn = div()
        .id("hive-drone-diff-accept")
        .px(px(10.))
        .py(px(4.))
        .rounded(px(4.))
        .bg(rgb(AMBER))
        .border_1()
        .border_color(rgb(AMBER))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(AMBER_INK))
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|s| s.bg(rgb(AMBER_BRIGHT)).border_color(rgb(AMBER_BRIGHT)))
        .on_click(move |_, window, cx| on_accept(DroneDiffEvent::Accept, window, cx))
        .child("Accept Diff (Enter)");

    let reject_btn = div()
        .id("hive-drone-diff-reject")
        .px(px(9.))
        .py(px(4.))
        .rounded(px(4.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_MUTED))
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|s| {
            s.bg(rgb(RED_DIFF_BG))
                .border_color(rgb(RED))
                .text_color(rgb(RED))
        })
        .on_click(move |_, window, cx| on_reject(DroneDiffEvent::Reject, window, cx))
        .child("Reject");

    let review_btn = div()
        .id("hive-drone-diff-review")
        .px(px(9.))
        .py(px(4.))
        .rounded(px(4.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_MUTED))
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|s| {
            s.bg(rgb(BG_HOVER))
                .border_color(rgb(AMBER))
                .text_color(rgb(TEXT_PRIMARY))
        })
        .on_click(move |_, window, cx| on_review(DroneDiffEvent::ReviewCode, window, cx))
        .child("Review Code");

    let diff_view_btn = div()
        .id("hive-drone-diff-view")
        .px(px(9.))
        .py(px(4.))
        .rounded(px(4.))
        .bg(rgb(BG_INPUT))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(TEXT_MUTED))
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(|s| {
            s.bg(rgb(BG_HOVER))
                .border_color(rgb(AMBER))
                .text_color(rgb(TEXT_PRIMARY))
        })
        .on_click(move |_, window, cx| on_diff_view(DroneDiffEvent::DiffView, window, cx))
        .child("Diff View");

    let action_bar = div()
        .w_full()
        .px(px(10.))
        .pt(px(2.))
        .pb(px(8.))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(accept_btn)
                .child(reject_btn)
                .child(review_btn)
                .child(diff_view_btn),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(rgb(TEXT_DIM))
                .whitespace_nowrap()
                .child("Esc to dismiss"),
        );

    div()
        .w_full()
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(8.))
        .overflow_hidden()
        .flex()
        .flex_col()
        .text_color(rgb(TEXT_PRIMARY))
        .child(accent_strip)
        .child(header)
        .child(diff_wrapper)
        .child(action_bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_highlights_cover_content_and_mute_only_context_lines() {
        let text = "let answer = 42;";
        let added = diff_line_highlights("+", text, "src/main.rs", false);
        assert!(!added.is_empty());
        assert!(added.iter().all(|(range, style)| {
            range.start < range.end
                && range.end <= text.len()
                && style.color.is_some()
                && style.fade_out.is_none()
        }));

        let context = diff_line_highlights(" ", text, "src/main.rs", true);
        assert!(!context.is_empty());
        assert!(context.iter().all(|(range, style)| {
            range.start < range.end
                && range.end <= text.len()
                && style.color.is_some()
                && style.fade_out == Some(0.45)
        }));
    }

    #[test]
    fn syntax_highlights_ignore_an_empty_diff_line() {
        assert!(diff_line_highlights("+", "", "src/main.rs", false).is_empty());
    }

    #[test]
    fn diff_counts_tracks_added_and_removed_lines() {
        let diff = InlineDroneDiff {
            drone_id: 14,
            role: "Refactor".to_string(),
            relative_time: "2s ago".to_string(),
            file_path: "src/main.rs".to_string(),
            lines: vec![
                (DiffLineKind::Context, "fn main() {".to_string()),
                (DiffLineKind::Removed, "    old_call();".to_string()),
                (DiffLineKind::Added, "    new_call();".to_string()),
                (DiffLineKind::Added, "    trace_ok();".to_string()),
                (DiffLineKind::Context, "}".to_string()),
            ],
        };
        assert_eq!(diff_counts(&diff), (2, 1));
    }

    #[test]
    fn diff_counts_empty_is_zero() {
        let diff = InlineDroneDiff {
            drone_id: 1,
            role: "Worker".to_string(),
            relative_time: "now".to_string(),
            file_path: "README.md".to_string(),
            lines: Vec::new(),
        };
        assert_eq!(diff_counts(&diff), (0, 0));
    }
}
