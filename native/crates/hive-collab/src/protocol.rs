// SPDX-License-Identifier: MPL-2.0
//! Versioned wire protocol for Hive zero-cloud LAN collaboration.
//!
//! Uses compact length-prefixed frames (`[version: u8][kind: u8][len: u32 LE][payload]`)
//! so QUIC streams and unreliable datagrams remain easy to evolve and validate.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Current wire protocol version.
pub const PROTOCOL_VERSION: u8 = 1;

/// Maximum single frame payload size (16 MiB) to guard against malformed inputs.
pub const MAX_FRAME_SIZE: usize = 16 * 1024 * 1024;

/// Granular per-peer permissions controlled by the session host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerPermissions {
    pub read_only: bool,
    pub can_edit: bool,
    pub can_use_ai: bool,
    pub can_control_swarm: bool,
}

impl PeerPermissions {
    /// Default permissions granted after a valid PIN pairing.
    pub fn default_collaborator() -> Self {
        Self {
            read_only: false,
            can_edit: true,
            can_use_ai: true,
            can_control_swarm: false,
        }
    }

    /// Strict read-only preset.
    pub fn read_only_preset() -> Self {
        Self {
            read_only: true,
            can_edit: false,
            can_use_ai: false,
            can_control_swarm: false,
        }
    }

    /// Effective edit permission (`can_edit` and not `read_only`).
    pub fn may_edit(&self) -> bool {
        !self.read_only && self.can_edit
    }

    /// Effective AI proxy permission.
    pub fn may_use_ai(&self) -> bool {
        !self.read_only && self.can_use_ai
    }

    /// Effective swarm dispatch permission.
    pub fn may_control_swarm(&self) -> bool {
        !self.read_only && self.can_control_swarm
    }
}

impl Default for PeerPermissions {
    fn default() -> Self {
        Self::default_collaborator()
    }
}

/// Text selection range inside a workspace-relative document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRange {
    pub start_line: u32,
    pub start_col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

/// Initial authentication handshake sent on the `Control/CRDT` stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handshake {
    pub protocol_version: u8,
    pub peer_id: String,
    pub display_name: String,
    pub pin: String,
    pub cert_fingerprint: String,
}

/// Host reply to a [`Handshake`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandshakeReply {
    pub accepted: bool,
    pub peer_id: String,
    pub assigned_color_rgb: u32,
    pub permissions: PeerPermissions,
    pub workspace_name: String,
    pub reason: Option<String>,
}

/// Ephemeral presence frame sent over QUIC unreliable datagrams (~20–30 Hz).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceUpdate {
    pub peer_id: String,
    pub display_name: String,
    pub color_rgb: u32,
    pub file_path: String,
    pub cursor_line: u32,
    pub cursor_col: u32,
    pub selections: Vec<SelectionRange>,
    pub viewport_top_line: u32,
    pub is_typing: bool,
}

/// Execution mode for a proxied AI request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProxyMode {
    #[default]
    Single,
    Swarm,
}

/// A sanitized chat message sent from a peer to the host AI proxy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProxyMessage {
    pub role: String,
    pub content: String,
}

/// Structured AI request sent by a peer over a reliable QUIC stream.
///
/// Never carries any API key or credential field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProxyRequest {
    pub request_id: u64,
    pub peer_id: String,
    pub model: String,
    pub mode: AiProxyMode,
    pub messages: Vec<AiProxyMessage>,
    pub context_refs: Vec<String>,
    pub max_tokens: Option<u32>,
}

/// Streaming response event sent from the host AI proxy back to the requesting peer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProxyResponse {
    Chunk {
        request_id: u64,
        delta: String,
    },
    Done {
        request_id: u64,
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
    },
    Error {
        request_id: u64,
        message: String,
    },
}

/// Compact drone slot summary broadcast over datagrams or control streams.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroneStatusMsg {
    pub active_count: u8,
    pub total_slots: u8,
    pub done_count: u8,
    pub failed_count: u8,
    pub summary: String,
}

/// Incremental `.hive/memory/*.md` sync message sent on the `Memory/Files` stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySyncMsg {
    pub relative_path: String,
    pub content: String,
    pub state_version: u64,
    pub deleted: bool,
}

/// Optional read-only build/test output broadcast from host to peers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildLogChunk {
    pub sequence: u64,
    pub command: String,
    pub text: String,
    pub finished_code: Option<i32>,
}

/// Reliable control/CRDT stream envelope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlMessage {
    Handshake(Handshake),
    HandshakeReply(HandshakeReply),
    PermissionsUpdated {
        peer_id: String,
        permissions: PeerPermissions,
    },
    PeerLeft {
        peer_id: String,
        reason: Option<String>,
    },
    DroneDiffAction {
        drone_id: u8,
        file_path: String,
        accepted: bool,
    },
    DiffConflictPaused {
        drone_id: u8,
        file_path: String,
        peer_id: String,
        reason: String,
    },
    CrdtDelta {
        file_path: String,
        state_vector: u64,
        delta: Vec<u8>,
    },
    ResyncRequest {
        known_state_vector: u64,
    },
    MemorySync(MemorySyncMsg),
    /// Directory creation/deletion sync so empty and newly created folders mirror across peers.
    DirSync {
        relative_path: String,
        deleted: bool,
    },
    /// Live in-memory unsaved buffer edit broadcast across host and peers (~30 Hz / instant typing).
    LiveBuffer {
        peer_id: String,
        relative_path: String,
        content: String,
        version: u64,
    },
    AiRequest(AiProxyRequest),
    AiResponse(AiProxyResponse),
    BuildLog(BuildLogChunk),
    DroneStatus(DroneStatusMsg),
}

/// Frame kind discriminator.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Control = 1,
    Presence = 2,
}

impl FrameKind {
    fn from_u8(v: u8) -> Result<Self> {
        match v {
            1 => Ok(Self::Control),
            2 => Ok(Self::Presence),
            other => bail!("unknown hive-collab frame kind: {other}"),
        }
    }
}

/// Encodes any `Serialize` message into a versioned length-prefixed binary frame.
pub fn encode_frame<T: Serialize>(kind: FrameKind, value: &T) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(value).context("failed to serialize collab frame payload")?;
    if payload.len() > MAX_FRAME_SIZE {
        bail!("collab frame exceeds max size ({} bytes)", payload.len());
    }
    let mut out = Vec::with_capacity(6 + payload.len());
    out.push(PROTOCOL_VERSION);
    out.push(kind as u8);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Decodes a versioned length-prefixed frame, returning `(FrameKind, raw_payload)`.
pub fn decode_frame_header(bytes: &[u8]) -> Result<(FrameKind, &[u8])> {
    if bytes.len() < 6 {
        bail!("truncated hive-collab frame header ({} bytes)", bytes.len());
    }
    let version = bytes[0];
    if version != PROTOCOL_VERSION {
        bail!("unsupported hive-collab protocol version {version} (expected {PROTOCOL_VERSION})");
    }
    let kind = FrameKind::from_u8(bytes[1])?;
    let len = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
    if len > MAX_FRAME_SIZE {
        bail!("collab frame payload too large ({len} bytes)");
    }
    if bytes.len() < 6 + len {
        bail!("truncated hive-collab frame payload (need {len}, got {})", bytes.len() - 6);
    }
    Ok((kind, &bytes[6..6 + len]))
}

/// Decodes a typed payload from a complete encoded frame.
pub fn decode_frame<T: for<'de> Deserialize<'de>>(expected: FrameKind, bytes: &[u8]) -> Result<T> {
    let (kind, payload) = decode_frame_header(bytes)?;
    if kind != expected {
        bail!("unexpected frame kind {kind:?} (expected {expected:?})");
    }
    serde_json::from_slice(payload).context("failed to deserialize collab frame payload")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_message_roundtrip() {
        let msg = ControlMessage::AiRequest(AiProxyRequest {
            request_id: 42,
            peer_id: "peer-1".to_string(),
            model: "google/gemini-4-helium".to_string(),
            mode: AiProxyMode::Swarm,
            messages: vec![AiProxyMessage {
                role: "user".to_string(),
                content: "Check tests".to_string(),
            }],
            context_refs: vec!["src/main.rs".to_string()],
            max_tokens: Some(1024),
        });
        let encoded = encode_frame(FrameKind::Control, &msg).unwrap();
        let decoded: ControlMessage = decode_frame(FrameKind::Control, &encoded).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn presence_datagram_roundtrip() {
        let update = PresenceUpdate {
            peer_id: "peer-2".to_string(),
            display_name: "Alex".to_string(),
            color_rgb: 0x10b981,
            file_path: "crates/app/src/main.rs".to_string(),
            cursor_line: 42,
            cursor_col: 7,
            selections: vec![SelectionRange {
                start_line: 40,
                start_col: 0,
                end_line: 42,
                end_col: 7,
            }],
            viewport_top_line: 25,
            is_typing: true,
        };
        let encoded = encode_frame(FrameKind::Presence, &update).unwrap();
        let decoded: PresenceUpdate = decode_frame(FrameKind::Presence, &encoded).unwrap();
        assert_eq!(decoded, update);
    }

    #[test]
    fn rejects_wrong_protocol_version() {
        let mut encoded = encode_frame(
            FrameKind::Control,
            &ControlMessage::ResyncRequest {
                known_state_vector: 5,
            },
        )
        .unwrap();
        encoded[0] = 99;
        assert!(decode_frame_header(&encoded).is_err());
    }
}
