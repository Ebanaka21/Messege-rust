use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::collections::HashSet;

#[derive(Debug, FromRow, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub conversation_id: i64,
    pub user_id: i64,
    pub message: String,
    pub attachment: Option<String>,
    #[sqlx(rename = "type")]
    pub msg_type: String,
    pub reply_to_id: Option<i64>,
    pub is_edited: bool,
    pub is_read: bool,
    pub voice_duration: Option<i64>,
    pub voice_waveform: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow, Serialize, Deserialize)]
pub struct Conversation {
    pub id: i64,
    #[sqlx(rename = "type")]
    pub conv_type: String,
    pub participants: serde_json::Value, // JSONB array of user IDs
}

/// Check if a user is a participant of the conversation.
/// Handles both integer `[1, 2]` and string `["1", "2"]` JSONB formats.
pub fn is_participant(participants: &serde_json::Value, user_id: u32) -> bool {
    if let Some(arr) = participants.as_array() {
        arr.iter().any(|v| {
            // Integer format: [1, 2, 3]
            if let Some(n) = v.as_u64() {
                return n == user_id as u64;
            }
            // String format: ["1", "2", "3"]
            if let Some(s) = v.as_str() {
                return s.parse::<u64>().ok() == Some(user_id as u64);
            }
            false
        })
    } else {
        false
    }
}

/// Get all participant IDs from a conversation.
pub fn get_participant_ids(participants: &serde_json::Value) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();

    if let Some(arr) = participants.as_array() {
        for value in arr {
            let parsed = value
                .as_u64()
                .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()));

            if let Some(id) = parsed {
                if id == 0 || id > u32::MAX as u64 {
                    continue;
                }
                let id_u32 = id as u32;
                if seen.insert(id_u32) {
                    ids.push(id_u32);
                }
            }
        }
    }

    ids
}

#[cfg(test)]
mod tests {
    use super::{get_participant_ids, is_participant};
    use serde_json::json;

    #[test]
    fn is_participant_supports_numeric_and_string_ids() {
        let participants = json!([1, "2", 3]);
        assert!(is_participant(&participants, 1));
        assert!(is_participant(&participants, 2));
        assert!(is_participant(&participants, 3));
        assert!(!is_participant(&participants, 4));
    }

    #[test]
    fn get_participant_ids_parses_and_deduplicates() {
        let participants = json!([1, "2", "2", 3, "bad", 0, 4294967296u64]);
        assert_eq!(get_participant_ids(&participants), vec![1, 2, 3]);
    }
}
