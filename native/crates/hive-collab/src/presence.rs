// SPDX-License-Identifier: MPL-2.0
//! Live presence throttling (~25 Hz), inactivity dimming (~5s), Follow Mode state,
//! and diff conflict guarding when a peer is actively typing inside a drone diff range.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::protocol::{PresenceUpdate, SelectionRange};

/// Minimum interval between routine cursor/typing datagrams (~33 Hz).
pub const PRESENCE_MIN_INTERVAL: Duration = Duration::from_millis(30);

/// Duration of inactivity after which a remote peer's floating name pill auto-dims.
pub const INACTIVITY_DIM_AFTER: Duration = Duration::from_secs(5);

/// Normalizes a workspace-relative path so presence lookups match across Windows and
/// POSIX peers (`\` vs `/`, leading `./`).
pub fn normalize_rel_path(path: &str) -> String {
    let mut normalized = path.replace('\\', "/");
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest.to_string();
    }
    normalized.trim_start_matches('/').to_string()
}

/// Tracked remote peer presence entry.
#[derive(Clone, Debug)]
pub struct RemotePresence {
    pub update: PresenceUpdate,
    pub last_seen: Instant,
    /// Last time the peer's cursor, selection, file or typing state actually changed.
    /// Heartbeat datagrams refresh `last_seen` without resetting this, so idle peers dim.
    pub last_moved: Instant,
}

impl RemotePresence {
    /// Returns `true` when the remote peer has been idle long enough to dim its name pill.
    pub fn is_dimmed(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_moved) >= INACTIVITY_DIM_AFTER
    }
}

/// Manages outbound datagram throttling, remote presence snapshots, and Follow Mode.
#[derive(Clone, Debug)]
pub struct PresenceTracker {
    min_interval: Duration,
    last_sent_at: Option<Instant>,
    last_file: String,
    last_selections: Vec<SelectionRange>,
    remotes: HashMap<String, RemotePresence>,
    pub following_peer_id: Option<String>,
}

impl Default for PresenceTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl PresenceTracker {
    pub fn new() -> Self {
        Self {
            min_interval: PRESENCE_MIN_INTERVAL,
            last_sent_at: None,
            last_file: String::new(),
            last_selections: Vec::new(),
            remotes: HashMap::new(),
            following_peer_id: None,
        }
    }

    /// Returns `true` if `update` should be transmitted now.
    ///
    /// File switches and selection changes bypass the throttle for immediate feedback.
    pub fn should_send(&mut self, update: &PresenceUpdate, now: Instant) -> bool {
        let immediate =
            update.file_path != self.last_file || update.selections != self.last_selections;
        let throttled_ok = match self.last_sent_at {
            None => true,
            Some(prev) => now.saturating_duration_since(prev) >= self.min_interval,
        };
        if immediate || throttled_ok {
            self.last_sent_at = Some(now);
            self.last_file = update.file_path.clone();
            self.last_selections = update.selections.clone();
            true
        } else {
            false
        }
    }

    /// Records an incoming presence datagram from a remote peer.
    pub fn apply_remote(&mut self, mut update: PresenceUpdate, now: Instant) {
        update.file_path = normalize_rel_path(&update.file_path);
        let moved = match self.remotes.get(&update.peer_id) {
            Some(previous) => {
                let p = &previous.update;
                p.file_path != update.file_path
                    || p.cursor_line != update.cursor_line
                    || p.cursor_col != update.cursor_col
                    || p.selections != update.selections
                    || p.is_typing != update.is_typing
                    || p.display_name != update.display_name
                    || p.color_rgb != update.color_rgb
            }
            None => true,
        };
        let last_moved = match self.remotes.get(&update.peer_id) {
            Some(previous) if !moved => previous.last_moved,
            _ => now,
        };
        self.remotes.insert(
            update.peer_id.clone(),
            RemotePresence {
                update,
                last_seen: now,
                last_moved,
            },
        );
    }

    /// Removes a disconnected peer from presence tracking and cancels Follow Mode if needed.
    pub fn remove_peer(&mut self, peer_id: &str) {
        self.remotes.remove(peer_id);
        if self.following_peer_id.as_deref() == Some(peer_id) {
            self.following_peer_id = None;
        }
    }

    /// Returns the active remote presence entry for a peer.
    pub fn get(&self, peer_id: &str) -> Option<&RemotePresence> {
        self.remotes.get(peer_id)
    }

    /// Returns all remote peers currently viewing `file_path`.
    pub fn peers_in_file(&self, file_path: &str) -> Vec<&RemotePresence> {
        let target = normalize_rel_path(file_path);
        self.remotes
            .values()
            .filter(|r| r.update.file_path == target)
            .collect()
    }

    /// Returns every known remote peer, sorted by display name for stable UI ordering.
    pub fn all_peers(&self) -> Vec<&RemotePresence> {
        let mut peers: Vec<&RemotePresence> = self.remotes.values().collect();
        peers.sort_by(|a, b| {
            a.update
                .display_name
                .to_ascii_lowercase()
                .cmp(&b.update.display_name.to_ascii_lowercase())
                .then_with(|| a.update.peer_id.cmp(&b.update.peer_id))
        });
        peers
    }

    /// Toggles Follow Mode for `peer_id`.
    pub fn toggle_follow(&mut self, peer_id: &str) {
        if self.following_peer_id.as_deref() == Some(peer_id) {
            self.following_peer_id = None;
        } else {
            self.following_peer_id = Some(peer_id.to_string());
        }
    }

    /// Cancels Follow Mode (called on manual local scroll).
    pub fn cancel_follow(&mut self) {
        self.following_peer_id = None;
    }

    /// Diff Conflict Guard: returns the peer ID if any peer is actively typing
    /// inside `[start_line, end_line]` of `file_path`.
    pub fn typing_peer_in_range(
        &self,
        file_path: &str,
        start_line: u32,
        end_line: u32,
        now: Instant,
    ) -> Option<&str> {
        self.remotes.values().find_map(|entry| {
            let u = &entry.update;
            if u.file_path == file_path
                && u.is_typing
                && !entry.is_dimmed(now)
                && u.cursor_line >= start_line
                && u.cursor_line <= end_line
            {
                Some(u.peer_id.as_str())
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(file: &str, line: u32, typing: bool) -> PresenceUpdate {
        PresenceUpdate {
            peer_id: "p1".to_string(),
            display_name: "Sam".to_string(),
            color_rgb: 0x38bdf8,
            file_path: file.to_string(),
            cursor_line: line,
            cursor_col: 0,
            selections: Vec::new(),
            viewport_top_line: 0,
            is_typing: typing,
        }
    }

    #[test]
    fn throttles_routine_moves_and_allows_file_switch_immediately() {
        let mut tracker = PresenceTracker::new();
        let t0 = Instant::now();
        assert!(tracker.should_send(&sample("a.rs", 1, false), t0));
        assert!(!tracker.should_send(&sample("a.rs", 2, false), t0 + Duration::from_millis(10)));
        assert!(tracker.should_send(&sample("b.rs", 1, false), t0 + Duration::from_millis(12)));
        assert!(tracker.should_send(&sample("b.rs", 2, false), t0 + Duration::from_millis(60)));
    }

    #[test]
    fn diff_conflict_guard_detects_active_peer_typing() {
        let mut tracker = PresenceTracker::new();
        let now = Instant::now();
        tracker.apply_remote(sample("src/lib.rs", 15, true), now);
        assert_eq!(tracker.typing_peer_in_range("src/lib.rs", 10, 20, now), Some("p1"));
        assert_eq!(tracker.typing_peer_in_range("src/lib.rs", 25, 35, now), None);
        assert_eq!(
            tracker.typing_peer_in_range("src/lib.rs", 10, 20, now + Duration::from_secs(6)),
            None
        );
    }

    #[test]
    fn normalizes_paths_and_lists_peers_for_whole_ide_visibility() {
        let mut tracker = PresenceTracker::new();
        let now = Instant::now();
        tracker.apply_remote(sample(r"src\lib.rs", 3, false), now);
        tracker.apply_remote(
            PresenceUpdate {
                peer_id: "p2".to_string(),
                display_name: "Alex".to_string(),
                ..sample("docs/readme.md", 9, false)
            },
            now,
        );
        assert_eq!(tracker.peers_in_file("./src/lib.rs").len(), 1);
        assert_eq!(tracker.all_peers().len(), 2);
        assert_eq!(tracker.all_peers()[0].update.display_name, "Alex");
    }

    #[test]
    fn idle_peer_dims_even_while_heartbeats_refresh_last_seen() {
        let mut tracker = PresenceTracker::new();
        let t0 = Instant::now();
        tracker.apply_remote(sample("src/lib.rs", 3, false), t0);
        let later = t0 + Duration::from_secs(6);
        // Same cursor/file: a heartbeat, not movement.
        tracker.apply_remote(sample("src/lib.rs", 3, false), later);
        let entry = tracker.get("p1").unwrap();
        assert!(entry.is_dimmed(later + Duration::from_millis(1)));
        // Movement brings it back.
        tracker.apply_remote(sample("src/lib.rs", 4, false), later + Duration::from_secs(1));
        assert!(!tracker.get("p1").unwrap().is_dimmed(later + Duration::from_secs(1)));
    }
}
