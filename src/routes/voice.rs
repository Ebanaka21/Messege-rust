use axum::{
    extract::{Extension, Multipart, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use serde_json::{json, Value};

use crate::auth::AuthUser;
use crate::models::message::{get_participant_ids, is_participant};
use crate::services::{audio_processing, mobile_push, notify, storage};
use crate::AppState;

/// POST /api/voice/upload
///
/// Multipart form fields:
///   - audio: voice recording file (required)
///   - conversation_id: target conversation (required)
///   - duration_ms: recording duration in milliseconds (required)
///   - waveform: JSON array of amplitudes (optional)
pub async fn upload_voice(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    mut multipart: Multipart,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = &state.pool;
    let config = &state.config;

    let mut audio_data: Option<Vec<u8>> = None;
    let mut audio_filename: Option<String> = None;
    let mut audio_mime: Option<String> = None;
    let mut conversation_id: Option<i64> = None;
    let mut duration_ms: Option<i64> = None;
    let mut waveform: Option<Value> = None;

    // Parse multipart fields
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| bad_request(&format!("Multipart error: {}", e)))?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "audio" => {
                audio_filename = field.file_name().map(|s| s.to_string());
                audio_mime = field.content_type().map(|s| s.to_string());
                audio_data = Some(
                    field
                        .bytes()
                        .await
                        .map_err(|e| bad_request(&format!("Failed to read audio: {}", e)))?
                        .to_vec(),
                );
            }
            "conversation_id" => {
                let text = field.text().await.unwrap_or_default();
                conversation_id = text.parse().ok();
            }
            "duration_ms" => {
                let text = field.text().await.unwrap_or_default();
                duration_ms = text.parse().ok();
            }
            "waveform" => {
                let text = field.text().await.unwrap_or_default();
                waveform = serde_json::from_str(&text).ok();
            }
            _ => {}
        }
    }

    // Validate required fields
    let audio_bytes = audio_data.ok_or_else(|| bad_request("Missing audio file"))?;
    let conv_id = conversation_id.ok_or_else(|| bad_request("Missing conversation_id"))?;
    let dur = duration_ms.ok_or_else(|| bad_request("Missing duration_ms"))?;

    // Validate audio size (max 25MB)
    if audio_bytes.len() > 25 * 1024 * 1024 {
        return Err(bad_request("Audio file too large (max 25MB)"));
    }

    tracing::info!(
        "Voice upload: user={}, conv={}, size={}KB, dur={}ms",
        user.id,
        conv_id,
        audio_bytes.len() / 1024,
        dur
    );

    // Check user is participant of conversation
    let conv = sqlx::query_as::<_, crate::models::message::Conversation>(
        "SELECT id, type, participants FROM conversations WHERE id = $1",
    )
    .bind(conv_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| server_error(&format!("DB error: {}", e)))?
    .ok_or_else(|| bad_request("Conversation not found"))?;

    if !is_participant(&conv.participants, user.id) {
        tracing::warn!(
            "Voice 403: user {} not in conv {} participants: {}",
            user.id,
            conv_id,
            conv.participants
        );
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"success": false, "message": "Not a participant"})),
        ));
    }

    // Determine file extension from MIME or filename
    let ext = match audio_mime.as_deref() {
        Some("audio/webm") => "webm",
        Some("audio/ogg") => "ogg",
        Some("audio/mp4") | Some("audio/m4a") => "m4a",
        Some("audio/wav") => "wav",
        _ => audio_filename
            .as_deref()
            .and_then(|f| f.rsplit('.').next())
            .unwrap_or("webm"),
    };

    let original_size = audio_bytes.len();
    let prepared =
        audio_processing::prepare_voice_payload(config, &audio_bytes, ext, audio_mime.as_deref())
            .await;

    tracing::info!(
        "Voice processing: processed={}, smart_engine={}, input={}KB, output={}KB, bitrate={}k, sample_rate={}Hz",
        prepared.processed,
        config.voice_smart_engine_enabled,
        original_size / 1024,
        prepared.bytes.len() / 1024,
        config.voice_target_bitrate_k,
        config.voice_target_sample_rate
    );

    // Save file to disk
    let filename =
        storage::save_voice_file(&config.upload_dir, &prepared.bytes, &prepared.extension)
            .await
            .map_err(|e| server_error(&e))?;

    let mime = prepared.mime;

    let original_name = audio_filename
        .clone()
        .unwrap_or_else(|| format!("voice.{}", prepared.extension));
    let file_size = prepared.bytes.len() as i64;

    // Insert file record
    let _file_record = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO files (user_id, filename, original_name, mime_type, size, path, type, is_public, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, 'voice_message', true, NOW(), NOW())
        RETURNING id
        "#,
    )
    .bind(user.id as i64)
    .bind(&filename)
    .bind(&original_name)
    .bind(&mime)
    .bind(file_size)
    .bind(format!("uploads/voices/{}", filename))
    .fetch_one(pool)
    .await
    .map_err(|e| server_error(&format!("Failed to create file record: {}", e)))?;

    let attachment_url = format!("{}/api/voice/files/{}", config.voice_base_url, filename);
    let attachment_json = json!([{
        "url": attachment_url,
        "name": original_name,
        "mime": mime,
    }]);

    // Insert message record (attachment is TEXT column, not JSONB — must be string)
    let attachment_str = attachment_json.to_string();
    let message = sqlx::query_as::<_, crate::models::message::Message>(
        r#"
        INSERT INTO messages (conversation_id, user_id, message, attachment, type, voice_duration, voice_waveform, created_at, updated_at)
        VALUES ($1, $2, '', $3, 'voice', $4, $5, NOW(), NOW())
        RETURNING *
        "#,
    )
    .bind(conv_id)
    .bind(user.id as i64)
    .bind(&attachment_str)
    .bind(dur)
    .bind(&waveform)
    .fetch_one(pool)
    .await
    .map_err(|e| server_error(&format!("Failed to create message: {}", e)))?;

    // Update conversation last_message_at
    let _ = sqlx::query(
        "UPDATE conversations SET last_message_at = NOW(), updated_at = NOW() WHERE id = $1",
    )
    .bind(conv_id)
    .execute(pool)
    .await;

    // Fetch user info for notification
    let user_info = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(user.id as i64)
    .fetch_optional(pool)
    .await
    .unwrap_or(None);

    let (username, avatar) = user_info.unwrap_or((user.username.clone(), None));

    // Notify all other participants via WebSocket
    let notif_data = json!({
        "id": message.id,
        "conversation_id": conv_id,
        "user_id": user.id,
        "message": "",
        "attachment": attachment_json,
        "type": "voice",
        "voice_duration": dur,
        "voice_waveform": waveform,
        "created_at": message.created_at.to_rfc3339(),
        "user": {
            "id": user.id,
            "username": username,
            "avatar": avatar,
        }
    });

    let participant_ids = get_participant_ids(&conv.participants);
    let socket_url = config.socket_server_url.clone();
    let notify_secret = config.notify_secret.clone();
    for &pid in &participant_ids {
        let url = socket_url.clone();
        let secret = notify_secret.clone();
        let data = notif_data.clone();
        tokio::spawn(async move {
            if let Err(e) =
                notify::send_ws_notification(&url, &secret, pid, "message:new", data).await
            {
                tracing::error!("Failed to notify user {}: {}", pid, e);
            }
        });
    }

    let push_pool = pool.clone();
    let push_cfg = config.clone();
    for &pid in &participant_ids {
        if pid == user.id {
            continue;
        }
        let push_pool = push_pool.clone();
        let push_cfg = push_cfg.clone();
        let sender = username.clone();
        let payload = json!({
            "conversation_id": conv_id,
            "message_id": message.id,
            "type": "voice",
            "sender_username": sender.clone(),
        });
        tokio::spawn(async move {
            mobile_push::send_push_to_user(
                &push_pool,
                &push_cfg,
                pid,
                Some(conv_id),
                &sender,
                "Voice message",
                payload,
            )
            .await;
        });
    }

    tracing::info!("Voice message created: id={}, conv={}", message.id, conv_id);

    Ok(Json(json!({
        "success": true,
        "message": {
            "id": message.id,
            "conversation_id": conv_id,
            "user_id": user.id,
            "message": "",
            "attachment": attachment_json,
            "type": "voice",
            "voice_duration": dur,
            "voice_waveform": waveform,
            "is_read": false,
            "created_at": message.created_at.to_rfc3339(),
            "updated_at": message.updated_at.to_rfc3339(),
            "user": {
                "id": user.id,
                "username": username,
            }
        }
    })))
}

pub async fn serve_voice(
    State(state): State<AppState>,
    axum::extract::Path(filename): axum::extract::Path<String>,
    req_headers: HeaderMap,
) -> Result<axum::response::Response, (StatusCode, Json<Value>)> {
    use axum::body::Body;
    use axum::http::header;
    use std::io::SeekFrom;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    let config = &state.config;
    let safe_filename = storage::sanitize_voice_filename(&filename)
        .ok_or_else(|| bad_request("Invalid filename"))?;
    let path = storage::voice_file_path(&config.upload_dir, &safe_filename);

    tracing::info!(
        "Serve voice: filename={}, path={}, exists={}",
        safe_filename,
        path.display(),
        path.exists()
    );

    if !path.exists() {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"success": false, "message": "File not found"})),
        ));
    }

    let file_size = tokio::fs::metadata(&path)
        .await
        .map_err(|e| server_error(&format!("Failed to stat file: {}", e)))?
        .len();

    let mime = detect_mime(&safe_filename);

    // Handle Range request (enables seeking in <audio> elements)
    if let Some(range_val) = req_headers.get(header::RANGE) {
        let range_str = range_val.to_str().unwrap_or("");

        match parse_byte_range(range_str, file_size) {
            Some((start, end)) => {
                let length = end - start + 1;

                let mut file = tokio::fs::File::open(&path)
                    .await
                    .map_err(|e| server_error(&format!("Failed to open file: {}", e)))?;
                file.seek(SeekFrom::Start(start))
                    .await
                    .map_err(|e| server_error(&format!("Seek failed: {}", e)))?;
                let mut buf = vec![0u8; length as usize];
                file.read_exact(&mut buf)
                    .await
                    .map_err(|e| server_error(&format!("Read failed: {}", e)))?;

                tracing::debug!(
                    "Serve voice range: {}-{}/{} ({}B)",
                    start,
                    end,
                    file_size,
                    length
                );

                return Ok(axum::response::Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_TYPE, mime)
                    .header(
                        header::CONTENT_RANGE,
                        format!("bytes {}-{}/{}", start, end, file_size),
                    )
                    .header(header::CONTENT_LENGTH, length.to_string())
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .body(Body::from(buf))
                    .unwrap());
            }
            None => {
                return Err((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    Json(json!({
                        "success": false,
                        "message": format!("Invalid range. File size: {} bytes", file_size)
                    })),
                ));
            }
        }
    }

    // Full file response
    let data = tokio::fs::read(&path)
        .await
        .map_err(|e| server_error(&format!("Failed to read file: {}", e)))?;

    Ok(axum::response::Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "public, max-age=86400")
        .body(Body::from(data))
        .unwrap())
}

/// Parse an HTTP Range header value into a (start, end) byte range (inclusive).
/// Supports:
///   bytes=500-999   → (500, 999)
///   bytes=500-      → (500, file_size-1)
///   bytes=-500      → last 500 bytes
fn parse_byte_range(range: &str, file_size: u64) -> Option<(u64, u64)> {
    if file_size == 0 {
        return None;
    }

    let range = range.strip_prefix("bytes=")?;
    let (start_str, end_str) = range.split_once('-')?;

    let (start, end) = if start_str.is_empty() {
        // bytes=-N: last N bytes
        let suffix: u64 = end_str.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = file_size.saturating_sub(suffix);
        (start, file_size - 1)
    } else {
        let start: u64 = start_str.trim().parse().ok()?;
        let end: u64 = if end_str.trim().is_empty() {
            file_size - 1
        } else {
            end_str.trim().parse::<u64>().ok()?.min(file_size - 1)
        };
        (start, end)
    };

    if start > end || start >= file_size {
        return None;
    }

    Some((start, end))
}

fn detect_mime(filename: &str) -> &'static str {
    if filename.ends_with(".webm") {
        "audio/webm"
    } else if filename.ends_with(".ogg") {
        "audio/ogg"
    } else if filename.ends_with(".wav") {
        "audio/wav"
    } else if filename.ends_with(".m4a") || filename.ends_with(".mp4") {
        "audio/mp4"
    } else {
        "application/octet-stream"
    }
}

fn bad_request(msg: &str) -> (StatusCode, Json<Value>) {
    tracing::warn!("Voice 400: {}", msg);
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"success": false, "message": msg})),
    )
}

fn server_error(msg: &str) -> (StatusCode, Json<Value>) {
    tracing::error!("Voice 500: {}", msg);
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"success": false, "message": msg})),
    )
}

#[cfg(test)]
mod tests {
    use super::parse_byte_range;

    #[test]
    fn range_exact_interval() {
        assert_eq!(parse_byte_range("bytes=500-999", 1000), Some((500, 999)));
    }

    #[test]
    fn range_open_ended() {
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
    }

    #[test]
    fn range_suffix() {
        assert_eq!(parse_byte_range("bytes=-200", 1000), Some((800, 999)));
    }

    #[test]
    fn range_suffix_larger_than_file() {
        assert_eq!(parse_byte_range("bytes=-5000", 1000), Some((0, 999)));
    }

    #[test]
    fn range_rejects_invalid() {
        assert_eq!(parse_byte_range("bytes=1000-1200", 1000), None);
        assert_eq!(parse_byte_range("bytes=bad-1200", 1000), None);
        assert_eq!(parse_byte_range("100-200", 1000), None);
    }
}
