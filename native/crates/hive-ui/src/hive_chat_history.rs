// SPDX-License-Identifier: MPL-2.0
//! Persistent local chat history storage for Hive AI (`~/.hive/chats/*.json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use hive_ai::{ChatRole, TokenUsage};
use serde::{Deserialize, Serialize};

use crate::hive_ai::DisplayMessage;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMessage {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenUsage>,
}

impl From<&DisplayMessage> for SavedMessage {
    fn from(msg: &DisplayMessage) -> Self {
        Self {
            id: msg.id,
            role: msg.role,
            content: msg.content.clone(),
            tokens: msg.tokens,
        }
    }
}

impl From<SavedMessage> for DisplayMessage {
    fn from(msg: SavedMessage) -> Self {
        Self {
            id: msg.id,
            role: msg.role,
            content: msg.content,
            streaming: false,
            tokens: msg.tokens,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChatSession {
    pub id: String,
    pub title: String,
    pub updated_at_secs: u64,
    pub messages: Vec<SavedMessage>,
}

/// Compact metadata row displayed in the Chat History popover/list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSessionSummary {
    pub id: String,
    pub title: String,
    pub updated_at_secs: u64,
    pub message_count: usize,
}

/// Returns `~/.hive/chats` (or `None` if home directory cannot be resolved).
pub fn chats_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)?;
    Some(home.join(".hive").join("chats"))
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Generates a compact unique session ID using the current timestamp in milliseconds.
pub fn new_session_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("chat-{ms}")
}

/// Derives a concise chat title from the first user message.
pub fn derive_title(messages: &[DisplayMessage]) -> String {
    let raw = messages
        .iter()
        .find(|m| m.role == ChatRole::User && !m.content.trim().is_empty())
        .map(|m| m.content.trim())
        .unwrap_or("New Chat");
    let first_line = raw.lines().next().unwrap_or(raw).trim();
    let mut title: String = first_line.chars().take(48).collect();
    if first_line.chars().count() > 48 {
        title.push('…');
    }
    if title.is_empty() {
        "New Chat".to_string()
    } else {
        title
    }
}

/// Saves a chat session atomically into `dir/<id>.json`.
pub fn save_session_to(dir: &Path, session: &SavedChatSession) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", sanitize_id(&session.id)));
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(session)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Loads a single chat session from `dir/<id>.json`.
pub fn load_session_from(dir: &Path, id: &str) -> std::io::Result<SavedChatSession> {
    let path = dir.join(format!("{}.json", sanitize_id(id)));
    let raw = fs::read_to_string(path)?;
    serde_json::from_str(&raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Lists saved sessions sorted newest-first.
pub fn list_sessions_from(dir: &Path) -> Vec<ChatSessionSummary> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(session) = serde_json::from_str::<SavedChatSession>(&raw) else {
            continue;
        };
        out.push(ChatSessionSummary {
            id: session.id,
            title: session.title,
            updated_at_secs: session.updated_at_secs,
            message_count: session.messages.len(),
        });
    }
    out.sort_by(|a, b| b.updated_at_secs.cmp(&a.updated_at_secs));
    out
}

/// Deletes a saved chat session from `dir`.
pub fn delete_session_from(dir: &Path, id: &str) -> std::io::Result<()> {
    let path = dir.join(format!("{}.json", sanitize_id(id)));
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_save_list_load_delete() {
        let dir = std::env::temp_dir().join(format!("hive-chat-hist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let msgs = vec![
            DisplayMessage {
                id: 1,
                role: ChatRole::User,
                content: "Zrób grę snake w Pythonie".to_string(),
                streaming: false,
                tokens: None,
            },
            DisplayMessage {
                id: 2,
                role: ChatRole::Assistant,
                content: "Gotowe!".to_string(),
                streaming: false,
                tokens: None,
            },
        ];
        let session = SavedChatSession {
            id: "chat-100".to_string(),
            title: derive_title(&msgs),
            updated_at_secs: 100,
            messages: msgs.iter().map(SavedMessage::from).collect(),
        };
        save_session_to(&dir, &session).expect("save ok");
        let list = list_sessions_from(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Zrób grę snake w Pythonie");
        let loaded = load_session_from(&dir, "chat-100").expect("load ok");
        assert_eq!(loaded.messages.len(), 2);
        delete_session_from(&dir, "chat-100").expect("delete ok");
        assert!(list_sessions_from(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
