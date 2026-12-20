// SPDX-License-Identifier: MPL-2.0
//! Reusable native GPUI quadcopter icon for Swarm cards and the memory graph.

use gpui::{
    App, BorderStyle, Bounds, Corners, Edges, Hsla, Pixels, Point, Size, Window, canvas, point,
    prelude::*, px, quad, rgb, rgba,
};

/// Returns a fixed-size canvas containing a centered quadcopter icon.
///
/// `color` and `accent` are opaque RGB colors; the accent is used for the
/// camera and the two forward rotor lights.
pub fn drone_icon(size: f32, color: u32, accent: u32) -> impl gpui::IntoElement {
    let size = size.max(0.0);
    let color: Hsla = rgb(color).into();
    let accent: Hsla = rgb(accent).into();

    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            paint_drone_icon(bounds, color, accent, window, cx);
        },
    )
    .w(px(size))
    .h(px(size))
    .flex_shrink_0()
}

/// Paints a centered quadcopter directly into `bounds`.
///
/// The drawing uses a normalized 40-unit design: a rounded central body, four
/// diagonal arms and circular rotors. Geometry and stroke widths snap to
/// physical pixels so the icon remains legible from 14 to 40 logical pixels.
pub fn paint_drone_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    accent: Hsla,
    window: &mut Window,
    _cx: &mut App,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let side = width.min(height);
    if !side.is_finite() || side <= 0.0 {
        return;
    }

    let scale = window.scale_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let snap = |value: f32| (value * scale).round() / scale;
    let center_x = f32::from(bounds.origin.x) + width * 0.5;
    let center_y = f32::from(bounds.origin.y) + height * 0.5;
    let side = snap(side).max(1.0 / scale);
    let left = snap(center_x - side * 0.5);
    let top = snap(center_y - side * 0.5);
    let at = |x: f32, y: f32| point(px(snap(left + x * side)), px(snap(top + y * side)));

    // Arms sit behind the body and rotor rings, forming an unmistakable X.
    let rotor_offset = 0.275;
    let arm_width = px((side * 0.055).max(1.0 / scale));
    let mut arms = gpui::PathBuilder::stroke(arm_width);
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        arms.move_to(at(0.5 + sx * 0.12, 0.5 + sy * 0.075));
        arms.line_to(at(0.5 + sx * rotor_offset, 0.5 + sy * rotor_offset));
    }
    if let Ok(path) = arms.build() {
        window.paint_path(path, color);
    }

    // Open rotor rings read more clearly than filled discs at small sizes.
    let rotor_radius = side * 0.115;
    let rotor_border = (side * 0.05).max(1.0 / scale);
    let hub_radius = (side * 0.032).max(0.5 / scale);
    for (sx, sy, forward) in [
        (-1.0, -1.0, false),
        (1.0, -1.0, false),
        (-1.0, 1.0, true),
        (1.0, 1.0, true),
    ] {
        let center = at(0.5 + sx * rotor_offset, 0.5 + sy * rotor_offset);
        paint_circle(
            center,
            rotor_radius,
            color,
            Some(rotor_border),
            scale,
            window,
        );
        paint_circle(
            center,
            hub_radius,
            if forward { accent } else { color },
            None,
            scale,
            window,
        );
    }

    // A wide, low body distinguishes the drone from a four-winged insect.
    let body_width = side * 0.42;
    let body_height = side * 0.27;
    let body = Bounds {
        origin: point(
            px(snap(center_x - body_width * 0.5)),
            px(snap(center_y - body_height * 0.5)),
        ),
        size: Size {
            width: px(snap(body_width).max(1.0 / scale)),
            height: px(snap(body_height).max(1.0 / scale)),
        },
    };
    let no_border = Edges::all(px(0.0));
    window.paint_quad(quad(
        body,
        Corners::all(px(snap(side * 0.08).max(0.5 / scale))),
        color,
        no_border,
        rgba(0),
        BorderStyle::Solid,
    ));

    // Amber camera eye, kept to at least one physical pixel across.
    paint_circle(
        point(px(snap(center_x)), px(snap(center_y))),
        (side * 0.035).max(0.65 / scale),
        accent,
        None,
        scale,
        window,
    );
}

fn paint_circle(
    center: Point<Pixels>,
    radius: f32,
    fill: Hsla,
    border_width: Option<f32>,
    scale: f32,
    window: &mut Window,
) {
    let diameter = (radius * 2.0 * scale).round().max(2.0) / scale;
    let bounds = Bounds {
        origin: point(
            px(f32::from(center.x) - diameter * 0.5),
            px(f32::from(center.y) - diameter * 0.5),
        ),
        size: Size {
            width: px(diameter),
            height: px(diameter),
        },
    };
    let (fill, border, border_color) = match border_width {
        Some(width) => (
            Hsla { a: 0.0, ..fill },
            Edges::all(px((width * scale).round().max(1.0) / scale)),
            fill,
        ),
        None => (fill, Edges::all(px(0.0)), rgba(0).into()),
    };
    window.paint_quad(quad(
        bounds,
        Corners::all(px(diameter * 0.5)),
        fill,
        border,
        border_color,
        BorderStyle::Solid,
    ));
}
