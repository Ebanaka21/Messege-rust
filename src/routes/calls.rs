use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::models::message::is_participant;
use crate::services::{mobile_push, notify};
use crate::AppState;

#[derive(Deserialize)]
pub struct InitiateCallRequest {
    pub conversation_id: i64,
    pub callee_id: i64,
    pub sdp_offer: String,
}

#[derive(Deserialize)]
pub struct AnswerCallRequest {
    pub sdp_answer: String,
}

#[derive(Deserialize)]
pub struct IceCandidateRequest {
    pub candidate: Value,
}

const MISSED_CALL_TEXT: &str = "Missed call";

fn call_message_text(duration_ms: i32) -> String {
    if duration_ms <= 0 {
        return MISSED_CALL_TEXT.to_string();
    }

    let duration_sec = duration_ms / 1000;
    format!(
        "Voice call • {}:{:02}",
        duration_sec / 60,
        duration_sec % 60
    )
}

/// POST /api/calls/initiate
pub async fn initiate_call(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Json(body): Json<InitiateCallRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    // Check user is participant
    let conv = sqlx::query_as::<_, crate::models::message::Conversation>(
        "SELECT id, type, participants FROM conversations WHERE id = $1",
    )
    .bind(body.conversation_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Conversation not found"))?;

    if !is_participant(&conv.participants, user.id) {
        return Err(forbidden("Not a participant"));
    }

    // Check callee is also participant
    if !is_participant(&conv.participants, body.callee_id as u32) {
        return Err(bad_request("Callee is not a participant"));
    }

    // Create call record
    let call_id = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO call_history (conversation_id, caller_id, callee_id, status, sdp_offer, started_at, created_at)
        VALUES ($1, $2, $3, 'ringing', $4, NOW(), NOW())
        RETURNING id::BIGINT
        "#,
    )
    .bind(body.conversation_id)
    .bind(user.id as i64)
    .bind(body.callee_id)
    .bind(&body.sdp_offer)
    .fetch_one(pool)
    .await
    .map_err(|e| server_error(&format!("Failed to create call: {}", e)))?;

    // Fetch caller info
    let caller_info = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(user.id as i64)
    .fetch_optional(pool)
    .await
    .unwrap_or(None)
    .unwrap_or((user.username.clone(), None));

    // Notify callee via WebSocket
    let _ = notify::send_ws_notification(
        &config.socket_server_url,
        &config.notify_secret,
        body.callee_id as u32,
        "call:incoming",
        json!({
            "call_id": call_id,
            "conversation_id": body.conversation_id,
            "caller_id": user.id,
            "caller": {
                "id": user.id,
                "username": caller_info.0,
                "avatar": caller_info.1,
            },
            "sdp_offer": body.sdp_offer,
        }),
    )
    .await;

    let push_pool = pool.clone();
    let push_cfg = config.clone();
    let push_title = caller_info.0.clone();
    tokio::spawn(async move {
        mobile_push::send_push_to_user(
            &push_pool,
            &push_cfg,
            body.callee_id as u32,
            Some(body.conversation_id),
            &push_title,
            "Incoming call",
            json!({
                "type": "call_incoming",
                "call_id": call_id,
                "conversation_id": body.conversation_id,
                "caller_id": user.id,
                "caller_username": push_title.clone(),
            }),
        )
        .await;
    });

    tracing::info!(
        "Call initiated: id={}, caller={}, callee={}",
        call_id,
        user.id,
        body.callee_id
    );

    Ok(Json(json!({
        "success": true,
        "call_id": call_id,
    })))
}

/// POST /api/calls/:id/answer
pub async fn answer_call(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(call_id): Path<i64>,
    Json(body): Json<AnswerCallRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| server_error(&format!("DB begin error: {}", e)))?;

    // Lock call row to prevent concurrent state transitions.
    let call = sqlx::query_as::<_, (i64, i64, String)>(
        "SELECT caller_id::BIGINT, callee_id::BIGINT, status FROM call_history WHERE id = $1 FOR UPDATE",
    )
    .bind(call_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Call not found"))?;

    let (caller_id, callee_id, status) = call;

    if callee_id != user.id as i64 {
        return Err(forbidden("Only callee can answer"));
    }
    if status != "ringing" {
        return Err(bad_request("Call is not in ringing state"));
    }

    sqlx::query(
        "UPDATE call_history SET status = 'answered', sdp_answer = $1, answered_at = NOW() WHERE id = $2",
    )
    .bind(&body.sdp_answer)
    .bind(call_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| server_error(&format!("DB commit error: {}", e)))?;

    // Notify caller
    let _ = notify::send_ws_notification(
        &config.socket_server_url,
        &config.notify_secret,
        caller_id as u32,
        "call:answered",
        json!({
            "call_id": call_id,
            "callee_id": user.id,
            "sdp_answer": body.sdp_answer,
        }),
    )
    .await;

    Ok(Json(json!({"success": true})))
}

/// POST /api/calls/:id/decline
pub async fn decline_call(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(call_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| server_error(&format!("DB begin error: {}", e)))?;

    let call = sqlx::query_as::<_, (i64, i64, i64, String)>(
        "SELECT conversation_id::BIGINT, caller_id::BIGINT, callee_id::BIGINT, status FROM call_history WHERE id = $1 FOR UPDATE",
    )
    .bind(call_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Call not found"))?;

    let (conv_id, caller_id, callee_id, status) = call;

    if callee_id != user.id as i64 && caller_id != user.id as i64 {
        return Err(forbidden("Not a call participant"));
    }
    if status != "ringing" {
        return Err(bad_request("Call is not in ringing state"));
    }

    sqlx::query("UPDATE call_history SET status = 'declined', ended_at = NOW() WHERE id = $1")
        .bind(call_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| server_error(&format!("DB error: {}", e)))?;

    // Create a "missed call" message in conversation
    let _ = sqlx::query(
        r#"
        INSERT INTO messages (conversation_id, user_id, message, type, created_at, updated_at)
        VALUES ($1, $2, $3, 'call', NOW(), NOW())
        "#,
    )
    .bind(conv_id)
    .bind(caller_id)
    .bind(MISSED_CALL_TEXT)
    .execute(&mut *tx)
    .await;

    tx.commit()
        .await
        .map_err(|e| server_error(&format!("DB commit error: {}", e)))?;

    // Notify the other party
    let other_id = if caller_id == user.id as i64 {
        callee_id
    } else {
        caller_id
    };
    let _ = notify::send_ws_notification(
        &config.socket_server_url,
        &config.notify_secret,
        other_id as u32,
        "call:declined",
        json!({ "call_id": call_id }),
    )
    .await;

    Ok(Json(json!({"success": true})))
}

/// POST /api/calls/:id/end
pub async fn end_call(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(call_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| server_error(&format!("DB begin error: {}", e)))?;

    let call = sqlx::query_as::<_, (i64, i64, i64, String, Option<chrono::DateTime<Utc>>)>(
        "SELECT conversation_id::BIGINT, caller_id::BIGINT, callee_id::BIGINT, status, answered_at FROM call_history WHERE id = $1 FOR UPDATE",
    )
    .bind(call_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Call not found"))?;

    let (conv_id, caller_id, callee_id, status, answered_at) = call;

    if callee_id != user.id as i64 && caller_id != user.id as i64 {
        return Err(forbidden("Not a call participant"));
    }

    if status != "answered" && status != "ringing" {
        return Err(bad_request("Call already ended"));
    }

    let now = Utc::now();
    let duration_ms = answered_at
        .map(|a| (now - a).num_milliseconds() as i32)
        .unwrap_or(0);

    sqlx::query(
        "UPDATE call_history SET status = 'ended', ended_at = $1, duration_ms = $2 WHERE id = $3",
    )
    .bind(now)
    .bind(duration_ms)
    .bind(call_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?;

    // Create call message in conversation
    let msg_text = call_message_text(duration_ms);

    let _ = sqlx::query(
        r#"
        INSERT INTO messages (conversation_id, user_id, message, type, voice_duration, created_at, updated_at)
        VALUES ($1, $2, $3, 'call', $4, NOW(), NOW())
        "#,
    )
    .bind(conv_id)
    .bind(caller_id)
    .bind(&msg_text)
    .bind(duration_ms)
    .execute(&mut *tx)
    .await;

    tx.commit()
        .await
        .map_err(|e| server_error(&format!("DB commit error: {}", e)))?;

    // Notify the other party
    let other_id = if caller_id == user.id as i64 {
        callee_id
    } else {
        caller_id
    };
    let _ = notify::send_ws_notification(
        &config.socket_server_url,
        &config.notify_secret,
        other_id as u32,
        "call:ended",
        json!({
            "call_id": call_id,
            "duration_ms": duration_ms,
        }),
    )
    .await;

    // Notify both parties about the new call message
    let participants = vec![caller_id as u32, callee_id as u32];
    let socket_url = config.socket_server_url.clone();
    let notify_secret = config.notify_secret.clone();
    for pid in participants {
        let url = socket_url.clone();
        let secret = notify_secret.clone();
        let text = msg_text.clone();
        tokio::spawn(async move {
            let _ = notify::send_ws_notification(
                &url,
                &secret,
                pid,
                "message:new",
                json!({
                    "conversation_id": conv_id,
                    "user_id": caller_id,
                    "message": text,
                    "type": "call",
                    "voice_duration": duration_ms,
                    "created_at": Utc::now().to_rfc3339(),
                }),
            )
            .await;
        });
    }

    Ok(Json(json!({"success": true, "duration_ms": duration_ms})))
}

/// POST /api/calls/:id/ice — relay ICE candidate to the other party
pub async fn ice_candidate(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(call_id): Path<i64>,
    Json(body): Json<IceCandidateRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    let call = sqlx::query_as::<_, (i64, i64)>(
        "SELECT caller_id::BIGINT, callee_id::BIGINT FROM call_history WHERE id = $1",
    )
    .bind(call_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Call not found"))?;

    let (caller_id, callee_id) = call;

    if caller_id != user.id as i64 && callee_id != user.id as i64 {
        return Err(forbidden("Not a call participant"));
    }

    // Send ICE candidate to the other party
    let other_id = if caller_id == user.id as i64 {
        callee_id
    } else {
        caller_id
    };

    let _ = notify::send_ws_notification(
        &config.socket_server_url,
        &config.notify_secret,
        other_id as u32,
        "call:ice_candidate",
        json!({
            "call_id": call_id,
            "candidate": body.candidate,
            "from_id": user.id,
        }),
    )
    .await;

    Ok(Json(json!({"success": true})))
}

/// GET /api/calls/config — audio quality settings for the frontend
pub async fn call_config(State(state): State<AppState>) -> Json<Value> {
    let c = &state.config;
    Json(json!({
        "bitrate_kbps": c.call_bitrate_kbps,
        "enable_fec": c.call_enable_fec,
        "enable_dtx": c.call_enable_dtx,
        "ptime_ms": c.call_ptime_ms,
        "ice_servers": [
            { "urls": "stun:stun.l.google.com:19302" },
            { "urls": "stun:stun1.l.google.com:19302" },
        ],
    }))
}

fn bad_request(msg: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"success": false, "message": msg})),
    )
}

fn forbidden(msg: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"success": false, "message": msg})),
    )
}

fn server_error(msg: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"success": false, "message": msg})),
    )
}

#[cfg(test)]
mod tests {
    use super::{call_message_text, MISSED_CALL_TEXT};

    #[test]
    fn call_message_text_returns_missed_for_zero_or_negative() {
        assert_eq!(call_message_text(0), MISSED_CALL_TEXT);
        assert_eq!(call_message_text(-1), MISSED_CALL_TEXT);
    }

    #[test]
    fn call_message_text_formats_duration() {
        assert_eq!(call_message_text(61_000), "Voice call • 1:01");
        assert_eq!(call_message_text(3_600_000), "Voice call • 60:00");
    }
}
