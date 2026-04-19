use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Json, Response},
};
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};

use crate::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: u32,
    pub username: String,
    pub display_name: Option<String>,
    pub email: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
struct JWTClaims {
    sub: Option<String>,
    user_id: Option<u32>,
    username: Option<String>,
    email: Option<String>,
    #[serde(rename = "type")]
    token_type: Option<String>,
    exp: Option<usize>,
}

/// Extract Bearer token from Authorization header.
fn extract_bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string())
}

/// Validate JWT locally using shared secret.
pub fn validate_token(token: &str, jwt_secret: &str) -> Result<AuthUser, String> {
    if jwt_secret.trim().is_empty() {
        return Err("JWT secret is not configured".into());
    }

    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;

    let token_data = decode::<JWTClaims>(
        token,
        &DecodingKey::from_secret(jwt_secret.as_bytes()),
        &validation,
    )
    .map_err(|e| format!("Invalid token: {}", e))?;

    let claims = token_data.claims;

    if claims.token_type.as_deref() == Some("refresh") {
        return Err("Refresh token cannot be used for voice auth".into());
    }

    let user_id = match claims.user_id {
        Some(v) if v > 0 => v,
        _ => claims
            .sub
            .as_deref()
            .ok_or_else(|| "Missing subject claim".to_string())?
            .parse::<u32>()
            .map_err(|_| "Invalid subject claim".to_string())?,
    };

    if user_id == 0 {
        return Err("Invalid user id in token".into());
    }

    let username = claims
        .username
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("user_{}", user_id));

    let email = claims
        .email
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("user_{}@local.invalid", user_id));

    if claims.exp.is_none() {
        return Err("Token does not contain exp claim".into());
    }

    Ok(AuthUser {
        id: user_id,
        username: username.clone(),
        display_name: Some(username),
        email,
        status: "online".into(),
    })
}

/// Axum middleware for token authentication (uses State instead of Extension).
pub async fn auth_middleware(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let token = match extract_bearer_token(req.headers()) {
        Some(t) => t,
        None => {
            tracing::warn!(
                "Auth: missing Bearer token for {} {}",
                req.method(),
                req.uri().path()
            );
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"success": false, "message": "Token missing"})),
            )
                .into_response();
        }
    };

    match validate_token(&token, &state.config.jwt_secret) {
        Ok(user) => {
            tracing::info!("Auth OK: user {} (id={})", user.username, user.id);
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Err(msg) => {
            tracing::warn!("Auth failed: {}", msg);
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"success": false, "message": msg})),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::validate_token;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde::Serialize;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[derive(Debug, Serialize)]
    struct TestClaims {
        sub: Option<String>,
        user_id: Option<u32>,
        username: Option<String>,
        email: Option<String>,
        #[serde(rename = "type")]
        token_type: Option<String>,
        exp: Option<usize>,
    }

    fn unix_now() -> usize {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::from_secs(0))
            .as_secs() as usize
    }

    fn issue_token(claims: TestClaims, secret: &str) -> String {
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(secret.as_bytes()),
        )
        .expect("token encode should succeed")
    }

    #[test]
    fn validate_token_accepts_user_id_claim() {
        let secret = "test-secret";
        let token = issue_token(
            TestClaims {
                sub: None,
                user_id: Some(123),
                username: Some("alice".into()),
                email: Some("alice@example.com".into()),
                token_type: Some("access".into()),
                exp: Some(unix_now() + 3600),
            },
            secret,
        );

        let user = validate_token(&token, secret).expect("token should be valid");
        assert_eq!(user.id, 123);
        assert_eq!(user.username, "alice");
        assert_eq!(user.email, "alice@example.com");
    }

    #[test]
    fn validate_token_accepts_sub_fallback() {
        let secret = "test-secret";
        let token = issue_token(
            TestClaims {
                sub: Some("321".into()),
                user_id: None,
                username: None,
                email: None,
                token_type: Some("access".into()),
                exp: Some(unix_now() + 3600),
            },
            secret,
        );

        let user = validate_token(&token, secret).expect("token should be valid");
        assert_eq!(user.id, 321);
        assert_eq!(user.username, "user_321");
        assert_eq!(user.email, "user_321@local.invalid");
    }

    #[test]
    fn validate_token_rejects_refresh_token() {
        let secret = "test-secret";
        let token = issue_token(
            TestClaims {
                sub: Some("1".into()),
                user_id: None,
                username: None,
                email: None,
                token_type: Some("refresh".into()),
                exp: Some(unix_now() + 3600),
            },
            secret,
        );

        let err = validate_token(&token, secret).expect_err("refresh token must be rejected");
        assert!(
            err.contains("Refresh token"),
            "unexpected error message: {}",
            err
        );
    }
}
