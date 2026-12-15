//! Account and team: `GET /v1/me`, `POST /v1/teams` (api/openapi.yaml, 04 section 3.1).
//! These run without `X-Team-Id` because the caller may not be in a team yet (D21).

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AppState, auth::AuthUser, error::ApiError};

#[derive(Serialize, sqlx::FromRow)]
pub struct TeamWithRole {
    id: Uuid,
    name: String,
    role: String,
    /// `team` or `personal` (docs/17 section 7.1).
    kind: String,
}

#[derive(Serialize)]
pub struct Me {
    user_id: String,
    display_name: String,
    teams: Vec<TeamWithRole>,
    /// Account details (absent for the development token and before migration 0011).
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email_verified: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mfa_enabled: Option<bool>,
    /// May open the operator console (`ADMIN_EMAILS`).
    is_admin: bool,
}

pub async fn me(State(st): State<AppState>, user: AuthUser) -> Result<Json<Me>, ApiError> {
    let sql = if crate::schema::level(&st).await? >= 8 {
        "SELECT t.id, t.name, m.role, t.kind FROM members m JOIN teams t ON t.id = m.team_id
          WHERE m.user_id = $1 ORDER BY (t.kind = 'personal') DESC, m.joined_at"
    } else {
        "SELECT t.id, t.name, m.role, 'team'::text AS kind FROM members m JOIN teams t ON t.id = m.team_id
          WHERE m.user_id = $1 ORDER BY m.joined_at"
    };
    let teams: Vec<TeamWithRole> = sqlx::query_as(sql)
        .bind(&user.user_id)
        .fetch_all(&st.db)
        .await?;
    let display_name: Option<(String,)> = sqlx::query_as(
        "SELECT display_name FROM members WHERE user_id = $1 ORDER BY joined_at LIMIT 1",
    )
    .bind(&user.user_id)
    .fetch_optional(&st.db)
    .await?;
    let account: Option<(String, bool, bool)> = match Uuid::parse_str(&user.user_id) {
        Ok(uid) if crate::schema::level(&st).await? >= 11 => {
            sqlx::query_as("SELECT email, email_verified_at IS NOT NULL, mfa_enabled_at IS NOT NULL FROM users WHERE id = $1")
                .bind(uid)
                .fetch_optional(&st.db)
                .await?
        }
        _ => None,
    };
    let is_admin = crate::admin::is_admin(&st, &user.user_id).await?;
    Ok(Json(Me {
        is_admin,
        email: account.as_ref().map(|a| a.0.clone()),
        email_verified: account.as_ref().map(|a| a.1),
        mfa_enabled: account.as_ref().map(|a| a.2),
        display_name: display_name
            .map(|d| d.0)
            .unwrap_or_else(|| user.user_id.clone()),
        user_id: user.user_id,
        teams,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTeam {
    name: String,
    display_name: String,
}

#[derive(Serialize)]
pub struct TeamEnvelope {
    team: TeamWithRole,
}

pub async fn create_team(
    State(st): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateTeam>,
) -> Result<(StatusCode, Json<TeamEnvelope>), ApiError> {
    let name = body.name.trim();
    let display = body.display_name.trim();
    if name.is_empty()
        || name.chars().count() > 80
        || display.is_empty()
        || display.chars().count() > 80
    {
        return Err(ApiError::invalid(
            "name and display_name must be 1-80 characters",
        ));
    }
    let mut tx = st.db.begin().await?;
    let (id,): (Uuid,) = sqlx::query_as("INSERT INTO teams (name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO members (team_id, user_id, display_name, role) VALUES ($1, $2, $3, 'owner')",
    )
    .bind(id)
    .bind(&user.user_id)
    .bind(display)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(TeamEnvelope {
            team: TeamWithRole {
                id,
                name: name.to_string(),
                role: "owner".into(),
                kind: "team".into(),
            },
        }),
    ))
}
