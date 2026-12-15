//! Plans, quotas and subscriptions (docs/18-saas-plan.md sections 8.3 and 8.5).
//!
//! * Entitlements belong to a space (a `teams` row). No subscription row = the free plan.
//! * Quotas are per month and counted from `usage_events` (the same table is the cost ledger).
//! * Stripe is the payment provider: Checkout to subscribe, the Customer Portal to manage, and a signed webhook
//!   that keeps `subscriptions` in step. The database, never the browser, decides what a space may do.
//! * Before migration 0012 everything here is a no-op (no limits), so the API still runs on an older database.

use std::time::Duration;

use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Datelike, TimeZone, Utc};
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::Sha256;
use uuid::Uuid;

use crate::{AppState, error::ApiError, schema};

/// A `past_due` subscription keeps its plan this long while the payment is retried.
const GRACE_DAYS: i64 = 7;
const WEBHOOK_TOLERANCE_SECS: i64 = 300;

// ------------------------------------------------------------------ runtime config

pub struct BillingRuntime {
    pub stripe_key: Option<String>,
    pub webhook_secret: Option<String>,
    pub app_url: String,
    pub http: reqwest::Client,
    /// Base of the Stripe API; overridable so tests can point it at a local stand-in.
    pub stripe_base: String,
    pub automatic_tax: bool,
}

impl Default for BillingRuntime {
    fn default() -> Self {
        Self {
            stripe_key: None,
            webhook_secret: None,
            app_url: "http://127.0.0.1:3000".into(),
            http: reqwest::Client::new(),
            stripe_base: "https://api.stripe.com".into(),
            automatic_tax: false,
        }
    }
}

impl BillingRuntime {
    pub fn from_env() -> Self {
        Self {
            stripe_key: std::env::var("STRIPE_SECRET_KEY")
                .ok()
                .filter(|s| !s.is_empty()),
            webhook_secret: std::env::var("STRIPE_WEBHOOK_SECRET")
                .ok()
                .filter(|s| !s.is_empty()),
            app_url: std::env::var("APP_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:3000".into())
                .trim_end_matches('/')
                .to_string(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("http client"),
            stripe_base: std::env::var("STRIPE_API_BASE")
                .unwrap_or_else(|_| "https://api.stripe.com".into()),
            automatic_tax: std::env::var("STRIPE_AUTOMATIC_TAX").as_deref() == Ok("1"),
        }
    }

    pub fn configured(&self) -> bool {
        self.stripe_key.is_some()
    }
}

/// Copies `STRIPE_PRICE_<PLAN>` (for example `STRIPE_PRICE_PRO`) into the plans table at startup.
pub async fn sync_price_ids(db: &sqlx::PgPool) {
    let Ok(ids) = sqlx::query_as::<_, (String,)>("SELECT id FROM plans")
        .fetch_all(db)
        .await
    else {
        return;
    };
    for (id,) in ids {
        if let Ok(price) = std::env::var(format!("STRIPE_PRICE_{}", id.to_uppercase()))
            && !price.is_empty()
        {
            let _ = sqlx::query("UPDATE plans SET stripe_price_id = $2 WHERE id = $1")
                .bind(&id)
                .bind(price)
                .execute(db)
                .await;
        }
    }
}

// ------------------------------------------------------------------ what is metered

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ItemSaved,
    AskQuestion,
    McpCall,
    VideoMinutes,
    /// Written by the worker (picture descriptions), so it is only ever constructed outside this crate's Rust code.
    #[allow(dead_code)]
    VisionCall,
}

impl Kind {
    pub fn db(self) -> &'static str {
        match self {
            Kind::ItemSaved => "item_saved",
            Kind::AskQuestion => "ask_question",
            Kind::McpCall => "mcp_call",
            Kind::VideoMinutes => "video_minutes",
            Kind::VisionCall => "vision_call",
        }
    }

    /// The key in `plans.limits` that caps it (vision calls are only recorded, for cost tracking).
    pub fn limit_key(self) -> Option<&'static str> {
        match self {
            Kind::ItemSaved => Some("items_per_month"),
            Kind::AskQuestion => Some("ask_per_month"),
            Kind::McpCall => Some("mcp_calls_per_month"),
            Kind::VideoMinutes => Some("video_minutes_per_month"),
            Kind::VisionCall => None,
        }
    }

    fn what(self) -> &'static str {
        match self {
            Kind::ItemSaved => "items you can save this month",
            Kind::AskQuestion => "questions you can ask this month",
            Kind::McpCall => "AI-tool lookups this month",
            Kind::VideoMinutes => "minutes of video and audio this month",
            Kind::VisionCall => "picture descriptions",
        }
    }
}

// ------------------------------------------------------------------ entitlements

#[derive(Clone, Debug)]
pub struct Entitlement {
    pub plan_id: String,
    pub plan_name: String,
    pub price_cents: Option<i32>,
    pub limits: Map<String, Value>,
    pub status: String,
    pub period_start: DateTime<Utc>,
    pub period_end: DateTime<Utc>,
    pub cancel_at_period_end: bool,
    pub trial_ends_at: Option<DateTime<Utc>>,
    pub has_customer: bool,
}

impl Entitlement {
    /// The cap for a limit key; `None` means unlimited.
    pub fn limit(&self, key: &str) -> Option<i64> {
        match self.limits.get(key).and_then(Value::as_i64) {
            Some(n) if n >= 0 => Some(n),
            _ => None,
        }
    }
}

/// First instant of the calendar month containing `now`, and of the next month (UTC).
pub fn calendar_month(now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let start = Utc
        .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
        .single()
        .expect("valid date");
    let (y, m) = if now.month() == 12 {
        (now.year() + 1, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    (
        start,
        Utc.with_ymd_and_hms(y, m, 1, 0, 0, 0)
            .single()
            .expect("valid date"),
    )
}

/// True if a subscription row still entitles the space to its paid plan right now.
pub fn paid_plan_applies(
    status: &str,
    past_due_since: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> bool {
    match status {
        "active" | "trialing" => true,
        "past_due" => past_due_since.is_none_or(|t| now - t < chrono::Duration::days(GRACE_DAYS)),
        _ => false,
    }
}

type PlanRow = (
    String,
    String,
    Option<i32>,
    Value,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<bool>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<String>,
);

pub async fn entitlement(st: &AppState, team: Uuid) -> Result<Entitlement, ApiError> {
    let now = Utc::now();
    let row: Option<PlanRow> = sqlx::query_as(
        "SELECT p.id, p.name, p.monthly_price_cents, p.limits, s.status, s.current_period_start, s.current_period_end,
                s.cancel_at_period_end, s.trial_ends_at, s.past_due_since, s.stripe_customer_id
           FROM teams t
           LEFT JOIN subscriptions s ON s.team_id = t.id
           LEFT JOIN plans p ON p.id = COALESCE(s.plan_id, 'free')
          WHERE t.id = $1",
    )
    .bind(team)
    .fetch_optional(&st.db)
    .await?;
    let Some((pid, pname, price, limits, status, ps, pe, cancel, trial, past_due_since, customer)) =
        row
    else {
        return Err(ApiError::not_found());
    };
    let status_str = status.clone().unwrap_or_else(|| "active".into());
    let applies = status
        .as_deref()
        .is_none_or(|s| paid_plan_applies(s, past_due_since, now));
    let (pid, pname, price, limits) = if applies {
        (pid, pname, price, limits)
    } else {
        let free: (String, String, Option<i32>, Value) = sqlx::query_as(
            "SELECT id, name, monthly_price_cents, limits FROM plans WHERE id = 'free'",
        )
        .fetch_one(&st.db)
        .await?;
        free
    };
    let (period_start, period_end) = match (applies && pid != "free", ps, pe) {
        (true, Some(a), Some(b)) => (a, b),
        _ => calendar_month(now),
    };
    Ok(Entitlement {
        plan_id: pid,
        plan_name: pname,
        price_cents: price,
        limits: limits.as_object().cloned().unwrap_or_default(),
        status: status_str,
        period_start,
        period_end,
        cancel_at_period_end: cancel.unwrap_or(false),
        trial_ends_at: trial,
        has_customer: customer.is_some(),
    })
}

pub async fn used(
    st: &AppState,
    team: Uuid,
    kind: Kind,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<f64, ApiError> {
    let (n,): (f64,) = sqlx::query_as(
        "SELECT COALESCE(sum(quantity), 0)::float8 FROM usage_events WHERE team_id = $1 AND kind = $2 AND occurred_at >= $3 AND occurred_at < $4",
    )
    .bind(team)
    .bind(kind.db())
    .bind(from)
    .bind(to)
    .fetch_one(&st.db)
    .await?;
    Ok(n)
}

fn quota_error(e: &Entitlement, key: &str, kind: Kind, limit: i64, used: f64) -> ApiError {
    ApiError::quota_exceeded(
        format!(
            "your {} plan includes {} {}; you have used {}. Upgrade, or wait until {}.",
            e.plan_name,
            limit,
            kind.what(),
            used as i64,
            e.period_end.format("%-d %B")
        ),
        json!({ "limit_key": key, "limit": limit, "used": used, "plan": e.plan_id, "resets_at": e.period_end, "upgrade_url": "/settings/billing" }),
    )
}

/// Refuses if adding `qty` would go over the plan's monthly cap. Does not record anything.
pub async fn check(st: &AppState, team: Uuid, kind: Kind, qty: f64) -> Result<(), ApiError> {
    if schema::level(st).await? < 12 {
        return Ok(());
    }
    let Some(key) = kind.limit_key() else {
        return Ok(());
    };
    let e = entitlement(st, team).await?;
    let Some(limit) = e.limit(key) else {
        return Ok(());
    };
    let u = used(st, team, kind, e.period_start, e.period_end).await?;
    if u + qty > limit as f64 {
        return Err(quota_error(&e, key, kind, limit, u));
    }
    Ok(())
}

/// Writes one usage row (the ledger). Never fails the request: a lost row is logged.
pub async fn record(
    st: &AppState,
    team: Uuid,
    user: Option<&str>,
    kind: Kind,
    qty: f64,
    item: Option<Uuid>,
    meta: Value,
) {
    if !matches!(schema::level(st).await, Ok(l) if l >= 12) {
        return;
    }
    let r = sqlx::query("INSERT INTO usage_events (team_id, user_id, kind, quantity, item_id, meta) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(team)
        .bind(user)
        .bind(kind.db())
        .bind(qty)
        .bind(item)
        .bind(meta)
        .execute(&st.db)
        .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, kind = kind.db(), "usage event not recorded");
    }
}

/// `check` then `record`, for operations that cannot be undone half way (a question to a paid model).
pub async fn charge(
    st: &AppState,
    team: Uuid,
    user: &str,
    kind: Kind,
    qty: f64,
) -> Result<(), ApiError> {
    check(st, team, kind, qty).await?;
    record(st, team, Some(user), kind, qty, None, json!({})).await;
    Ok(())
}

/// Refuses an upload that would take the space over its storage cap.
pub async fn check_storage(st: &AppState, team: Uuid, adding_bytes: i64) -> Result<(), ApiError> {
    if schema::level(st).await? < 12 {
        return Ok(());
    }
    let e = entitlement(st, team).await?;
    let Some(limit_mb) = e.limit("storage_mb") else {
        return Ok(());
    };
    let (bytes,): (i64,) = sqlx::query_as(
        "SELECT COALESCE(sum(size_bytes), 0)::bigint FROM uploads WHERE team_id = $1 AND completed",
    )
    .bind(team)
    .fetch_one(&st.db)
    .await?;
    if bytes + adding_bytes > limit_mb * 1_048_576 {
        return Err(ApiError::quota_exceeded(
            format!(
                "your {} plan includes {} MB of files; upgrade to add more",
                e.plan_name, limit_mb
            ),
            json!({ "limit_key": "storage_mb", "limit": limit_mb, "used": bytes / 1_048_576, "plan": e.plan_id, "upgrade_url": "/settings/billing" }),
        ));
    }
    Ok(())
}

/// Refuses an invitation or a join that would take the team over its member cap.
pub async fn check_members(st: &AppState, team: Uuid, adding: i64) -> Result<(), ApiError> {
    if schema::level(st).await? < 12 {
        return Ok(());
    }
    let e = entitlement(st, team).await?;
    let Some(limit) = e.limit("members") else {
        return Ok(());
    };
    let (n,): (i64,) = sqlx::query_as("SELECT count(*) FROM members WHERE team_id = $1")
        .bind(team)
        .fetch_one(&st.db)
        .await?;
    if n + adding > limit {
        return Err(ApiError::quota_exceeded(
            format!(
                "your {} plan includes {} members; upgrade to add more people",
                e.plan_name, limit
            ),
            json!({ "limit_key": "members", "limit": limit, "used": n, "plan": e.plan_id, "upgrade_url": "/settings/billing" }),
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------ API: plans and the current plan

/// `GET /v1/billing/plans`: what can be bought. Public: the pricing section shows it to people who have no account yet.
pub async fn list_plans(State(st): State<AppState>) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 12).await?;
    type PlanListRow = (
        String,
        String,
        String,
        Option<i32>,
        String,
        Value,
        Value,
        bool,
    );
    let rows: Vec<PlanListRow> = sqlx::query_as(
        "SELECT id, name, description, monthly_price_cents, currency, limits, features, stripe_price_id IS NOT NULL
           FROM plans WHERE public ORDER BY sort",
    )
    .fetch_all(&st.db)
    .await?;
    let plans: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, desc, price, cur, limits, features, purchasable)| {
            json!({ "id": id, "name": name, "description": desc, "monthly_price_cents": price, "currency": cur,
                    "limits": limits, "features": features, "purchasable": purchasable && st.billing.configured() })
        })
        .collect();
    Ok(Json(json!({ "plans": plans })))
}

/// `GET /v1/billing`: the space's plan, what it has used this month, and what it can do next.
pub async fn current(
    State(st): State<AppState>,
    ctx: crate::auth::TeamCtx,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 12).await?;
    let e = entitlement(&st, ctx.team_id).await?;
    let mut usage = Map::new();
    for kind in [
        Kind::ItemSaved,
        Kind::AskQuestion,
        Kind::McpCall,
        Kind::VideoMinutes,
    ] {
        let key = kind.limit_key().expect("metered kinds have a limit key");
        let u = used(&st, ctx.team_id, kind, e.period_start, e.period_end).await?;
        usage.insert(key.into(), json!({ "used": u, "limit": e.limit(key) }));
    }
    let (members,): (i64,) = sqlx::query_as("SELECT count(*) FROM members WHERE team_id = $1")
        .bind(ctx.team_id)
        .fetch_one(&st.db)
        .await?;
    usage.insert(
        "members".into(),
        json!({ "used": members, "limit": e.limit("members") }),
    );
    let (bytes,): (i64,) = sqlx::query_as(
        "SELECT COALESCE(sum(size_bytes), 0)::bigint FROM uploads WHERE team_id = $1 AND completed",
    )
    .bind(ctx.team_id)
    .fetch_one(&st.db)
    .await?;
    usage.insert(
        "storage_mb".into(),
        json!({ "used": bytes / 1_048_576, "limit": e.limit("storage_mb") }),
    );
    let is_owner = crate::settings::is_owner(&st, &ctx).await?;
    Ok(Json(json!({
        "plan": { "id": e.plan_id, "name": e.plan_name, "monthly_price_cents": e.price_cents },
        "status": e.status,
        "period": { "start": e.period_start, "end": e.period_end },
        "cancel_at_period_end": e.cancel_at_period_end,
        "trial_ends_at": e.trial_ends_at,
        "usage": usage,
        "can_manage": is_owner,
        "has_customer": e.has_customer,
        "provider_configured": st.billing.configured(),
    })))
}

// ------------------------------------------------------------------ API: Stripe Checkout and Portal

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRequest {
    plan: String,
}

async fn stripe_post(
    st: &AppState,
    path: &str,
    form: &[(&str, String)],
) -> Result<Value, ApiError> {
    let key =
        st.billing.stripe_key.as_ref().ok_or_else(|| {
            ApiError::unsupported("online payments are not set up on this server")
        })?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form.iter().map(|(k, v)| (*k, v.as_str())))
        .finish();
    let res = st
        .billing
        .http
        .post(format!("{}{}", st.billing.stripe_base, path))
        .bearer_auth(key)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| ApiError::internal(format!("payment provider unreachable: {e}")))?;
    let ok = res.status().is_success();
    let v: Value = res.json().await.map_err(ApiError::internal)?;
    if ok {
        Ok(v)
    } else {
        Err(ApiError::internal(format!(
            "payment provider error: {}",
            v["error"]["message"].as_str().unwrap_or("unknown")
        )))
    }
}

async fn owner_of(st: &AppState, ctx: &crate::auth::TeamCtx) -> Result<(), ApiError> {
    if crate::settings::is_owner(st, ctx).await? {
        Ok(())
    } else {
        Err(ApiError::owner_only())
    }
}

/// `POST /v1/billing/checkout`: returns the hosted payment page for a plan. Owners only.
pub async fn checkout(
    State(st): State<AppState>,
    ctx: crate::auth::TeamCtx,
    Json(b): Json<CheckoutRequest>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 12).await?;
    owner_of(&st, &ctx).await?;
    let row: Option<(Option<String>, i32)> = sqlx::query_as("SELECT stripe_price_id, sort FROM plans WHERE id = $1 AND public AND monthly_price_cents > 0")
        .bind(&b.plan)
        .fetch_optional(&st.db)
        .await?;
    let Some((Some(price), _)) = row else {
        return Err(ApiError::invalid(
            "that plan cannot be bought online; choose another or contact us",
        ));
    };
    let customer: Option<(Option<String>,)> =
        sqlx::query_as("SELECT stripe_customer_id FROM subscriptions WHERE team_id = $1")
            .bind(ctx.team_id)
            .fetch_optional(&st.db)
            .await?;
    let team = ctx.team_id.to_string();
    let mut form: Vec<(&str, String)> = vec![
        ("mode", "subscription".into()),
        ("line_items[0][price]", price),
        ("line_items[0][quantity]", "1".into()),
        (
            "success_url",
            format!("{}/settings/billing?checkout=success", st.billing.app_url),
        ),
        (
            "cancel_url",
            format!("{}/settings/billing?checkout=cancelled", st.billing.app_url),
        ),
        ("client_reference_id", team.clone()),
        ("metadata[team_id]", team.clone()),
        ("subscription_data[metadata][team_id]", team),
        ("allow_promotion_codes", "true".into()),
    ];
    if st.billing.automatic_tax {
        form.push(("automatic_tax[enabled]", "true".into()));
    }
    match customer.and_then(|c| c.0) {
        Some(c) => form.push(("customer", c)),
        None => {
            let email: Option<(String,)> =
                sqlx::query_as("SELECT email FROM users WHERE id::text = $1")
                    .bind(&ctx.user_id)
                    .fetch_optional(&st.db)
                    .await?;
            if let Some((e,)) = email {
                form.push(("customer_email", e));
            }
        }
    }
    let v = stripe_post(&st, "/v1/checkout/sessions", &form).await?;
    let url = v["url"]
        .as_str()
        .ok_or_else(|| ApiError::internal("payment provider returned no url"))?;
    crate::authflows::audit(
        &st,
        Uuid::parse_str(&ctx.user_id).ok(),
        Some(ctx.team_id),
        "checkout_started",
        json!({ "plan": b.plan }),
        "",
    )
    .await;
    Ok(Json(json!({ "url": url })))
}

/// `POST /v1/billing/portal`: the hosted page to change card, plan or cancel. Owners only.
pub async fn portal(
    State(st): State<AppState>,
    ctx: crate::auth::TeamCtx,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 12).await?;
    owner_of(&st, &ctx).await?;
    let c: Option<(Option<String>,)> =
        sqlx::query_as("SELECT stripe_customer_id FROM subscriptions WHERE team_id = $1")
            .bind(ctx.team_id)
            .fetch_optional(&st.db)
            .await?;
    let Some(customer) = c.and_then(|c| c.0) else {
        return Err(ApiError::invalid("there is no subscription to manage yet"));
    };
    let v = stripe_post(
        &st,
        "/v1/billing_portal/sessions",
        &[
            ("customer", customer),
            (
                "return_url",
                format!("{}/settings/billing", st.billing.app_url),
            ),
        ],
    )
    .await?;
    Ok(Json(json!({ "url": v["url"] })))
}

// ------------------------------------------------------------------ webhook

/// Checks a `Stripe-Signature` header (`t=...,v1=...`) against the raw body: HMAC-SHA256 of `"{t}.{body}"`, any `v1`
/// may match, and the timestamp must be within five minutes.
pub fn verify_signature(payload: &[u8], header: &str, secret: &str, now_unix: i64) -> bool {
    let mut t: Option<i64> = None;
    let mut sigs: Vec<&str> = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = v.parse().ok(),
            Some(("v1", v)) => sigs.push(v),
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    if (now_unix - t).abs() > WEBHOOK_TOLERANCE_SECS {
        return false;
    }
    let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(secret.as_bytes())
        .expect("hmac accepts any key length");
    mac.update(format!("{t}.").as_bytes());
    mac.update(payload);
    let want = data_encoding::HEXLOWER.encode(&mac.finalize().into_bytes());
    sigs.iter()
        .any(|s| crate::auth::constant_time_eq(s.as_bytes(), want.as_bytes()))
}

/// What a subscription event changes.
#[derive(Debug, PartialEq)]
pub struct SubUpdate {
    pub team: Option<Uuid>,
    pub customer: Option<String>,
    pub subscription: String,
    pub status: &'static str,
    pub price_id: Option<String>,
    pub period_start: Option<DateTime<Utc>>,
    pub period_end: Option<DateTime<Utc>>,
    pub cancel_at_period_end: bool,
    pub trial_end: Option<DateTime<Utc>>,
}

fn unix(v: &Value) -> Option<DateTime<Utc>> {
    v.as_i64().and_then(|s| DateTime::from_timestamp(s, 0))
}

/// Our status for a Stripe subscription status.
pub fn map_status(s: &str) -> &'static str {
    match s {
        "active" => "active",
        "trialing" => "trialing",
        "past_due" | "unpaid" => "past_due",
        "incomplete" => "incomplete",
        _ => "canceled", // canceled, incomplete_expired, paused
    }
}

/// Reads a `customer.subscription.*` object. The billing period moved from the subscription to its items in newer
/// Stripe API versions, so both places are read.
pub fn parse_subscription(obj: &Value) -> Option<SubUpdate> {
    let item = &obj["items"]["data"][0];
    let pick = |k: &str| unix(&obj[k]).or_else(|| unix(&item[k]));
    Some(SubUpdate {
        team: obj["metadata"]["team_id"]
            .as_str()
            .and_then(|s| Uuid::parse_str(s).ok()),
        customer: obj["customer"].as_str().map(str::to_string),
        subscription: obj["id"].as_str()?.to_string(),
        status: map_status(obj["status"].as_str()?),
        price_id: item["price"]["id"].as_str().map(str::to_string),
        period_start: pick("current_period_start"),
        period_end: pick("current_period_end"),
        cancel_at_period_end: obj["cancel_at_period_end"].as_bool().unwrap_or(false),
        trial_end: unix(&obj["trial_end"]),
    })
}

/// `POST /v1/billing/webhook`: Stripe tells us a subscription changed. Public (no login); the signature is the proof.
pub async fn webhook(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let Some(secret) = &st.billing.webhook_secret else {
        return Err(ApiError::unsupported("webhooks are not configured"));
    };
    let sig = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_signature(&body, sig, secret, Utc::now().timestamp()) {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_signature",
            "bad signature",
        ));
    }
    let event: Value = serde_json::from_slice(&body).map_err(|_| ApiError::invalid("not JSON"))?;
    let (Some(id), Some(kind)) = (event["id"].as_str(), event["type"].as_str()) else {
        return Err(ApiError::invalid("not a Stripe event"));
    };
    // Providers retry; handle each event once.
    let fresh = sqlx::query("INSERT INTO billing_events (id, type, payload) VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING")
        .bind(id)
        .bind(kind)
        .bind(&event)
        .execute(&st.db)
        .await?
        .rows_affected()
        == 1;
    if !fresh {
        return Ok(StatusCode::OK);
    }
    let outcome: Result<(), ApiError> = async {
    let obj = &event["data"]["object"];
    match kind {
        "checkout.session.completed" => {
            // Remember who the customer is, so later events (which carry only the customer) find the space.
            let team = obj["client_reference_id"]
                .as_str()
                .or(obj["metadata"]["team_id"].as_str())
                .and_then(|s| Uuid::parse_str(s).ok());
            if let (Some(team), Some(customer)) = (team, obj["customer"].as_str()) {
                sqlx::query(
                    "INSERT INTO subscriptions (team_id, plan_id, status, stripe_customer_id, stripe_subscription_id)
                     VALUES ($1, 'free', 'incomplete', $2, $3)
                     ON CONFLICT (team_id) DO UPDATE SET stripe_customer_id = EXCLUDED.stripe_customer_id,
                       stripe_subscription_id = COALESCE(EXCLUDED.stripe_subscription_id, subscriptions.stripe_subscription_id), updated_at = now()",
                )
                .bind(team)
                .bind(customer)
                .bind(obj["subscription"].as_str())
                .execute(&st.db)
                .await?;
            }
        }
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => {
            if let Some(u) = parse_subscription(obj) {
                apply_subscription(&st, u, kind == "customer.subscription.deleted").await?;
            }
        }
        "invoice.payment_failed" => {
            if let Some(sub) = obj["subscription"].as_str() {
                sqlx::query("UPDATE subscriptions SET status = 'past_due', past_due_since = COALESCE(past_due_since, now()), updated_at = now() WHERE stripe_subscription_id = $1")
                    .bind(sub)
                    .execute(&st.db)
                    .await?;
                notify_owners(&st, "stripe_subscription_id", sub, "Your HyperMind payment did not go through", "We could not charge your card for HyperMind. Your plan stays active for 7 days while we retry. Update the card under Settings, Billing, Manage.\n").await;
            }
        }
        "invoice.paid" => {
            if let Some(sub) = obj["subscription"].as_str() {
                sqlx::query("UPDATE subscriptions SET status = CASE WHEN status = 'past_due' THEN 'active' ELSE status END, past_due_since = NULL, updated_at = now() WHERE stripe_subscription_id = $1")
                    .bind(sub)
                    .execute(&st.db)
                    .await?;
            }
        }
        _ => {}
    }
    Ok(())
    }
    .await;
    if let Err(e) = outcome {
        // Not handled: forget that we saw it, so the provider's retry gets another go instead of "already handled".
        let _ = sqlx::query("DELETE FROM billing_events WHERE id = $1")
            .bind(id)
            .execute(&st.db)
            .await;
        return Err(e);
    }
    Ok(StatusCode::OK)
}

async fn notify_owners(st: &AppState, col: &str, value: &str, subject: &str, body: &str) {
    // `col` is one of two constant column names chosen above, never input.
    let sql = format!(
        "SELECT u.email FROM subscriptions s JOIN members m ON m.team_id = s.team_id AND m.role = 'owner' JOIN users u ON u.id::text = m.user_id WHERE s.{col} = $1"
    );
    if let Ok(rows) = sqlx::query_as::<_, (String,)>(sqlx::AssertSqlSafe(sql))
        .bind(value)
        .fetch_all(&st.db)
        .await
    {
        for (email,) in rows {
            st.auth
                .mailer
                .send(&st.db, &email, "payment_failed", subject, body)
                .await;
        }
    }
}

async fn apply_subscription(st: &AppState, u: SubUpdate, deleted: bool) -> Result<(), ApiError> {
    // Which space? The metadata we set at checkout, else the subscription / customer we already know.
    let team: Option<Uuid> = match u.team {
        Some(t) => Some(t),
        None => {
            let r: Option<(Uuid,)> = sqlx::query_as("SELECT team_id FROM subscriptions WHERE stripe_subscription_id = $1 OR ($2::text IS NOT NULL AND stripe_customer_id = $2) LIMIT 1")
                .bind(&u.subscription)
                .bind(&u.customer)
                .fetch_optional(&st.db)
                .await?;
            r.map(|r| r.0)
        }
    };
    let Some(team) = team else {
        tracing::warn!(subscription = %u.subscription, "subscription event for an unknown space");
        return Ok(());
    };
    let plan: Option<(String,)> = match &u.price_id {
        Some(p) => {
            sqlx::query_as("SELECT id FROM plans WHERE stripe_price_id = $1")
                .bind(p)
                .fetch_optional(&st.db)
                .await?
        }
        None => None,
    };
    let status = if deleted { "canceled" } else { u.status };
    // Unknown price: keep the plan we had (an admin added a price we do not map) rather than guessing.
    sqlx::query(
        "INSERT INTO subscriptions (team_id, plan_id, status, stripe_customer_id, stripe_subscription_id, current_period_start,
                                    current_period_end, cancel_at_period_end, trial_ends_at, past_due_since)
         VALUES ($1, COALESCE($2, 'free'), $3, $4, $5, $6, $7, $8, $9, CASE WHEN $3 = 'past_due' THEN now() END)
         ON CONFLICT (team_id) DO UPDATE SET
           plan_id = COALESCE($2, subscriptions.plan_id), status = $3,
           stripe_customer_id = COALESCE($4, subscriptions.stripe_customer_id), stripe_subscription_id = $5,
           current_period_start = COALESCE($6, subscriptions.current_period_start), current_period_end = COALESCE($7, subscriptions.current_period_end),
           cancel_at_period_end = $8, trial_ends_at = $9,
           past_due_since = CASE WHEN $3 = 'past_due' THEN COALESCE(subscriptions.past_due_since, now()) ELSE NULL END,
           updated_at = now()",
    )
    .bind(team)
    .bind(plan.map(|p| p.0))
    .bind(status)
    .bind(&u.customer)
    .bind(&u.subscription)
    .bind(u.period_start)
    .bind(u.period_end)
    .bind(u.cancel_at_period_end)
    .bind(u.trial_end)
    .execute(&st.db)
    .await?;
    crate::authflows::audit(
        st,
        None,
        Some(team),
        "subscription_changed",
        json!({ "status": status, "subscription": u.subscription }),
        "",
    )
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn sign(payload: &str, secret: &str, ts: i64) -> String {
        let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{ts}.{payload}").as_bytes());
        format!(
            "t={ts},v1={}",
            data_encoding::HEXLOWER.encode(&mac.finalize().into_bytes())
        )
    }

    #[test]
    fn signature_checks() {
        let body = r#"{"id":"evt_1"}"#;
        let h = sign(body, "whsec_test", 1_700_000_000);
        assert!(verify_signature(
            body.as_bytes(),
            &h,
            "whsec_test",
            1_700_000_100
        ));
        assert!(
            !verify_signature(body.as_bytes(), &h, "whsec_other", 1_700_000_100),
            "wrong secret"
        );
        assert!(
            !verify_signature(b"{\"id\":\"evt_2\"}", &h, "whsec_test", 1_700_000_100),
            "tampered body"
        );
        assert!(
            !verify_signature(body.as_bytes(), &h, "whsec_test", 1_700_001_000),
            "too old (replay)"
        );
        assert!(
            !verify_signature(body.as_bytes(), "t=1700000000", "whsec_test", 1_700_000_000),
            "no v1"
        );
        assert!(!verify_signature(
            body.as_bytes(),
            "garbage",
            "whsec_test",
            1_700_000_000
        ));
        // several v1 values (key rotation): any may match
        let both = format!("{h},v1=deadbeef");
        assert!(verify_signature(
            body.as_bytes(),
            &both,
            "whsec_test",
            1_700_000_100
        ));
    }

    #[test]
    fn calendar_months() {
        let (a, b) = calendar_month(t("2026-12-15T12:00:00Z"));
        assert_eq!(
            (a, b),
            (t("2026-12-01T00:00:00Z"), t("2027-01-01T00:00:00Z"))
        );
        let (a, b) = calendar_month(t("2026-02-28T23:59:59Z"));
        assert_eq!(
            (a, b),
            (t("2026-02-01T00:00:00Z"), t("2026-03-01T00:00:00Z"))
        );
    }

    #[test]
    fn grace_period() {
        let now = t("2026-12-15T00:00:00Z");
        assert!(paid_plan_applies("active", None, now));
        assert!(paid_plan_applies("trialing", None, now));
        assert!(
            paid_plan_applies("past_due", Some(t("2026-12-10T00:00:00Z")), now),
            "5 days in: still in grace"
        );
        assert!(
            !paid_plan_applies("past_due", Some(t("2026-12-01T00:00:00Z")), now),
            "14 days in: back to free"
        );
        assert!(!paid_plan_applies("canceled", None, now));
        assert!(!paid_plan_applies("incomplete", None, now));
    }

    #[test]
    fn status_mapping() {
        assert_eq!(map_status("active"), "active");
        assert_eq!(map_status("unpaid"), "past_due");
        assert_eq!(map_status("incomplete_expired"), "canceled");
        assert_eq!(map_status("paused"), "canceled");
    }

    #[test]
    fn subscription_event_old_and_new_shapes() {
        let team = Uuid::from_u128(9);
        let old = json!({ "id": "sub_1", "customer": "cus_1", "status": "active", "cancel_at_period_end": true,
            "current_period_start": 1_700_000_000, "current_period_end": 1_702_592_000, "trial_end": null,
            "metadata": { "team_id": team.to_string() }, "items": { "data": [ { "price": { "id": "price_pro" } } ] } });
        let u = parse_subscription(&old).unwrap();
        assert_eq!(
            (
                u.team,
                u.status,
                u.price_id.as_deref(),
                u.cancel_at_period_end
            ),
            (Some(team), "active", Some("price_pro"), true)
        );
        assert_eq!(u.period_end, DateTime::from_timestamp(1_702_592_000, 0));
        // newer API versions: the period sits on the item
        let new = json!({ "id": "sub_2", "customer": "cus_2", "status": "past_due", "metadata": {},
            "items": { "data": [ { "current_period_start": 1_700_000_000, "current_period_end": 1_702_592_000, "price": { "id": "price_team" } } ] } });
        let u = parse_subscription(&new).unwrap();
        assert_eq!(
            (u.team, u.status, u.period_start),
            (None, "past_due", DateTime::from_timestamp(1_700_000_000, 0))
        );
        assert!(
            parse_subscription(&json!({ "status": "active" })).is_none(),
            "no id"
        );
    }

    #[test]
    fn unlimited_means_none() {
        let mut limits = Map::new();
        limits.insert("items_per_month".into(), json!(50));
        limits.insert("ask_per_month".into(), json!(-1));
        let e = Entitlement {
            plan_id: "free".into(),
            plan_name: "Free".into(),
            price_cents: Some(0),
            limits,
            status: "active".into(),
            period_start: Utc::now(),
            period_end: Utc::now(),
            cancel_at_period_end: false,
            trial_ends_at: None,
            has_customer: false,
        };
        assert_eq!(e.limit("items_per_month"), Some(50));
        assert_eq!(e.limit("ask_per_month"), None, "-1 = unlimited");
        assert_eq!(e.limit("missing"), None);
    }

    #[test]
    fn kinds_map_to_limit_keys() {
        assert_eq!(Kind::ItemSaved.limit_key(), Some("items_per_month"));
        assert_eq!(Kind::VisionCall.limit_key(), None);
        assert_eq!(Kind::McpCall.db(), "mcp_call");
    }
}
