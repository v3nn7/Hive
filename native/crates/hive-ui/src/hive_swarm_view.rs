// SPDX-License-Identifier: MPL-2.0
//! Native GPUI content views for the Hive Swarm workspace.
//!
//! The overview, board, and members views share the same obsidian + amber surface
//! language and deliberately render drones only. They are content-only: the parent
//! owns the Swarm section tabs and composer.

use std::collections::HashSet;

use gpui::{
    Div, FontWeight, InteractiveElement, MouseButton, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, px, rgb,
};

use crate::hive_ai::{ActivityKind, DroneSlot, DroneStatus, HiveAiState, SwarmActivityLine};
use crate::hive_drone_icon::drone_icon;
use crate::hive_text_selection::{
    HiveChatSelection, drag_listener, handle_mouse_down, selectable_text,
};
use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, BG_AMBER_TINT, BG_CARD, BG_HOVER, BG_INPUT, BG_SIDEBAR, BORDER, GREEN,
    RED, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// Renders the calm Swarm overview: goal, live counters, prioritized activity, and
/// a compact summary of the whole drone team.
pub fn render_swarm_overview(
    state: &crate::hive_ai::HiveAiState,
    selection: &HiveChatSelection,
) -> Stateful<Div> {
    selection.begin();

    let (running, done, failed) = state.swarm_counts();
    let team = TeamSummary::from_state(state);
    let status = if failed > 0 {
        ("Needs Attention", RED)
    } else if running > 0 {
        ("In Progress", AMBER)
    } else if done > 0 {
        ("Ready For Review", GREEN)
    } else {
        ("Ready", TEXT_MUTED)
    };

    let press_selection = selection.clone();
    let drag_selection = selection.clone();
    let mut view = div()
        .id("hive-swarm-overview-scroll")
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .bg(rgb(BG_SIDEBAR))
        .px(px(12.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(drag_listener(&drag_selection))
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let _ = handle_mouse_down(&press_selection, event, window, cx);
        });

    view = view
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(section_label("Swarm"))
                        .child(
                            div()
                                .text_size(px(19.))
                                .line_height(px(24.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .child("Overview"),
                        ),
                )
                .child(status_pill_label(status.0, status.1)),
        )
        .child(render_goal_card(state, selection))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(7.))
                .child(render_metric("Running", running, AMBER))
                .child(render_metric("Done", done, GREEN))
                .child(render_metric("Failed", failed, RED)),
        );

    if !state.swarm_activity.is_empty() {
        view = view.child(render_activity(state.swarm_activity.as_slice(), selection));
    }

    view.child(render_team_summary(&team))
}

/// Renders a compact, vertically stacked board grouped by the real drone
/// lifecycle: failed drones need attention, running/editing drones are active,
/// and done drones are ready for review.
pub fn render_swarm_board(state: &HiveAiState) -> Stateful<Div> {
    let mut view = content_scroll("hive-swarm-board-scroll").child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(section_label("Swarm"))
            .child(
                div()
                    .text_size(px(19.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT_PRIMARY))
                    .child("Drone Board"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("A clear view of what needs you and what is moving."),
            ),
    );

    let (running, done, failed) = state.swarm_counts();
    view = view.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.))
            .child(mini_count("Running", running, AMBER))
            .child(mini_count("Review", done, GREEN))
            .child(mini_count("Needs You", failed, RED)),
    );

    let groups: [(&str, u32, &[DroneStatus], &str); 3] = [
        (
            "Needs You",
            RED,
            &[DroneStatus::Failed],
            "Failed drones waiting for your attention.",
        ),
        (
            "Running",
            AMBER,
            &[DroneStatus::Running, DroneStatus::Editing],
            "Drones working through the task.",
        ),
        (
            "Review",
            GREEN,
            &[DroneStatus::Done],
            "Done drones with changes to inspect.",
        ),
    ];

    let mut visible_drones = 0;
    for (title, color, statuses, description) in groups {
        let members: Vec<&DroneSlot> = state
            .drones
            .iter()
            .filter(|drone| statuses.contains(&drone.status))
            .collect();
        if members.is_empty() {
            continue;
        }
        visible_drones += members.len();
        let mut section = div().w_full().flex().flex_col().gap(px(7.)).child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(div().w(px(3.)).h(px(15.)).rounded_full().bg(rgb(color)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .child(format!("{title} · {}", members.len())),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .line_height(px(14.))
                                .text_color(rgb(TEXT_DIM))
                                .child(description),
                        ),
                ),
        );

        for drone in members {
            section = section.child(render_drone_card(drone));
        }
        view = view.child(section);
    }

    if visible_drones == 0 {
        view = view.child(render_empty_state(
            "Board Is Clear",
            "No drones are active. Dispatch a task and their progress will appear here.",
        ));
    } else {
        view = view.child(
            div()
                .w_full()
                .px(px(2.))
                .py(px(2.))
                .text_size(px(10.5))
                .line_height(px(15.))
                .text_color(rgb(TEXT_DIM))
                .child("Done drones stay in Review until you have inspected their changes."),
        );
    }

    view
}

/// Renders every non-idle drone as a responsive member card, with identity,
/// role, current file, progress, lifecycle status, and line-change counts.
pub fn render_swarm_members(state: &HiveAiState) -> Stateful<Div> {
    let members: Vec<&DroneSlot> = state
        .drones
        .iter()
        .filter(|drone| drone.status != DroneStatus::Idle)
        .collect();
    let idle = state
        .drones
        .iter()
        .filter(|drone| drone.status == DroneStatus::Idle)
        .count();
    let (running, done, failed) = state.swarm_counts();

    let mut view = content_scroll("hive-swarm-members-scroll")
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(section_label("Swarm"))
                .child(
                    div()
                        .text_size(px(19.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child("Members"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.))
                        .text_color(rgb(TEXT_MUTED))
                        .child("Every drone and the work it currently owns."),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(mini_count("Active", running, AMBER))
                .child(mini_count("Done", done, GREEN))
                .child(mini_count("Failed", failed, RED))
                .child(mini_count("Available", idle, TEXT_MUTED)),
        );

    if members.is_empty() {
        view = view.child(render_empty_state(
            "No Drones Yet",
            "Your available drone slots are ready. Dispatch a task to bring the team online.",
        ));
    } else {
        for drone in members {
            view = view.child(render_drone_card(drone));
        }
    }

    view
}

fn content_scroll(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .bg(rgb(BG_SIDEBAR))
        .px(px(12.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(10.))
}

fn section_label(label: &'static str) -> Div {
    div()
        .text_size(px(9.5))
        .line_height(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(AMBER_BRIGHT))
        .child(label.to_uppercase())
}

fn status_pill_label(label: &str, color: u32) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .py(px(3.))
        .rounded_full()
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(color))
        .text_size(px(9.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(SharedString::from(label.to_owned()))
}

fn render_metric(label: &str, value: usize, color: u32) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .p(px(8.))
        .rounded(px(7.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(20.))
                .line_height(px(23.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(value.to_string()),
        )
        .child(
            div()
                .text_size(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT_MUTED))
                .whitespace_nowrap()
                .child(SharedString::from(label.to_owned())),
        )
}

fn mini_count(label: &str, value: usize, color: u32) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .px(px(7.))
        .py(px(3.))
        .rounded(px(5.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .text_size(px(10.))
        .whitespace_nowrap()
        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(color)))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_PRIMARY))
                .child(value.to_string()),
        )
        .child(
            div()
                .text_color(rgb(TEXT_MUTED))
                .child(SharedString::from(label.to_owned())),
        )
}

fn render_goal_card(state: &HiveAiState, selection: &HiveChatSelection) -> Div {
    let has_task = !state.swarm_task.trim().is_empty();
    let task = if has_task {
        state.swarm_task.as_str()
    } else {
        "No active swarm task. Describe a goal below and dispatch your drones."
    };

    div()
        .w_full()
        .p(px(11.))
        .rounded(px(8.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(AMBER_BRIGHT))
                        .child("Goal / Task"),
                )
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(rgb(TEXT_DIM))
                        .child(format!("Dispatch #{}", state.swarm_dispatch_id)),
                ),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(rgb(if has_task { TEXT_PRIMARY } else { TEXT_DIM }))
                .child(selectable_text(
                    selection,
                    SharedString::from(task.to_owned()),
                    "\n\n",
                )),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivityGroup {
    Attention,
    Active,
    Complete,
    Note,
}

fn activity_group(kind: ActivityKind) -> ActivityGroup {
    match kind {
        ActivityKind::Fail => ActivityGroup::Attention,
        ActivityKind::Progress | ActivityKind::Ok => ActivityGroup::Active,
        ActivityKind::Pass => ActivityGroup::Complete,
        ActivityKind::Info => ActivityGroup::Note,
    }
}

fn render_activity(activity: &[SwarmActivityLine], selection: &HiveChatSelection) -> Div {
    let groups: [(&str, u32, ActivityGroup); 4] = [
        ("Needs Attention", RED, ActivityGroup::Attention),
        ("Active Now", AMBER, ActivityGroup::Active),
        ("Completed", GREEN, ActivityGroup::Complete),
        ("Notes", TEXT_MUTED, ActivityGroup::Note),
    ];
    let mut section = div().w_full().flex().flex_col().gap(px(7.)).child(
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
                    .child("Threads & Activity"),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(TEXT_DIM))
                    .child("Latest First"),
            ),
    );

    for (label, color, group) in groups {
        let lines: Vec<&SwarmActivityLine> = activity
            .iter()
            .rev()
            .filter(|line| activity_group(line.kind) == group)
            .collect();
        if lines.is_empty() {
            continue;
        }

        let mut group_view = div()
            .w_full()
            .p(px(8.))
            .rounded(px(7.))
            .bg(rgb(BG_CARD))
            .border_1()
            .border_color(rgb(BORDER))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(color)))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(color))
                            .child(SharedString::from(label.to_owned())),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(TEXT_DIM))
                            .child(lines.len().to_string()),
                    ),
            );

        for line in lines {
            let drone_label = match line.drone_id {
                Some(id) => format!("Drone #{id:02}"),
                None => "Swarm".to_owned(),
            };
            group_view = group_view.child(
                div()
                    .w_full()
                    .pl(px(8.))
                    .border_l_2()
                    .border_color(rgb(color))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(TEXT_MUTED))
                                    .child(drone_label),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(color))
                                    .child(SharedString::from(line.tag.clone())),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(selectable_text(
                                selection,
                                SharedString::from(line.text.clone()),
                                "\n",
                            )),
                    ),
            );
        }
        section = section.child(group_view);
    }

    section
}

struct TeamSummary {
    total: usize,
    deployed: usize,
    available: usize,
    files: usize,
    added: u64,
    removed: u64,
    progress: u8,
}

impl TeamSummary {
    fn from_state(state: &HiveAiState) -> Self {
        let deployed_drones: Vec<&DroneSlot> = state
            .drones
            .iter()
            .filter(|drone| drone.status != DroneStatus::Idle)
            .collect();
        let files: HashSet<&str> = deployed_drones
            .iter()
            .filter_map(|drone| drone.file.as_deref())
            .filter(|file| !file.trim().is_empty())
            .collect();
        let added = deployed_drones
            .iter()
            .map(|drone| u64::from(drone.added))
            .sum();
        let removed = deployed_drones
            .iter()
            .map(|drone| u64::from(drone.removed))
            .sum();
        let progress = if deployed_drones.is_empty() {
            0
        } else {
            let total: u32 = deployed_drones
                .iter()
                .map(|drone| u32::from(drone.progress.min(100)))
                .sum();
            ((total / deployed_drones.len() as u32).min(100)) as u8
        };

        Self {
            total: state.drones.len(),
            deployed: deployed_drones.len(),
            available: state.drones.len() - deployed_drones.len(),
            files: files.len(),
            added,
            removed,
            progress,
        }
    }
}

fn render_team_summary(team: &TeamSummary) -> Div {
    div()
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
                        .child("Team Summary"),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(TEXT_MUTED))
                        .child(format!("{}/{} Deployed", team.deployed, team.total)),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(summary_fact(
                    "Available",
                    team.available.to_string(),
                    TEXT_MUTED,
                ))
                .child(summary_fact("Files", team.files.to_string(), TEXT_PRIMARY))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .font_family("monospace")
                        .text_size(px(10.5))
                        .child(
                            div()
                                .text_color(rgb(GREEN))
                                .child(format!("+{}", team.added)),
                        )
                        .child(
                            div()
                                .text_color(rgb(RED))
                                .child(format!("-{}", team.removed)),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(TEXT_MUTED))
                                .child("Team Progress"),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(AMBER_BRIGHT))
                                .child(format!("{}%", team.progress)),
                        ),
                )
                .child(render_progress_segments(team.progress, AMBER)),
        )
}

fn summary_fact(label: &str, value: String, color: u32) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .px(px(6.))
        .py(px(3.))
        .rounded(px(4.))
        .bg(rgb(BG_INPUT))
        .text_size(px(10.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .child(value),
        )
        .child(
            div()
                .text_color(rgb(TEXT_MUTED))
                .child(SharedString::from(label.to_owned())),
        )
}

fn render_drone_card(drone: &DroneSlot) -> Div {
    let status = status_style(drone.status);
    let role = if drone.role.trim().is_empty() {
        "Unassigned Role"
    } else {
        drone.role.as_str()
    };
    let file = drone
        .file
        .as_deref()
        .map(compact_file_path)
        .unwrap_or_else(|| "No file assigned".to_owned());

    div()
        .w_full()
        .p(px(10.))
        .rounded(px(8.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .hover(|style| style.bg(rgb(BG_HOVER)))
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .w(px(30.))
                        .h(px(30.))
                        .rounded(px(7.))
                        .bg(rgb(BG_AMBER_TINT))
                        .border_1()
                        .border_color(rgb(AMBER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(drone_icon(19., AMBER_BRIGHT, AMBER)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_DIM))
                                .child(format!("Drone #{:02}", drone.id)),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .child(SharedString::from(role.to_owned())),
                        ),
                )
                .child(status_pill_label(status.0, status.1)),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .px(px(7.))
                .py(px(5.))
                .rounded(px(5.))
                .bg(rgb(BG_INPUT))
                .border_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(9.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_DIM))
                        .child("FILE"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family("monospace")
                        .text_size(px(10.))
                        .text_color(rgb(if drone.file.is_some() {
                            TEXT_MUTED
                        } else {
                            TEXT_DIM
                        }))
                        .child(file),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(TEXT_MUTED))
                                .child("Progress"),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(status.1))
                                .child(format!("{}%", drone.progress.min(100))),
                        ),
                )
                .child(render_progress_segments(drone.progress, status.1)),
        )
        .child(
            div()
                .w_full()
                .pt(px(7.))
                .border_t_1()
                .border_color(rgb(BORDER))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(rgb(TEXT_DIM))
                        .child(status.2),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .font_family("monospace")
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(
                            div()
                                .text_color(rgb(GREEN))
                                .child(format!("+{}", drone.added)),
                        )
                        .child(
                            div()
                                .text_color(rgb(RED))
                                .child(format!("-{}", drone.removed)),
                        ),
                ),
        )
}

fn status_style(status: DroneStatus) -> (&'static str, u32, &'static str) {
    match status {
        DroneStatus::Idle => ("Idle", TEXT_MUTED, "Available for work"),
        DroneStatus::Running => ("Running", AMBER, "Working on the task"),
        DroneStatus::Editing => ("Editing", AMBER_BRIGHT, "Applying changes"),
        DroneStatus::Done => ("Done", GREEN, "Ready for review"),
        DroneStatus::Failed => ("Failed", RED, "Needs your attention"),
    }
}

fn render_progress_segments(progress: u8, color: u32) -> Div {
    let progress = progress.min(100);
    let filled = (u16::from(progress) / 10) as usize;
    let mut segments = div().w_full().flex().flex_row().gap(px(2.));

    for index in 0..10 {
        segments = segments.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(4.))
                .rounded_full()
                .bg(rgb(if index < filled { color } else { BORDER })),
        );
    }

    segments
}

fn compact_file_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    if normalized.chars().count() <= 48 {
        return normalized;
    }

    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() <= 2 {
        return format!("…{normalized}");
    }

    let filename = parts.last().copied().unwrap_or_default();
    let parent = parts[parts.len() - 2];
    format!("…/{parent}/{filename}")
}

fn render_empty_state(title: &str, message: &str) -> Div {
    div()
        .w_full()
        .mt(px(6.))
        .p(px(14.))
        .rounded(px(8.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(5.))
        .child(
            div()
                .w(px(30.))
                .h(px(30.))
                .rounded(px(8.))
                .bg(rgb(BG_AMBER_TINT))
                .border_1()
                .border_color(rgb(AMBER))
                .flex()
                .items_center()
                .justify_center()
                .child(drone_icon(21., AMBER_BRIGHT, AMBER)),
        )
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_PRIMARY))
                .child(SharedString::from(title.to_owned())),
        )
        .child(
            div()
                .w_full()
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(rgb(TEXT_MUTED))
                .child(SharedString::from(message.to_owned())),
        )
}
