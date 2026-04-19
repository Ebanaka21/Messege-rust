use serde_json::Value;

/// Send a WebSocket notification via the Go socket server's /api/notify endpoint.
///
/// `notify_secret` — pass `&config.notify_secret`. Empty string → no auth header sent.
pub async fn send_ws_notification(
    socket_server_url: &str,
    notify_secret: &str,
    user_id: u32,
    event: &str,
    data: Value,
) -> Result<(), String> {
    let client = reqwest::Client::new();

    let payload = serde_json::json!({
        "user_id": user_id,
        "event": event,
        "data": data,
    });

    let mut retries = 0u32;
    let max_retries = 3u32;

    loop {
        let mut req = client
            .post(format!("{}/api/notify", socket_server_url))
            .header("Content-Type", "application/json")
            .json(&payload)
            .timeout(std::time::Duration::from_secs(5));

        if !notify_secret.is_empty() {
            req = req.header("X-Notify-Secret", notify_secret);
        }

        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                tracing::debug!("WS notification sent: {} to user {}", event, user_id);
                return Ok(());
            }
            Ok(resp) => {
                let status = resp.status();
                retries += 1;
                if retries >= max_retries {
                    return Err(format!(
                        "Notify failed after {} retries, status: {}",
                        max_retries, status
                    ));
                }
                tokio::time::sleep(std::time::Duration::from_millis(100 * retries as u64)).await;
            }
            Err(e) => {
                retries += 1;
                if retries >= max_retries {
                    return Err(format!("Notify error: {}", e));
                }
                tokio::time::sleep(std::time::Duration::from_millis(100 * retries as u64)).await;
            }
        }
    }
}
