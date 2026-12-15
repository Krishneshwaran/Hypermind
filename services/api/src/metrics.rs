//! Prometheus metrics (docs/18 section 8.6): `GET /metrics`, protected by `Authorization: Bearer $METRICS_TOKEN`
//! (404 when the variable is not set). Request counters come from a middleware; business and queue gauges are read
//! from the database when scraped, so they are always current and need no background task.

use std::{
    fmt::Write,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use axum::{
    extract::{MatchedPath, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::AppState;

static REQ_2XX: AtomicU64 = AtomicU64::new(0);
static REQ_3XX: AtomicU64 = AtomicU64::new(0);
static REQ_4XX: AtomicU64 = AtomicU64::new(0);
static REQ_5XX: AtomicU64 = AtomicU64::new(0);
static LAT_MS_SUM: AtomicU64 = AtomicU64::new(0);
static LAT_COUNT: AtomicU64 = AtomicU64::new(0);
// Latency buckets in milliseconds (cumulative counts are computed when scraping).
const BUCKETS_MS: [u64; 8] = [10, 25, 50, 100, 250, 500, 1000, 5000];
static LAT_BUCKET: [AtomicU64; 9] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Middleware: counts every response by class and records its latency. Health checks and the scrape itself are skipped.
pub async fn track(req: Request, next: Next) -> Response {
    START.get_or_init(Instant::now);
    let skip = matches!(
        req.extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str),
        Some("/metrics" | "/healthz" | "/readyz")
    );
    let t0 = Instant::now();
    let res = next.run(req).await;
    if !skip {
        match res.status().as_u16() {
            200..=299 => REQ_2XX.fetch_add(1, Ordering::Relaxed),
            300..=399 => REQ_3XX.fetch_add(1, Ordering::Relaxed),
            400..=499 => REQ_4XX.fetch_add(1, Ordering::Relaxed),
            _ => REQ_5XX.fetch_add(1, Ordering::Relaxed),
        };
        let ms = t0.elapsed().as_millis() as u64;
        LAT_MS_SUM.fetch_add(ms, Ordering::Relaxed);
        LAT_COUNT.fetch_add(1, Ordering::Relaxed);
        LAT_BUCKET[BUCKETS_MS
            .iter()
            .position(|b| ms <= *b)
            .unwrap_or(BUCKETS_MS.len())]
        .fetch_add(1, Ordering::Relaxed);
    }
    res
}

fn gauge(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} gauge");
}

/// `GET /metrics`
pub async fn scrape(State(st): State<AppState>, headers: axum::http::HeaderMap) -> Response {
    let Ok(token) = std::env::var("METRICS_TOKEN") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let given = crate::sessions::bearer(&headers).unwrap_or("");
    if token.is_empty() || !crate::auth::constant_time_eq(given.as_bytes(), token.as_bytes()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut o = String::new();
    let _ = writeln!(
        o,
        "# HELP hypermind_http_requests_total Responses by status class.\n# TYPE hypermind_http_requests_total counter"
    );
    for (class, c) in [
        ("2xx", &REQ_2XX),
        ("3xx", &REQ_3XX),
        ("4xx", &REQ_4XX),
        ("5xx", &REQ_5XX),
    ] {
        let _ = writeln!(
            o,
            "hypermind_http_requests_total{{class=\"{class}\"}} {}",
            c.load(Ordering::Relaxed)
        );
    }
    let _ = writeln!(
        o,
        "# HELP hypermind_http_request_duration_seconds Request latency.\n# TYPE hypermind_http_request_duration_seconds histogram"
    );
    let mut cum = 0;
    for (i, b) in BUCKETS_MS.iter().enumerate() {
        cum += LAT_BUCKET[i].load(Ordering::Relaxed);
        let _ = writeln!(
            o,
            "hypermind_http_request_duration_seconds_bucket{{le=\"{}\"}} {cum}",
            *b as f64 / 1000.0
        );
    }
    cum += LAT_BUCKET[BUCKETS_MS.len()].load(Ordering::Relaxed);
    let _ = writeln!(
        o,
        "hypermind_http_request_duration_seconds_bucket{{le=\"+Inf\"}} {cum}"
    );
    let _ = writeln!(
        o,
        "hypermind_http_request_duration_seconds_sum {}",
        LAT_MS_SUM.load(Ordering::Relaxed) as f64 / 1000.0
    );
    let _ = writeln!(
        o,
        "hypermind_http_request_duration_seconds_count {}",
        LAT_COUNT.load(Ordering::Relaxed)
    );
    gauge(
        &mut o,
        "hypermind_uptime_seconds",
        "Seconds since the first request.",
    );
    let _ = writeln!(
        o,
        "hypermind_uptime_seconds {}",
        START.get().map_or(0, |s| s.elapsed().as_secs())
    );

    if let Ok(rows) =
        sqlx::query_as::<_, (String, i64)>("SELECT status::text, count(*) FROM items GROUP BY 1")
            .fetch_all(&st.db)
            .await
    {
        gauge(&mut o, "hypermind_items", "Items by processing status.");
        for (s, n) in rows {
            let _ = writeln!(o, "hypermind_items{{status=\"{s}\"}} {n}");
        }
    }
    if let Ok((age,)) = sqlx::query_as::<_, (Option<f64>,)>(
        "SELECT extract(epoch FROM now() - min(created_at))::float8 FROM items WHERE status IN ('queued','processing')",
    )
    .fetch_one(&st.db)
    .await
    {
        gauge(&mut o, "hypermind_queue_oldest_seconds", "Age of the oldest item waiting to be processed (0 = queue empty).");
        let _ = writeln!(o, "hypermind_queue_oldest_seconds {}", age.unwrap_or(0.0));
    }
    if let Ok((n,)) = sqlx::query_as::<_, (i64,)>("SELECT count(*) FROM items WHERE status = 'failed' AND updated_at > now() - interval '24 hours'").fetch_one(&st.db).await {
        gauge(&mut o, "hypermind_items_failed_24h", "Items that failed in the last 24 hours.");
        let _ = writeln!(o, "hypermind_items_failed_24h {n}");
    }
    if let Ok((n,)) = sqlx::query_as::<_, (i64,)>("SELECT count(*) FROM users")
        .fetch_one(&st.db)
        .await
    {
        gauge(&mut o, "hypermind_users", "Registered accounts.");
        let _ = writeln!(o, "hypermind_users {n}");
    }
    if crate::schema::level(&st).await.is_ok_and(|l| l >= 12)
        && let Ok(rows) = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT plan_id, status, count(*) FROM subscriptions GROUP BY 1, 2",
        )
        .fetch_all(&st.db)
        .await
    {
        gauge(
            &mut o,
            "hypermind_subscriptions",
            "Subscriptions by plan and status.",
        );
        for (p, s, n) in rows {
            let _ = writeln!(
                o,
                "hypermind_subscriptions{{plan=\"{p}\",status=\"{s}\"}} {n}"
            );
        }
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], o).into_response()
}
