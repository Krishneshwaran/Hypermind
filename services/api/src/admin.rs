//! Operator console (docs/18 section 8.4): what is happening in the product, and the few actions support needs.
//! Only people listed in `ADMIN_EMAILS` (comma separated) with a confirmed email may call it, and in production
//! only with two-factor sign-in on. It never returns saved content (items, passages, notes): counts, errors and
//! account facts only. Every action is written to the audit log.

use axum::{
    Json,
    extract::{FromRequestParts, Path, Query, State},
    http::{StatusCode, request::Parts},
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AppState, auth::AuthUser, error::ApiError};

pub struct AdminUser {
    pub user_id: Uuid,
}

fn admin_emails() -> Vec<String> {
    std::env::var("ADMIN_EMAILS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// True if this account may use the console.
pub async fn is_admin(st: &AppState, user_id: &str) -> Result<bool, ApiError> {
    let Ok(uid) = Uuid::parse_str(user_id) else {
        return Ok(false);
    };
    if crate::schema::level(st).await? < 11 {
        return Ok(false);
    }
    let row: Option<(String, bool, bool)> = sqlx::query_as(
        "SELECT lower(email), email_verified_at IS NOT NULL, mfa_enabled_at IS NOT NULL FROM users WHERE id = $1",
    )
    .bind(uid)
    .fetch_optional(&st.db)
    .await?;
    Ok(row.is_some_and(|(email, verified, mfa)| {
        verified && (mfa || !st.auth.production) && admin_emails().contains(&email)
    }))
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !is_admin(state, &user.user_id).await? {
            // Same answer as an unknown route: do not advertise the console.
            return Err(ApiError::not_found());
        }
        Ok(AdminUser {
            user_id: Uuid::parse_str(&user.user_id).map_err(ApiError::internal)?,
        })
    }
}

/// An account as the console lists it: id, email, name, joined, confirmed, two-factor, last sign-in, spaces, items saved.
type UserRow = (
    Uuid,
    String,
    String,
    chrono::DateTime<chrono::Utc>,
    bool,
    bool,
    Option<chrono::DateTime<chrono::Utc>>,
    i64,
    i64,
);
/// A failed item: id, team, type, domain, error, when, attempts.
type FailureRow = (
    Uuid,
    Uuid,
    String,
    Option<String>,
    Option<String>,
    chrono::DateTime<chrono::Utc>,
    i32,
);

/// One number from a constant `SELECT count(*) ...` query.
async fn count(st: &AppState, sql: &'static str) -> Result<i64, sqlx::Error> {
    sqlx::query_as::<_, (i64,)>(sql)
        .fetch_one(&st.db)
        .await
        .map(|r| r.0)
}

/// `GET /v1/admin/overview`
pub async fn overview(State(st): State<AppState>, _a: AdminUser) -> Result<Json<Value>, ApiError> {
    let level = crate::schema::level(&st).await?;
    let users = count(&st, "SELECT count(*) FROM users").await?;
    let new_7d = count(
        &st,
        "SELECT count(*) FROM users WHERE created_at > now() - interval '7 days'",
    )
    .await?;
    let teams = count(&st, "SELECT count(*) FROM teams WHERE kind = 'team'")
        .await
        .unwrap_or(0);
    let spaces = count(&st, "SELECT count(*) FROM teams WHERE kind = 'personal'")
        .await
        .unwrap_or(0);
    let items: Vec<(String, i64)> =
        sqlx::query_as("SELECT status::text, count(*) FROM items GROUP BY 1")
            .fetch_all(&st.db)
            .await?;
    let (oldest_queue_secs,): (Option<f64>,) = sqlx::query_as(
        "SELECT extract(epoch FROM now() - min(created_at))::float8 FROM items WHERE status IN ('queued', 'processing')",
    )
    .fetch_one(&st.db)
    .await?;
    let failed_24h = count(&st, "SELECT count(*) FROM items WHERE status = 'failed' AND updated_at > now() - interval '24 hours'").await?;
    let signups: Vec<(chrono::NaiveDate, i64)> = sqlx::query_as(
        "SELECT created_at::date, count(*) FROM users WHERE created_at > now() - interval '14 days' GROUP BY 1 ORDER BY 1",
    )
    .fetch_all(&st.db)
    .await?;
    let mut out = json!({
        "users": users, "signups_7d": new_7d, "teams": teams, "personal_spaces": spaces,
        "items_by_status": items.into_iter().collect::<std::collections::BTreeMap<_, _>>(),
        "queue": { "oldest_waiting_seconds": oldest_queue_secs, "failed_24h": failed_24h },
        "signups_by_day": signups.into_iter().map(|(d, n)| json!({ "date": d, "count": n })).collect::<Vec<_>>(),
    });
    if level >= 12 {
        let plans: Vec<(String, i64, Option<i64>)> = sqlx::query_as(
            "SELECT p.id, count(*), sum(p.monthly_price_cents)::bigint FROM subscriptions s JOIN plans p ON p.id = s.plan_id
              WHERE s.status IN ('active', 'trialing', 'past_due') GROUP BY p.id ORDER BY p.id",
        )
        .fetch_all(&st.db)
        .await?;
        let usage: Vec<(String, f64)> = sqlx::query_as(
            "SELECT kind, sum(quantity)::float8 FROM usage_events WHERE occurred_at >= date_trunc('month', now()) GROUP BY 1 ORDER BY 1",
        )
        .fetch_all(&st.db)
        .await?;
        out["subscriptions"] = json!(
            plans
                .iter()
                .map(|(id, n, cents)| json!({ "plan": id, "count": n, "monthly_cents": cents }))
                .collect::<Vec<_>>()
        );
        out["mrr_cents"] = json!(plans.iter().map(|p| p.2.unwrap_or(0)).sum::<i64>());
        out["usage_this_month"] = json!(
            usage
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>()
        );
        let past_due = count(
            &st,
            "SELECT count(*) FROM subscriptions WHERE status = 'past_due'",
        )
        .await?;
        out["past_due"] = json!(past_due);
    }
    if level >= 11 {
        let mail_failed = count(&st, "SELECT count(*) FROM email_outbox WHERE sent_at IS NULL AND error IS NOT NULL AND created_at > now() - interval '24 hours'").await?;
        out["emails_failed_24h"] = json!(mail_failed);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct UserSearch {
    q: Option<String>,
}

/// `GET /v1/admin/users?q=`: find an account by part of its email (at most 50).
pub async fn users(
    State(st): State<AppState>,
    _a: AdminUser,
    Query(p): Query<UserSearch>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    let q = p.q.unwrap_or_default().trim().to_lowercase();
    let rows: Vec<UserRow> = sqlx::query_as(
        "SELECT u.id, u.email, u.display_name, u.created_at, u.email_verified_at IS NOT NULL, u.mfa_enabled_at IS NOT NULL, u.last_login_at,
                (SELECT count(*) FROM members m WHERE m.user_id = u.id::text),
                (SELECT count(*) FROM items i WHERE i.saved_by = u.id::text)
           FROM users u WHERE $1 = '' OR lower(u.email) LIKE '%' || $1 || '%' ORDER BY u.created_at DESC LIMIT 50",
    )
    .bind(q.replace(['%', '_'], ""))
    .fetch_all(&st.db)
    .await?;
    let users: Vec<Value> = rows
        .into_iter()
        .map(|(id, email, name, at, verified, mfa, last, spaces, items)| {
            json!({ "id": id, "email": email, "display_name": name, "created_at": at, "email_verified": verified, "mfa": mfa,
                    "last_login_at": last, "spaces": spaces, "items_saved": items })
        })
        .collect();
    Ok(Json(json!({ "users": users })))
}

/// `GET /v1/admin/failures`: the latest items that could not be processed, with the (user-safe) error. No content.
pub async fn failures(State(st): State<AppState>, _a: AdminUser) -> Result<Json<Value>, ApiError> {
    let rows: Vec<FailureRow> = sqlx::query_as(
        "SELECT id, team_id, type::text, source_domain, error, updated_at, attempts FROM items WHERE status = 'failed' ORDER BY updated_at DESC LIMIT 50",
    )
    .fetch_all(&st.db)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, team, ty, domain, err, at, attempts)| json!({ "item_id": id, "team_id": team, "type": ty, "domain": domain, "error": err, "at": at, "attempts": attempts }))
        .collect();
    Ok(Json(json!({ "failures": items })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantPlan {
    plan: String,
    /// How long the grant lasts, in days (default 30, at most 365).
    days: Option<i64>,
    reason: String,
}

/// `POST /v1/admin/teams/{team}/plan`: give a space a plan without payment (a partner, a refund, a trial).
pub async fn grant_plan(
    State(st): State<AppState>,
    admin: AdminUser,
    Path(team): Path<Uuid>,
    Json(b): Json<GrantPlan>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 12).await?;
    let days = b.days.unwrap_or(30);
    if !(1..=365).contains(&days) || b.reason.trim().len() < 5 {
        return Err(ApiError::invalid(
            "days must be 1-365 and a reason is required",
        ));
    }
    let plan: Option<(String,)> = sqlx::query_as("SELECT id FROM plans WHERE id = $1")
        .bind(&b.plan)
        .fetch_optional(&st.db)
        .await?;
    let exists: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM teams WHERE id = $1")
        .bind(team)
        .fetch_optional(&st.db)
        .await?;
    if plan.is_none() || exists.is_none() {
        return Err(ApiError::not_found());
    }
    sqlx::query(
        "INSERT INTO subscriptions (team_id, plan_id, status, current_period_start, current_period_end)
         VALUES ($1, $2, 'active', now(), now() + make_interval(days => $3))
         ON CONFLICT (team_id) DO UPDATE SET plan_id = $2, status = 'active', current_period_start = now(),
           current_period_end = now() + make_interval(days => $3), cancel_at_period_end = false, past_due_since = NULL, updated_at = now()",
    )
    .bind(team)
    .bind(&b.plan)
    .bind(days as i32)
    .execute(&st.db)
    .await?;
    crate::authflows::audit(
        &st,
        Some(admin.user_id),
        Some(team),
        "admin_granted_plan",
        json!({ "plan": b.plan, "days": days, "reason": b.reason.trim() }),
        "",
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/admin/items/{id}/retry`: put a failed item back in the queue.
pub async fn retry_item(
    State(st): State<AppState>,
    admin: AdminUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let r: Option<(Uuid,)> = sqlx::query_as(
        "UPDATE items SET status = 'queued', attempts = 0, next_attempt_at = NULL, locked_at = NULL, error = NULL, updated_at = now()
          WHERE id = $1 AND status = 'failed' RETURNING team_id",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some((team,)) = r else {
        return Err(ApiError::not_found());
    };
    crate::authflows::audit(
        &st,
        Some(admin.user_id),
        Some(team),
        "admin_retried_item",
        json!({ "item": id }),
        "",
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
