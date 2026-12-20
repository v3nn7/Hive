// SPDX-License-Identifier: MPL-2.0
//! Native GPUI force-directed Memory Graph & Swarm Visualizer for `.hive/memory`.
//! Renders wiki-link relationships between memory notes and live swarm drone overlays
//! using GPUI's `canvas` painting API with zero WebView or extra crate dependencies.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use gpui::{
    App, BorderStyle, Bounds, Corners, Div, Edges, Font, FontWeight, Hsla, Pixels, Point, Size,
    TextAlign, TextRun, Window, canvas, div, point, prelude::*, px, quad, rgb, rgba,
};

use crate::hive_ai::MemoryNode;

use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, BG_CARD, BG_EDITOR, BORDER, GREEN, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY,
};

/// Physics cooling cutoff below which the simulation stops completely (0% CPU).
const TEMPERATURE_THRESHOLD: f32 = 0.005;
/// Exponential cooling factor applied after each simulation step.
const COOLING_FACTOR: f32 = 0.94;
/// Velocity damping factor per simulation step.
const DAMPING: f32 = 0.82;
/// Minimum and maximum interactive zoom bounds.
const MIN_ZOOM: f32 = 0.35;
const MAX_ZOOM: f32 = 3.0;
/// Maximum world radius to prevent disconnected nodes from drifting away.
const MAX_RADIUS: f32 = 320.0;
/// Golden angle in radians for even initial node placement.
const GOLDEN_ANGLE: f32 = 2.399_963_1;

/// Events emitted by the Memory Graph header and canvas controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryGraphEvent {
    JumpToMemoryFolder,
    ToggleMaximize,
    Close,
    ZoomIn,
    ZoomOut,
    ResetView,
}

/// Force-directed layout and viewport state for the Memory Graph visualizer.
#[derive(Clone, Debug)]
pub struct MemoryGraphState {
    pub nodes: Vec<MemoryNode>,
    pub positions: Vec<(f32, f32)>,
    pub velocities: Vec<(f32, f32)>,
    pub temperature: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
    pub hovered_node: Option<usize>,
    pub dragging: bool,
}

impl Default for MemoryGraphState {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            positions: Vec::new(),
            velocities: Vec::new(),
            temperature: 0.0,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            hovered_node: None,
            dragging: false,
        }
    }
}

impl MemoryGraphState {
    /// Synchronizes graph nodes with the latest `.hive/memory` scan.
    /// Existing nodes keep their positions; unchanged snapshots do not reheat physics.
    pub fn sync_nodes(&mut self, nodes: &[MemoryNode]) {
        if nodes_equal(&self.nodes, nodes) {
            return;
        }

        let mut old_positions: HashMap<&str, (f32, f32)> = HashMap::with_capacity(self.nodes.len());
        let mut old_velocities: HashMap<&str, (f32, f32)> =
            HashMap::with_capacity(self.nodes.len());
        for (idx, node) in self.nodes.iter().enumerate() {
            if let Some(&pos) = self.positions.get(idx) {
                old_positions.insert(node.id.as_str(), pos);
            }
            if let Some(&vel) = self.velocities.get(idx) {
                old_velocities.insert(node.id.as_str(), vel);
            }
        }

        let mut next_positions = Vec::with_capacity(nodes.len());
        let mut next_velocities = Vec::with_capacity(nodes.len());
        let total = nodes.len().max(1) as f32;

        for (idx, node) in nodes.iter().enumerate() {
            if let (Some(&pos), Some(&vel)) = (
                old_positions.get(node.id.as_str()),
                old_velocities.get(node.id.as_str()),
            ) {
                next_positions.push(pos);
                next_velocities.push(vel);
            } else {
                let angle = (idx as f32) * GOLDEN_ANGLE;
                let radius = 38.0 + 96.0 * (((idx as f32) + 0.5) / total).sqrt();
                next_positions.push((angle.cos() * radius, angle.sin() * radius));
                next_velocities.push((0.0, 0.0));
            }
        }

        self.nodes = nodes.to_vec();
        self.positions = next_positions;
        self.velocities = next_velocities;
        self.hovered_node = self.hovered_node.filter(|&i| i < self.nodes.len());
        self.temperature = if self.nodes.is_empty() { 0.0 } else { 1.0 };
    }

    /// Advances the force-directed simulation by one step.
    /// Returns `true` while still cooling/moving, or `false` once settled at 0% CPU.
    pub fn step_physics(&mut self) -> bool {
        if self.temperature < TEMPERATURE_THRESHOLD || self.nodes.is_empty() {
            self.temperature = 0.0;
            return false;
        }

        let n = self.nodes.len();
        if n == 1 {
            self.positions[0].0 *= 0.85;
            self.positions[0].1 *= 0.85;
            self.velocities[0] = (0.0, 0.0);
            self.temperature *= COOLING_FACTOR;
            if self.temperature < TEMPERATURE_THRESHOLD {
                self.temperature = 0.0;
                return false;
            }
            return true;
        }

        let mut forces = vec![(0.0_f32, 0.0_f32); n];
        let edges = resolve_edges(&self.nodes);

        // Pairwise repulsion (Coulomb-style with softening).
        let repulsion = 2_400.0_f32;
        for i in 0..n {
            for j in (i + 1)..n {
                let mut dx = self.positions[i].0 - self.positions[j].0;
                let mut dy = self.positions[i].1 - self.positions[j].1;
                let dist_sq = dx * dx + dy * dy + 16.0;
                let dist = dist_sq.sqrt();
                if dist < 0.001 {
                    dx = 1.0;
                    dy = 0.0;
                }
                let f = repulsion / dist_sq;
                let fx = (dx / dist) * f;
                let fy = (dy / dist) * f;
                forces[i].0 += fx;
                forces[i].1 += fy;
                forces[j].0 -= fx;
                forces[j].1 -= fy;
            }
        }

        // Spring attraction along resolved links.
        let ideal_len = 86.0_f32;
        let stiffness = 0.06_f32;
        for &(from, to) in &edges {
            let dx = self.positions[to].0 - self.positions[from].0;
            let dy = self.positions[to].1 - self.positions[from].1;
            let dist = (dx * dx + dy * dy).sqrt().max(0.1);
            let displacement = dist - ideal_len;
            let f = displacement * stiffness;
            let fx = (dx / dist) * f;
            let fy = (dy / dist) * f;
            forces[from].0 += fx;
            forces[from].1 += fy;
            forces[to].0 -= fx;
            forces[to].1 -= fy;
        }

        // Gentle centering gravity to keep isolated notes inside the viewport.
        let gravity = 0.035_f32;
        for i in 0..n {
            forces[i].0 -= self.positions[i].0 * gravity;
            forces[i].1 -= self.positions[i].1 * gravity;
        }

        let temp = self.temperature;
        let max_step = 18.0 * temp;
        for i in 0..n {
            let vx = (self.velocities[i].0 + forces[i].0 * temp) * DAMPING;
            let vy = (self.velocities[i].1 + forces[i].1 * temp) * DAMPING;
            let speed = (vx * vx + vy * vy).sqrt();
            let (cvx, cvy) = if speed > max_step && speed > 0.0 {
                let scale = max_step / speed;
                (vx * scale, vy * scale)
            } else {
                (vx, vy)
            };
            self.velocities[i] = (cvx, cvy);
            let mut nx = self.positions[i].0 + cvx;
            let mut ny = self.positions[i].1 + cvy;
            let rad = (nx * nx + ny * ny).sqrt();
            if rad > MAX_RADIUS {
                let clamp_scale = MAX_RADIUS / rad;
                nx *= clamp_scale;
                ny *= clamp_scale;
            }
            self.positions[i] = (nx, ny);
        }

        self.temperature *= COOLING_FACTOR;
        if self.temperature < TEMPERATURE_THRESHOLD {
            self.temperature = 0.0;
            for vel in &mut self.velocities {
                *vel = (0.0, 0.0);
            }
            false
        } else {
            true
        }
    }

    /// Resets pan, zoom, and interaction flags back to the default framing.
    pub fn reset_view(&mut self) {
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.zoom = 1.0;
        self.hovered_node = None;
        self.dragging = false;
    }

    /// Adjusts zoom level while clamping within safe readable limits.
    pub fn adjust_zoom(&mut self, delta: f32) {
        self.zoom = (self.zoom + delta).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    /// Pans the graph viewport in logical pixels.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.pan_x += dx;
        self.pan_y += dy;
    }
}

/// Renders the obsidian + amber Memory Graph & Swarm Visualizer panel.
pub fn render_memory_graph_panel(
    state: &mut MemoryGraphState,
    memory_nodes: &[MemoryNode],
    active_drones: usize,
    maximized: bool,
    show_header: bool,
    on_event: impl Fn(MemoryGraphEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    state.sync_nodes(memory_nodes);
    let _is_moving = state.step_physics();

    let node_count = state.nodes.len();
    let edges = resolve_edges(&state.nodes);
    let positions = state.positions.clone();
    let labels: Vec<String> = state.nodes.iter().map(|n| truncate_label(&n.label)).collect();
    let degrees = compute_degrees(node_count, &edges);
    let pan_x = state.pan_x;
    let pan_y = state.pan_y;
    let zoom = state.zoom;
    let hovered = state.hovered_node;
    let settled = state.temperature < TEMPERATURE_THRESHOLD;

    let mut root = div()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(BG_EDITOR))
        .text_color(rgb(TEXT_PRIMARY))
        .overflow_hidden();

    if show_header {
        let on_jump = on_event.clone();
        let on_zoom_out = on_event.clone();
        let on_reset = on_event.clone();
        let on_zoom_in = on_event.clone();
        let on_max = on_event.clone();
        let on_close = on_event.clone();

        let header = div()
            .w_full()
            .h(px(34.))
            .px(px(10.))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .bg(rgb(BG_CARD))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(
                        div()
                            .w(px(7.))
                            .h(px(7.))
                            .rounded_full()
                            .bg(rgb(if active_drones > 0 { GREEN } else { AMBER })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .truncate()
                            .child("Memory Graph & Swarm Visualizer"),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(BG_EDITOR))
                            .text_size(px(10.))
                            .text_color(rgb(TEXT_MUTED))
                            .child(format!("{} notes · {} drones", node_count, active_drones)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(header_button(
                        "hive-mg-jump",
                        ".hive/memory",
                        true,
                        move |window, cx| on_jump(MemoryGraphEvent::JumpToMemoryFolder, window, cx),
                    ))
                    .child(header_button(
                        "hive-mg-zoom-out",
                        "−",
                        false,
                        move |window, cx| on_zoom_out(MemoryGraphEvent::ZoomOut, window, cx),
                    ))
                    .child(header_button(
                        "hive-mg-reset",
                        "1:1",
                        false,
                        move |window, cx| on_reset(MemoryGraphEvent::ResetView, window, cx),
                    ))
                    .child(header_button(
                        "hive-mg-zoom-in",
                        "+",
                        false,
                        move |window, cx| on_zoom_in(MemoryGraphEvent::ZoomIn, window, cx),
                    ))
                    .child(header_button(
                        "hive-mg-maximize",
                        if maximized { "⤡" } else { "⤢" },
                        false,
                        move |window, cx| on_max(MemoryGraphEvent::ToggleMaximize, window, cx),
                    ))
                    .child(header_button(
                        "hive-mg-close",
                        "×",
                        false,
                        move |window, cx| on_close(MemoryGraphEvent::Close, window, cx),
                    )),
            );
        root = root.child(header);
    }

    let graph_canvas = canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            paint_graph(
                bounds,
                &positions,
                &edges,
                &labels,
                &degrees,
                active_drones,
                pan_x,
                pan_y,
                zoom,
                hovered,
                window,
                cx,
            );
        },
    )
    .size_full();

    let mut body = div()
        .relative()
        .flex_1()
        .min_h(px(120.))
        .w_full()
        .bg(rgb(BG_EDITOR))
        .overflow_hidden()
        .child(graph_canvas);

    if node_count == 0 {
        let on_empty_jump = on_event;
        body = body.child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .px(px(20.))
                .child(
                    div()
                        .w(px(10.))
                        .h(px(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(AMBER))
                        .bg(rgb(BG_CARD)),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT_PRIMARY))
                        .child("No Memory Notes Found"),
                )
                .child(
                    div()
                        .max_w(px(280.))
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .text_center()
                        .child(
                            "Add Markdown notes with [[wiki-links]] inside .hive/memory to visualize your swarm knowledge graph.",
                        ),
                )
                .child(
                    div()
                        .id("hive-mg-empty-jump")
                        .mt(px(4.))
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(AMBER))
                        .bg(rgb(BG_CARD))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(AMBER_BRIGHT))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(AMBER_BRIGHT)))
                        .on_click(move |_, window, cx| {
                            on_empty_jump(MemoryGraphEvent::JumpToMemoryFolder, window, cx);
                        })
                        .child("Open .hive/memory"),
                ),
        );
    }

    let status_pill = div()
        .absolute()
        .left(px(8.))
        .bottom(px(8.))
        .px(px(7.))
        .py(px(2.))
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgba((BG_CARD << 8) | 0xdc))
        .text_size(px(10.))
        .text_color(rgb(TEXT_DIM))
        .child(format!(
            "{:.0}% · {}",
            zoom * 100.0,
            if node_count == 0 {
                "Empty"
            } else if settled {
                "Settled"
            } else {
                "Cooling"
            }
        ));

    body = body.child(status_pill);
    root.child(body)
}

fn header_button(
    id: &'static str,
    label: &'static str,
    accent: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(6.))
        .h(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if accent { AMBER } else { BORDER }))
        .bg(rgb(BG_EDITOR))
        .text_size(px(10.5))
        .font_weight(if accent {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(if accent { AMBER_BRIGHT } else { TEXT_MUTED }))
        .cursor_pointer()
        .hover(|s| {
            s.text_color(rgb(if accent { AMBER_BRIGHT } else { TEXT_PRIMARY }))
                .border_color(rgb(AMBER))
        })
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn paint_graph(
    bounds: Bounds<Pixels>,
    positions: &[(f32, f32)],
    edges: &[(usize, usize)],
    labels: &[String],
    degrees: &[usize],
    active_drones: usize,
    pan_x: f32,
    pan_y: f32,
    zoom: f32,
    hovered: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let origin_x = f32::from(bounds.origin.x);
    let origin_y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 1.0 || height <= 1.0 {
        return;
    }

    let center_x = origin_x + width * 0.5 + pan_x;
    let center_y = origin_y + height * 0.5 + pan_y;

    // Subtle background dot grid for spatial depth.
    let grid_step = (28.0 * zoom).clamp(18.0, 56.0);
    let dot_color = rgba((BORDER << 8) | 0x66);
    let start_x = origin_x + ((center_x - origin_x).rem_euclid(grid_step));
    let start_y = origin_y + ((center_y - origin_y).rem_euclid(grid_step));
    let mut gx = start_x;
    while gx < origin_x + width {
        let mut gy = start_y;
        while gy < origin_y + height {
            paint_circle(gx, gy, 1.0, dot_color.into(), None, window);
            gy += grid_step;
        }
        gx += grid_step;
    }

    if positions.is_empty() {
        return;
    }

    let to_screen = |idx: usize| -> Point<Pixels> {
        let (x, y) = positions[idx];
        point(px(center_x + x * zoom), px(center_y + y * zoom))
    };

    // Draw subtle 1px edges first so nodes sit cleanly on top.
    let normal_edge: Hsla = rgba((BORDER << 8) | 0xcc).into();
    let active_edge: Hsla = rgba((AMBER << 8) | 0xaa).into();
    for &(from, to) in edges {
        let p0 = to_screen(from);
        let p1 = to_screen(to);
        let is_active = hovered == Some(from) || hovered == Some(to);
        let mut builder = gpui::PathBuilder::stroke(px(1.0));
        builder.move_to(p0);
        builder.line_to(p1);
        if let Ok(path) = builder.build() {
            window.paint_path(path, if is_active { active_edge } else { normal_edge });
        }
    }

    // Draw nodes with amber/gold active styling and green drone overlay dots.
    let font: Font = window.text_style().font();
    let font_size = px((10.5 * zoom.sqrt()).clamp(9.0, 12.5));
    let line_height = px(f32::from(font_size) + 3.0);

    for (idx, _) in positions.iter().enumerate() {
        let p = to_screen(idx);
        let sx = f32::from(p.x);
        let sy = f32::from(p.y);
        let deg = degrees.get(idx).copied().unwrap_or(0);
        let is_hovered = hovered == Some(idx);
        let is_linked = deg > 0;
        let radius = (4.5 + (deg as f32).min(6.0) * 0.9) * zoom.clamp(0.75, 1.4);

        if is_hovered || is_linked {
            let halo_color = if is_hovered {
                rgba((AMBER_BRIGHT << 8) | 0x33)
            } else {
                rgba((AMBER << 8) | 0x1f)
            };
            paint_circle(sx, sy, radius + 4.5, halo_color.into(), None, window);
        }

        let fill_color = if is_hovered {
            rgb(AMBER_BRIGHT).into()
        } else if is_linked {
            rgb(AMBER).into()
        } else {
            rgb(TEXT_MUTED).into()
        };
        let border_color = if is_hovered {
            Some(rgb(TEXT_PRIMARY).into())
        } else {
            Some(rgb(BG_EDITOR).into())
        };
        paint_circle(sx, sy, radius, fill_color, border_color, window);

        // Label beneath each node.
        if let Some(label) = labels.get(idx) {
            if !label.is_empty() {
                let text_color: Hsla = if is_hovered {
                    rgb(TEXT_PRIMARY).into()
                } else {
                    rgb(TEXT_MUTED).into()
                };
                let run = TextRun {
                    len: label.len(),
                    font: font.clone(),
                    color: text_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window
                    .text_system()
                    .shape_line(label.clone().into(), font_size, &[run], None);
                let label_x = px(sx - f32::from(shaped.width) * 0.5);
                let label_y = px(sy + radius + 3.0);
                let _ = shaped.paint(
                    point(label_x, label_y),
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }
    }

    // Green live swarm drone overlay dots orbiting active memory nodes.
    let drone_dots = active_drones.min(18);
    if drone_dots > 0 {
        let green_halo: Hsla = rgba((GREEN << 8) | 0x44).into();
        let green_fill: Hsla = rgb(GREEN).into();
        for d in 0..drone_dots {
            let host = d % positions.len();
            let p = to_screen(host);
            let ring = (d / positions.len()) as f32;
            let angle = (d as f32) * (TAU / (drone_dots.max(1) as f32)) - PI * 0.25;
            let orbit = (12.0 + ring * 6.0) * zoom.clamp(0.75, 1.4);
            let dx = f32::from(p.x) + angle.cos() * orbit;
            let dy = f32::from(p.y) + angle.sin() * orbit;
            paint_circle(dx, dy, 4.2, green_halo, None, window);
            paint_circle(dx, dy, 2.3, green_fill, None, window);
        }
    }
}

fn paint_circle(
    cx: f32,
    cy: f32,
    radius: f32,
    fill: Hsla,
    border: Option<Hsla>,
    window: &mut Window,
) {
    let diameter = radius * 2.0;
    let b = Bounds {
        origin: point(px(cx - radius), px(cy - radius)),
        size: Size {
            width: px(diameter),
            height: px(diameter),
        },
    };
    let (border_widths, border_color) = match border {
        Some(color) => (Edges::all(px(1.0)), color),
        None => (Edges::all(px(0.0)), rgba(0).into()),
    };
    window.paint_quad(quad(
        b,
        Corners::all(px(radius)),
        fill,
        border_widths,
        border_color,
        BorderStyle::Solid,
    ));
}

fn nodes_equal(a: &[MemoryNode], b: &[MemoryNode]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).all(|(x, y)| {
        x.id == y.id && x.label == y.label && x.path == y.path && x.links == y.links
    })
}

fn resolve_edges(nodes: &[MemoryNode]) -> Vec<(usize, usize)> {
    let mut lookup: HashMap<String, usize> = HashMap::with_capacity(nodes.len() * 2);
    for (idx, node) in nodes.iter().enumerate() {
        lookup.insert(node.id.to_ascii_lowercase(), idx);
        lookup.insert(node.label.to_ascii_lowercase(), idx);
    }

    let mut edges = Vec::new();
    for (from, node) in nodes.iter().enumerate() {
        for raw_link in &node.links {
            let key = raw_link
                .trim()
                .trim_end_matches(".md")
                .to_ascii_lowercase();
            if let Some(&to) = lookup.get(&key) {
                if to != from {
                    let pair = if from < to { (from, to) } else { (to, from) };
                    if !edges.contains(&pair) {
                        edges.push(pair);
                    }
                }
            }
        }
    }
    edges
}

fn compute_degrees(count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut degrees = vec![0; count];
    for &(a, b) in edges {
        degrees[a] += 1;
        degrees[b] += 1;
    }
    degrees
}

fn truncate_label(label: &str) -> String {
    const MAX_CHARS: usize = 20;
    let mut chars = label.chars();
    let collected: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn sample_node(id: &str, links: &[&str]) -> MemoryNode {
        MemoryNode {
            id: id.to_string(),
            label: id.to_string(),
            path: PathBuf::from(format!(".hive/memory/{id}.md")),
            links: links.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn sync_nodes_preserves_existing_positions_and_skips_unchanged() {
        let mut state = MemoryGraphState::default();
        let initial = vec![sample_node("arch", &["swarm"]), sample_node("swarm", &[])];
        state.sync_nodes(&initial);
        assert_eq!(state.positions.len(), 2);
        assert_eq!(state.temperature, 1.0);

        // Manually move a node and cool physics down.
        state.positions[0] = (42.0, -18.0);
        state.temperature = 0.0;

        // Re-syncing identical nodes must not reheat or move anything.
        state.sync_nodes(&initial);
        assert_eq!(state.temperature, 0.0);
        assert_eq!(state.positions[0], (42.0, -18.0));

        // Adding a new node keeps existing position and reheats physics.
        let expanded = vec![
            sample_node("arch", &["swarm"]),
            sample_node("swarm", &[]),
            sample_node("memory", &["arch"]),
        ];
        state.sync_nodes(&expanded);
        assert_eq!(state.positions.len(), 3);
        assert_eq!(state.positions[0], (42.0, -18.0));
        assert_eq!(state.temperature, 1.0);
    }

    #[test]
    fn physics_cools_exponentially_and_settles_at_zero_cpu() {
        let mut state = MemoryGraphState::default();
        let nodes = vec![
            sample_node("alpha", &["beta"]),
            sample_node("beta", &["gamma"]),
            sample_node("gamma", &[]),
        ];
        state.sync_nodes(&nodes);

        let mut steps = 0;
        while state.step_physics() {
            steps += 1;
            assert!(steps < 200, "physics must settle rapidly");
        }

        assert!(steps > 0);
        assert_eq!(state.temperature, 0.0);
        assert!(!state.step_physics(), "settled graph must stay at 0% CPU");
        assert!(state.positions.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
    }
}
