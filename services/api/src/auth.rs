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
                Some(user_id) => {
                    // One person (or one runaway script) cannot hammer the API: generous for a human, a wall for a loop.
                    if !state.auth.limits.allow(
                        &format!("req:{user_id}"),
                        1500,
                        std::time::Duration::from_secs(60),
                    ) {
                        return Err(ApiError::rate_limited(
                            "too many requests; slow down and try again in a minute",
                        ));
                    }
                    Ok(AuthUser { user_id })
                }
                None => Err(ApiError::unauthenticated()),
            };
        }
        // Personal tokens (`hm_...`) for integrations (Zapier, Make, scripts, Obsidian): bound to one team, and only
        // allowed on the few routes in `token_route_allowed`. They are the same tokens the MCP server accepts.
        if token.starts_with(crate::tokens::PREFIX) {
            if !token_route_allowed(parts.method.as_str(), parts.uri.path()) {
                return Err(ApiError::forbidden_msg(
                    "personal tokens can save and read items, search, recall and use time travel; use the app for anything else",
                ));
            }
            let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
                "SELECT t.id, t.team_id, t.user_id FROM api_tokens t
                   JOIN members m ON m.team_id = t.team_id AND m.user_id = t.user_id
                  WHERE t.token_hash = $1 AND t.revoked_at IS NULL",
            )
            .bind(crate::tokens::hash(token))
            .fetch_optional(&state.db)
            .await?;
            let Some((token_id, team_id, user_id)) = row else {
                return Err(ApiError::unauthenticated());
            };
            if !state.mcp_limits.allow(token_id) {
                return Err(ApiError::rate_limited(
                    "too many requests with this token; slow down",
                ));
            }
            let db = state.db.clone();
            tokio::spawn(async move {
                let _ = sqlx::query("UPDATE api_tokens SET last_used_at = now() WHERE id = $1 AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')")
                    .bind(token_id)
                    .execute(&db)
                    .await;
            });
            parts.extensions.insert(TokenTeam(team_id));
            return Ok(AuthUser { user_id });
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
/// Set when the request was authenticated with a personal token: the one team that token belongs to.
#[derive(Clone, Copy)]
pub struct TokenTeam(pub Uuid);

/// The routes a personal token may call: saving, reading and finding items. Never accounts, billing, members, tokens,
/// deleting or exporting everything.
pub fn token_route_allowed(method: &str, path: &str) -> bool {
    match (method, path) {
        (
            "GET",
            "/v1/items" | "/v1/search" | "/v1/recall" | "/v1/timeline" | "/v1/timeline/near"
            | "/v1/timeline/day",
        ) => true,
        ("POST", "/v1/items") => true,
        ("GET", p) => p.strip_prefix("/v1/items/").is_some_and(|rest| {
            let id = rest.strip_suffix("/similar").unwrap_or(rest);
            Uuid::parse_str(id).is_ok()
        }),
        _ => false,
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
        let given: Option<Uuid> = parts
            .headers
            .get("x-team-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| Uuid::parse_str(v).ok());
        // A personal token belongs to one team: the header may be left out, but may not name another team.
        let team_id: Uuid = match (parts.extensions.get::<TokenTeam>().copied(), given) {
            (Some(TokenTeam(t)), None) => t,
            (Some(TokenTeam(t)), Some(g)) if g == t => t,
            (Some(_), Some(_)) => return Err(ApiError::forbidden()),
            (None, Some(g)) => g,
            (None, None) => {
                return Err(ApiError::invalid(
                    "X-Team-Id header with a team UUID is required",
                ));
            }
        };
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

#[cfg(test)]
mod token_route_tests {
    use super::token_route_allowed as ok;

    #[test]
    fn personal_tokens_get_a_short_list() {
        for (m, p) in [
            ("GET", "/v1/items"),
            ("POST", "/v1/items"),
            ("GET", "/v1/search"),
            ("GET", "/v1/recall"),
            ("GET", "/v1/timeline/near"),
            ("GET", "/v1/items/9bdc28d1-27b2-4a25-a624-c9e2bd78072a"),
            (
                "GET",
                "/v1/items/9bdc28d1-27b2-4a25-a624-c9e2bd78072a/similar",
            ),
        ] {
            assert!(ok(m, p), "{m} {p}");
        }
        for (m, p) in [
            ("DELETE", "/v1/items/9bdc28d1-27b2-4a25-a624-c9e2bd78072a"),
            ("PATCH", "/v1/items/9bdc28d1-27b2-4a25-a624-c9e2bd78072a"),
            ("GET", "/v1/export"),
            ("POST", "/v1/forget"),
            ("GET", "/v1/tokens"),
            ("POST", "/v1/tokens"),
            ("GET", "/v1/billing"),
            ("POST", "/v1/billing/checkout"),
            ("DELETE", "/v1/me"),
            ("GET", "/v1/me"),
            ("POST", "/v1/teams/x/invites"),
            ("GET", "/v1/items/not-a-uuid"),
            (
                "GET",
                "/v1/items/9bdc28d1-27b2-4a25-a624-c9e2bd78072a/edits",
            ),
            ("GET", "/v1/admin/overview"),
        ] {
            assert!(!ok(m, p), "{m} {p}");
        }
    }
}
