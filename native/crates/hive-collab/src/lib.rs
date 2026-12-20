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

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use quinn::{Endpoint, RecvStream, SendStream};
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
    _advertiser: Option<DiscoveryAdvertiser>,
}

/// Best-effort detection of the host machine's primary LAN IPv4 address (zero packets sent).
pub fn detect_lan_ip() -> Option<IpAddr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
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

fn collect_workspace_snapshot(root: &Path) -> Vec<MemorySyncMsg> {
    const MAX_FILES: usize = 200;
    const MAX_FILE_BYTES: u64 = 256 * 1024;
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
            if matches!(
                name.as_str(),
                ".git" | "target" | "node_modules" | "upstream" | "__pycache__"
            ) {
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

        let accept_endpoint = endpoint.clone();
        let accept_session = session.clone();
        let accept_tx = event_tx;
        tokio::spawn(async move {
            while let Some(incoming) = accept_endpoint.accept().await {
                let sess = accept_session.clone();
                let tx = accept_tx.clone();
                let ws_root = workspace_root.clone();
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

                    // Send initial workspace snapshot so joining peer sees the project immediately.
                    if let Some(root) = ws_root.as_deref() {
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

                    // Keep stream alive until peer disconnects or sends control frames.
                    while let Ok(Some(msg)) = read_control_frame(&mut recv).await {
                        let _ = tx.send(CollabEvent::Control(msg));
                    }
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
            _advertiser: advertiser,
        })
    }

    /// Returns the direct join link (`hive://<ip>:<port>?pin=<6-digit-pin>`).
    pub fn join_link(&self) -> String {
        let pin = self
            .session
            .lock()
            .map(|s| s.pairing_pin.clone())
            .unwrap_or_default();
        format_join_link(self.local_addr, &pin)
    }

    /// Cleanly closes the host QUIC endpoint.
    pub fn stop(self) {
        self.endpoint.close(0u32.into(), b"host stopped");
    }
}

/// Active Hive LAN collaboration client handle.
pub struct CollabClient {
    pub server_addr: SocketAddr,
    pub endpoint: Endpoint,
}

impl CollabClient {
    /// Creates a client endpoint ready to pair with `server_addr`.
    pub fn new(server_addr: SocketAddr, expected_fingerprint: Option<String>) -> Result<Self> {
        let endpoint = create_client_endpoint(expected_fingerprint)?;
        Ok(Self {
            server_addr,
            endpoint,
        })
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
        let conn = endpoint
            .connect(server_addr, "hive-collab")
            .context("failed to start QUIC connect")?
            .await
            .context("failed to connect to LAN host")?;
        let (mut send, mut recv) = conn.open_bi().await?;
        let peer_id = format!("peer-{}", generate_pin());
        let hs = Handshake {
            protocol_version: PROTOCOL_VERSION,
            peer_id: peer_id.clone(),
            display_name,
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

        let tx = event_tx.clone();
        tokio::spawn(async move {
            let mut file_count = 0usize;
            while let Ok(Some(msg)) = read_control_frame(&mut recv).await {
                match msg {
                    ControlMessage::MemorySync(file) => {
                        if !file.deleted
                            && let Some(target) = safe_join_relative(&dest_dir, &file.relative_path)
                        {
                            if let Some(parent) = target.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            if std::fs::write(&target, file.content.as_bytes()).is_ok() {
                                file_count += 1;
                            }
                        }
                    }
                    ControlMessage::ResyncRequest { .. } => {
                        let _ = tx.send(CollabEvent::WorkspaceSynced {
                            workspace_name: ws_name.clone(),
                            dest_dir: dest_dir.clone(),
                            file_count,
                        });
                    }
                    other => {
                        let _ = tx.send(CollabEvent::Control(other));
                    }
                }
            }
            let _ = tx.send(CollabEvent::Status("Disconnected from LAN host".to_string()));
        });

        Ok(Self {
            server_addr,
            endpoint,
        })
    }

    /// Closes the client QUIC endpoint.
    pub fn disconnect(self) {
        self.endpoint.close(0u32.into(), b"client disconnected");
    }
}
