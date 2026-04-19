use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[allow(dead_code)]
#[derive(Debug, FromRow, Serialize, Deserialize)]
pub struct CallHistory {
    pub id: i32,
    pub conversation_id: i32,
    pub caller_id: i32,
    pub callee_id: i32,
    pub status: String,
    pub sdp_offer: Option<String>,
    pub sdp_answer: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub answered_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
}
