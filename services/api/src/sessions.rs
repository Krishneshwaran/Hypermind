//! Email/password sign-in (ADR 0009): `POST /v1/auth/login`, `POST /v1/auth/logout`.
//! Passwords are stored as argon2id PHC strings; session tokens (`hs_...`) only as SHA-256.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AppState, auth::AuthUser, error::ApiError, tokens};

pub const SESSION_PREFIX: &str = "hs_";
const MAX_FAILED_PER_WINDOW: u32 = 10; // per email, per 15 minutes
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// A valid argon2id hash of a random string, used when the email does not exist, so a wrong
/// email and a wrong password take the same time (no account enumeration by timing).
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Zm9vYmFyZm9vYmFyZm9vYmFyZm9vYmFyZm9vYmFyZm8";

#[derive(Default)]
pub struct LoginLimiter {
    failures: Mutex<HashMap<String, (Instant, u32)>>,
}

impl LoginLimiter {
    fn blocked(&self, key: &str) -> bool {
        let map = self.failures.lock().expect("login limiter lock");
        matches!(map.get(key), Some((at, n)) if at.elapsed() < WINDOW && *n >= MAX_FAILED_PER_WINDOW)
    }
    fn fail(&self, key: &str) {
        let mut map = self.failures.lock().expect("login limiter lock");
        let e = map.entry(key.to_string()).or_insert((Instant::now(), 0));
        if e.0.elapsed() >= WINDOW {
            *e = (Instant::now(), 0);
        }
        e.1 += 1;
    }
    pub fn clear(&self, key: &str) {
        self.failures
            .lock()
            .expect("login limiter lock")
            .remove(key);
    }
}

pub fn verify(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

/// Verifies a password on a blocking thread (argon2 is deliberately slow).
pub async fn verify_blocking(password: String, phc: String) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(move || verify(&password, &phc))
        .await
        .map_err(ApiError::internal)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    email: String,
    password: String,
    /// Six-digit code from the authenticator app, or a recovery code, when two-factor sign-in is on.
    code: Option<String>,
}

#[derive(Serialize)]
pub struct LoginResponse {
    token: String,
    expires_at: DateTime<Utc>,
    user: LoginUser,
}

#[derive(Serialize)]
pub struct LoginUser {
    user_id: String,
    email: String,
    display_name: String,
}

impl LoginUser {
    pub fn new(user_id: String, email: String, display_name: String) -> Self {
        Self {
            user_id,
            email,
            display_name,
        }
    }
}

pub async fn login(
    State(st): State<AppState>,
    crate::authflows::ClientIp(ip): crate::authflows::ClientIp,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let email = body.email.trim().to_lowercase();
    if email.is_empty()
        || email.len() > 254
        || body.password.is_empty()
        || body.password.len() > 1024
    {
        return Err(ApiError::invalid("email and password are required"));
    }
    // Per account and per network: one attacker cannot lock everyone out, nor try one password on many accounts.
    if st.login_limits.blocked(&email) || st.login_limits.blocked(&format!("ip:{ip}")) {
        return Err(ApiError::rate_limited(
            "too many failed sign-ins; try again in 15 minutes",
        ));
    }
    let row: Option<(Uuid, String, String, String)> = sqlx::query_as(
        "SELECT id, email, password_hash, display_name FROM users WHERE lower(email) = $1",
    )
    .bind(&email)
    .fetch_optional(&st.db)
    .await?;
    // Verify on a blocking thread: argon2 is deliberately slow (tens of ms).
    let (phc, password) = (
        row.as_ref().map_or(DUMMY_HASH.to_string(), |r| r.2.clone()),
        body.password,
    );
    let ok = verify_blocking(password, phc).await?;
    let Some((id, stored_email, _, display_name)) = row.filter(|_| ok) else {
        st.login_limits.fail(&email);
        st.login_limits.fail(&format!("ip:{ip}"));
        return Err(ApiError::unauthenticated_msg("wrong email or password"));
    };
    let level = crate::schema::level(&st).await?;
    if level >= 11 {
        // The password was right; if two-factor is on, a code is also required.
        let sf = crate::authflows::load_second_factor(&st, id).await?;
        if sf.enabled {
            let Some(code) = body.code.as_deref().filter(|c| !c.trim().is_empty()) else {
                return Err(ApiError::coded(
                    axum::http::StatusCode::UNAUTHORIZED,
                    "mfa_required",
                    "enter the 6-digit code from your authenticator app",
                ));
            };
            if !crate::authflows::check_second_factor(&st, id, &sf, code).await? {
                st.login_limits.fail(&email);
                st.login_limits.fail(&format!("ip:{ip}"));
                return Err(ApiError::coded(
                    axum::http::StatusCode::UNAUTHORIZED,
                    "invalid_code",
                    "that code is not right or was already used",
                ));
            }
        }
    }
    st.login_limits.clear(&email);

    let (token, expires_at) = crate::authflows::issue_session(&st, id, &headers, &ip).await?;
    if level >= 11 {
        let _ = sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
            .bind(id)
            .execute(&st.db)
            .await;
        crate::authflows::audit(&st, Some(id), None, "login", serde_json::json!({}), &ip).await;
    }
    Ok(Json(LoginResponse {
        token,
        expires_at,
        user: LoginUser {
            user_id: id.to_string(),
            email: stored_email,
            display_name,
        },
    }))
}

/// Ends the current session (the bearer token of this request). Dev tokens are not affected.
pub async fn logout(
    State(st): State<AppState>,
    _user: AuthUser,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    if let Some(t) = bearer(&headers).filter(|t| t.starts_with(SESSION_PREFIX)) {
        sqlx::query(
            "UPDATE sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
        )
        .bind(tokens::hash(t))
        .execute(&st.db)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

/// Resolves an `hs_` session token to a user id (not expired, not revoked). Notes when it was last used (at most
/// once a minute per session) so the "your devices" list can show it.
pub async fn session_user(st: &AppState, token: &str) -> Result<Option<String>, ApiError> {
    let hash = tokens::hash(token);
    if crate::schema::level(st).await? >= 11 {
        let row: Option<(Uuid, bool)> = sqlx::query_as(
            "SELECT user_id, (last_used_at IS NULL OR last_used_at < now() - interval '1 minute') FROM sessions
              WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
        )
        .bind(&hash)
        .fetch_optional(&st.db)
        .await?;
        if let Some((_, true)) = row {
            let db = st.db.clone();
            tokio::spawn(async move {
                let _ =
                    sqlx::query("UPDATE sessions SET last_used_at = now() WHERE token_hash = $1")
                        .bind(hash)
                        .execute(&db)
                        .await;
            });
        }
        return Ok(row.map(|r| r.0.to_string()));
    }
    let row: Option<(Uuid,)> = sqlx::query_as(
        "SELECT user_id FROM sessions WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(hash)
    .fetch_optional(&st.db)
    .await?;
    Ok(row.map(|r| r.0.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dummy_hash_parses_and_rejects() {
        assert!(PasswordHash::new(DUMMY_HASH).is_ok());
        assert!(!verify("anything", DUMMY_HASH));
    }

    #[test]
    fn verifies_argon2id_hash() {
        use argon2::password_hash::{PasswordHasher, SaltString};
        let salt = SaltString::from_b64("c29tZXNhbHRzb21lc2FsdA").unwrap();
        let phc = Argon2::default()
            .hash_password(b"pw", &salt)
            .unwrap()
            .to_string();
        assert!(verify("pw", &phc));
        assert!(!verify("nope", &phc));
    }

    #[test]
    fn limiter_blocks_after_ten_failures() {
        let l = LoginLimiter::default();
        for _ in 0..MAX_FAILED_PER_WINDOW {
            assert!(!l.blocked("a@b.c"));
            l.fail("a@b.c");
        }
        assert!(l.blocked("a@b.c"));
        l.clear("a@b.c");
        assert!(!l.blocked("a@b.c"));
    }
}
