//! Authentication and team membership (docs/architecture/12-security.md sections 1-2).
//!
//! Neon Auth JWT verification is not implemented yet (open item V2). Until then the only way in
//! is a development token, enabled with HYPERMIND_DEV_AUTH=1 and refused unless the API listens
//! on a loopback address (see `Config::load`).

use axum::{extract::FromRequestParts, http::request::Parts};
use uuid::Uuid;

use crate::{AppState, error::ApiError};

#[derive(Clone, Debug)]
pub struct DevAuth {
    pub token: String,
    pub user_id: String,
}

/// The authenticated user (any `/v1` route).
pub struct AuthUser {
    pub user_id: String,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token =
            crate::sessions::bearer(&parts.headers).ok_or_else(ApiError::unauthenticated)?;
        // Email/password sessions (ADR 0009).
        if token.starts_with(crate::sessions::SESSION_PREFIX) {
            return match crate::sessions::session_user(state, token).await? {
                Some(user_id) => Ok(AuthUser { user_id }),
                None => Err(ApiError::unauthenticated()),
            };
        }
        // Development token (loopback only), kept for local testing.
        match &state.dev_auth {
            Some(dev) if constant_time_eq(token.as_bytes(), dev.token.as_bytes()) => Ok(AuthUser {
                user_id: dev.user_id.clone(),
            }),
            _ => Err(ApiError::unauthenticated()),
        }
    }
}
/// The authenticated user acting in the team named by `X-Team-Id`, after a membership check.
pub struct TeamCtx {
    pub team_id: Uuid,
    pub user_id: String,
}

impl FromRequestParts<AppState> for TeamCtx {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let team_id: Uuid = parts
            .headers
            .get("x-team-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| Uuid::parse_str(v).ok())
            .ok_or_else(|| ApiError::invalid("X-Team-Id header with a team UUID is required"))?;
        if !state.members.contains(team_id, &user.user_id) {
            let t0 = std::time::Instant::now();
            let member: Option<(String,)> =
                sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2")
                    .bind(team_id)
                    .bind(&user.user_id)
                    .fetch_optional(&state.db)
                    .await?;
            tracing::debug!(
                membership_ms = t0.elapsed().as_millis() as u64,
                "membership check (database)"
            );
            member.ok_or_else(ApiError::forbidden)?;
            state.members.insert(team_id, &user.user_id);
        }
        Ok(TeamCtx {
            team_id,
            user_id: user.user_id,
        })
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::constant_time_eq;

    #[test]
    fn compares_tokens() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}

/// Remembers successful membership checks for a short time, so a search does not pay an extra
/// database round trip per request. Only positive results are cached; a removed member keeps
/// access for at most `MEMBER_CACHE_TTL` (12-security.md section 2).
pub const MEMBER_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Default)]
pub struct MemberCache {
    inner: std::sync::Mutex<std::collections::HashMap<(Uuid, String), std::time::Instant>>,
}

impl MemberCache {
    pub fn contains(&self, team: Uuid, user: &str) -> bool {
        let mut map = self.inner.lock().expect("member cache lock");
        match map.get(&(team, user.to_string())) {
            Some(at) if at.elapsed() < MEMBER_CACHE_TTL => true,
            Some(_) => {
                map.remove(&(team, user.to_string()));
                false
            }
            None => false,
        }
    }

    /// Forgets one membership at once (a removed member must not keep access for the rest of the cache time).
    pub fn remove(&self, team: Uuid, user: &str) {
        self.inner
            .lock()
            .expect("member cache lock")
            .remove(&(team, user.to_string()));
    }

    /// Forgets every membership of a user (their account was deleted).
    pub fn remove_user(&self, user: &str) {
        self.inner
            .lock()
            .expect("member cache lock")
            .retain(|(_, u), _| u != user);
    }

    pub fn insert(&self, team: Uuid, user: &str) {
        let mut map = self.inner.lock().expect("member cache lock");
        if map.len() > 10_000 {
            map.retain(|_, at| at.elapsed() < MEMBER_CACHE_TTL);
        }
        map.insert((team, user.to_string()), std::time::Instant::now());
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn caches_positive_membership() {
        let c = MemberCache::default();
        let t = Uuid::from_u128(1);
        assert!(!c.contains(t, "u"));
        c.insert(t, "u");
        assert!(c.contains(t, "u"));
        assert!(!c.contains(t, "other"));
        assert!(!c.contains(Uuid::from_u128(2), "u"));
    }
}
