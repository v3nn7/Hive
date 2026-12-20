// SPDX-License-Identifier: MPL-2.0
//! Compact sub-tab navigation for the Hive Swarm view.

use gpui::{
    App, Div, FontWeight, InteractiveElement, KeyDownEvent, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px, rgb,
};

use crate::hive_ai::{DroneStatus, SwarmSection};
use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_AMBER_TINT, BG_HOVER, BG_INPUT, BG_SIDEBAR, BORDER, GREEN,
    TEXT_MUTED, TEXT_PRIMARY,
};

/// Renders the Swarm sub-tab strip with a live indicator while drones are active.
///
/// The Board badge counts real, non-idle drone work items and is omitted when the
/// board is empty to preserve space in the narrow right sidebar.
pub fn render_swarm_tabs(
    state: &crate::hive_ai::HiveAiState,
    on_select: impl Fn(crate::hive_ai::SwarmSection, &mut gpui::Window, &mut gpui::App)
    + Clone
    + 'static,
) -> gpui::Div {
    let selected = state.swarm_section;
    let board_count = state
        .drones
        .iter()
        .filter(|drone| drone.status != DroneStatus::Idle)
        .count();
    let board_badge = (board_count > 0).then_some(board_count);

    let on_overview = on_select.clone();
    let on_board = on_select.clone();
    let on_members = on_select.clone();
    let on_graph = on_select;

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .bg(rgb(BG_SIDEBAR))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(render_swarm_tab(
            "hive-swarm-tab-overview",
            SwarmSection::Overview,
            "Overview",
            None,
            selected,
            0,
            on_overview,
        ))
        .child(render_swarm_tab(
            "hive-swarm-tab-board",
            SwarmSection::Board,
            "Board",
            board_badge,
            selected,
            1,
            on_board,
        ))
        .child(render_swarm_tab(
            "hive-swarm-tab-members",
            SwarmSection::Members,
            "Members",
            None,
            selected,
            2,
            on_members,
        ))
        .child(render_swarm_tab(
            "hive-swarm-tab-graph",
            SwarmSection::Graph,
            "Graph",
            None,
            selected,
            3,
            on_graph,
        ))
        .when(state.active_drone_count() > 0, |strip| {
            strip.child(
                div()
                    .id("hive-swarm-live-indicator")
                    .flex_shrink_0()
                    .size(px(6.))
                    .mx(px(2.))
                    .rounded_full()
                    .bg(rgb(GREEN)),
            )
        })
}

fn render_swarm_tab(
    id: &'static str,
    section: SwarmSection,
    label: &'static str,
    count: Option<usize>,
    selected: SwarmSection,
    tab_index: isize,
    on_select: impl Fn(SwarmSection, &mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let active = section == selected;
    let on_key = on_select.clone();
    let mut tab = div()
        .id(id)
        .tab_index(tab_index)
        .relative()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .px(px(4.))
        .py(px(5.))
        .rounded(px(4.))
        .border_1()
        .border_color(if active { rgb(AMBER) } else { rgb(BG_SIDEBAR) })
        .bg(rgb(if active { BG_AMBER_TINT } else { BG_SIDEBAR }))
        .text_size(px(11.))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(if active { AMBER } else { TEXT_MUTED }))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|style| {
            if active {
                style
                    .bg(rgb(BG_AMBER_TINT))
                    .border_color(rgb(AMBER_BRIGHT))
                    .text_color(rgb(AMBER_BRIGHT))
            } else {
                style
                    .bg(rgb(BG_HOVER))
                    .border_color(rgb(BORDER))
                    .text_color(rgb(TEXT_PRIMARY))
            }
        })
        .focus_visible(|style| {
            if active {
                style
                    .bg(rgb(BG_AMBER_TINT))
                    .border_color(rgb(AMBER_BRIGHT))
                    .text_color(rgb(AMBER_BRIGHT))
            } else {
                style
                    .bg(rgb(BG_HOVER))
                    .border_color(rgb(AMBER))
                    .text_color(rgb(TEXT_PRIMARY))
            }
        })
        .child(label);

    if let Some(count) = count {
        tab = tab.child(
            div()
                .flex_shrink_0()
                .px(px(4.))
                .py(px(1.))
                .rounded(px(3.))
                .bg(rgb(if active { AMBER } else { BG_INPUT }))
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if active { AMBER_INK } else { TEXT_MUTED }))
                .child(count.to_string()),
        );
    }

    if active {
        tab = tab.child(
            div()
                .absolute()
                .bottom(px(0.))
                .left(px(6.))
                .right(px(6.))
                .h(px(2.))
                .rounded_full()
                .bg(rgb(AMBER)),
        );
    }

    tab.on_click(move |_, window, cx| on_select(section, window, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                on_key(section, window, cx);
            }
        })
}
