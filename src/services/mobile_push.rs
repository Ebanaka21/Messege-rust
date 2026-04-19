use std::{collections::HashMap, time::Duration};

use serde_json::{json, Value};
use sqlx::PgPool;

use crate::config::Config;

pub async fn send_push_to_user(
    pool: &PgPool,
    config: &Config,
    user_id: u32,
    conversation_id: Option<i64>,
    title: &str,
    body: &str,
    data: Value,
) {
    if !config.expo_push_enabled || user_id == 0 {
        return;
    }

    let endpoint = config.expo_push_endpoint.trim();
    if endpoint.is_empty() {
        return;
    }

    let tokens = match sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT token, NULLIF(device_id, '') as device_id FROM mobile_push_tokens WHERE user_id = $1 AND active = true",
    )
    .bind(user_id as i64)
    .fetch_all(pool)
    .await
    {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(
                "Mobile push lookup failed for user {}: {}",
                user_id,
                err
            );
            return;
        }
    };

    if tokens.is_empty() {
        return;
    }

    let normalized_conversation_id = conversation_id.filter(|id| *id > 0);
    let mut suppress_cache = HashMap::<String, bool>::new();
    let mut suppress_check_available = normalized_conversation_id.is_some();
    let client = reqwest::Client::new();

    for (token, device_id) in tokens {
        let token = token.trim().to_string();
        if token.is_empty() {
            continue;
        }

        if let Some(conv_id) = normalized_conversation_id {
            let normalized_device = device_id.unwrap_or_default().trim().to_string();
            let cache_key = if normalized_device.is_empty() {
                "__any__".to_string()
            } else {
                normalized_device.clone()
            };

            let should_suppress = if let Some(cached) = suppress_cache.get(&cache_key) {
                *cached
            } else if suppress_check_available {
                match should_suppress_for_device(
                    pool,
                    user_id as i64,
                    conv_id,
                    if normalized_device.is_empty() {
                        None
                    } else {
                        Some(normalized_device.as_str())
                    },
                    config.mobile_push_context_ttl_sec as i64,
                )
                .await
                {
                    Ok(value) => {
                        suppress_cache.insert(cache_key, value);
                        value
                    }
                    Err(err) => {
                        if is_missing_table_error(&err) {
                            tracing::debug!(
                                "Mobile push context table not available, disabling suppression checks: {}",
                                err
                            );
                        } else {
                            tracing::warn!(
                                "Mobile push suppression lookup failed for user {}: {}",
                                user_id,
                                err
                            );
                        }
                        suppress_check_available = false;
                        false
                    }
                }
            } else {
                false
            };

            if should_suppress {
                continue;
            }
        }

        let payload = json!({
            "to": token,
            "title": title,
            "body": body,
            "data": data,
            "sound": "default",
            "priority": "high",
        });

        let response = client
            .post(endpoint)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&payload)
            .timeout(Duration::from_secs(6))
            .send()
            .await;

        match response {
            Ok(resp) => {
                if !resp.status().is_success() {
                    tracing::warn!(
                        "Mobile push failed for user {} with status {}",
                        user_id,
                        resp.status()
                    );
                }
            }
            Err(err) => {
                tracing::warn!("Mobile push error for user {}: {}", user_id, err);
            }
        }
    }
}

async fn should_suppress_for_device(
    pool: &PgPool,
    user_id: i64,
    conversation_id: i64,
    device_id: Option<&str>,
    ttl_sec: i64,
) -> Result<bool, sqlx::Error> {
    if let Some(device) = device_id {
        return sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS (
                SELECT 1
                FROM mobile_push_contexts
                WHERE user_id = $1
                  AND device_id = $2
                  AND app_state = 'foreground'
                  AND active_conversation_id = $3
                  AND last_seen_at >= NOW() - make_interval(secs => $4)
            )
            "#,
        )
        .bind(user_id)
        .bind(device)
        .bind(conversation_id)
        .bind(ttl_sec)
        .fetch_one(pool)
        .await;
    }

    sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM mobile_push_contexts
            WHERE user_id = $1
              AND app_state = 'foreground'
              AND active_conversation_id = $2
              AND last_seen_at >= NOW() - make_interval(secs => $3)
        )
        "#,
    )
    .bind(user_id)
    .bind(conversation_id)
    .bind(ttl_sec)
    .fetch_one(pool)
    .await
}

fn is_missing_table_error(err: &sqlx::Error) -> bool {
    match err {
        sqlx::Error::Database(db_err) => db_err.code().as_deref() == Some("42P01"),
        _ => false,
    }
}
