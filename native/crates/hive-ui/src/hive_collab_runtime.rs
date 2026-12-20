// SPDX-License-Identifier: MPL-2.0
//! Lazy Tokio runtime bridge connecting `hive-collab` (QUIC TLS 1.3 + mDNS + workspace sync)
//! to the Hive Settings modal and workbench UI.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::OnceLock;

use hive_collab::{CollabClient, CollabEvent, CollabHost, DiscoveredHost, PeerEntry, spawn_browser};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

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
    events_rx: Option<UnboundedReceiver<CollabEvent>>,
    pub join_link: Option<String>,
    pub join_links: Vec<(String, String)>,
    pub discovered_hosts: Vec<DiscoveredHost>,
    discovery_rx: Option<UnboundedReceiver<DiscoveredHost>>,
    pub pin: Option<String>,
    pub peers: Vec<PeerEntry>,
    pub connected_label: Option<String>,
    pub last_status: Option<String>,
    pub synced_workspace: Option<(String, PathBuf, usize)>,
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
        self.host.is_some() || self.events_rx.is_some()
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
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
        let dest_parent = collab_sync_dir().ok_or_else(|| "Cannot resolve home directory".to_string())?;
        let link_for_task = join_link.clone();
        self.events_rx = Some(rx);
        self.last_status = Some(format!("Connecting to {join_link}..."));
        self.connected_label = Some("Connecting...".to_string());
        collab_runtime().spawn(async move {
            match CollabClient::connect_and_pair(link_for_task, display_name, dest_parent, tx.clone()).await {
                Ok(_client) => {
                    // Client receive loop is already spawned inside `connect_and_pair`.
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
        self.events_rx = None;
        self.join_link = None;
        self.join_links.clear();
        self.pin = None;
        self.peers.clear();
        self.connected_label = None;
        self.synced_workspace = None;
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

    /// Drains pending `CollabEvent`s without blocking the UI thread.
    /// Returns `true` when state changed and the UI should repaint.
    pub fn poll_events(&mut self) -> bool {
        let mut changed = false;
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
                Ok(CollabEvent::Status(msg)) => {
                    if msg.starts_with("Connected to ") {
                        self.connected_label = Some(msg.clone());
                    } else if msg.starts_with("Disconnected") || msg.starts_with("Join failed") {
                        self.connected_label = None;
                    }
                    self.last_status = Some(msg);
                    changed = true;
                }
                Ok(CollabEvent::HostDiscovered(_) | CollabEvent::Presence(_) | CollabEvent::Control(_) | CollabEvent::AiAudit(_)) => {}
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
