//! Which migrations the database has, so the API runs before and after 0007 / 0008 are applied.
//! Checked once per process (a restart picks up a newly applied migration).

use std::sync::atomic::{AtomicI32, Ordering};

use crate::{AppState, error::ApiError};

static LEVEL: AtomicI32 = AtomicI32::new(0);

/// 6 = base schema, 7 = `team_settings`, 8 = knowledge pipeline (0008), 9 = time model (0009), 10 = visual tags (0010), 11 = account flows (0011), 12 = billing (0012), 13 = OAuth sign-in (0013).
pub async fn level(st: &AppState) -> Result<i32, ApiError> {
    let cached = LEVEL.load(Ordering::Relaxed);
    if cached != 0 {
        return Ok(cached);
    }
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT table_name || '.' || column_name FROM information_schema.columns
          WHERE table_schema = 'public' AND ((table_name = 'items' AND column_name = 'source_meta')
             OR (table_name = 'items' AND column_name = 'occurred_at')
             OR (table_name = 'images' AND column_name = 'visual_tags')
             OR (table_name = 'users' AND column_name = 'email_verified_at')
             OR (table_name = 'plans' AND column_name = 'limits')
             OR (table_name = 'oauth_states' AND column_name = 'verifier')
             OR (table_name = 'team_settings' AND column_name IN ('team_id', 'audio_provider')))",
    )
    .fetch_all(&st.db)
    .await?;
    let has = |k: &str| rows.iter().any(|r| r.0 == k);
    let lv = if has("oauth_states.verifier")
        && has("plans.limits")
        && has("users.email_verified_at")
        && has("images.visual_tags")
        && has("items.occurred_at")
        && has("items.source_meta")
        && has("team_settings.audio_provider")
    {
        13
    } else if has("plans.limits")
        && has("users.email_verified_at")
        && has("images.visual_tags")
        && has("items.occurred_at")
        && has("items.source_meta")
        && has("team_settings.audio_provider")
    {
        12
    } else if has("users.email_verified_at")
        && has("images.visual_tags")
        && has("items.occurred_at")
        && has("items.source_meta")
        && has("team_settings.audio_provider")
    {
        11
    } else if has("images.visual_tags")
        && has("items.occurred_at")
        && has("items.source_meta")
        && has("team_settings.audio_provider")
    {
        10
    } else if has("items.occurred_at")
        && has("items.source_meta")
        && has("team_settings.audio_provider")
    {
        9
    } else if has("items.source_meta") && has("team_settings.audio_provider") {
        8
    } else if has("team_settings.team_id") {
        7
    } else {
        6
    };
    LEVEL.store(lv, Ordering::Relaxed);
    Ok(lv)
}

/// 409-style error for features that need migration 0008.
pub async fn require(st: &AppState, min: i32) -> Result<(), ApiError> {
    if level(st).await? >= min {
        Ok(())
    } else {
        Err(ApiError::needs_migration())
    }
}
