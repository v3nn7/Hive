// SPDX-License-Identifier: MPL-2.0
//! Obsidian + amber LAN collaboration status indicator and popover UI.
//!
//! Renders the compact `LAN: Hosting (N peers)` / `LAN: Connected (<host>)` pill
//! and its interactive popover (pairing PIN, copy join link, peer permissions,
//! Follow Mode toggles, and quick actions).

use gpui::{
    App, Div, FontWeight, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use hive_collab::{PeerEntry, PeerPermissions};

use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, AMBER_INK, BG_CARD, BG_HOVER, BG_INPUT, BORDER, GREEN, RED, TEXT_DIM,
    TEXT_MUTED, TEXT_PRIMARY,
};

/// Current LAN session mode displayed in the bottom status bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LanMode {
    #[default]
    Offline,
    Hosting {
        peer_count: usize,
        pin: String,
        join_link: String,
        key_fingerprint: String,
    },
    Connected {
        host_name: String,
    },
}

/// UI actions emitted from the LAN collaboration popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanPopoverEvent {
    TogglePopover,
    StartHosting,
    StopSession,
    CopyJoinLink,
    RotatePin,
    ToggleFollow(String),
    TogglePermission {
        peer_id: String,
        permissions: PeerPermissions,
    },
    KickPeer(String),
}

/// Renders the slim bottom status bar indicator for LAN collaboration.
pub fn render_lan_status_item(
    mode: &LanMode,
    on_click: impl Fn(LanPopoverEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (dot_color, label): (u32, SharedString) = match mode {
        LanMode::Offline => (TEXT_DIM, "LAN: Off".into()),
        LanMode::Hosting { peer_count, .. } => (
            GREEN,
            format!("LAN: Hosting ({peer_count} peers)").into(),
        ),
        LanMode::Connected { host_name } => (
            AMBER,
            format!("LAN: Connected ({host_name})").into(),
        ),
    };

    div()
        .id("hive-lan-status")
        .px(px(6.))
        .h_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BG_HOVER)))
        .text_size(px(11.))
        .text_color(rgb(TEXT_PRIMARY))
        .on_click(move |_, w, c| on_click(LanPopoverEvent::TogglePopover, w, c))
        .child(div().size(px(6.)).rounded_full().bg(rgb(dot_color)))
        .child(label)
}

/// Renders the interactive obsidian + amber LAN collaboration popover card.
pub fn render_lan_popover(
    mode: &LanMode,
    peers: &[PeerEntry],
    following_peer_id: Option<&str>,
    on_event: impl Fn(LanPopoverEvent, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let mut card = div()
        .w(px(300.))
        .p(px(10.))
        .rounded(px(6.))
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_col()
        .gap(px(8.))
        .text_color(rgb(TEXT_PRIMARY));

    // Header
    card = card.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("LAN Collaboration"),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(TEXT_DIM))
                    .child("QUIC · TLS 1.3"),
            ),
    );

    match mode {
        LanMode::Offline => {
            let on_start = on_event.clone();
            card = card
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .child("Zero-cloud LAN session via mDNS + QUIC."),
                )
                .child(
                    div()
                        .id("hive-lan-start-host")
                        .w_full()
                        .py(px(6.))
                        .rounded(px(4.))
                        .bg(rgb(AMBER))
                        .hover(|s| s.bg(rgb(AMBER_BRIGHT)))
                        .text_color(rgb(AMBER_INK))
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(move |_, w, c| on_start(LanPopoverEvent::StartHosting, w, c))
                        .child("Start Hosting"),
                );
        }
        LanMode::Hosting {
            pin,
            join_link,
            key_fingerprint,
            ..
        } => {
            let on_copy = on_event.clone();
            let on_rotate = on_event.clone();
            let on_stop = on_event.clone();
            card = card
                .child(
                    div()
                        .p(px(8.))
                        .rounded(px(4.))
                        .bg(rgb(BG_INPUT))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_size(px(10.5)).text_color(rgb(TEXT_MUTED)).child("Pairing PIN"))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(AMBER_BRIGHT))
                                        .child(pin.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(TEXT_DIM))
                                .overflow_hidden()
                                .child(join_link.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(GREEN))
                                .child(format!("Key: {key_fingerprint}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            div()
                                .id("hive-lan-copy-link")
                                .flex_1()
                                .py(px(5.))
                                .rounded(px(4.))
                                .bg(rgb(AMBER))
                                .hover(|s| s.bg(rgb(AMBER_BRIGHT)))
                                .text_color(rgb(AMBER_INK))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, w, c| on_copy(LanPopoverEvent::CopyJoinLink, w, c))
                                .child("Copy Join Link"),
                        )
                        .child(
                            div()
                                .id("hive-lan-rotate-pin")
                                .px(px(8.))
                                .py(px(5.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .hover(|s| s.bg(rgb(BG_HOVER)))
                                .text_size(px(11.))
                                .cursor_pointer()
                                .on_click(move |_, w, c| on_rotate(LanPopoverEvent::RotatePin, w, c))
                                .child("New PIN"),
                        ),
                )
                .child(
                    div()
                        .id("hive-lan-stop-host")
                        .w_full()
                        .py(px(4.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .hover(|s| s.border_color(rgb(RED)).text_color(rgb(RED)))
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(move |_, w, c| on_stop(LanPopoverEvent::StopSession, w, c))
                        .child("Stop Hosting"),
                );
        }
        LanMode::Connected { host_name } => {
            let on_stop = on_event.clone();
            card = card
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(TEXT_MUTED))
                        .child(format!("Connected to {host_name}")),
                )
                .child(
                    div()
                        .id("hive-lan-disconnect")
                        .w_full()
                        .py(px(4.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .hover(|s| s.border_color(rgb(RED)).text_color(rgb(RED)))
                        .text_size(px(11.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(move |_, w, c| on_stop(LanPopoverEvent::StopSession, w, c))
                        .child("Disconnect"),
                );
        }
    }

    if !peers.is_empty() {
        let mut list = div().flex().flex_col().gap(px(4.)).child(
            div()
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_MUTED))
                .child(format!("Peers ({})", peers.len())),
        );
        for peer in peers {
            let is_following = following_peer_id == Some(peer.peer_id.as_str());
            let pid_follow = peer.peer_id.clone();
            let pid_ai = peer.peer_id.clone();
            let pid_kick = peer.peer_id.clone();
            let mut perms_ai = peer.permissions;
            perms_ai.can_use_ai = !perms_ai.can_use_ai;
            let on_f = on_event.clone();
            let on_a = on_event.clone();
            let on_k = on_event.clone();

            list = list.child(
                div()
                    .p(px(6.))
                    .rounded(px(4.))
                    .bg(rgb(BG_INPUT))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(peer.color_rgb)))
                            .child(div().text_size(px(11.)).child(peer.display_name.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("lan-follow-{}", peer.peer_id)))
                                    .px(px(5.))
                                    .py(px(2.))
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(rgb(if is_following { AMBER } else { BORDER }))
                                    .text_size(px(10.))
                                    .text_color(rgb(if is_following { AMBER_BRIGHT } else { TEXT_MUTED }))
                                    .cursor_pointer()
                                    .on_click(move |_, w, c| on_f(LanPopoverEvent::ToggleFollow(pid_follow.clone()), w, c))
                                    .child(if is_following { "Following" } else { "Follow" }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("lan-ai-{}", peer.peer_id)))
                                    .px(px(5.))
                                    .py(px(2.))
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(rgb(if peer.permissions.may_use_ai() { GREEN } else { BORDER }))
                                    .text_size(px(10.))
                                    .text_color(rgb(if peer.permissions.may_use_ai() { GREEN } else { TEXT_DIM }))
                                    .cursor_pointer()
                                    .on_click(move |_, w, c| {
                                        on_a(
                                            LanPopoverEvent::TogglePermission {
                                                peer_id: pid_ai.clone(),
                                                permissions: perms_ai,
                                            },
                                            w,
                                            c,
                                        )
                                    })
                                    .child("AI"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("lan-kick-{}", peer.peer_id)))
                                    .px(px(5.))
                                    .py(px(2.))
                                    .rounded(px(3.))
                                    .text_size(px(10.))
                                    .text_color(rgb(TEXT_DIM))
                                    .hover(|s| s.text_color(rgb(RED)))
                                    .cursor_pointer()
                                    .on_click(move |_, w, c| on_k(LanPopoverEvent::KickPeer(pid_kick.clone()), w, c))
                                    .child("Kick"),
                            ),
                    ),
            );
        }
        card = card.child(list);
    }

    card
}
