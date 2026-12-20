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

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use quinn::Endpoint;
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

impl CollabHost {
    /// Starts a QUIC LAN collaboration host and advertises it via mDNS-SD.
    pub fn start(
        bind_addr: SocketAddr,
        workspace_name: String,
        _event_tx: UnboundedSender<CollabEvent>,
    ) -> Result<Self> {
        let (endpoint, cert_fingerprint) = create_server_endpoint(bind_addr)?;
        let local_addr = endpoint.local_addr()?;
        let session = Arc::new(Mutex::new(SessionState::new(
            workspace_name.clone(),
            cert_fingerprint.clone(),
        )));
        let advertiser = DiscoveryAdvertiser::start(
            &workspace_name,
            &workspace_name,
            local_addr.port(),
            &cert_fingerprint,
        )
        .ok();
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

    /// Closes the client QUIC endpoint.
    pub fn disconnect(self) {
        self.endpoint.close(0u32.into(), b"client disconnected");
    }
}
