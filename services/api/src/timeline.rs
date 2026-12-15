//! Time travel (docs/18-saas-plan.md section 4): what was I doing around a given moment, one day in detail,
//! and counts per day / month / year.
//!
//! Two clocks (migration 0009): `created_at` is when an item was saved, `occurred_at` when the person saw it.
//! Everything here uses `occurred_at`. Every query filters by `team_id` (AGENTS.md rule 2).

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    AppState,
    auth::TeamCtx,
    error::ApiError,
    items::{ItemSummary, load_summaries},
    schema,
    search::ITEM_TYPES,
};

pub const PRECISIONS: &[&str] = &["minute", "hour", "day", "month", "year", "estimated"];

/// What `validate_occurred` returns: the time to store (if one was given), its precision, and the time zone name.
pub type Occurred = (Option<DateTime<Utc>>, String, Option<String>);

/// Checks the optional time fields of a save or an edit. Returns the (time, precision, zone) to store.
/// A time more than a day in the future or before 1970 is refused (a typo, or a clock far off).
pub fn validate_occurred(
    at: Option<DateTime<Utc>>,
    precision: Option<&str>,
    zone: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Occurred, ApiError> {
    if let Some(t) = at {
        if t > now + Duration::days(1) {
            return Err(ApiError::invalid("occurred_at is in the future"));
        }
        if t.timestamp() < 0 {
            return Err(ApiError::invalid("occurred_at is before 1970"));
        }
    }
    let precision = match precision {
        Some(p) if PRECISIONS.contains(&p) => p.to_string(),
        Some(_) => {
            return Err(ApiError::invalid(
                "occurred_precision must be minute, hour, day, month, year or estimated",
            ));
        }
        None => "minute".to_string(),
    };
    let zone = match zone.map(str::trim).filter(|z| !z.is_empty()) {
        Some(z) if valid_zone_shape(z) => Some(z.to_string()),
        Some(_) => {
            return Err(ApiError::invalid(
                "time_zone must be an IANA name such as Asia/Kolkata",
            ));
        }
        None => None,
    };
    Ok((at, precision, zone))
}

/// Cheap shape check; the database validates the name when it is used for a query.
pub fn valid_zone_shape(z: &str) -> bool {
    !z.is_empty()
        && z.len() <= 64
        && z.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/'))
}

/// Smallest widening step that contains a gap. The steps are what a person means by
/// "around then": half an hour, a few hours, that day, a few days, two weeks, two months, a year.
pub fn window_label(gap_secs: i64) -> &'static str {
    const STEPS: &[(i64, &str)] = &[
        (30 * 60, "30m"),
        (3 * 3600, "3h"),
        (86_400, "1d"),
        (3 * 86_400, "3d"),
        (14 * 86_400, "14d"),
        (60 * 86_400, "60d"),
        (365 * 86_400, "1y"),
    ];
    let g = gap_secs.abs();
    STEPS
        .iter()
        .find(|(s, _)| g <= *s)
        .map(|(_, l)| *l)
        .unwrap_or("any")
}

async fn zone_ok(st: &AppState, zone: &str) -> Result<bool, ApiError> {
    if !valid_zone_shape(zone) {
        return Ok(false);
    }
    let (ok,): (bool,) =
        sqlx::query_as("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
            .bind(zone)
            .fetch_one(&st.db)
            .await?;
    Ok(ok)
}

async fn require_zone(st: &AppState, zone: Option<&str>) -> Result<String, ApiError> {
    let z = zone.unwrap_or("UTC");
    if zone_ok(st, z).await? {
        Ok(z.to_string())
    } else {
        Err(ApiError::invalid(
            "unknown time zone; use an IANA name such as Asia/Kolkata",
        ))
    }
}

fn parse_types(types: &Option<String>) -> Result<Option<Vec<String>>, ApiError> {
    let list: Option<Vec<String>> = types.as_deref().map(|t| {
        t.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    });
    if let Some(ts) = &list
        && ts.iter().any(|t| !ITEM_TYPES.contains(&t.as_str()))
    {
        return Err(ApiError::invalid("unknown item type in types"));
    }
    Ok(list)
}

// ------------------------------------------------------------------ nearest to a moment

#[derive(Deserialize)]
pub struct NearParams {
    /// An exact instant (RFC 3339), or use `local` + `tz`.
    at: Option<DateTime<Utc>>,
    /// A wall-clock time without offset, e.g. `2023-02-13T10:00:00`, read in the zone `tz`.
    local: Option<NaiveDateTime>,
    tz: Option<String>,
    limit: Option<i64>,
    types: Option<String>,
}

#[derive(Serialize)]
struct NearItem {
    item: ItemSummary,
    /// Seconds from the asked moment: negative = before it, positive = after it.
    offset_seconds: i64,
    relation: &'static str,
}

/// `GET /v1/timeline/near`: the items closest in time to a moment, before and after, with how far off each is.
pub async fn near(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<NearParams>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 9).await?;
    let limit = p.limit.unwrap_or(12);
    if !(1..=50).contains(&limit) {
        return Err(ApiError::invalid("limit must be 1-50"));
    }
    let types = parse_types(&p.types)?;
    let at: DateTime<Utc> = match (p.at, p.local) {
        (Some(a), None) => a,
        (None, Some(l)) => {
            let zone = require_zone(&st, p.tz.as_deref()).await?;
            let (t,): (DateTime<Utc>,) = sqlx::query_as("SELECT ($1::timestamp AT TIME ZONE $2)")
                .bind(l)
                .bind(&zone)
                .fetch_one(&st.db)
                .await?;
            t
        }
        _ => {
            return Err(ApiError::invalid(
                "give exactly one of at or local (with tz)",
            ));
        }
    };
    // Two index range scans (the closest `limit` on each side) are enough to find the closest `limit` overall.
    let rows: Vec<(Uuid, DateTime<Utc>)> = sqlx::query_as(
        "(SELECT i.id, i.occurred_at FROM items i
           WHERE i.team_id = $1 AND i.occurred_at <= $2 AND ($4::text[] IS NULL OR i.type::text = ANY($4))
           ORDER BY i.occurred_at DESC, i.id LIMIT $3)
         UNION ALL
         (SELECT i.id, i.occurred_at FROM items i
           WHERE i.team_id = $1 AND i.occurred_at > $2 AND ($4::text[] IS NULL OR i.type::text = ANY($4))
           ORDER BY i.occurred_at ASC, i.id LIMIT $3)",
    )
    .bind(ctx.team_id)
    .bind(at)
    .bind(limit)
    .bind(&types)
    .fetch_all(&st.db)
    .await?;
    let mut ranked: Vec<(Uuid, i64)> = rows
        .iter()
        .map(|(id, t)| (*id, (*t - at).num_seconds()))
        .collect();
    ranked.sort_by_key(|(id, off)| (off.abs(), *id));
    ranked.truncate(limit as usize);

    let ids: Vec<Uuid> = ranked.iter().map(|(id, _)| *id).collect();
    let mut by_id: std::collections::HashMap<Uuid, ItemSummary> =
        load_summaries(&st, ctx.team_id, &ids)
            .await?
            .into_iter()
            .map(|i| (i.id, i))
            .collect();
    let exact = ranked.iter().filter(|(_, o)| o.abs() <= 1800).count();
    let window = ranked
        .first()
        .map(|(_, o)| window_label(*o))
        .unwrap_or("none");
    let items: Vec<NearItem> = ranked
        .iter()
        .filter_map(|(id, off)| {
            by_id.remove(id).map(|item| NearItem {
                item,
                offset_seconds: *off,
                relation: if *off == 0 {
                    "at"
                } else if *off < 0 {
                    "before"
                } else {
                    "after"
                },
            })
        })
        .collect();
    Ok(Json(json!({
        "at": at,
        "window": window,
        "exact_count": exact,
        "items": items,
    })))
}

// ------------------------------------------------------------------ one day

#[derive(Deserialize)]
pub struct DayParams {
    date: NaiveDate,
    tz: Option<String>,
}

/// `GET /v1/timeline/day`: everything of one local day, grouped by hour, with the previous and next day that has data.
pub async fn day(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<DayParams>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 9).await?;
    let zone = require_zone(&st, p.tz.as_deref()).await?;
    const START: &str = "($2::date)::timestamp AT TIME ZONE $3";
    const END: &str = "(($2::date) + 1)::timestamp AT TIME ZONE $3";
    let rows: Vec<(Uuid, i32)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT i.id, extract(hour FROM i.occurred_at AT TIME ZONE $3)::int
           FROM items i
          WHERE i.team_id = $1 AND i.occurred_at >= {START} AND i.occurred_at < {END}
          ORDER BY i.occurred_at, i.id LIMIT 500"
    )))
    .bind(ctx.team_id)
    .bind(p.date)
    .bind(&zone)
    .fetch_all(&st.db)
    .await?;
    let prev: Option<(Option<NaiveDate>,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT (max(occurred_at) AT TIME ZONE $3)::date FROM items WHERE team_id = $1 AND occurred_at < {START}"
    )))
    .bind(ctx.team_id)
    .bind(p.date)
    .bind(&zone)
    .fetch_optional(&st.db)
    .await?;
    let next: Option<(Option<NaiveDate>,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT (min(occurred_at) AT TIME ZONE $3)::date FROM items WHERE team_id = $1 AND occurred_at >= {END}"
    )))
    .bind(ctx.team_id)
    .bind(p.date)
    .bind(&zone)
    .fetch_optional(&st.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let mut by_id: std::collections::HashMap<Uuid, ItemSummary> =
        load_summaries(&st, ctx.team_id, &ids)
            .await?
            .into_iter()
            .map(|i| (i.id, i))
            .collect();
    let mut hours: Vec<Value> = Vec::new();
    for (id, hour) in &rows {
        let Some(item) = by_id.remove(id) else {
            continue;
        };
        match hours.last_mut() {
            Some(h) if h["hour"] == json!(hour) => {
                h["items"].as_array_mut().expect("array").push(json!(item))
            }
            _ => hours.push(json!({ "hour": hour, "items": [item] })),
        }
    }
    Ok(Json(json!({
        "date": p.date,
        "tz": zone,
        "total": rows.len(),
        "hours": hours,
        "previous_day": prev.and_then(|r| r.0),
        "next_day": next.and_then(|r| r.0),
    })))
}

// ------------------------------------------------------------------ zoom: counts per day / month / year

#[derive(Deserialize)]
pub struct ZoomParams {
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    /// Viewer's offset from UTC in minutes; ignored when `tz` is given.
    tz_offset_min: Option<i32>,
    tz: Option<String>,
    /// `day` (default), `month` or `year`.
    granularity: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Bucket {
    date: NaiveDate,
    count: i64,
    types: Value,
}

/// `GET /v1/timeline`: item counts per day, month or year in a range (defaults: the last 90 days).
pub async fn zoom(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<ZoomParams>,
) -> Result<Json<Value>, ApiError> {
    let level = schema::level(&st).await?;
    let gran = p.granularity.as_deref().unwrap_or("day");
    let (trunc, max_days) = match gran {
        "day" => ("day", 800),
        "month" => ("month", 366 * 40),
        "year" => ("year", 366 * 200),
        _ => return Err(ApiError::invalid("granularity must be day, month or year")),
    };
    let until = p.until.unwrap_or_else(Utc::now);
    let since = p.since.unwrap_or(until - Duration::days(90));
    if until - since > Duration::days(max_days) {
        return Err(ApiError::invalid(format!(
            "at most {max_days} days per request at this granularity"
        )));
    }
    // Before migration 0009 only the saved time exists.
    let col = if level >= 9 {
        "i.occurred_at"
    } else {
        "i.created_at"
    };
    let local = match &p.tz {
        Some(z) => {
            let z = require_zone(&st, Some(z)).await?;
            (format!("({col} AT TIME ZONE $4)"), z, 0)
        }
        None => {
            let tz = p.tz_offset_min.unwrap_or(0);
            if !(-840..=840).contains(&tz) {
                return Err(ApiError::invalid("tz_offset_min must be -840..840"));
            }
            (
                format!("(({col} AT TIME ZONE 'UTC') + make_interval(mins => $5))"),
                String::new(),
                tz,
            )
        }
    };
    let sql = format!(
        "SELECT d.date, sum(d.n)::bigint AS count, jsonb_object_agg(d.type, d.n) AS types
           FROM (SELECT date_trunc('{trunc}', {expr})::date AS date, i.type::text AS type, count(*) AS n
                   FROM items i WHERE i.team_id = $1 AND {col} >= $2 AND {col} < $3
                  GROUP BY 1, 2) d
          GROUP BY d.date ORDER BY d.date DESC",
        expr = local.0
    );
    // $4 / $5 are always bound; the unused one is simply not referenced by the statement.
    let days: Vec<Bucket> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.team_id)
        .bind(since)
        .bind(until)
        .bind(&local.1)
        .bind(local.2)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(
        json!({ "days": days, "granularity": gran, "since": since, "until": until }),
    ))
}

// ------------------------------------------------------------------ time-aware ranking

/// How much a memory's closeness in time can lift its rank: up to +50 % of its score.
const TIME_BOOST: f64 = 0.5;

/// Soft time hint for search ("that countdown reel, around March 2023"): a result seen close to `at` gets up
/// to 50 % more score, fading out over `spread_days`; one far away keeps its score. Nothing is filtered out,
/// because a wrong guess of the month must not hide the right answer. Results are re-sorted afterwards.
pub fn rerank_by_time(
    results: &mut [crate::search::SearchResult],
    at: DateTime<Utc>,
    spread_days: f64,
) {
    let tau = spread_days * 86_400.0;
    for r in results.iter_mut() {
        let gap = (r.item.occurred_at - at).num_seconds().abs() as f64;
        r.score *= 1.0 + TIME_BOOST * (-gap / tau).exp();
    }
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn window_steps_widen() {
        assert_eq!(window_label(0), "30m");
        assert_eq!(window_label(-1800), "30m");
        assert_eq!(window_label(1801), "3h");
        assert_eq!(window_label(5 * 3600), "1d");
        assert_eq!(window_label(2 * 86_400), "3d");
        assert_eq!(window_label(10 * 86_400), "14d");
        assert_eq!(window_label(40 * 86_400), "60d");
        assert_eq!(window_label(200 * 86_400), "1y");
        assert_eq!(window_label(5 * 365 * 86_400), "any");
    }

    #[test]
    fn occurred_validation() {
        let now = t("2026-12-15T12:00:00Z");
        let (at, p, z) = validate_occurred(
            Some(t("2023-02-13T10:00:00Z")),
            None,
            Some("Asia/Kolkata"),
            now,
        )
        .unwrap();
        assert_eq!(at, Some(t("2023-02-13T10:00:00Z")));
        assert_eq!((p.as_str(), z.as_deref()), ("minute", Some("Asia/Kolkata")));
        assert!(
            validate_occurred(Some(t("2026-12-20T00:00:00Z")), None, None, now).is_err(),
            "future"
        );
        assert!(
            validate_occurred(Some(t("1960-01-01T00:00:00Z")), None, None, now).is_err(),
            "before 1970"
        );
        assert!(
            validate_occurred(None, Some("decade"), None, now).is_err(),
            "bad precision"
        );
        assert!(
            validate_occurred(None, Some("month"), Some("a b"), now).is_err(),
            "bad zone"
        );
        // a few hours ahead is tolerated: phone clocks and zones drift
        assert!(validate_occurred(Some(t("2026-12-15T20:00:00Z")), None, None, now).is_ok());
    }

    #[test]
    fn time_hint_lifts_near_results_without_hiding_far_ones() {
        use crate::{
            items::{ItemSummary, SavedBy},
            search::{Match, SearchResult},
        };
        let mk = |n: u128, score: f64, seen: &str| SearchResult {
            item: ItemSummary {
                id: Uuid::from_u128(n),
                item_type: "note".into(),
                status: "ready".into(),
                extraction_status: None,
                title: None,
                source_domain: None,
                url: None,
                thumbnail_url: None,
                summary: None,
                tags: vec![],
                saved_by: SavedBy {
                    user_id: "u".into(),
                    display_name: "U".into(),
                },
                created_at: t("2026-12-01T00:00:00Z"),
                occurred_at: t(seen),
                occurred_precision: "day".into(),
                cluster: None,
            },
            score,
            matched: Match {
                kind: "chunk".into(),
                snippet: String::new(),
                chunk_id: None,
                image_id: None,
                start_ms: None,
            },
        };
        // far result scores slightly higher on meaning alone; near result should overtake it
        let mut v = vec![
            mk(1, 0.80, "2021-01-01T00:00:00Z"),
            mk(2, 0.70, "2023-03-10T00:00:00Z"),
        ];
        rerank_by_time(&mut v, t("2023-03-15T00:00:00Z"), 30.0);
        assert_eq!(
            v[0].item.id,
            Uuid::from_u128(2),
            "near-in-time result moves up"
        );
        assert_eq!(v.len(), 2, "nothing is dropped");
        // a much better meaning match still wins over a merely-near one
        let mut v = vec![
            mk(1, 0.95, "2021-01-01T00:00:00Z"),
            mk(2, 0.40, "2023-03-14T00:00:00Z"),
        ];
        rerank_by_time(&mut v, t("2023-03-15T00:00:00Z"), 30.0);
        assert_eq!(v[0].item.id, Uuid::from_u128(1));
    }

    #[test]
    fn zone_shape() {
        assert!(valid_zone_shape("America/Argentina/Buenos_Aires"));
        assert!(valid_zone_shape("Etc/GMT+5"));
        assert!(!valid_zone_shape("x'; drop table items; --"));
        assert!(!valid_zone_shape(""));
    }
}
