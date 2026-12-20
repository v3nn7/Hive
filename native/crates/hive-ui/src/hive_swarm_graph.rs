// SPDX-License-Identifier: MPL-2.0
//! Native GPUI Swarm Graph for the Hive AI sidebar.
//!
//! The graph is a single cached canvas rather than a tree of per-drone elements.
//! Drone snapshots and their deterministic hexagonal layout are rebuilt only when
//! the source slots change; playback only repaints the canvas.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_6, TAU};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    App, BorderStyle, Bounds, Corners, Div, Edges, FontWeight, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Point, ScrollDelta, Size, Stateful, Styled,
    TextAlign, TextRun, Window, canvas, div, point, prelude::*, px, quad, rgb, rgba,
};

use crate::hive_ai::{DroneSlot, DroneStatus, HiveAiState, MAX_SWARM_DRONES};
use crate::hive_drone_icon::{drone_icon, paint_drone_icon};
use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, BG_CARD, BG_EDITOR, BG_HOVER, BORDER, GREEN, RED, TEXT_DIM, TEXT_MUTED,
    TEXT_PRIMARY,
};

const MIN_ZOOM: f32 = 0.55;
const MAX_ZOOM: f32 = 2.5;
const CELL_RADIUS: f32 = 24.0;
const COORDINATOR_RADIUS: f32 = 27.0;
const HEX_SIZE: f32 = 27.0;
const SQRT_3: f32 = 1.732_050_8;
const STATUS_DONE: u32 = 0x38bdf8;
const MAX_PAN: f32 = 1_200.0;

/// Controls which drone slots are visible in the graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwarmGraphFilter {
    /// Show the complete Hive swarm.
    #[default]
    Hive,
    /// Show drones whose role or file contains an @mention or "mention".
    Mentions,
}

impl SwarmGraphFilter {
    pub fn matches(self, drone: &DroneSlot) -> bool {
        match self {
            Self::Hive => true,
            Self::Mentions => {
                is_mention(&drone.role) || drone.file.as_deref().is_some_and(is_mention)
            }
        }
    }
}

/// Animation speed for status pulses travelling over drone connectors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwarmGraphPacing {
    /// Slow, calm pulses.
    Calm,
    /// Default steady pulse.
    #[default]
    Steady,
    /// Fast pulse for active work.
    Fast,
}

impl SwarmGraphPacing {
    pub fn cycle_ms(self) -> f32 {
        match self {
            Self::Calm => 1_800.0,
            Self::Steady => 1_000.0,
            Self::Fast => 520.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Calm => "0.5×",
            Self::Steady => "1×",
            Self::Fast => "2×",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Calm => Self::Steady,
            Self::Steady => Self::Fast,
            Self::Fast => Self::Calm,
        }
    }
}

/// Events emitted by Swarm Graph controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwarmGraphEvent {
    TogglePlayback,
    ZoomIn,
    ZoomOut,
    ResetView,
    SetFilter(SwarmGraphFilter),
    SetPacing(SwarmGraphPacing),
}

/// Screen-space pan offset. Interior mutability lets the canvas drag without
/// borrowing the parent view's state for the lifetime of a GPUI callback.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwarmGraphPan {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct GraphDrag {
    active: bool,
    last_x: f32,
    last_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HexCell {
    q: i32,
    r: i32,
    ring: u8,
}

#[derive(Clone, Debug)]
struct GraphDrone {
    slot: DroneSlot,
    hex: HexCell,
    position: (f32, f32),
    mentions: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct GraphCounts {
    total: usize,
    running: usize,
    editing: usize,
    done: usize,
    failed: usize,
    idle: usize,
    added: u32,
    removed: u32,
    progress_sum: u32,
}

impl GraphCounts {
    fn active(self) -> usize {
        self.running + self.editing
    }

    fn average_progress(self) -> u8 {
        if self.total == 0 {
            0
        } else {
            (self.progress_sum / self.total as u32).min(100) as u8
        }
    }
}

#[derive(Clone, Debug, Default)]
struct SwarmGraphSnapshot {
    drones: Vec<GraphDrone>,
    counts: GraphCounts,
    revision: u64,
}

/// Persistent UI and cached layout state for the Swarm Graph.
#[derive(Clone, Debug)]
pub struct SwarmGraphState {
    pub zoom: f32,
    pub pan: Rc<RefCell<SwarmGraphPan>>,
    drag: Rc<RefCell<GraphDrag>>,
    pub filter: SwarmGraphFilter,
    pub pacing: SwarmGraphPacing,
    pub playing: bool,
    playback_started_ms: u64,
    playback_pacing: SwarmGraphPacing,
    paused_phase: f32,
    snapshot: Arc<SwarmGraphSnapshot>,
}

impl Default for SwarmGraphState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Rc::new(RefCell::new(SwarmGraphPan::default())),
            drag: Rc::new(RefCell::new(GraphDrag::default())),
            filter: SwarmGraphFilter::Hive,
            pacing: SwarmGraphPacing::Steady,
            playing: true,
            playback_started_ms: 0,
            playback_pacing: SwarmGraphPacing::Steady,
            paused_phase: 0.0,
            snapshot: Arc::new(SwarmGraphSnapshot::default()),
        }
    }
}

impl SwarmGraphState {
    /// Synchronizes the cached graph with the latest drone slots.
    ///
    /// Unchanged snapshots are a no-op. Existing drone IDs keep their hex cell
    /// when possible, so streaming progress updates never make the layout jump.
    pub fn sync_drones(&mut self, drones: &[DroneSlot]) {
        let source_len = drones.len().min(MAX_SWARM_DRONES);
        if source_len == self.snapshot.drones.len()
            && self
                .snapshot
                .drones
                .iter()
                .zip(drones.iter().take(MAX_SWARM_DRONES))
                .all(|(cached, next)| same_slot(&cached.slot, next))
        {
            return;
        }

        let mut slots: Vec<DroneSlot> = drones
            .iter()
            .take(MAX_SWARM_DRONES)
            .cloned()
            .map(|mut slot| {
                slot.progress = slot.progress.min(100);
                slot
            })
            .collect();
        slots.sort_by_key(|slot| slot.id);

        if self.snapshot.drones.len() == slots.len()
            && self
                .snapshot
                .drones
                .iter()
                .zip(&slots)
                .all(|(cached, next)| same_slot(&cached.slot, next))
        {
            return;
        }

        let cells = hex_coordinates(slots.len());
        let old_cells: HashMap<u8, usize> = self
            .snapshot
            .drones
            .iter()
            .enumerate()
            .map(|(index, drone)| (drone.slot.id, index + 1))
            .collect();
        let mut used = vec![false; cells.len()];
        let mut assignments = vec![None; slots.len()];
        if !used.is_empty() {
            used[0] = true; // The coordinator owns the center cell.
        }

        for (index, slot) in slots.iter().enumerate() {
            if let Some(&cell_index) = old_cells.get(&slot.id) {
                if cell_index > 0 && cell_index < cells.len() && !used[cell_index] {
                    assignments[index] = Some(cell_index);
                    used[cell_index] = true;
                }
            }
        }

        let mut next_free = 1;
        for assignment in &mut assignments {
            if assignment.is_some() {
                continue;
            }
            while next_free < cells.len() && used[next_free] {
                next_free += 1;
            }
            if next_free < cells.len() {
                *assignment = Some(next_free);
                used[next_free] = true;
            }
        }

        let mut counts = GraphCounts {
            total: slots.len(),
            ..GraphCounts::default()
        };
        let mut graph_drones = Vec::with_capacity(slots.len());
        for (slot, assignment) in slots.into_iter().zip(assignments) {
            let Some(cell_index) = assignment else {
                continue;
            };
            let hex = cells[cell_index];
            let position = hex_position(hex);
            counts.added = counts.added.saturating_add(slot.added);
            counts.removed = counts.removed.saturating_add(slot.removed);
            counts.progress_sum = counts.progress_sum.saturating_add(slot.progress as u32);
            match slot.status {
                DroneStatus::Idle => counts.idle += 1,
                DroneStatus::Running => counts.running += 1,
                DroneStatus::Editing => counts.editing += 1,
                DroneStatus::Done => counts.done += 1,
                DroneStatus::Failed => counts.failed += 1,
            }
            graph_drones.push(GraphDrone {
                mentions: is_mention(&slot.role) || slot.file.as_deref().is_some_and(is_mention),
                slot,
                hex,
                position,
            });
        }

        self.snapshot = Arc::new(SwarmGraphSnapshot {
            drones: graph_drones,
            counts,
            revision: self.snapshot.revision.saturating_add(1),
        });
    }

    pub fn set_filter(&mut self, filter: SwarmGraphFilter) {
        self.filter = filter;
    }

    pub fn set_pacing(&mut self, pacing: SwarmGraphPacing) {
        self.pacing = pacing;
    }

    pub fn toggle_playback(&mut self) {
        if self.playing {
            self.paused_phase = self.raw_phase(now_ms(), self.playback_pacing);
            self.playing = false;
            self.playback_started_ms = 0;
        } else {
            self.playing = true;
            self.playback_started_ms = now_ms();
        }
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        let mut pan = self.pan.borrow_mut();
        pan.x = (pan.x + dx).clamp(-MAX_PAN, MAX_PAN);
        pan.y = (pan.y + dy).clamp(-MAX_PAN, MAX_PAN);
    }

    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        *self.pan.borrow_mut() = SwarmGraphPan::default();
        *self.drag.borrow_mut() = GraphDrag::default();
    }

    pub fn visible_count(&self) -> usize {
        self.snapshot
            .drones
            .iter()
            .filter(|drone| self.filter == SwarmGraphFilter::Hive || drone.mentions)
            .count()
    }

    fn playback_frame(&mut self) -> PlaybackFrame {
        let now = now_ms();
        if self.playback_pacing != self.pacing {
            self.paused_phase = self.raw_phase(now, self.playback_pacing);
            self.playback_pacing = self.pacing;
            if self.playing {
                self.playback_started_ms = now;
            }
        }
        if self.playing && self.playback_started_ms == 0 {
            self.playback_started_ms = now;
        } else if !self.playing && self.playback_started_ms != 0 {
            self.paused_phase = self.raw_phase(now, self.playback_pacing);
            self.playback_started_ms = 0;
        }
        PlaybackFrame {
            started_ms: self.playback_started_ms,
            frozen_phase: self.paused_phase,
            playing: self.playing,
            cycle_ms: self.pacing.cycle_ms(),
        }
    }

    fn raw_phase(&self, now_ms: u64, pacing: SwarmGraphPacing) -> f32 {
        if !self.playing || self.playback_started_ms == 0 {
            return self.paused_phase;
        }
        let elapsed = now_ms.saturating_sub(self.playback_started_ms) as f32;
        (elapsed / pacing.cycle_ms()).fract()
    }
}

#[derive(Clone, Copy, Debug)]
struct PlaybackFrame {
    started_ms: u64,
    frozen_phase: f32,
    playing: bool,
    cycle_ms: f32,
}

impl PlaybackFrame {
    fn phase_at(self, now_ms: u64) -> f32 {
        if !self.playing || self.started_ms == 0 {
            return self.frozen_phase;
        }
        let elapsed = now_ms.saturating_sub(self.started_ms) as f32;
        (elapsed / self.cycle_ms.max(1.0)).fract()
    }
}

/// Renders the Swarm Graph as a compact native sidebar surface.
pub fn render_swarm_graph(
    state: &HiveAiState,
    graph: &mut SwarmGraphState,
    on_event: impl Fn(SwarmGraphEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    graph.sync_drones(&state.drones);
    let playback = graph.playback_frame();
    let snapshot = Arc::clone(&graph.snapshot);
    let counts = snapshot.counts;
    let visible_count = graph.visible_count();
    let total = counts.total;
    let average_progress = counts.average_progress();
    let filter = graph.filter;
    let pacing = graph.pacing;
    let playing = graph.playing;
    let has_active = counts.active() > 0;
    let zoom = graph.zoom;
    let pan = *graph.pan.borrow();

    let focus = snapshot
        .drones
        .iter()
        .filter(|drone| filter == SwarmGraphFilter::Hive || drone.mentions)
        .find(|drone| {
            matches!(
                drone.slot.status,
                DroneStatus::Running | DroneStatus::Editing
            )
        })
        .or_else(|| {
            snapshot
                .drones
                .iter()
                .find(|drone| filter == SwarmGraphFilter::Hive || drone.mentions)
        });

    let on_play = on_event.clone();
    let on_zoom_out = on_event.clone();
    let on_reset = on_event.clone();
    let on_zoom_in = on_event.clone();
    let on_hive = on_event.clone();
    let on_mentions = on_event.clone();
    let next_pacing = pacing.next();
    let on_pacing = on_event.clone();
    let on_scroll = on_event;

    let zoom_label = format!("{:.0}%", zoom * 100.0);
    let stats_label = if counts.active() == 0 && counts.done == 0 && counts.failed == 0 {
        format!("{} idle · {average_progress}%", counts.idle)
    } else {
        format!(
            "{} active · {} done · {} failed · {average_progress}%",
            counts.active(),
            counts.done,
            counts.failed
        )
    };
    let header = div()
        .w_full()
        .px(px(8.))
        .py(px(5.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .bg(rgb(BG_CARD))
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .w(px(6.))
                                .h(px(6.))
                                .rounded_full()
                                .bg(rgb(if counts.active() > 0 { GREEN } else { AMBER })),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .truncate()
                                .child("Swarm Graph"),
                        )
                        .child(
                            div()
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(3.))
                                .bg(rgb(BG_EDITOR))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .text_size(px(9.))
                                .text_color(rgb(TEXT_MUTED))
                                .child(format!("{visible_count}/{total}")),
                        ),
                )
                .child(header_button(
                    "hive-swarm-graph-play",
                    if playing { "II" } else { "Play" },
                    true,
                    move |window, cx| on_play(SwarmGraphEvent::TogglePlayback, window, cx),
                ))
                .child(header_button(
                    "hive-swarm-graph-zoom-out",
                    "−",
                    false,
                    move |window, cx| on_zoom_out(SwarmGraphEvent::ZoomOut, window, cx),
                ))
                .child(header_button(
                    "hive-swarm-graph-reset",
                    zoom_label,
                    false,
                    move |window, cx| on_reset(SwarmGraphEvent::ResetView, window, cx),
                ))
                .child(header_button(
                    "hive-swarm-graph-zoom-in",
                    "+",
                    false,
                    move |window, cx| on_zoom_in(SwarmGraphEvent::ZoomIn, window, cx),
                )),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(header_button(
                    "hive-swarm-graph-filter-hive",
                    "Hive",
                    filter == SwarmGraphFilter::Hive,
                    move |window, cx| {
                        on_hive(
                            SwarmGraphEvent::SetFilter(SwarmGraphFilter::Hive),
                            window,
                            cx,
                        )
                    },
                ))
                .child(header_button(
                    "hive-swarm-graph-filter-mentions",
                    "Mentions",
                    filter == SwarmGraphFilter::Mentions,
                    move |window, cx| {
                        on_mentions(
                            SwarmGraphEvent::SetFilter(SwarmGraphFilter::Mentions),
                            window,
                            cx,
                        )
                    },
                ))
                .child(header_button(
                    "hive-swarm-graph-pacing",
                    format!("Pace {}", pacing.label()),
                    false,
                    move |window, cx| {
                        on_pacing(SwarmGraphEvent::SetPacing(next_pacing), window, cx)
                    },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(9.5))
                        .text_color(rgb(TEXT_DIM))
                        .truncate()
                        .child(stats_label),
                ),
        );

    let canvas_snapshot = Arc::clone(&snapshot);
    let graph_canvas = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let reduce_motion = cx.reduce_motion();
            let phase = if reduce_motion {
                0.0
            } else {
                playback.phase_at(now_ms())
            };
            paint_swarm_graph(
                bounds,
                &canvas_snapshot,
                filter,
                pan,
                zoom,
                phase,
                window,
                cx,
            );
            if playing && !reduce_motion && has_active {
                window.request_animation_frame();
            }
        },
    )
    .size_full();

    let pan_for_move = Rc::clone(&graph.pan);
    let drag_for_down = Rc::clone(&graph.drag);
    let drag_for_move = Rc::clone(&graph.drag);
    let drag_for_up = Rc::clone(&graph.drag);
    let drag_for_up_out = Rc::clone(&graph.drag);

    let mut body = div()
        .id("hive-swarm-graph-canvas")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .bg(rgb(BG_EDITOR))
        .child(graph_canvas)
        .on_mouse_down(MouseButton::Left, move |event, _, _| {
            let position = event.position;
            *drag_for_down.borrow_mut() = GraphDrag {
                active: true,
                last_x: f32::from(position.x),
                last_y: f32::from(position.y),
            };
        })
        .on_mouse_move(move |event, window, _| {
            let position = event.position;
            let next_x = f32::from(position.x);
            let next_y = f32::from(position.y);
            let mut drag = drag_for_move.borrow_mut();
            if !drag.active {
                return;
            }
            let mut pan = pan_for_move.borrow_mut();
            pan.x = (pan.x + next_x - drag.last_x).clamp(-MAX_PAN, MAX_PAN);
            pan.y = (pan.y + next_y - drag.last_y).clamp(-MAX_PAN, MAX_PAN);
            drag.last_x = next_x;
            drag.last_y = next_y;
            drop(pan);
            drop(drag);
            window.refresh();
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| {
            drag_for_up.borrow_mut().active = false;
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
            drag_for_up_out.borrow_mut().active = false;
        })
        .on_scroll(move |event, window, cx| {
            let delta_y = match event.delta {
                ScrollDelta::Pixels(delta) => f32::from(delta.y),
                ScrollDelta::Lines(delta) => delta.y * 16.0,
                ScrollDelta::Pages(delta) => delta.y * 240.0,
            };
            if delta_y.abs() > 0.01 {
                cx.stop_propagation();
                let event = if delta_y < 0.0 {
                    SwarmGraphEvent::ZoomIn
                } else {
                    SwarmGraphEvent::ZoomOut
                };
                on_scroll(event, window, cx);
            }
        });

    if visible_count == 0 {
        let (title, message) = if total == 0 {
            (
                "No Drones Yet",
                "Dispatch a swarm task to see drone activity and progress here.",
            )
        } else {
            (
                "No Mention Drones",
                "Drones with @mentions in their role or file will appear here.",
            )
        };
        body = body.child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .px(px(24.))
                .child(drone_icon(38.0, TEXT_DIM, AMBER))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(title),
                )
                .child(
                    div()
                        .max_w(px(270.))
                        .text_size(px(10.5))
                        .line_height(px(15.))
                        .text_color(rgb(TEXT_MUTED))
                        .text_center()
                        .child(message),
                ),
        );
    }

    let footer = div()
        .w_full()
        .px(px(8.))
        .py(px(5.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .bg(rgb(BG_CARD))
        .border_t_1()
        .border_color(rgb(BORDER));

    let footer = if let Some(focus) = focus {
        let status_color = status_color(focus.slot.status);
        let detail = match &focus.slot.file {
            Some(file) => format!(
                "{} · {}% · +{} −{}",
                truncate_chars(file, 34),
                focus.slot.progress,
                focus.slot.added,
                focus.slot.removed
            ),
            None => format!(
                "{} · {}% · +{} −{}",
                status_label(focus.slot.status),
                focus.slot.progress,
                focus.slot.added,
                focus.slot.removed
            ),
        };
        footer.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(drone_icon(26.0, status_color, AMBER))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT_PRIMARY))
                                .truncate()
                                .child(format!(
                                    "D{:02} · {}",
                                    focus.slot.id,
                                    truncate_chars(&focus.slot.role, 30)
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(9.5))
                                .text_color(rgb(TEXT_MUTED))
                                .truncate()
                                .child(detail),
                        ),
                ),
        )
    } else {
        footer.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .child(drone_icon(24.0, TEXT_DIM, AMBER))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(10.))
                        .text_color(rgb(TEXT_MUTED))
                        .truncate()
                        .child(if total == 0 {
                            "Coordinator ready · Waiting for a swarm task"
                        } else {
                            "Coordinator ready · No drones match this filter"
                        }),
                ),
        )
    };

    let footer = footer.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(7.))
            .child(legend_item(TEXT_DIM, "Idle"))
            .child(legend_item(GREEN, "Running"))
            .child(legend_item(AMBER, "Editing"))
            .child(legend_item(STATUS_DONE, "Done"))
            .child(legend_item(RED, "Failed")),
    );

    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(rgb(BG_EDITOR))
        .text_color(rgb(TEXT_PRIMARY))
        .child(header)
        .child(body)
        .child(footer)
}

fn header_button(
    id: &'static str,
    label: impl IntoElement + 'static,
    accent: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(22.))
        .min_w(px(22.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if accent { AMBER } else { BORDER }))
        .bg(rgb(if accent { BG_HOVER } else { BG_EDITOR }))
        .text_size(px(9.5))
        .font_weight(if accent {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(rgb(if accent { AMBER_BRIGHT } else { TEXT_MUTED }))
        .cursor_pointer()
        .hover(|style| {
            style.border_color(rgb(AMBER)).text_color(rgb(if accent {
                AMBER_BRIGHT
            } else {
                TEXT_PRIMARY
            }))
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
}

fn legend_item(color: u32, label: &'static str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .text_size(px(9.))
        .text_color(rgb(TEXT_DIM))
        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(rgb(color)))
        .child(label)
}

#[allow(
    clippy::too_many_arguments,
    reason = "keeps the canvas paint signature flat"
)]
fn paint_swarm_graph(
    bounds: Bounds<Pixels>,
    snapshot: &SwarmGraphSnapshot,
    filter: SwarmGraphFilter,
    pan: SwarmGraphPan,
    zoom: f32,
    phase: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let origin_x = f32::from(bounds.origin.x);
    let origin_y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 2.0 || height <= 2.0 {
        return;
    }

    paint_grid(origin_x, origin_y, width, height, pan, window);

    let world = world_bounds(snapshot);
    let world_width = (world.2 - world.0).max(1.0);
    let world_height = (world.3 - world.1).max(1.0);
    let fit = ((width - 28.0) / world_width)
        .min((height - 36.0) / world_height)
        .clamp(0.35, 1.2);
    let scale = fit * zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    let center_x = origin_x + width * 0.5 + pan.x;
    let center_y = origin_y + height * 0.5 + pan.y;
    let coordinator_radius = (COORDINATOR_RADIUS * scale).clamp(19.0, 44.0);
    let cell_radius = (CELL_RADIUS * scale).clamp(12.0, 34.0);

    for (index, drone) in snapshot.drones.iter().enumerate() {
        if filter == SwarmGraphFilter::Mentions && !drone.mentions {
            continue;
        }
        let drone_x = center_x + drone.position.0 * scale;
        let drone_y = center_y + drone.position.1 * scale;
        paint_connector(
            center_x,
            center_y,
            drone_x,
            drone_y,
            coordinator_radius,
            cell_radius,
            status_color(drone.slot.status),
            drone.slot.status,
            (phase + index as f32 * 0.073 + drone.hex.ring as f32 * 0.017).fract(),
            scale,
            window,
        );
    }

    for drone in &snapshot.drones {
        if filter == SwarmGraphFilter::Mentions && !drone.mentions {
            continue;
        }
        let drone_x = center_x + drone.position.0 * scale;
        let drone_y = center_y + drone.position.1 * scale;
        paint_drone_cell(
            drone_x,
            drone_y,
            cell_radius,
            drone,
            snapshot.drones.len(),
            window,
            cx,
        );
    }

    paint_coordinator(
        center_x,
        center_y,
        coordinator_radius,
        snapshot.counts,
        window,
        cx,
    );
}

fn paint_grid(
    origin_x: f32,
    origin_y: f32,
    width: f32,
    height: f32,
    pan: SwarmGraphPan,
    window: &mut Window,
) {
    let step = 26.0;
    let start_x = origin_x + (pan.x.rem_euclid(step));
    let start_y = origin_y + (pan.y.rem_euclid(step));
    let dot: Hsla = rgba((BORDER << 8) | 0x66).into();
    let mut x = start_x;
    while x < origin_x + width {
        let mut y = start_y;
        while y < origin_y + height {
            paint_circle(x, y, 0.8, dot, window);
            y += step;
        }
        x += step;
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "connector geometry and status are painted together"
)]
fn paint_connector(
    center_x: f32,
    center_y: f32,
    drone_x: f32,
    drone_y: f32,
    coordinator_radius: f32,
    cell_radius: f32,
    color: u32,
    status: DroneStatus,
    phase: f32,
    scale: f32,
    window: &mut Window,
) {
    let dx = drone_x - center_x;
    let dy = drone_y - center_y;
    let distance = (dx * dx + dy * dy).sqrt();
    if distance <= coordinator_radius + cell_radius + 2.0 {
        return;
    }
    let ux = dx / distance;
    let uy = dy / distance;
    let start = point(
        px(center_x + ux * (coordinator_radius + 2.0)),
        px(center_y + uy * (coordinator_radius + 2.0)),
    );
    let end = point(
        px(drone_x - ux * (cell_radius + 2.0)),
        px(drone_y - uy * (cell_radius + 2.0)),
    );
    let active = matches!(status, DroneStatus::Running | DroneStatus::Editing);
    let alpha = if active { 0xc0 } else { 0x72 };
    let line_color: Hsla = rgba((color << 8) | alpha).into();
    let mut builder = gpui::PathBuilder::stroke(px(if active { 1.35 } else { 1.0 }));
    builder.move_to(start);
    builder.line_to(end);
    if let Ok(path) = builder.build() {
        window.paint_path(path, line_color);
    }

    if active {
        let pulse_distance = coordinator_radius
            + 3.0
            + phase * (distance - coordinator_radius - cell_radius - 6.0).max(0.0);
        let pulse_color: Hsla = rgba((color << 8) | 0xe8).into();
        paint_circle(
            center_x + ux * pulse_distance,
            center_y + uy * pulse_distance,
            (2.2 * scale).clamp(1.4, 3.2),
            pulse_color,
            window,
        );
    }
}

fn paint_drone_cell(
    center_x: f32,
    center_y: f32,
    radius: f32,
    drone: &GraphDrone,
    drone_count: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let color = status_color(drone.slot.status);
    let active = matches!(
        drone.slot.status,
        DroneStatus::Running | DroneStatus::Editing
    );
    let fill: Hsla = rgba((color << 8) | if active { 0x24 } else { 0x16 }).into();
    let border: Hsla = rgba((color << 8) | if active { 0xf0 } else { 0xb8 }).into();
    if active {
        let halo: Hsla = rgba((color << 8) | 0x20).into();
        paint_hex(center_x, center_y, radius + 3.0, halo, halo, 0.0, window);
    }
    paint_hex(
        center_x,
        center_y,
        radius,
        fill,
        border,
        if active { 1.4 } else { 1.0 },
        window,
    );

    let icon_size = (radius * 0.76).clamp(11.0, 23.0);
    let icon_center_y = center_y - radius * 0.28;
    let icon_bounds = Bounds {
        origin: point(
            px(center_x - icon_size * 0.5),
            px(icon_center_y - icon_size * 0.5),
        ),
        size: Size {
            width: px(icon_size),
            height: px(icon_size),
        },
    };
    paint_drone_icon(
        icon_bounds,
        rgb(color).into(),
        rgb(AMBER_BRIGHT).into(),
        window,
        cx,
    );

    let id_size = if drone_count > 36 { 8.5 } else { 9.5 };
    paint_centered_text(
        &format!("D{:02}", drone.slot.id),
        center_x,
        center_y + radius * 0.06,
        id_size,
        rgb(TEXT_PRIMARY).into(),
        FontWeight::SEMIBOLD,
        window,
        cx,
    );

    if radius >= 22.0 && drone_count <= 18 {
        paint_centered_text(
            &truncate_chars(&drone.slot.role, 8),
            center_x,
            center_y + radius * 0.36,
            8.0,
            rgb(TEXT_MUTED).into(),
            FontWeight::NORMAL,
            window,
            cx,
        );
    }

    let bar_width = radius * 1.05;
    let bar_height = 2.0;
    let bar_x = center_x - bar_width * 0.5;
    let bar_y = center_y + radius * 0.70;
    paint_rounded_rect(
        bar_x,
        bar_y,
        bar_width,
        bar_height,
        1.0,
        rgba((BORDER << 8) | 0xd0).into(),
        window,
    );
    let progress_width = bar_width * (drone.slot.progress.min(100) as f32 / 100.0);
    if progress_width > 0.5 {
        paint_rounded_rect(
            bar_x,
            bar_y,
            progress_width,
            bar_height,
            1.0,
            rgb(color).into(),
            window,
        );
    }

    paint_circle(
        center_x + radius * 0.58,
        center_y - radius * 0.58,
        2.0,
        rgb(color).into(),
        window,
    );
}

fn paint_coordinator(
    center_x: f32,
    center_y: f32,
    radius: f32,
    counts: GraphCounts,
    window: &mut Window,
    cx: &mut App,
) {
    let halo: Hsla = rgba((AMBER << 8) | 0x18).into();
    paint_hex(center_x, center_y, radius + 5.0, halo, halo, 0.0, window);
    paint_hex(
        center_x,
        center_y,
        radius,
        rgba((AMBER << 8) | 0x14).into(),
        rgb(AMBER).into(),
        1.6,
        window,
    );

    let title = if radius >= 31.0 {
        "COORDINATOR"
    } else {
        "COORD"
    };
    paint_centered_text(
        title,
        center_x,
        center_y - radius * 0.43,
        8.5,
        rgb(AMBER_BRIGHT).into(),
        FontWeight::BOLD,
        window,
        cx,
    );
    if radius < 27.0 {
        paint_centered_text(
            &counts.total.to_string(),
            center_x,
            center_y - radius * 0.16,
            10.5,
            rgb(TEXT_PRIMARY).into(),
            FontWeight::SEMIBOLD,
            window,
            cx,
        );
    } else {
        paint_centered_text(
            &format!("{} Drones", counts.total),
            center_x,
            center_y - radius * 0.12,
            10.0,
            rgb(TEXT_PRIMARY).into(),
            FontWeight::SEMIBOLD,
            window,
            cx,
        );
        paint_centered_text(
            &format!("{} Active · {} Done", counts.active(), counts.done),
            center_x,
            center_y + radius * 0.13,
            8.0,
            rgb(TEXT_MUTED).into(),
            FontWeight::NORMAL,
            window,
            cx,
        );
    }

    let bar_width = radius * 1.15;
    let bar_x = center_x - bar_width * 0.5;
    let bar_y = center_y + radius * if radius < 27.0 { 0.55 } else { 0.48 };
    paint_rounded_rect(
        bar_x,
        bar_y,
        bar_width,
        3.0,
        1.5,
        rgba((BORDER << 8) | 0xd0).into(),
        window,
    );
    let progress_width = bar_width * (counts.average_progress() as f32 / 100.0);
    if progress_width > 0.5 {
        paint_rounded_rect(
            bar_x,
            bar_y,
            progress_width,
            3.0,
            1.5,
            rgb(AMBER).into(),
            window,
        );
    }
}

fn paint_centered_text(
    text: &str,
    center_x: f32,
    top_y: f32,
    size: f32,
    color: Hsla,
    weight: FontWeight,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() {
        return;
    }
    let mut font = window.text_style().font();
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.to_string().into(), px(size), &[run], None);
    let x = center_x - f32::from(shaped.width) * 0.5;
    let _ = shaped.paint(
        point(px(x), px(top_y)),
        px(size + 2.0),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

fn paint_hex(
    center_x: f32,
    center_y: f32,
    radius: f32,
    fill: Hsla,
    border: Hsla,
    border_width: f32,
    window: &mut Window,
) {
    let points = hex_points(center_x, center_y, radius);
    let mut fill_builder = gpui::PathBuilder::fill();
    fill_builder.add_polygon(&points, true);
    if let Ok(path) = fill_builder.build() {
        window.paint_path(path, fill);
    }
    if border_width > 0.0 {
        let mut stroke_builder = gpui::PathBuilder::stroke(px(border_width));
        stroke_builder.add_polygon(&points, true);
        if let Ok(path) = stroke_builder.build() {
            window.paint_path(path, border);
        }
    }
}

fn hex_points(center_x: f32, center_y: f32, radius: f32) -> [Point<Pixels>; 6] {
    std::array::from_fn(|index| {
        let angle = -FRAC_PI_6 + index as f32 * TAU / 6.0;
        point(
            px(center_x + angle.cos() * radius),
            px(center_y + angle.sin() * radius),
        )
    })
}

fn paint_rounded_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    fill: Hsla,
    window: &mut Window,
) {
    let bounds = Bounds {
        origin: point(px(x), px(y)),
        size: Size {
            width: px(width.max(0.5)),
            height: px(height.max(0.5)),
        },
    };
    window.paint_quad(quad(
        bounds,
        Corners::all(px(radius)),
        fill,
        Edges::all(px(0.0)),
        rgba(0),
        BorderStyle::Solid,
    ));
}

fn paint_circle(center_x: f32, center_y: f32, radius: f32, fill: Hsla, window: &mut Window) {
    let diameter = radius * 2.0;
    let bounds = Bounds {
        origin: point(px(center_x - radius), px(center_y - radius)),
        size: Size {
            width: px(diameter),
            height: px(diameter),
        },
    };
    window.paint_quad(quad(
        bounds,
        Corners::all(px(radius)),
        fill,
        Edges::all(px(0.0)),
        rgba(0),
        BorderStyle::Solid,
    ));
}

fn status_color(status: DroneStatus) -> u32 {
    match status {
        DroneStatus::Idle => TEXT_DIM,
        DroneStatus::Running => GREEN,
        DroneStatus::Editing => AMBER,
        DroneStatus::Done => STATUS_DONE,
        DroneStatus::Failed => RED,
    }
}

fn status_label(status: DroneStatus) -> &'static str {
    match status {
        DroneStatus::Idle => "Idle",
        DroneStatus::Running => "Running",
        DroneStatus::Editing => "Editing",
        DroneStatus::Done => "Done",
        DroneStatus::Failed => "Failed",
    }
}

fn same_slot(a: &DroneSlot, b: &DroneSlot) -> bool {
    a.id == b.id
        && a.role == b.role
        && a.file == b.file
        && a.added == b.added
        && a.removed == b.removed
        && a.progress.min(100) == b.progress.min(100)
        && a.status == b.status
}

fn is_mention(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    value.contains('@') || value.contains("mention")
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn hex_coordinates(drone_count: usize) -> Vec<HexCell> {
    let radius = match drone_count {
        0 => 0,
        1..=6 => 1,
        7..=18 => 2,
        19..=36 => 3,
        _ => 4,
    };
    let mut cells = vec![HexCell {
        q: 0,
        r: 0,
        ring: 0,
    }];
    let directions = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];
    for ring in 1..=radius {
        let mut q = ring as i32;
        let mut r = 0;
        for (dq, dr) in directions {
            for _ in 0..ring {
                cells.push(HexCell {
                    q,
                    r,
                    ring: ring as u8,
                });
                q += dq;
                r += dr;
            }
        }
    }
    cells.truncate(drone_count + 1);
    cells
}

fn hex_position(cell: HexCell) -> (f32, f32) {
    (
        HEX_SIZE * SQRT_3 * (cell.q as f32 + cell.r as f32 * 0.5),
        HEX_SIZE * 1.5 * cell.r as f32,
    )
}

fn world_bounds(snapshot: &SwarmGraphSnapshot) -> (f32, f32, f32, f32) {
    let mut min_x = -COORDINATOR_RADIUS;
    let mut max_x = COORDINATOR_RADIUS;
    let mut min_y = -COORDINATOR_RADIUS;
    let mut max_y = COORDINATOR_RADIUS;
    for drone in &snapshot.drones {
        min_x = min_x.min(drone.position.0 - CELL_RADIUS);
        max_x = max_x.max(drone.position.0 + CELL_RADIUS);
        min_y = min_y.min(drone.position.1 - CELL_RADIUS);
        max_y = max_y.max(drone.position.1 + CELL_RADIUS);
    }
    (min_x, min_y, max_x, max_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drone(id: u8, role: &str, status: DroneStatus, progress: u8) -> DroneSlot {
        DroneSlot {
            id,
            role: role.to_string(),
            file: None,
            added: 0,
            removed: 0,
            progress,
            status,
        }
    }

    #[test]
    fn sync_is_cached_and_preserves_positions_on_progress_updates() {
        let mut graph = SwarmGraphState::default();
        let drones = vec![
            drone(1, "Planner", DroneStatus::Running, 10),
            drone(2, "Editor", DroneStatus::Editing, 20),
        ];
        graph.sync_drones(&drones);
        assert_eq!(graph.snapshot.drones.len(), 2);
        assert_eq!(graph.snapshot.revision, 1);
        let cached = Arc::clone(&graph.snapshot);
        let first_position = graph.snapshot.drones[0].position;

        graph.sync_drones(&drones);
        assert!(Arc::ptr_eq(&cached, &graph.snapshot));

        let mut updated = drones;
        updated[0].progress = 80;
        graph.sync_drones(&updated);
        assert_eq!(graph.snapshot.revision, 2);
        assert_eq!(graph.snapshot.drones[0].position, first_position);
        assert_eq!(graph.snapshot.drones[0].slot.progress, 80);
    }

    #[test]
    fn layout_handles_empty_single_and_sixty_drones_deterministically() {
        let mut empty = SwarmGraphState::default();
        empty.sync_drones(&[]);
        assert_eq!(empty.snapshot.drones.len(), 0);
        assert_eq!(empty.snapshot.counts.average_progress(), 0);

        let mut single = SwarmGraphState::default();
        single.sync_drones(&[drone(7, "Solo", DroneStatus::Done, 100)]);
        assert_eq!(single.snapshot.drones.len(), 1);
        assert_eq!(single.snapshot.drones[0].hex.ring, 1);

        let drones: Vec<DroneSlot> = (1..=60)
            .map(|id| drone(id, "Worker", DroneStatus::Idle, 0))
            .collect();
        let mut first = SwarmGraphState::default();
        let mut second = SwarmGraphState::default();
        first.sync_drones(&drones);
        second.sync_drones(&drones);
        assert_eq!(first.snapshot.drones.len(), MAX_SWARM_DRONES);
        assert_eq!(
            first
                .snapshot
                .drones
                .iter()
                .map(|drone| (drone.hex, drone.position))
                .collect::<Vec<_>>(),
            second
                .snapshot
                .drones
                .iter()
                .map(|drone| (drone.hex, drone.position))
                .collect::<Vec<_>>()
        );
        assert!(
            first
                .snapshot
                .drones
                .iter()
                .all(|drone| drone.hex.ring <= 4)
        );
    }

    #[test]
    fn mentions_filter_uses_role_and_file_mentions() {
        let mut graph = SwarmGraphState::default();
        let role_mention = drone(1, "Review @team", DroneStatus::Running, 50);
        let mut file_mention = drone(2, "Editor", DroneStatus::Done, 100);
        file_mention.file = Some("src/mention.rs".to_string());
        let ordinary = drone(3, "Worker", DroneStatus::Idle, 0);
        graph.sync_drones(&[role_mention.clone(), file_mention, ordinary]);

        assert_eq!(graph.visible_count(), 3);
        graph.set_filter(SwarmGraphFilter::Mentions);
        assert_eq!(graph.visible_count(), 2);
        assert!(SwarmGraphFilter::Mentions.matches(&role_mention));
    }

    #[test]
    fn pacing_controls_phase_and_playback_can_freeze() {
        assert!(SwarmGraphPacing::Calm.cycle_ms() > SwarmGraphPacing::Steady.cycle_ms());
        assert!(SwarmGraphPacing::Steady.cycle_ms() > SwarmGraphPacing::Fast.cycle_ms());
        assert_eq!(SwarmGraphPacing::Fast.next(), SwarmGraphPacing::Calm);

        let frame = PlaybackFrame {
            started_ms: 1_000,
            frozen_phase: 0.0,
            playing: true,
            cycle_ms: 1_000.0,
        };
        assert_eq!(frame.phase_at(1_000), 0.0);
        assert!((frame.phase_at(1_500) - 0.5).abs() < 0.0001);
        let paused = PlaybackFrame {
            playing: false,
            frozen_phase: 0.25,
            ..frame
        };
        assert_eq!(paused.phase_at(9_999), 0.25);

        let mut graph = SwarmGraphState::default();
        graph.toggle_playback();
        assert!(!graph.playing);
        graph.toggle_playback();
        assert!(graph.playing);
    }
}
