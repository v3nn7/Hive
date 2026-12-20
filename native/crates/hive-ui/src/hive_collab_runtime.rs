// SPDX-License-Identifier: MPL-2.0
//! Lazy Tokio runtime bridge connecting `hive-collab` (QUIC TLS 1.3 + mDNS + workspace sync)
//! to the Hive Settings modal and workbench UI.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use hive_collab::{
    CollabClient, CollabEvent, CollabHost, ControlMessage, DiscoveredHost, PeerEntry,
    PresenceTracker, PresenceUpdate, RemotePresence, SelectionRange, spawn_browser,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::oneshot;

const TYPING_INDICATOR_DURATION: Duration = Duration::from_millis(1500);

fn collab_runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("hive-collab-rt")
            .enable_all()
            .build()
            .expect("failed to initialize Hive LAN collab tokio runtime")
    })
}

/// Live UI-facing state for a running `hive-collab` host or client session.
#[derive(Default)]
pub struct LanCollabRuntime {
    host: Option<CollabHost>,
    client: Option<CollabClient>,
    client_ready_rx: Option<oneshot::Receiver<CollabClient>>,
    events_rx: Option<UnboundedReceiver<CollabEvent>>,
    pub join_link: Option<String>,
    pub join_links: Vec<(String, String)>,
    pub discovered_hosts: Vec<DiscoveredHost>,
    discovery_rx: Option<UnboundedReceiver<DiscoveredHost>>,
    pub pin: Option<String>,
    pub peers: Vec<PeerEntry>,
    pub presence: PresenceTracker,
    pub connected_label: Option<String>,
    pub last_status: Option<String>,
    pub synced_workspace: Option<(String, PathBuf, usize)>,
    local_peer_id: String,
    local_display_name: String,
    local_color_rgb: u32,
    local_version: u64,
    last_sent_buffers: HashMap<String, String>,
    live_buffers: HashMap<String, String>,
    pending_live_edits: Vec<(String, String)>,
    last_typing_at: Option<Instant>,
    explorer_dirty: bool,
}

impl std::fmt::Debug for LanCollabRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanCollabRuntime")
            .field("hosting", &self.host.is_some())
            .field("connected", &self.client.is_some())
            .field("peers", &self.peers.len())
            .field("join_link", &self.join_link)
            .finish()
    }
}

impl LanCollabRuntime {
    pub fn is_hosting(&self) -> bool {
        self.host.is_some()
    }

    pub fn is_connected(&self) -> bool {
        self.client.is_some() || self.connected_label.is_some()
    }

    pub fn is_active(&self) -> bool {
        self.host.is_some() || self.client.is_some() || self.events_rx.is_some()
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    /// Returns the label of the workspace we joined, when connected as a client.
    pub fn connected_label(&self) -> Option<&str> {
        self.connected_label.as_deref()
    }

    /// Returns every remote peer's presence snapshot for whole-IDE cursor visibility.
    pub fn all_remote_presences(&self) -> Vec<(PresenceUpdate, bool)> {
        let now = Instant::now();
        self.presence
            .all_peers()
            .into_iter()
            .map(|entry| (entry.update.clone(), entry.is_dimmed(now)))
            .collect()
    }

    /// Starts a real QUIC TLS 1.3 LAN host bound to `0.0.0.0:0` and advertises via mDNS.
    pub fn start_host(
        &mut self,
        workspace_name: String,
        workspace_root: Option<PathBuf>,
    ) -> Result<String, String> {
        self.stop();
        let (tx, rx) = unbounded_channel();
        let bind_addr: SocketAddr = "0.0.0.0:0".parse().expect("valid bind addr");
        let _guard = collab_runtime().enter();
        let host = CollabHost::start_with_workspace(bind_addr, workspace_name, workspace_root, tx)
            .map_err(|err| format!("Failed to start LAN host: {err}"))?;
        let link = host.join_link();
        let links = host.join_links();
        let pin = host
            .session
            .lock()
            .map(|s| s.pairing_pin.clone())
            .unwrap_or_default();
        self.local_peer_id = "host".to_string();
        self.local_display_name = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "Host".to_string());
        self.local_color_rgb = 0xf59e0b;
        self.join_link = Some(link.clone());
        self.join_links = links;
        self.pin = Some(pin);
        self.peers.clear();
        self.events_rx = Some(rx);
        self.host = Some(host);
        self.last_status = Some(format!("Hosting at {link}"));
        Ok(link)
    }

    /// Connects to a remote Hive LAN host using `hive://<ip>:<port>?pin=<6-digit>` and
    /// syncs the host's workspace snapshot into `~/.hive/collab/<workspace_name>/`.
    pub fn join_host(&mut self, join_link: String, display_name: String) -> Result<(), String> {
        self.stop();
        let (tx, rx) = unbounded_channel();
        let (client_tx, client_rx) = oneshot::channel();
        let dest_parent =
            collab_sync_dir().ok_or_else(|| "Cannot resolve home directory".to_string())?;
        let link_for_task = join_link.clone();
        self.local_display_name = display_name.clone();
        self.events_rx = Some(rx);
        self.client_ready_rx = Some(client_rx);
        self.last_status = Some(format!("Connecting to {join_link}..."));
        self.connected_label = Some("Connecting...".to_string());
        collab_runtime().spawn(async move {
            match CollabClient::connect_and_pair(link_for_task, display_name, dest_parent, tx.clone())
                .await
            {
                Ok(client) => {
                    let _ = client_tx.send(client);
                }
                Err(err) => {
                    let _ = tx.send(CollabEvent::Status(format!("Join failed: {err}")));
                }
            }
        });
        Ok(())
    }

    /// Stops any active host or client session cleanly.
    pub fn stop(&mut self) {
        if let Some(host) = self.host.take() {
            host.stop();
        }
        if let Some(client) = self.client.take() {
            client.disconnect();
        }
        self.client_ready_rx = None;
        self.events_rx = None;
        self.join_link = None;
        self.join_links.clear();
        self.pin = None;
        self.peers.clear();
        self.presence = PresenceTracker::new();
        self.connected_label = None;
        self.synced_workspace = None;
        self.last_sent_buffers.clear();
        self.live_buffers.clear();
        self.pending_live_edits.clear();
        self.last_typing_at = None;
        self.local_version = 0;
    }

    /// Starts the background mDNS browser once so active hosts appear automatically.
    pub fn ensure_discovery_running(&mut self) {
        if self.discovery_rx.is_some() {
            return;
        }
        let (tx, rx) = unbounded_channel();
        if spawn_browser(tx).is_ok() {
            self.discovery_rx = Some(rx);
        }
    }

    /// Sends the local editor's live buffer text if it changed since the last broadcast
    /// (and was not just applied from a remote peer).
    pub fn broadcast_live_buffer_if_changed(&mut self, relative_path: &str, content: &str) {
        if self.host.is_none() && self.client.is_none() {
            return;
        }
        if self.last_sent_buffers.get(relative_path).map(String::as_str) == Some(content) {
            return;
        }
        self.local_version = self.local_version.saturating_add(1);
        let version = self.local_version;
        self.last_sent_buffers
            .insert(relative_path.to_string(), content.to_string());
        self.live_buffers
            .insert(relative_path.to_string(), content.to_string());
        self.last_typing_at = Some(Instant::now());
        if let Some(host) = self.host.as_ref() {
            host.broadcast_live_buffer(relative_path.to_string(), content.to_string(), version);
        } else if let Some(client) = self.client.as_ref() {
            client.send_live_buffer(relative_path.to_string(), content.to_string(), version);
        }
    }

    /// Records the current cursor, selection, and viewport state and broadcasts it
    /// (~25 Hz throttled, immediate on file switch or selection change).
    pub fn broadcast_local_presence(
        &mut self,
        file_path: String,
        cursor_line: u32,
        cursor_col: u32,
        selections: Vec<SelectionRange>,
        viewport_top_line: u32,
    ) {
        if self.host.is_none() && self.client.is_none() {
            return;
        }
        let now = Instant::now();
        let is_typing = self
            .last_typing_at
            .is_some_and(|t| now.saturating_duration_since(t) <= TYPING_INDICATOR_DURATION);
        let file_path = hive_collab::presence::normalize_rel_path(&file_path);
        let update = PresenceUpdate {
            peer_id: self.local_peer_id.clone(),
            display_name: self.local_display_name.clone(),
            color_rgb: self.local_color_rgb,
            file_path,
            cursor_line,
            cursor_col,
            selections,
            viewport_top_line,
            is_typing,
        };
        if !self.presence.should_send(&update, now) {
            return;
        }
        if let Some(host) = self.host.as_ref() {
            host.broadcast_presence(update);
        } else if let Some(client) = self.client.as_ref() {
            client.send_presence(update);
        }
    }

    /// Drains queued remote live buffer edits for the workbench to apply to open editor tabs.
    pub fn take_pending_live_edits(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.pending_live_edits)
    }

    /// Returns and clears whether a remote file or folder change requires refreshing Explorer.
    pub fn take_explorer_dirty(&mut self) -> bool {
        std::mem::take(&mut self.explorer_dirty)
    }

    /// Returns all remote peer presence snapshots currently viewing `relative_path`.
    pub fn remote_presences_in_file(&self, relative_path: &str) -> Vec<&RemotePresence> {
        self.presence.peers_in_file(relative_path)
    }

    /// Returns the most recent live remote buffer text for `relative_path`, if any.
    pub fn live_buffer(&self, relative_path: &str) -> Option<&str> {
        self.live_buffers.get(relative_path).map(String::as_str)
    }

    /// Drains pending `CollabEvent`s without blocking the UI thread.
    /// Returns `true` when state changed and the UI should repaint.
    pub fn poll_events(&mut self) -> bool {
        let mut changed = false;
        if let Some(mut crx) = self.client_ready_rx.take() {
            match crx.try_recv() {
                Ok(client) => {
                    self.local_peer_id = client.peer_id.clone();
                    self.local_display_name = client.display_name.clone();
                    self.local_color_rgb = client.color_rgb;
                    self.client = Some(client);
                    changed = true;
                }
                Err(oneshot::error::TryRecvError::Empty) => {
                    self.client_ready_rx = Some(crx);
                }
                Err(oneshot::error::TryRecvError::Closed) => {}
            }
        }
        if let Some(drx) = self.discovery_rx.as_mut() {
            loop {
                match drx.try_recv() {
                    Ok(host) => {
                        self.discovered_hosts.retain(|h| h.addr != host.addr);
                        self.discovered_hosts.push(host);
                        changed = true;
                    }
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                        self.discovery_rx = None;
                        break;
                    }
                }
            }
        }
        let Some(rx) = self.events_rx.as_mut() else {
            return changed;
        };
        let now = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(CollabEvent::HostStarted { addr, pin, .. }) => {
                    self.pin = Some(pin.clone());
                    self.join_link = Some(hive_collab::format_join_link(addr, &pin));
                    changed = true;
                }
                Ok(CollabEvent::PeerJoined(peer)) => {
                    self.peers.retain(|p| p.peer_id != peer.peer_id);
                    self.last_status = Some(format!("Peer joined: {}", peer.display_name));
                    self.peers.push(peer);
                    changed = true;
                }
                Ok(CollabEvent::PeerLeft { peer_id, .. }) => {
                    let before = self.peers.len();
                    self.peers.retain(|p| p.peer_id != peer_id);
                    self.presence.remove_peer(&peer_id);
                    if self.peers.len() != before {
                        self.last_status = Some(format!("Peer left: {peer_id}"));
                    }
                    changed = true;
                }
                Ok(CollabEvent::WorkspaceSynced {
                    workspace_name,
                    dest_dir,
                    file_count,
                }) => {
                    self.connected_label = Some(workspace_name.clone());
                    self.last_status = Some(format!(
                        "Synced {file_count} files from '{workspace_name}' to {}",
                        dest_dir.display()
                    ));
                    self.synced_workspace = Some((workspace_name, dest_dir, file_count));
                    changed = true;
                }
                Ok(CollabEvent::Presence(update)) => {
                    if update.peer_id != self.local_peer_id {
                        self.presence.apply_remote(update, now);
                        changed = true;
                    }
                }
                Ok(CollabEvent::Control(ControlMessage::LiveBuffer {
                    peer_id,
                    relative_path,
                    content,
                    ..
                })) => {
                    if peer_id != self.local_peer_id {
                        self.last_sent_buffers
                            .insert(relative_path.clone(), content.clone());
                        self.live_buffers
                            .insert(relative_path.clone(), content.clone());
                        self.pending_live_edits.push((relative_path, content));
                        changed = true;
                    }
                }
                Ok(CollabEvent::Control(ControlMessage::MemorySync(file))) => {
                    self.explorer_dirty = true;
                    if file.deleted {
                        self.last_sent_buffers.remove(&file.relative_path);
                        self.live_buffers.remove(&file.relative_path);
                    } else {
                        self.last_sent_buffers
                            .insert(file.relative_path.clone(), file.content.clone());
                        self.live_buffers
                            .insert(file.relative_path.clone(), file.content.clone());
                        self.pending_live_edits
                            .push((file.relative_path, file.content));
                    }
                    changed = true;
                }
                Ok(CollabEvent::Control(ControlMessage::DirSync { .. })) => {
                    self.explorer_dirty = true;
                    changed = true;
                }
                Ok(CollabEvent::Status(msg)) => {
                    if msg.starts_with("Connected to ") {
                        self.connected_label = Some(msg.clone());
                    } else if msg.starts_with("Disconnected") || msg.starts_with("Join failed") {
                        self.connected_label = None;
                        self.client = None;
                    }
                    self.last_status = Some(msg);
                    changed = true;
                }
                Ok(
                    CollabEvent::HostDiscovered(_)
                    | CollabEvent::Control(_)
                    | CollabEvent::AiAudit(_),
                ) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    self.events_rx = None;
                    break;
                }
            }
        }
        changed
    }
}

fn collab_sync_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    Some(home.join(".hive").join("collab"))
}
