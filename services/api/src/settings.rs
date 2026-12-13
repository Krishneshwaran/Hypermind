//! Team settings and AI provider lists: `GET/PUT /v1/settings`, `GET /v1/llm/providers`,
//! `GET /v1/llm/providers/{provider}/models` (api/openapi.yaml, D1, docs/16 sections 4-5).
//!
//! Provider keys stay in the worker's environment; this module only stores the team's choices.
//! Audio / video provider, summaries and keep-video need migration 0008; before it they read as
//! defaults and cannot be changed.

use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    auth::TeamCtx,
    error::ApiError,
    schema,
    worker::{Capabilities, LLM_PROVIDERS, LlmModel},
};

pub const AUDIO_PROVIDERS: &[&str] = &["auto", "elevenlabs", "local"];
pub const VIDEO_PROVIDERS: &[&str] = &["auto", "gemini", "local", "frames", "off"];

#[derive(Serialize, sqlx::FromRow, Debug, PartialEq)]
pub struct TeamSettings {
    pub llm_provider: Option<String>,
    pub llm_model: Option<String>,
    pub frame_descriptions: bool,
    pub audio_provider: String,
    pub video_provider: String,
    pub summaries: bool,
    pub keep_video: bool,
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for TeamSettings {
    fn default() -> Self {
        Self {
            llm_provider: None,
            llm_model: None,
            frame_descriptions: false,
            audio_provider: "auto".into(),
            video_provider: "auto".into(),
            summaries: true,
            keep_video: false,
            updated_at: None,
        }
    }
}

const SELECT_8: &str =
    "SELECT llm_provider, llm_model, frame_descriptions, audio_provider, video_provider,
        summaries, keep_video, updated_at FROM team_settings WHERE team_id = $1";
const SELECT_7: &str =
    "SELECT llm_provider, llm_model, frame_descriptions, 'auto'::text AS audio_provider,
        'auto'::text AS video_provider, true AS summaries, false AS keep_video, updated_at
        FROM team_settings WHERE team_id = $1";

/// Settings for one team (defaults if never saved). Always filtered by team.
pub async fn load(st: &AppState, team: Uuid) -> Result<TeamSettings, ApiError> {
    let level = schema::level(st).await?;
    if level < 7 {
        return Ok(TeamSettings::default());
    }
    let row: Option<TeamSettings> = sqlx::query_as(if level >= 8 { SELECT_8 } else { SELECT_7 })
        .bind(team)
        .fetch_optional(&st.db)
        .await?;
    Ok(row.unwrap_or_default())
}

pub async fn get_settings(
    State(st): State<AppState>,
    ctx: TeamCtx,
) -> Result<Json<TeamSettings>, ApiError> {
    Ok(Json(load(&st, ctx.team_id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PutSettings {
    llm_provider: Option<String>,
    llm_model: Option<String>,
    frame_descriptions: bool,
    audio_provider: Option<String>,
    video_provider: Option<String>,
    summaries: Option<bool>,
    keep_video: Option<bool>,
}

/// Same rule as the worker and the database CHECK: letters, digits and `._:/@-`, 1-200 chars.
pub fn valid_model(m: &str) -> bool {
    (1..=200).contains(&m.len())
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@-".contains(c))
}

fn validate(body: &PutSettings) -> Result<(Option<&str>, Option<&str>), ApiError> {
    if let Some(a) = &body.audio_provider
        && !AUDIO_PROVIDERS.contains(&a.as_str())
    {
        return Err(ApiError::invalid("unknown audio_provider"));
    }
    if let Some(v) = &body.video_provider
        && !VIDEO_PROVIDERS.contains(&v.as_str())
    {
        return Err(ApiError::invalid("unknown video_provider"));
    }
    let provider = body.llm_provider.as_deref();
    let model = body.llm_model.as_deref().map(str::trim);
    match (provider, model) {
        (None, None) if body.frame_descriptions => Err(ApiError::invalid(
            "frame descriptions need an AI provider and model",
        )),
        (None, None) => Ok((None, None)),
        (Some(p), Some(m)) => {
            if !LLM_PROVIDERS.contains(&p) {
                return Err(ApiError::invalid("unknown llm_provider"));
            }
            if !valid_model(m) {
                return Err(ApiError::invalid(
                    "llm_model must be 1-200 letters, digits or ._:/@-",
                ));
            }
            Ok((Some(p), Some(m)))
        }
        _ => Err(ApiError::invalid(
            "llm_provider and llm_model must both be set or both be null",
        )),
    }
}

pub async fn is_owner(st: &AppState, ctx: &TeamCtx) -> Result<bool, ApiError> {
    let role: Option<(String,)> =
        sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2")
            .bind(ctx.team_id)
            .bind(&ctx.user_id)
            .fetch_optional(&st.db)
            .await?;
    Ok(role.map(|r| r.0).as_deref() == Some("owner"))
}

pub async fn put_settings(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Json(body): Json<PutSettings>,
) -> Result<Json<TeamSettings>, ApiError> {
    let (provider, model) = validate(&body)?;
    schema::require(&st, 7).await?;
    if !is_owner(&st, &ctx).await? {
        return Err(ApiError::owner_only());
    }
    if let Some(p) = provider {
        let providers = st.worker.llm_providers().await?;
        if !providers.iter().any(|x| x.id == p && x.configured) {
            return Err(ApiError::invalid(
                "this provider has no API key or URL on the server (see .env.example)",
            ));
        }
    }
    let level = schema::level(&st).await?;
    let extended = body.audio_provider.is_some()
        || body.video_provider.is_some()
        || body.summaries.is_some()
        || body.keep_video.is_some();
    if extended && level < 8 {
        return Err(ApiError::needs_migration());
    }
    sqlx::query(
        "INSERT INTO team_settings (team_id, llm_provider, llm_model, frame_descriptions, updated_by, updated_at)
         VALUES ($1, $2, $3, $4, $5, now())
         ON CONFLICT (team_id) DO UPDATE SET llm_provider = EXCLUDED.llm_provider,
             llm_model = EXCLUDED.llm_model, frame_descriptions = EXCLUDED.frame_descriptions,
             updated_by = EXCLUDED.updated_by, updated_at = now()",
    )
    .bind(ctx.team_id)
    .bind(provider)
    .bind(model)
    .bind(body.frame_descriptions)
    .bind(&ctx.user_id)
    .execute(&st.db)
    .await?;
    if level >= 8 {
        sqlx::query(
            "UPDATE team_settings SET audio_provider = COALESCE($2, audio_provider),
                    video_provider = COALESCE($3, video_provider), summaries = COALESCE($4, summaries),
                    keep_video = COALESCE($5, keep_video)
              WHERE team_id = $1",
        )
        .bind(ctx.team_id)
        .bind(&body.audio_provider)
        .bind(&body.video_provider)
        .bind(body.summaries)
        .bind(body.keep_video)
        .execute(&st.db)
        .await?;
    }
    Ok(Json(load(&st, ctx.team_id).await?))
}

/// Providers with `configured`, plus audio and video engines (docs/16 sections 4-5).
pub async fn list_providers(
    State(st): State<AppState>,
    _ctx: TeamCtx,
) -> Result<Json<Capabilities>, ApiError> {
    Ok(Json(st.worker.capabilities().await?))
}

#[derive(Serialize)]
pub struct Models {
    models: Vec<LlmModel>,
}

pub async fn list_models(
    State(st): State<AppState>,
    _ctx: TeamCtx,
    Path(provider): Path<String>,
) -> Result<Json<Models>, ApiError> {
    if !LLM_PROVIDERS.contains(&provider.as_str()) {
        return Err(ApiError::invalid("unknown provider"));
    }
    Ok(Json(Models {
        models: st.worker.llm_models(&provider).await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(p: Option<&str>, m: Option<&str>, f: bool) -> PutSettings {
        PutSettings {
            llm_provider: p.map(Into::into),
            llm_model: m.map(Into::into),
            frame_descriptions: f,
            audio_provider: None,
            video_provider: None,
            summaries: None,
            keep_video: None,
        }
    }

    #[test]
    fn validates_provider_model_pairs() {
        assert!(validate(&body(None, None, false)).is_ok());
        assert!(validate(&body(None, None, true)).is_err());
        assert!(validate(&body(Some("openai"), None, false)).is_err());
        assert!(validate(&body(Some("cohere"), Some("x"), false)).is_err());
        assert!(validate(&body(Some("ollama"), Some("llama3.2:latest"), true)).is_ok());
        assert!(validate(&body(Some("gemini"), Some("../x?y"), false)).is_err());
    }

    #[test]
    fn validates_engines() {
        let mut b = body(None, None, false);
        b.audio_provider = Some("local".into());
        b.video_provider = Some("frames".into());
        assert!(validate(&b).is_ok());
        b.video_provider = Some("vlc".into());
        assert!(validate(&b).is_err());
    }

    #[test]
    fn model_names() {
        assert!(valid_model("claude-sonnet-4-5@20250929"));
        assert!(valid_model("library/llava:7b"));
        assert!(!valid_model(""));
        assert!(!valid_model("a b"));
        assert!(!valid_model(&"a".repeat(201)));
    }
}
