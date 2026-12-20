// SPDX-License-Identifier: MPL-2.0
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use hive_collab::{
    CollabClient, CollabEvent, CollabHost, FrameKind, PresenceUpdate, decode_frame, encode_frame,
};
use tokio::sync::mpsc::unbounded_channel;

fn update(peer: &str, line: u32) -> PresenceUpdate {
    PresenceUpdate {
        peer_id: peer.to_string(),
        display_name: "Test".to_string(),
        color_rgb: 0x10b981,
        file_path: "src/lib.rs".to_string(),
        cursor_line: line,
        cursor_col: 3,
        selections: Vec::new(),
        viewport_top_line: 0,
        is_typing: false,
    }
}

async fn next_presence(rx: &mut tokio::sync::mpsc::UnboundedReceiver<CollabEvent>) -> Option<PresenceUpdate> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(CollabEvent::Presence(update))) => return Some(update),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return None,
        }
    }
}

#[tokio::test]
async fn presence_travels_both_ways_over_loopback() {
    let root = std::env::temp_dir().join(format!("hive-collab-presence-{}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "fn main() {}\n").unwrap();
    let (host_tx, mut host_rx) = unbounded_channel();
    let host = CollabHost::start_with_workspace(
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        "presence-test".to_string(),
        Some(PathBuf::from(&root)),
        host_tx,
    )
    .unwrap();
    let pin = host.session.lock().unwrap().pairing_pin.clone();
    let link = hive_collab::format_join_link(host.local_addr, &pin);
    let dest = std::env::temp_dir().join(format!("hive-collab-presence-dest-{}", std::process::id()));
    let (client_tx, mut client_rx) = unbounded_channel();
    let client = CollabClient::connect_and_pair(link, "Client".to_string(), dest.clone(), client_tx)
        .await
        .unwrap();

    // Wait until client initial sync finished.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut synced = false;
    while !synced && tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_millis(200), client_rx.recv()).await {
            Ok(Some(CollabEvent::WorkspaceSynced { .. })) => synced = true,
            _ => {}
        }
    }
    assert!(synced, "client never synced");

    // Host -> client.
    host.broadcast_presence(update("host", 1));
    let got = next_presence(&mut client_rx)
        .await
        .expect("client received no presence from host");
    assert_eq!(got.peer_id, "host");
    assert_eq!(got.cursor_line, 1);

    // Client -> host.
    let client_peer = client.peer_id.clone();
    client.send_presence(update(&client_peer, 7));
    let got = next_presence(&mut host_rx)
        .await
        .expect("host received no presence from client");
    assert_eq!(got.peer_id, client_peer);
    assert_eq!(got.cursor_line, 7);

    // Direct raw datagram probe for debugging.
    let raw = encode_frame(FrameKind::Presence, &update(&client_peer, 9)).unwrap();
    let decoded: PresenceUpdate = decode_frame(FrameKind::Presence, &raw).unwrap();
    assert_eq!(decoded.cursor_line, 9);

    client.disconnect();
    host.stop();
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(dest);
}
