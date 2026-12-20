// SPDX-License-Identifier: MPL-2.0
//! Headless, zero-cloud LAN collaboration crate for Hive.
//!
//! Zero GPUI dependency — runs purely on `tokio`, `quinn`, `rcgen`, and `mdns-sd`.

pub mod ai_proxy;
pub mod discovery;
pub mod presence;
pub mod protocol;
pub mod session;
pub mod transport;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use quinn::{Endpoint, RecvStream, SendStream};
use tokio::sync::broadcast;
use tokio::sync::mpsc::UnboundedSender;

pub use ai_proxy::{AiAuditEvent, AiProxy, AiProxyPolicy, key_fingerprint, scrub_secret};
pub use discovery::{DiscoveredHost, DiscoveryAdvertiser, SERVICE_TYPE, spawn_browser};
pub use presence::{INACTIVITY_DIM_AFTER, PRESENCE_MIN_INTERVAL, PresenceTracker, RemotePresence};
pub use protocol::{
    AiProxyMessage, AiProxyMode, AiProxyRequest, AiProxyResponse, BuildLogChunk, ControlMessage,
    DroneStatusMsg, FrameKind, Handshake, HandshakeReply, MAX_FRAME_SIZE, MemorySyncMsg,
    PROTOCOL_VERSION, PeerPermissions, PresenceUpdate, SelectionRange, decode_frame,
    decode_frame_header, encode_frame,
};
pub use session::{
    PEER_PALETTE, PeerAuthState, PeerEntry, SessionState, format_join_link, generate_pin,
    parse_join_link,
};
pub use transport::{
    create_client_endpoint, create_server_endpoint, generate_self_signed_cert, reconnect_backoff,
    sha256_hex,
};

/// High-level events emitted by a [`CollabHost`] or [`CollabClient`] to the IDE.
#[derive(Clone, Debug)]
pub enum CollabEvent {
    HostStarted {
        addr: SocketAddr,
        pin: String,
        cert_fingerprint: String,
    },
    HostDiscovered(DiscoveredHost),
    PeerJoined(PeerEntry),
    PeerLeft {
        peer_id: String,
        reason: Option<String>,
    },
    WorkspaceSynced {
        workspace_name: String,
        dest_dir: PathBuf,
        file_count: usize,
    },
    Presence(PresenceUpdate),
    Control(ControlMessage),
    AiAudit(AiAuditEvent),
    Status(String),
}

/// Commands issued by the IDE to the collaboration runtime.
#[derive(Clone, Debug)]
pub enum CollabCommand {
    BroadcastPresence(PresenceUpdate),
    BroadcastControl(ControlMessage),
    SetPermissions {
        peer_id: String,
        permissions: PeerPermissions,
    },
    KickPeer(String),
    Stop,
}

/// Active Hive LAN collaboration host handle.
pub struct CollabHost {
    pub local_addr: SocketAddr,
    pub cert_fingerprint: String,
    pub session: Arc<Mutex<SessionState>>,
    endpoint: Endpoint,
    stopped: Arc<AtomicBool>,
    presence_bcast: broadcast::Sender<(String, PresenceUpdate)>,
    live_bcast: broadcast::Sender<(String, ControlMessage)>,
    _advertiser: Option<DiscoveryAdvertiser>,
}

/// Best-effort detection of the host machine's primary LAN IPv4 address (zero packets sent).
pub fn detect_lan_ip() -> Option<IpAddr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

/// Detects all usable local IPv4 addresses, labeled so VPN interfaces such as
/// Radmin VPN (`26.x.x.x`), Tailscale (`100.x.x.x`), and Hamachi (`25.x.x.x`)
/// are surfaced alongside regular LAN adapters.
pub fn detect_all_local_ips() -> Vec<(String, IpAddr)> {
    let mut found: Vec<(String, IpAddr)> = Vec::new();
    let mut push_unique = |ip: IpAddr| {
        if !ip.is_ipv4() || ip.is_loopback() || ip.is_unspecified() {
            return;
        }
        if found.iter().any(|(_, existing)| *existing == ip) {
            return;
        }
        let IpAddr::V4(v4) = ip else { return };
        let oct = v4.octets();
        let label = match oct {
            [26, _, _, _] => "Radmin VPN",
            [100, b, _, _] if (64..=127).contains(&b) => "Tailscale",
            [25, _, _, _] => "Hamachi",
            [192, 168, _, _] | [10, _, _, _] => "LAN",
            [172, b, _, _] if (16..=31).contains(&b) => "LAN",
            [169, 254, _, _] => return,
            _ => "Net",
        };
        found.push((label.to_string(), ip));
    };

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("ipconfig");
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        if let Ok(out) = cmd.output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some((_, rhs)) = line.split_once(':') {
                    let candidate = rhs.trim().trim_end_matches("(Preferred)").trim();
                    if let Ok(ip) = candidate.parse::<std::net::Ipv4Addr>() {
                        push_unique(IpAddr::V4(ip));
                    }
                }
            }
        }
    }

    if let Some(primary) = detect_lan_ip() {
        push_unique(primary);
    }

    // Put VPN interfaces (Radmin/Tailscale/Hamachi) first so they are obvious to click.
    found.sort_by_key(|(label, _)| match label.as_str() {
        "Radmin VPN" => 0,
        "Tailscale" => 1,
        "Hamachi" => 2,
        "LAN" => 3,
        _ => 4,
    });
    found
}

async fn write_control_frame(send: &mut SendStream, msg: &ControlMessage) -> Result<()> {
    let frame = encode_frame(FrameKind::Control, msg)?;
    send.write_all(&frame).await?;
    Ok(())
}

async fn read_control_frame(recv: &mut RecvStream) -> Result<Option<ControlMessage>> {
    let mut header = [0u8; 6];
    match recv.read_exact(&mut header).await {
        Ok(()) => {}
        Err(quinn::ReadExactError::FinishedEarly(_)) => return Ok(None),
        Err(err) => return Err(err.into()),
    }
    let len = u32::from_le_bytes([header[2], header[3], header[4], header[5]]) as usize;
    if len > MAX_FRAME_SIZE {
        anyhow::bail!("collab control frame exceeds MAX_FRAME_SIZE ({len})");
    }
    let mut buf = vec![0u8; 6 + len];
    buf[..6].copy_from_slice(&header);
    recv.read_exact(&mut buf[6..]).await?;
    let msg = decode_frame::<ControlMessage>(FrameKind::Control, &buf)?;
    Ok(Some(msg))
}

/// Tracks either a file change (`MemorySync`) or a directory creation/deletion (`DirSync`).
#[derive(Clone, Debug)]
enum FsSyncItem {
    File(MemorySyncMsg),
    Dir { relative_path: String, deleted: bool },
}

fn should_skip_sync_entry(name: &str) -> bool {
    matches!(name, ".git" | "target" | "node_modules" | "upstream" | "__pycache__")
}

fn collect_workspace_dirs(root: &Path) -> Vec<String> {
    const MAX_DIRS: usize = 2000;
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= MAX_DIRS {
                return out;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if should_skip_sync_entry(&name) {
                continue;
            }
            if path.is_dir() {
                if let Ok(rel) = path.strip_prefix(root) {
                    let rel_str = rel.to_string_lossy().replace('\\', "/");
                    if !rel_str.is_empty() {
                        out.push(rel_str);
                    }
                }
                stack.push(path);
            }
        }
    }
    out
}

fn collect_workspace_snapshot(root: &Path) -> Vec<MemorySyncMsg> {
    const MAX_FILES: usize = 4000;
    const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if out.len() >= MAX_FILES {
                return out;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if should_skip_sync_entry(&name) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.len() > MAX_FILE_BYTES {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                out.push(MemorySyncMsg {
                    relative_path: rel_str,
                    content,
                    state_version: 1,
                    deleted: false,
                });
            }
        }
    }
    out
}

/// Fast stat-gated workspace diff (`mtime` + `len` checked first so 30 ms polling
/// only reads files that actually changed on disk — near-zero CPU when idle).
/// Also tracks directories so empty/new folders mirror immediately.
fn poll_workspace_changes(
    root: &Path,
    stats: &mut HashMap<String, (u128, u64)>,
    dirs: &mut HashSet<String>,
    known: &Arc<Mutex<HashMap<String, String>>>,
    version_counter: &mut u64,
) -> Vec<FsSyncItem> {
    const MAX_FILES: usize = 4000;
    const MAX_DIRS: usize = 2000;
    const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
    let mut seen_files = HashMap::<String, (u128, u64)>::new();
    let mut seen_dirs = HashSet::<String>::new();
    let mut changes = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if should_skip_sync_entry(&name) {
                continue;
            }
            if path.is_dir() {
                if seen_dirs.len() < MAX_DIRS {
                    if let Ok(rel) = path.strip_prefix(root) {
                        let rel_str = rel.to_string_lossy().replace('\\', "/");
                        if !rel_str.is_empty() {
                            if !dirs.contains(&rel_str) {
                                changes.push(FsSyncItem::Dir {
                                    relative_path: rel_str.clone(),
                                    deleted: false,
                                });
                            }
                            seen_dirs.insert(rel_str);
                        }
                    }
                    stack.push(path);
                }
            } else if path.is_file() && seen_files.len() < MAX_FILES {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.len() > MAX_FILE_BYTES {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                let sig = (mtime, meta.len());
                seen_files.insert(rel_str.clone(), sig);
                if stats.get(&rel_str) == Some(&sig) {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let is_new_or_changed = known
                    .lock()
                    .ok()
                    .is_some_and(|mut k| {
                        if k.get(&rel_str) == Some(&content) {
                            false
                        } else {
                            k.insert(rel_str.clone(), content.clone());
                            true
                        }
                    });
                if is_new_or_changed {
                    *version_counter = version_counter.saturating_add(1);
                    changes.push(FsSyncItem::File(MemorySyncMsg {
                        relative_path: rel_str,
                        content,
                        state_version: *version_counter,
                        deleted: false,
                    }));
                }
            }
        }
    }
    // Detect deleted files.
    for old_path in stats.keys() {
        if !seen_files.contains_key(old_path) {
            if let Ok(mut k) = known.lock() {
                k.remove(old_path);
            }
            *version_counter = version_counter.saturating_add(1);
            changes.push(FsSyncItem::File(MemorySyncMsg {
                relative_path: old_path.clone(),
                content: String::new(),
                state_version: *version_counter,
                deleted: true,
            }));
        }
    }
    // Detect deleted directories (deepest first).
    let mut removed_dirs: Vec<String> = dirs
        .iter()
        .filter(|d| !seen_dirs.contains(*d))
        .cloned()
        .collect();
    removed_dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
    for old_dir in removed_dirs {
        changes.push(FsSyncItem::Dir {
            relative_path: old_dir,
            deleted: true,
        });
    }
    *stats = seen_files;
    *dirs = seen_dirs;
    changes
}

fn apply_sync_dir(root: &Path, rel: &str, deleted: bool) -> bool {
    let Some(target) = safe_join_relative(root, rel) else {
        return false;
    };
    if deleted {
        if target.exists() {
            return std::fs::remove_dir_all(&target).is_ok();
        }
        return false;
    }
    if target.is_dir() {
        return false;
    }
    std::fs::create_dir_all(&target).is_ok()
}

fn apply_sync_file(root: &Path, file: &MemorySyncMsg, known: &Arc<Mutex<HashMap<String, String>>>) -> bool {
    let Some(target) = safe_join_relative(root, &file.relative_path) else {
        return false;
    };
    if file.deleted {
        if let Ok(mut k) = known.lock() {
            k.remove(&file.relative_path);
        }
        let _ = std::fs::remove_file(&target);
        return true;
    }
    if let Ok(mut k) = known.lock() {
        k.insert(file.relative_path.clone(), file.content.clone());
    }
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&target, file.content.as_bytes()).is_ok()
}

fn safe_join_relative(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

impl CollabHost {
    /// Starts a QUIC LAN collaboration host and advertises it via mDNS-SD.
    pub fn start(
        bind_addr: SocketAddr,
        workspace_name: String,
        event_tx: UnboundedSender<CollabEvent>,
    ) -> Result<Self> {
        Self::start_with_workspace(bind_addr, workspace_name, None, event_tx)
    }

    /// Starts a QUIC LAN host with a live accept loop that authenticates peers and sends
    /// an initial snapshot of `workspace_root`.
    pub fn start_with_workspace(
        bind_addr: SocketAddr,
        workspace_name: String,
        workspace_root: Option<PathBuf>,
        event_tx: UnboundedSender<CollabEvent>,
    ) -> Result<Self> {
        let (endpoint, cert_fingerprint) = create_server_endpoint(bind_addr)?;
        let bound_addr = endpoint.local_addr()?;
        let advertised_ip = if bound_addr.ip().is_unspecified() {
            detect_lan_ip().unwrap_or(bound_addr.ip())
        } else {
            bound_addr.ip()
        };
        let local_addr = SocketAddr::new(advertised_ip, bound_addr.port());
        let session = Arc::new(Mutex::new(SessionState::new(
            workspace_name.clone(),
            cert_fingerprint.clone(),
        )));
        let pin = session
            .lock()
            .map(|s| s.pairing_pin.clone())
            .unwrap_or_default();
        let advertiser = DiscoveryAdvertiser::start(
            &workspace_name,
            &workspace_name,
            local_addr.port(),
            &cert_fingerprint,
        )
        .ok();
        let _ = event_tx.send(CollabEvent::HostStarted {
            addr: local_addr,
            pin,
            cert_fingerprint: cert_fingerprint.clone(),
        });

        let (sync_bcast, _) = broadcast::channel::<(String, ControlMessage)>(512);
        let (presence_bcast, _) = broadcast::channel::<(String, PresenceUpdate)>(256);
        let (live_bcast, _) = broadcast::channel::<(String, ControlMessage)>(256);
        let stopped = Arc::new(AtomicBool::new(false));
        let host_known = Arc::new(Mutex::new(HashMap::<String, String>::new()));
        if let Some(root) = workspace_root.as_deref() {
            let mut seed_stats = HashMap::new();
            let mut seed_dirs = HashSet::new();
            let mut ver = 0u64;
            let _ = poll_workspace_changes(root, &mut seed_stats, &mut seed_dirs, &host_known, &mut ver);
            // Spawn 30 ms realtime stat-gated watcher broadcasting host edits, new folders, and deletions to all peers.
            let watch_root = root.to_path_buf();
            let watch_known = host_known.clone();
            let watch_bcast = sync_bcast.clone();
            let watch_tx = event_tx.clone();
            let watch_stopped = stopped.clone();
            tokio::spawn(async move {
                let mut stats = seed_stats;
                let mut dirs = seed_dirs;
                let mut version = ver;
                let mut interval = tokio::time::interval(Duration::from_millis(30));
                loop {
                    interval.tick().await;
                    if watch_stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let changes = poll_workspace_changes(
                        &watch_root,
                        &mut stats,
                        &mut dirs,
                        &watch_known,
                        &mut version,
                    );
                    for item in changes {
                        let (status, ctrl) = match item {
                            FsSyncItem::File(msg) => {
                                let label = if msg.deleted { "Deleted" } else { "Synced" };
                                (format!("{label}: {}", msg.relative_path), ControlMessage::MemorySync(msg))
                            }
                            FsSyncItem::Dir { relative_path, deleted } => {
                                let label = if deleted { "Deleted folder" } else { "Synced folder" };
                                (format!("{label}: {relative_path}"), ControlMessage::DirSync { relative_path, deleted })
                            }
                        };
                        let _ = watch_tx.send(CollabEvent::Status(status));
                        let _ = watch_bcast.send(("host".to_string(), ctrl));
                    }
                }
            });
        }

        let accept_endpoint = endpoint.clone();
        let accept_session = session.clone();
        let accept_tx = event_tx;
        let accept_bcast = sync_bcast;
        let accept_presence = presence_bcast.clone();
        let accept_live = live_bcast.clone();
        let accept_known = host_known;
        tokio::spawn(async move {
            while let Some(incoming) = accept_endpoint.accept().await {
                let sess = accept_session.clone();
                let tx = accept_tx.clone();
                let ws_root = workspace_root.clone();
                let bcast = accept_bcast.clone();
                let pbcast = accept_presence.clone();
                let lbcast = accept_live.clone();
                let known = accept_known.clone();
                tokio::spawn(async move {
                    let conn = match incoming.await {
                        Ok(c) => c,
                        Err(err) => {
                            let _ = tx.send(CollabEvent::Status(format!(
                                "Incoming LAN connection failed: {err}"
                            )));
                            return;
                        }
                    };
                    let Ok((mut send, mut recv)) = conn.accept_bi().await else {
                        return;
                    };
                    let Ok(Some(ControlMessage::Handshake(hs))) = read_control_frame(&mut recv).await else {
                        return;
                    };
                    let (reply, joined_entry) = match sess.lock() {
                        Ok(mut s) => {
                            let reply = s.authenticate(&hs);
                            let entry = reply.accepted.then(|| PeerEntry {
                                peer_id: hs.peer_id.clone(),
                                display_name: hs.display_name.clone(),
                                color_rgb: reply.assigned_color_rgb,
                                permissions: reply.permissions,
                                auth_state: PeerAuthState::Authenticated,
                                muted: false,
                            });
                            (reply, entry)
                        }
                        Err(_) => return,
                    };
                    let _ = write_control_frame(&mut send, &ControlMessage::HandshakeReply(reply)).await;
                    let Some(entry) = joined_entry else {
                        let _ = tx.send(CollabEvent::Status(format!(
                            "Rejected peer '{}' (invalid PIN)",
                            hs.display_name
                        )));
                        return;
                    };
                    let peer_id = entry.peer_id.clone();
                    let _ = tx.send(CollabEvent::PeerJoined(entry));

                    // Send initial workspace snapshot (directories first, then files) so joining peer sees the whole project.
                    if let Some(root) = ws_root.as_deref() {
                        for dir_rel in collect_workspace_dirs(root) {
                            if write_control_frame(
                                &mut send,
                                &ControlMessage::DirSync {
                                    relative_path: dir_rel,
                                    deleted: false,
                                },
                            )
                            .await
                            .is_err()
                            {
                                break;
                            }
                        }
                        let files = collect_workspace_snapshot(root);
                        for file in files {
                            if write_control_frame(&mut send, &ControlMessage::MemorySync(file))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        let _ = write_control_frame(
                            &mut send,
                            &ControlMessage::ResyncRequest {
                                known_state_vector: 0,
                            },
                        )
                        .await;
                    }

                    // Forward realtime host & peer file changes and live unsaved buffer edits to this peer.
                    let mut peer_rx = bcast.subscribe();
                    let mut live_rx = lbcast.subscribe();
                    let writer_peer_id = peer_id.clone();
                    let writer_task = tokio::spawn(async move {
                        loop {
                            tokio::select! {
                                res = peer_rx.recv() => match res {
                                    Ok((origin, msg)) => {
                                        if origin == writer_peer_id {
                                            continue;
                                        }
                                        if write_control_frame(&mut send, &msg)
                                            .await
                                            .is_err()
                                        {
                                            break;
                                        }
                                    }
                                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                    Err(broadcast::error::RecvError::Closed) => break,
                                },
                                res = live_rx.recv() => match res {
                                    Ok((origin, msg)) => {
                                        if origin == writer_peer_id {
                                            continue;
                                        }
                                        if write_control_frame(&mut send, &msg).await.is_err() {
                                            break;
                                        }
                                    }
                                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                    Err(broadcast::error::RecvError::Closed) => break,
                                },
                            }
                        }
                    });

                    // Receive 30 Hz unreliable presence datagrams from this peer & relay to others.
                    let dgram_conn = conn.clone();
                    let dgram_tx = tx.clone();
                    let dgram_bcast = pbcast.clone();
                    let dgram_peer_id = peer_id.clone();
                    let dgram_task = tokio::spawn(async move {
                        while let Ok(bytes) = dgram_conn.read_datagram().await {
                            if let Ok(update) = decode_frame::<PresenceUpdate>(FrameKind::Presence, &bytes) {
                                let _ = dgram_bcast.send((dgram_peer_id.clone(), update.clone()));
                                let _ = dgram_tx.send(CollabEvent::Presence(update));
                            }
                        }
                    });

                    // Forward 30 Hz presence datagrams from host & other peers to this peer.
                    let p_send_conn = conn.clone();
                    let mut p_rx = pbcast.subscribe();
                    let p_peer_id = peer_id.clone();
                    let p_writer_task = tokio::spawn(async move {
                        loop {
                            match p_rx.recv().await {
                                Ok((origin, update)) => {
                                    if origin == p_peer_id {
                                        continue;
                                    }
                                    if let Ok(frame) = encode_frame(FrameKind::Presence, &update)
                                        && p_send_conn.send_datagram(frame.into()).is_err()
                                    {
                                        break;
                                    }
                                }
                                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                Err(broadcast::error::RecvError::Closed) => break,
                            }
                        }
                    });

                    // Receive realtime file edits and live unsaved buffers from this peer and fan out to others.
                    while let Ok(Some(msg)) = read_control_frame(&mut recv).await {
                        match msg {
                            ControlMessage::MemorySync(file) => {
                                if let Some(root) = ws_root.as_deref() {
                                    if apply_sync_file(root, &file, &known) {
                                        let label = if file.deleted { "Peer deleted" } else { "Peer synced" };
                                        let _ = tx.send(CollabEvent::Status(format!(
                                            "{label}: {}",
                                            file.relative_path
                                        )));
                                        let ctrl = ControlMessage::MemorySync(file);
                                        let _ = tx.send(CollabEvent::Control(ctrl.clone()));
                                        let _ = bcast.send((peer_id.clone(), ctrl));
                                    }
                                }
                            }
                            ControlMessage::DirSync { relative_path, deleted } => {
                                if let Some(root) = ws_root.as_deref() {
                                    if apply_sync_dir(root, &relative_path, deleted) {
                                        let label = if deleted { "Peer deleted folder" } else { "Peer created folder" };
                                        let _ = tx.send(CollabEvent::Status(format!(
                                            "{label}: {relative_path}"
                                        )));
                                        let ctrl = ControlMessage::DirSync { relative_path, deleted };
                                        let _ = tx.send(CollabEvent::Control(ctrl.clone()));
                                        let _ = bcast.send((peer_id.clone(), ctrl));
                                    }
                                }
                            }
                            ControlMessage::LiveBuffer {
                                relative_path,
                                content,
                                version,
                                ..
                            } => {
                                let stamped = ControlMessage::LiveBuffer {
                                    peer_id: peer_id.clone(),
                                    relative_path,
                                    content,
                                    version,
                                };
                                let _ = lbcast.send((peer_id.clone(), stamped.clone()));
                                let _ = tx.send(CollabEvent::Control(stamped));
                            }
                            other => {
                                let _ = tx.send(CollabEvent::Control(other));
                            }
                        }
                    }
                    writer_task.abort();
                    dgram_task.abort();
                    p_writer_task.abort();
                    let _ = tx.send(CollabEvent::PeerLeft {
                        peer_id,
                        reason: Some("disconnected".to_string()),
                    });
                });
            }
        });

        Ok(Self {
            local_addr,
            cert_fingerprint,
            session,
            endpoint,
            stopped,
            presence_bcast,
            live_bcast,
            _advertiser: advertiser,
        })
    }

    /// Broadcasts a 30 Hz cursor/selection/typing `PresenceUpdate` datagram to all peers.
    pub fn broadcast_presence(&self, update: PresenceUpdate) {
        let _ = self.presence_bcast.send(("host".to_string(), update));
    }

    /// Broadcasts a live unsaved buffer edit from the host to all connected peers.
    pub fn broadcast_live_buffer(&self, relative_path: String, content: String, version: u64) {
        let msg = ControlMessage::LiveBuffer {
            peer_id: "host".to_string(),
            relative_path,
            content,
            version,
        };
        let _ = self.live_bcast.send(("host".to_string(), msg));
    }

    /// Returns the direct join link (`hive://<ip>:<port>?pin=<6-digit-pin>`).
    pub fn join_link(&self) -> String {
        self.join_links()
            .into_iter()
            .next()
            .map(|(_, url)| url)
            .unwrap_or_else(|| {
                let pin = self
                    .session
                    .lock()
                    .map(|s| s.pairing_pin.clone())
                    .unwrap_or_default();
                format_join_link(self.local_addr, &pin)
            })
    }

    /// Returns labeled join links for every detected local/VPN adapter
    /// (e.g. Radmin VPN `26.x.x.x`, Tailscale `100.x.x.x`, LAN `192.168.x.x`).
    pub fn join_links(&self) -> Vec<(String, String)> {
        let pin = self
            .session
            .lock()
            .map(|s| s.pairing_pin.clone())
            .unwrap_or_default();
        let port = self.local_addr.port();
        let ips = detect_all_local_ips();
        if ips.is_empty() {
            return vec![("LAN".to_string(), format_join_link(self.local_addr, &pin))];
        }
        ips.into_iter()
            .map(|(label, ip)| (label, format_join_link(SocketAddr::new(ip, port), &pin)))
            .collect()
    }

    /// Cleanly closes the host QUIC endpoint and stops the 30 Hz watcher.
    pub fn stop(self) {
        self.stopped.store(true, Ordering::Release);
        self.endpoint.close(0u32.into(), b"host stopped");
    }
}

/// Active Hive LAN collaboration client handle.
pub struct CollabClient {
    pub server_addr: SocketAddr,
    pub endpoint: Endpoint,
    pub peer_id: String,
    pub display_name: String,
    pub color_rgb: u32,
    out_tx: tokio::sync::mpsc::UnboundedSender<ControlMessage>,
    presence_tx: tokio::sync::mpsc::UnboundedSender<PresenceUpdate>,
}

impl CollabClient {
    /// Creates a client endpoint ready to pair with `server_addr`.
    pub fn new(server_addr: SocketAddr, expected_fingerprint: Option<String>) -> Result<Self> {
        let endpoint = create_client_endpoint(expected_fingerprint)?;
        let (out_tx, _) = tokio::sync::mpsc::unbounded_channel();
        let (presence_tx, _) = tokio::sync::mpsc::unbounded_channel();
        Ok(Self {
            server_addr,
            endpoint,
            peer_id: String::new(),
            display_name: String::new(),
            color_rgb: 0x38bdf8,
            out_tx,
            presence_tx,
        })
    }

    /// Sends a live cursor/selection/typing presence update over QUIC datagrams.
    pub fn send_presence(&self, update: PresenceUpdate) {
        let _ = self.presence_tx.send(update);
    }

    /// Sends a live unsaved in-memory buffer edit to the host (which relays it to all peers).
    pub fn send_live_buffer(&self, relative_path: String, content: String, version: u64) {
        let _ = self.out_tx.send(ControlMessage::LiveBuffer {
            peer_id: self.peer_id.clone(),
            relative_path,
            content,
            version,
        });
    }

    /// Connects to a host via `hive://<ip>:<port>?pin=<6-digit-pin>`, pairs, and syncs
    /// the host's workspace snapshot into `dest_parent/<workspace_name>/`.
    pub async fn connect_and_pair(
        join_link: String,
        display_name: String,
        dest_parent: PathBuf,
        event_tx: UnboundedSender<CollabEvent>,
    ) -> Result<Self> {
        let (server_addr, pin) = parse_join_link(&join_link)?;
        let endpoint = create_client_endpoint(None)?;
        let connect_fut = endpoint
            .connect(server_addr, "hive-collab")
            .context("failed to start QUIC connect")?;
        let conn = tokio::time::timeout(std::time::Duration::from_secs(8), connect_fut)
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "timed out connecting to {server_addr} — use Radmin VPN/Tailscale link or allow Hive UDP in Windows Firewall"
                )
            })?
            .context("failed to connect to LAN host")?;
        let (mut send, mut recv) = conn.open_bi().await?;
        let peer_id = format!("peer-{}", generate_pin());
        let hs = Handshake {
            protocol_version: PROTOCOL_VERSION,
            peer_id: peer_id.clone(),
            display_name: display_name.clone(),
            pin,
            cert_fingerprint: String::new(),
        };
        write_control_frame(&mut send, &ControlMessage::Handshake(hs)).await?;
        let Some(ControlMessage::HandshakeReply(reply)) = read_control_frame(&mut recv).await?
        else {
            anyhow::bail!("host closed stream before sending HandshakeReply");
        };
        if !reply.accepted {
            let reason = reply.reason.unwrap_or_else(|| "rejected".to_string());
            let _ = event_tx.send(CollabEvent::Status(format!("Pairing rejected: {reason}")));
            anyhow::bail!("pairing rejected: {reason}");
        }
        let assigned_color = reply.assigned_color_rgb;
        let ws_name = if reply.workspace_name.trim().is_empty() {
            "shared-workspace".to_string()
        } else {
            reply.workspace_name.clone()
        };
        let _ = event_tx.send(CollabEvent::Status(format!(
            "Connected to '{ws_name}' ({server_addr})"
        )));

        let safe_ws_name: String = ws_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
            .collect();
        let dest_dir = dest_parent.join(if safe_ws_name.is_empty() {
            "shared-workspace"
        } else {
            &safe_ws_name
        });
        let _ = std::fs::create_dir_all(&dest_dir);

        let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<ControlMessage>();
        let (presence_tx, mut presence_rx) = tokio::sync::mpsc::unbounded_channel::<PresenceUpdate>();

        let tx = event_tx.clone();
        let endpoint_for_loop = endpoint.clone();
        let conn_for_loop = conn.clone();
        let client_known = Arc::new(Mutex::new(HashMap::<String, String>::new()));
        let watch_root = dest_dir.clone();
        let watch_known = client_known.clone();
        let watch_tx = event_tx.clone();
        let out_tx_for_loop = out_tx.clone();

        // Receive 30 Hz presence datagrams from host & other peers.
        let p_recv_conn = conn.clone();
        let p_recv_tx = event_tx.clone();
        let p_recv_self_id = peer_id.clone();
        let p_recv_task = tokio::spawn(async move {
            while let Ok(bytes) = p_recv_conn.read_datagram().await {
                if let Ok(update) = decode_frame::<PresenceUpdate>(FrameKind::Presence, &bytes) {
                    if update.peer_id != p_recv_self_id {
                        let _ = p_recv_tx.send(CollabEvent::Presence(update));
                    }
                }
            }
        });

        // Send outbound 30 Hz presence datagrams to host.
        let p_send_conn = conn;
        let p_send_task = tokio::spawn(async move {
            while let Some(update) = presence_rx.recv().await {
                if let Ok(frame) = encode_frame(FrameKind::Presence, &update) {
                    if p_send_conn.send_datagram(frame.into()).is_err() {
                        break;
                    }
                }
            }
        });

        tokio::spawn(async move {
            let _keep_alive = (endpoint_for_loop, conn_for_loop);
            let writer_task = tokio::spawn(async move {
                while let Some(msg) = out_rx.recv().await {
                    if write_control_frame(&mut send, &msg).await.is_err() {
                        break;
                    }
                }
            });

            let mut file_count = 0usize;
            let mut initial_sync_done = false;
            let mut watcher_task: Option<tokio::task::JoinHandle<()>> = None;

            while let Ok(Some(msg)) = read_control_frame(&mut recv).await {
                match msg {
                    ControlMessage::MemorySync(file) => {
                        if apply_sync_file(&dest_dir, &file, &client_known) {
                            file_count += 1;
                            if initial_sync_done {
                                let label = if file.deleted { "Deleted live" } else { "Synced live" };
                                let _ = tx.send(CollabEvent::Status(format!(
                                    "{label}: {}",
                                    file.relative_path
                                )));
                                let _ = tx.send(CollabEvent::Control(
                                    ControlMessage::MemorySync(file),
                                ));
                            }
                        }
                    }
                    ControlMessage::DirSync { relative_path, deleted } => {
                        if apply_sync_dir(&dest_dir, &relative_path, deleted) && initial_sync_done {
                            let label = if deleted { "Deleted folder" } else { "Synced folder" };
                            let _ = tx.send(CollabEvent::Status(format!(
                                "{label}: {relative_path}"
                            )));
                            let _ = tx.send(CollabEvent::Control(ControlMessage::DirSync {
                                relative_path,
                                deleted,
                            }));
                        }
                    }
                    ControlMessage::ResyncRequest { .. } => {
                        if !initial_sync_done {
                            initial_sync_done = true;
                            let _ = tx.send(CollabEvent::WorkspaceSynced {
                                workspace_name: ws_name.clone(),
                                dest_dir: dest_dir.clone(),
                                file_count,
                            });
                            // Start 30 ms realtime watcher pushing client edits, folders, and deletions back to host.
                            let wr = watch_root.clone();
                            let wk = watch_known.clone();
                            let wtx = watch_tx.clone();
                            let wout = out_tx_for_loop.clone();
                            watcher_task = Some(tokio::spawn(async move {
                                let mut stats = HashMap::new();
                                let mut dirs = HashSet::new();
                                let mut version = 0u64;
                                // Seed stats and dirs from already-synced workspace so we don't echo them back.
                                let _ = poll_workspace_changes(&wr, &mut stats, &mut dirs, &wk, &mut version);
                                let mut interval = tokio::time::interval(Duration::from_millis(30));
                                loop {
                                    interval.tick().await;
                                    if wout.is_closed() {
                                        break;
                                    }
                                    let changes = poll_workspace_changes(
                                        &wr,
                                        &mut stats,
                                        &mut dirs,
                                        &wk,
                                        &mut version,
                                    );
                                    for item in changes {
                                        let (status, ctrl) = match item {
                                            FsSyncItem::File(msg) => {
                                                let label = if msg.deleted { "Sent delete" } else { "Sent edit" };
                                                (
                                                    format!("{label}: {}", msg.relative_path),
                                                    ControlMessage::MemorySync(msg),
                                                )
                                            }
                                            FsSyncItem::Dir { relative_path, deleted } => {
                                                let label = if deleted { "Sent folder delete" } else { "Sent folder" };
                                                (
                                                    format!("{label}: {relative_path}"),
                                                    ControlMessage::DirSync { relative_path, deleted },
                                                )
                                            }
                                        };
                                        let _ = wtx.send(CollabEvent::Status(status));
                                        if wout.send(ctrl).is_err() {
                                            return;
                                        }
                                    }
                                }
                            }));
                        }
                    }
                    other => {
                        let _ = tx.send(CollabEvent::Control(other));
                    }
                }
            }
            if let Some(wt) = watcher_task {
                wt.abort();
            }
            p_recv_task.abort();
            p_send_task.abort();
            writer_task.abort();
            let _ = tx.send(CollabEvent::Status("Disconnected from LAN host".to_string()));
        });

        Ok(Self {
            server_addr,
            endpoint,
            peer_id,
            display_name,
            color_rgb: assigned_color,
            out_tx,
            presence_tx,
        })
    }

    /// Closes the client QUIC endpoint.
    pub fn disconnect(self) {
        self.endpoint.close(0u32.into(), b"client disconnected");
    }
}
