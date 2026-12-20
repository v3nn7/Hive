// SPDX-License-Identifier: MPL-2.0
//! Session state: 6-digit PIN pairing, peer table, granular permissions,
//! distinct peer colors (amber `#f59e0b` is reserved exclusively for active drones),
//! and `hive://<ip>:<port>?pin=<6-digit-pin>` join URI helpers.

use std::collections::HashMap;
use std::net::SocketAddr;

use anyhow::{Result, bail};

use crate::protocol::{Handshake, HandshakeReply, PeerPermissions};

/// Distinct collaborator colors (Hive amber `#f59e0b` is intentionally excluded).
pub const PEER_PALETTE: &[u32] = &[
    0x10b981, // emerald
    0x38bdf8, // sky
    0xa78bfa, // violet
    0xfb7185, // coral
    0x2dd4bf, // teal-mint
    0x818cf8, // indigo
];

/// Authentication lifecycle for a connected LAN peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerAuthState {
    PendingApproval,
    Authenticated,
    Kicked,
}

/// One peer tracked by the host session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerEntry {
    pub peer_id: String,
    pub display_name: String,
    pub color_rgb: u32,
    pub permissions: PeerPermissions,
    pub auth_state: PeerAuthState,
    pub muted: bool,
}

/// Generates a random 6-digit pairing PIN using OS randomness.
pub fn generate_pin() -> String {
    let mut buf = [0u8; 4];
    let _ = getrandom::fill(&mut buf);
    let value = u32::from_le_bytes(buf) % 1_000_000;
    format!("{value:06}")
}

/// Builds a direct join URI: `hive://<ip>:<port>?pin=<6-digit-pin>`.
pub fn format_join_link(addr: SocketAddr, pin: &str) -> String {
    format!("hive://{addr}?pin={pin}")
}

/// Parses a `hive://<ip>:<port>?pin=<6-digit-pin>` URI into `(SocketAddr, pin)`.
pub fn parse_join_link(uri: &str) -> Result<(SocketAddr, String)> {
    let rest = uri
        .trim()
        .strip_prefix("hive://")
        .ok_or_else(|| anyhow::anyhow!("join link must start with hive://"))?;
    let (addr_str, query) = rest
        .split_once('?')
        .ok_or_else(|| anyhow::anyhow!("join link missing ?pin= query parameter"))?;
    let addr: SocketAddr = addr_str
        .parse()
        .map_err(|err| anyhow::anyhow!("invalid join address '{addr_str}': {err}"))?;
    let pin = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("pin="))
        .ok_or_else(|| anyhow::anyhow!("join link missing pin value"))?;
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        bail!("pairing PIN must be exactly 6 digits");
    }
    Ok((addr, pin.to_string()))
}

/// Host-side session table managing pairing PIN, peers, and permissions.
#[derive(Clone, Debug)]
pub struct SessionState {
    pub workspace_name: String,
    pub pairing_pin: String,
    pub cert_fingerprint: String,
    pub require_host_approval: bool,
    peers: HashMap<String, PeerEntry>,
    next_color_idx: usize,
}

impl SessionState {
    /// Creates a new host session with a fresh 6-digit PIN.
    pub fn new(workspace_name: String, cert_fingerprint: String) -> Self {
        Self {
            workspace_name,
            pairing_pin: generate_pin(),
            cert_fingerprint,
            require_host_approval: false,
            peers: HashMap::new(),
            next_color_idx: 0,
        }
    }

    /// Rotates the 6-digit pairing PIN.
    pub fn rotate_pin(&mut self) -> String {
        self.pairing_pin = generate_pin();
        self.pairing_pin.clone()
    }

    /// Allocates the next unique peer color from [`PEER_PALETTE`].
    pub fn allocate_color(&mut self) -> u32 {
        let color = PEER_PALETTE[self.next_color_idx % PEER_PALETTE.len()];
        self.next_color_idx = self.next_color_idx.wrapping_add(1);
        color
    }

    /// Validates a peer's [`Handshake`] against the current PIN and cert fingerprint.
    pub fn authenticate(&mut self, hs: &Handshake) -> HandshakeReply {
        if hs.pin != self.pairing_pin {
            return HandshakeReply {
                accepted: false,
                peer_id: hs.peer_id.clone(),
                assigned_color_rgb: 0,
                permissions: PeerPermissions::read_only_preset(),
                workspace_name: self.workspace_name.clone(),
                reason: Some("Invalid pairing PIN".to_string()),
            };
        }
        if !self.cert_fingerprint.is_empty()
            && !hs.cert_fingerprint.is_empty()
            && hs.cert_fingerprint != self.cert_fingerprint
        {
            return HandshakeReply {
                accepted: false,
                peer_id: hs.peer_id.clone(),
                assigned_color_rgb: 0,
                permissions: PeerPermissions::read_only_preset(),
                workspace_name: self.workspace_name.clone(),
                reason: Some("Certificate fingerprint mismatch".to_string()),
            };
        }

        let color = self.allocate_color();
        let auth_state = if self.require_host_approval {
            PeerAuthState::PendingApproval
        } else {
            PeerAuthState::Authenticated
        };
        let permissions = PeerPermissions::default_collaborator();
        self.peers.insert(
            hs.peer_id.clone(),
            PeerEntry {
                peer_id: hs.peer_id.clone(),
                display_name: hs.display_name.clone(),
                color_rgb: color,
                permissions,
                auth_state,
                muted: false,
            },
        );
        HandshakeReply {
            accepted: true,
            peer_id: hs.peer_id.clone(),
            assigned_color_rgb: color,
            permissions,
            workspace_name: self.workspace_name.clone(),
            reason: (auth_state == PeerAuthState::PendingApproval)
                .then(|| "Awaiting host approval".to_string()),
        }
    }

    /// Approves a peer waiting in `PendingApproval`.
    pub fn approve_peer(&mut self, peer_id: &str) -> bool {
        if let Some(peer) = self.peers.get_mut(peer_id) {
            peer.auth_state = PeerAuthState::Authenticated;
            return true;
        }
        false
    }

    /// Updates granular permissions for an existing peer.
    pub fn set_permissions(&mut self, peer_id: &str, permissions: PeerPermissions) -> bool {
        if let Some(peer) = self.peers.get_mut(peer_id) {
            peer.permissions = permissions;
            return true;
        }
        false
    }

    /// Mutes or unmutes a peer's presence updates / broadcasts.
    pub fn set_muted(&mut self, peer_id: &str, muted: bool) -> bool {
        if let Some(peer) = self.peers.get_mut(peer_id) {
            peer.muted = muted;
            return true;
        }
        false
    }

    /// Kicks and removes a peer from the session.
    pub fn kick_peer(&mut self, peer_id: &str) -> Option<PeerEntry> {
        self.peers.remove(peer_id)
    }

    /// Looks up a peer by ID.
    pub fn peer(&self, peer_id: &str) -> Option<&PeerEntry> {
        self.peers.get(peer_id)
    }

    /// Returns all currently tracked peers sorted by display name.
    pub fn peers(&self) -> Vec<PeerEntry> {
        let mut list: Vec<PeerEntry> = self.peers.values().cloned().collect();
        list.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        list
    }

    /// Number of authenticated peers.
    pub fn authenticated_count(&self) -> usize {
        self.peers
            .values()
            .filter(|p| p.auth_state == PeerAuthState::Authenticated)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_pairing_accepts_valid_and_rejects_invalid() {
        let mut session = SessionState::new("Hive".to_string(), "deadbeef".to_string());
        let good_pin = session.pairing_pin.clone();

        let bad = session.authenticate(&Handshake {
            protocol_version: 1,
            peer_id: "p1".to_string(),
            display_name: "Bob".to_string(),
            pin: "000000".to_string(),
            cert_fingerprint: "deadbeef".to_string(),
        });
        assert!(!bad.accepted || good_pin == "000000");

        let ok = session.authenticate(&Handshake {
            protocol_version: 1,
            peer_id: "p2".to_string(),
            display_name: "Alice".to_string(),
            pin: good_pin,
            cert_fingerprint: "deadbeef".to_string(),
        });
        assert!(ok.accepted);
        assert_ne!(ok.assigned_color_rgb, 0xf59e0b);
        assert_eq!(session.authenticated_count(), 1);
    }

    #[test]
    fn permissions_and_unique_colors() {
        let mut session = SessionState::new("Hive".to_string(), String::new());
        let c1 = session.allocate_color();
        let c2 = session.allocate_color();
        let c3 = session.allocate_color();
        assert_ne!(c1, c2);
        assert_ne!(c2, c3);
        assert!(!PEER_PALETTE.contains(&0xf59e0b));

        let ro = PeerPermissions::read_only_preset();
        assert!(!ro.may_edit());
        assert!(!ro.may_use_ai());
        assert!(!ro.may_control_swarm());
    }

    #[test]
    fn join_link_roundtrip() {
        let addr: SocketAddr = "192.168.1.42:4433".parse().unwrap();
        let link = format_join_link(addr, "123456");
        assert_eq!(link, "hive://192.168.1.42:4433?pin=123456");
        let (parsed_addr, parsed_pin) = parse_join_link(&link).unwrap();
        assert_eq!(parsed_addr, addr);
        assert_eq!(parsed_pin, "123456");
    }
}
