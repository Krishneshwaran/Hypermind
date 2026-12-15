//! Teams people can join (docs/18 section 8.2): invitations, the member list, leaving and removing members.
//! Personal spaces ("My mind") have exactly one member and cannot be shared this way.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AppState, auth::AuthUser, authflows::ClientIp, error::ApiError, tokens};

const INVITE_DAYS: i32 = 7;
const MAX_MEMBERS: i64 = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InviteBody {
    /// If given, the invitation is also sent by email.
    email: Option<String>,
}

fn invite_code() -> String {
    use rand::RngExt;
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut rng = rand::rng();
    (0..24)
        .map(|_| A[rng.random_range(0..A.len())] as char)
        .collect()
}

async fn role_in(st: &AppState, team: Uuid, user: &str) -> Result<(String, String), ApiError> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT m.role, t.kind FROM members m JOIN teams t ON t.id = m.team_id WHERE m.team_id = $1 AND m.user_id = $2",
    )
    .bind(team)
    .bind(user)
    .fetch_optional(&st.db)
    .await?;
    row.ok_or_else(ApiError::forbidden)
}

/// `POST /v1/teams/{team_id}/invites`: a single-use link, valid for a week. Owners only.
pub async fn create_invite(
    State(st): State<AppState>,
    user: AuthUser,
    Path(team): Path<Uuid>,
    Json(b): Json<InviteBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    crate::schema::require(&st, 11).await?;
    let (role, kind) = role_in(&st, team, &user.user_id).await?;
    if role != "owner" {
        return Err(ApiError::owner_only());
    }
    if kind != "team" {
        return Err(ApiError::invalid(
            "a personal space cannot have other members",
        ));
    }
    let uid = Uuid::parse_str(&user.user_id).ok();
    if !st.auth.limits.allow(
        &format!("invite:{team}"),
        30,
        std::time::Duration::from_secs(3600),
    ) {
        return Err(ApiError::rate_limited(
            "too many invitations; try again later",
        ));
    }
    let (members,): (i64,) = sqlx::query_as("SELECT count(*) FROM members WHERE team_id = $1")
        .bind(team)
        .fetch_one(&st.db)
        .await?;
    if members >= MAX_MEMBERS {
        return Err(ApiError::invalid("this team is full"));
    }
    // Plan member cap: invitations that are still open count as seats, so a team cannot invite past its plan.
    let (open,): (i64,) = sqlx::query_as("SELECT count(*) FROM invites WHERE team_id = $1 AND used_by IS NULL AND expires_at > now()").bind(team).fetch_one(&st.db).await?;
    crate::billing::check_members(&st, team, open + 1).await?;
    let email = match b.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        Some(e) => Some(crate::authflows::normalize_email(e)?),
        None => None,
    };
    let code = invite_code();
    let (expires_at,): (DateTime<Utc>,) = sqlx::query_as(
        "INSERT INTO invites (code, team_id, created_by, expires_at) VALUES ($1, $2, $3, now() + make_interval(days => $4)) RETURNING expires_at",
    )
    .bind(tokens::hash(&code))
    .bind(team)
    .bind(&user.user_id)
    .bind(INVITE_DAYS)
    .fetch_one(&st.db)
    .await?;
    let link = format!("{}/join/{}", st.auth.app_url, code);
    if let Some(e) = &email {
        let (team_name,): (String,) = sqlx::query_as("SELECT name FROM teams WHERE id = $1")
            .bind(team)
            .fetch_one(&st.db)
            .await?;
        let (inviter,): (String,) =
            sqlx::query_as("SELECT display_name FROM members WHERE team_id = $1 AND user_id = $2")
                .bind(team)
                .bind(&user.user_id)
                .fetch_one(&st.db)
                .await?;
        st.auth
            .mailer
            .send(
                &st.db,
                e,
                "team_invite",
                &format!("{inviter} invited you to {team_name} on HyperMind"),
                &format!("{inviter} invited you to the team \"{team_name}\" on HyperMind, a shared memory for your team.\n\nJoin here (the link works once, for {INVITE_DAYS} days):\n\n{link}\n"),
            )
            .await;
    }
    crate::authflows::audit(
        &st,
        uid,
        Some(team),
        "invite_created",
        json!({ "emailed": email.is_some() }),
        "",
    )
    .await;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "code": code, "url": link, "expires_at": expires_at })),
    ))
}

/// `POST /v1/invites/{code}/accept`: joins the team. The code is stored hashed and works once.
pub async fn accept_invite(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    user: AuthUser,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    if !st.auth.limits.allow(
        &format!("accept:{}", user.user_id),
        20,
        std::time::Duration::from_secs(900),
    ) {
        return Err(ApiError::rate_limited("too many attempts; try again later"));
    }
    let mut tx = st.db.begin().await?;
    // Claim the code and read its team in one statement, so two people cannot both use it.
    let row: Option<(Uuid,)> = sqlx::query_as(
        "UPDATE invites SET used_by = $2, used_at = now()
          WHERE code = $1 AND used_by IS NULL AND expires_at > now() RETURNING team_id",
    )
    .bind(tokens::hash(code.trim()))
    .bind(&user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((team,)) = row else {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_invite",
            "this invitation is invalid, used or expired",
        ));
    };
    let already: Option<(String,)> =
        sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2")
            .bind(team)
            .bind(&user.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if already.is_some() {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "already_member",
            "you are already in this team",
        ));
    }
    let (members,): (i64,) = sqlx::query_as("SELECT count(*) FROM members WHERE team_id = $1")
        .bind(team)
        .fetch_one(&mut *tx)
        .await?;
    if members >= MAX_MEMBERS {
        return Err(ApiError::invalid("this team is full"));
    }
    let display: Option<(String,)> = sqlx::query_as(
        "SELECT display_name FROM members WHERE user_id = $1 ORDER BY joined_at LIMIT 1",
    )
    .bind(&user.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let display = display.map(|d| d.0).unwrap_or_else(|| "Member".into());
    sqlx::query(
        "INSERT INTO members (team_id, user_id, display_name, role) VALUES ($1, $2, $3, 'member')",
    )
    .bind(team)
    .bind(&user.user_id)
    .bind(&display)
    .execute(&mut *tx)
    .await?;
    let (name,): (String,) = sqlx::query_as("SELECT name FROM teams WHERE id = $1")
        .bind(team)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    crate::authflows::audit(
        &st,
        Uuid::parse_str(&user.user_id).ok(),
        Some(team),
        "member_joined",
        json!({}),
        &ip,
    )
    .await;
    Ok(Json(
        json!({ "team": { "id": team, "name": name, "role": "member", "kind": "team" } }),
    ))
}

/// `GET /v1/teams/{team_id}/members`: anyone in the team can see who is in it.
pub async fn list_members(
    State(st): State<AppState>,
    user: AuthUser,
    Path(team): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    role_in(&st, team, &user.user_id).await?;
    let rows: Vec<(String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT user_id, display_name, role, joined_at FROM members WHERE team_id = $1 ORDER BY (role = 'owner') DESC, joined_at",
    )
    .bind(team)
    .fetch_all(&st.db)
    .await?;
    let members: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, role, at)| json!({ "user_id": id, "display_name": name, "role": role, "joined_at": at, "you": id == user.user_id }))
        .collect();
    Ok(Json(json!({ "members": members })))
}

/// `DELETE /v1/teams/{team_id}/members/{user_id}`: an owner removes someone, or anyone leaves. The last owner cannot
/// leave (the team would have no one in charge). Access ends at once, not after the membership cache expires.
pub async fn remove_member(
    State(st): State<AppState>,
    user: AuthUser,
    Path((team, member)): Path<(Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let (role, kind) = role_in(&st, team, &user.user_id).await?;
    let leaving = member == user.user_id;
    if !leaving && role != "owner" {
        return Err(ApiError::owner_only());
    }
    if kind != "team" {
        return Err(ApiError::invalid(
            "a personal space cannot be left; delete the account instead",
        ));
    }
    let mut tx = st.db.begin().await?;
    let target: Option<(String,)> =
        sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2 FOR UPDATE")
            .bind(team)
            .bind(&member)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((target_role,)) = target else {
        return Err(ApiError::not_found());
    };
    if target_role == "owner" {
        let (owners,): (i64,) =
            sqlx::query_as("SELECT count(*) FROM members WHERE team_id = $1 AND role = 'owner'")
                .bind(team)
                .fetch_one(&mut *tx)
                .await?;
        if owners <= 1 {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "last_owner",
                "a team needs an owner; make someone else an owner first, or delete the team",
            ));
        }
    }
    sqlx::query("DELETE FROM members WHERE team_id = $1 AND user_id = $2")
        .bind(team)
        .bind(&member)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    st.members.remove(team, &member);
    crate::authflows::audit(
        &st,
        Uuid::parse_str(&user.user_id).ok(),
        Some(team),
        if leaving {
            "member_left"
        } else {
            "member_removed"
        },
        json!({ "member": member }),
        "",
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleBody {
    role: String,
}

/// `PATCH /v1/teams/{team_id}/members/{user_id}`: an owner makes someone an owner or a member.
pub async fn set_role(
    State(st): State<AppState>,
    user: AuthUser,
    Path((team, member)): Path<(Uuid, String)>,
    Json(b): Json<RoleBody>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    if !["owner", "member"].contains(&b.role.as_str()) {
        return Err(ApiError::invalid("role must be owner or member"));
    }
    let (role, kind) = role_in(&st, team, &user.user_id).await?;
    if role != "owner" || kind != "team" {
        return Err(ApiError::owner_only());
    }
    let mut tx = st.db.begin().await?;
    if b.role == "member" {
        // Lock the owner rows so two owners cannot demote each other at the same moment.
        let owners = sqlx::query(
            "SELECT user_id FROM members WHERE team_id = $1 AND role = 'owner' FOR UPDATE",
        )
        .bind(team)
        .fetch_all(&mut *tx)
        .await?
        .len();
        let target_is_owner: Option<(String,)> =
            sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2")
                .bind(team)
                .bind(&member)
                .fetch_optional(&mut *tx)
                .await?;
        if target_is_owner.is_some_and(|r| r.0 == "owner") && owners <= 1 {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "last_owner",
                "a team needs an owner",
            ));
        }
    }
    let r = sqlx::query("UPDATE members SET role = $3 WHERE team_id = $1 AND user_id = $2")
        .bind(team)
        .bind(&member)
        .bind(&b.role)
        .execute(&mut *tx)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tx.commit().await?;
    crate::authflows::audit(
        &st,
        Uuid::parse_str(&user.user_id).ok(),
        Some(team),
        "member_role_changed",
        json!({ "member": member, "role": b.role }),
        "",
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn invite_codes_are_long_and_unambiguous() {
        let c = super::invite_code();
        assert_eq!(c.len(), 24);
        assert!(!c.contains(['0', 'O', '1', 'l', 'I']));
        assert_ne!(c, super::invite_code());
    }
}
