//! "A mind of everything I see" (docs/17-roadmap.md): personal spaces, timeline, creators, topic
//! pages, recaps, resurfacing, spaced review, export, forget, bookmark import and forward-to email.
//! Everything is scoped to the caller's active team (space); most of it needs migration 0008.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{AuthUser, TeamCtx},
    error::ApiError,
    items::{CreateItem, ItemSummary, create_item_core, load_summaries},
    items_edit::forget_items,
    schema, settings,
};

async fn summaries_in_order(
    st: &AppState,
    team: Uuid,
    ids: &[Uuid],
) -> Result<Vec<ItemSummary>, ApiError> {
    let mut by_id: HashMap<Uuid, ItemSummary> = load_summaries(st, team, ids)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    Ok(ids.iter().filter_map(|i| by_id.remove(i)).collect())
}

// ------------------------------------------------------------------ personal space (17 section 7.1)

#[derive(Serialize)]
pub struct SpaceOut {
    id: Uuid,
    name: String,
    role: String,
    kind: String,
}

/// `POST /v1/spaces/personal`: the caller's private space, created on first use (D42: a personal
/// space is a team of one with kind `personal`; items are shared to teams by copying).
pub async fn personal_space(
    State(st): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 8).await?;
    let existing: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT t.id, t.name FROM teams t JOIN members m ON m.team_id = t.id
          WHERE t.kind = 'personal' AND m.user_id = $1 AND m.role = 'owner' ORDER BY t.created_at LIMIT 1",
    )
    .bind(&user.user_id)
    .fetch_optional(&st.db)
    .await?;
    let (id, name) = match existing {
        Some(v) => v,
        None => {
            let display: Option<(String,)> = sqlx::query_as(
                "SELECT display_name FROM members WHERE user_id = $1 ORDER BY joined_at LIMIT 1",
            )
            .bind(&user.user_id)
            .fetch_optional(&st.db)
            .await?;
            let display = display.map(|d| d.0).unwrap_or_else(|| "Me".into());
            let mut tx = st.db.begin().await?;
            let (id,): (Uuid,) = sqlx::query_as(
                "INSERT INTO teams (name, kind) VALUES ('My mind', 'personal') RETURNING id",
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO members (team_id, user_id, display_name, role) VALUES ($1, $2, $3, 'owner')")
                .bind(id)
                .bind(&user.user_id)
                .bind(&display)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            (id, "My mind".into())
        }
    };
    Ok(Json(
        json!({ "space": SpaceOut { id, name, role: "owner".into(), kind: "personal".into() } }),
    ))
}

// ------------------------------------------------------------------ creators and savers (17 section 4.4)

#[derive(Serialize, sqlx::FromRow)]
pub struct CreatorRow {
    creator: String,
    handle: Option<String>,
    count: i64,
    last_saved: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct SaverRow {
    user_id: String,
    display_name: Option<String>,
    count: i64,
    last_saved: DateTime<Utc>,
}

pub async fn people(State(st): State<AppState>, ctx: TeamCtx) -> Result<Json<Value>, ApiError> {
    let savers: Vec<SaverRow> = sqlx::query_as(
        "SELECT i.saved_by AS user_id, max(m.display_name) AS display_name, count(*) AS count, max(i.created_at) AS last_saved
           FROM items i LEFT JOIN members m ON m.team_id = i.team_id AND m.user_id = i.saved_by
          WHERE i.team_id = $1 GROUP BY i.saved_by ORDER BY count DESC",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    let creators: Vec<CreatorRow> = if schema::level(&st).await? >= 8 {
        sqlx::query_as(
            "SELECT coalesce(source_meta->>'creator', author, source_meta->>'creator_handle') AS creator,
                    max(source_meta->>'creator_handle') AS handle, count(*) AS count, max(created_at) AS last_saved
               FROM items WHERE team_id = $1 AND coalesce(source_meta->>'creator', author, source_meta->>'creator_handle') IS NOT NULL
              GROUP BY 1 ORDER BY count DESC, last_saved DESC LIMIT 200",
        )
        .bind(ctx.team_id)
        .fetch_all(&st.db)
        .await?
    } else {
        sqlx::query_as(
            "SELECT author AS creator, NULL::text AS handle, count(*) AS count, max(created_at) AS last_saved
               FROM items WHERE team_id = $1 AND author IS NOT NULL GROUP BY author ORDER BY count DESC LIMIT 200",
        )
        .bind(ctx.team_id)
        .fetch_all(&st.db)
        .await?
    };
    Ok(Json(json!({ "creators": creators, "savers": savers })))
}

// ------------------------------------------------------------------ topic pages and recaps (17 sections 4.5, 5.1)

#[derive(Deserialize)]
struct SourceRef {
    n: usize,
    item_id: Uuid,
}

async fn resolve_sources(
    st: &AppState,
    team: Uuid,
    sources: &Value,
) -> Result<Vec<Value>, ApiError> {
    let refs: Vec<SourceRef> = serde_json::from_value(sources.clone()).unwrap_or_default();
    let ids: Vec<Uuid> = refs.iter().map(|r| r.item_id).collect();
    let mut by_id: HashMap<Uuid, ItemSummary> = load_summaries(st, team, &ids)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    Ok(refs
        .into_iter()
        .filter_map(|r| Some(json!({ "n": r.n, "item": by_id.remove(&r.item_id)? })))
        .collect())
}

#[derive(Serialize, sqlx::FromRow)]
pub struct TopicRow {
    id: Uuid,
    title: String,
    item_count: i32,
    updated_at: DateTime<Utc>,
    cluster_id: Option<Uuid>,
}

pub async fn topics(State(st): State<AppState>, ctx: TeamCtx) -> Result<Json<Value>, ApiError> {
    if schema::level(&st).await? < 8 {
        return Ok(Json(json!({ "topics": [] })));
    }
    let rows: Vec<TopicRow> = sqlx::query_as(
        "SELECT id, title, item_count, updated_at, cluster_id FROM topic_pages WHERE team_id = $1
          ORDER BY item_count DESC, updated_at DESC",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({ "topics": rows })))
}

pub async fn topic(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 8).await?;
    let row: Option<(String, String, Value, i32, DateTime<Utc>)> = sqlx::query_as(
        "SELECT title, body, sources, item_count, updated_at FROM topic_pages WHERE id = $1 AND team_id = $2",
    )
    .bind(id)
    .bind(ctx.team_id)
    .fetch_optional(&st.db)
    .await?;
    let (title, body, sources, item_count, updated_at) = row.ok_or_else(ApiError::not_found)?;
    let sources = resolve_sources(&st, ctx.team_id, &sources).await?;
    Ok(Json(
        json!({ "topic": { "id": id, "title": title, "body": body, "item_count": item_count,
                               "updated_at": updated_at, "sources": sources } }),
    ))
}

type RecapRow = (Uuid, DateTime<Utc>, DateTime<Utc>, String, Value);

#[derive(Deserialize)]
pub struct RecapParams {
    period: Option<String>,
    limit: Option<i64>,
}

pub async fn recaps(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<RecapParams>,
) -> Result<Json<Value>, ApiError> {
    if schema::level(&st).await? < 8 {
        return Ok(Json(json!({ "recaps": [] })));
    }
    let period = p.period.unwrap_or_else(|| "week".into());
    if !["day", "week"].contains(&period.as_str()) {
        return Err(ApiError::invalid("period must be day or week"));
    }
    let rows: Vec<RecapRow> = sqlx::query_as(
        "SELECT id, period_start, period_end, body, sources FROM recaps WHERE team_id = $1 AND period = $2
          ORDER BY period_start DESC LIMIT $3",
    )
    .bind(ctx.team_id)
    .bind(&period)
    .bind(p.limit.unwrap_or(6).clamp(1, 30))
    .fetch_all(&st.db)
    .await?;
    let mut out = Vec::new();
    for (id, start, end, body, sources) in rows {
        let sources = resolve_sources(&st, ctx.team_id, &sources).await?;
        out.push(json!({ "id": id, "period": period, "period_start": start, "period_end": end, "body": body, "sources": sources }));
    }
    Ok(Json(json!({ "recaps": out })))
}

// ------------------------------------------------------------------ resurface (17 section 5.2)

pub async fn resurface(State(st): State<AppState>, ctx: TeamCtx) -> Result<Json<Value>, ApiError> {
    let ids = |rows: Vec<(Uuid,)>| rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    // Same calendar day in earlier months and years.
    let on_this_day = ids(sqlx::query_as(
        "SELECT id FROM items WHERE team_id = $1 AND status = 'ready'
            AND extract(day FROM created_at) = extract(day FROM now()) AND created_at < now() - interval '25 days'
          ORDER BY created_at DESC LIMIT 6",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?);
    let never_opened = if schema::level(&st).await? >= 8 {
        ids(sqlx::query_as(
            "SELECT id FROM items WHERE team_id = $1 AND saved_by = $2 AND status = 'ready' AND first_opened_at IS NULL
                AND created_at < now() - interval '3 days' ORDER BY random() LIMIT 6",
        )
        .bind(ctx.team_id)
        .bind(&ctx.user_id)
        .fetch_all(&st.db)
        .await?)
    } else {
        vec![]
    };
    let rediscover = ids(sqlx::query_as(
        "SELECT id FROM items WHERE team_id = $1 AND status = 'ready' AND created_at < now() - interval '30 days'
          ORDER BY random() LIMIT 6",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?);
    Ok(Json(json!({
        "on_this_day": summaries_in_order(&st, ctx.team_id, &on_this_day).await?,
        "never_opened": summaries_in_order(&st, ctx.team_id, &never_opened).await?,
        "rediscover": summaries_in_order(&st, ctx.team_id, &rediscover).await?,
    })))
}

// ------------------------------------------------------------------ spaced review (17 section 5.3, D40: SM-2)

/// SM-2 step: returns (interval days, ease, reps). Grade: again=0, hard=3, good=4, easy=5.
pub fn sm2(interval: f32, ease: f32, reps: i32, grade: u8) -> (f32, f32, i32) {
    let q = grade as f32;
    let ease = (ease + 0.1 - (5.0 - q) * (0.08 + (5.0 - q) * 0.02)).max(1.3);
    if grade < 3 {
        return (0.0, ease, 0); // again: show it later today
    }
    let interval = match reps {
        0 => 1.0,
        1 => 6.0,
        _ => (interval * ease).round(),
    };
    let interval = if grade == 5 { interval * 1.3 } else { interval };
    (interval.min(3650.0), ease, reps + 1)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct CardRow {
    id: Uuid,
    item_id: Uuid,
    question: String,
    answer: String,
    reps: i32,
    due_at: DateTime<Utc>,
}

pub async fn review_due(State(st): State<AppState>, ctx: TeamCtx) -> Result<Json<Value>, ApiError> {
    if schema::level(&st).await? < 8 {
        return Ok(Json(json!({ "cards": [], "due": 0, "total": 0 })));
    }
    let cards: Vec<CardRow> = sqlx::query_as(
        "SELECT id, item_id, question, answer, reps, due_at FROM review_cards
          WHERE team_id = $1 AND user_id = $2 AND due_at <= now() ORDER BY due_at LIMIT 30",
    )
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .fetch_all(&st.db)
    .await?;
    let (due, total): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE due_at <= now()), count(*) FROM review_cards WHERE team_id = $1 AND user_id = $2",
    )
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .fetch_one(&st.db)
    .await?;
    let ids: Vec<Uuid> = cards.iter().map(|c| c.item_id).collect();
    let mut by_id: HashMap<Uuid, ItemSummary> = load_summaries(&st, ctx.team_id, &ids)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let out: Vec<Value> = cards
        .into_iter()
        .map(|c| {
            let item = by_id.get(&c.item_id).map(|s| json!({ "id": s.id, "title": s.title, "type": s.item_type }));
            json!({ "id": c.id, "question": c.question, "answer": c.answer, "reps": c.reps, "due_at": c.due_at, "item": item })
        })
        .collect();
    by_id.clear();
    Ok(Json(json!({ "cards": out, "due": due, "total": total })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grade {
    grade: String,
}

pub async fn review_grade(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
    Json(g): Json<Grade>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 8).await?;
    let grade = match g.grade.as_str() {
        "again" => 0,
        "hard" => 3,
        "good" => 4,
        "easy" => 5,
        _ => return Err(ApiError::invalid("grade must be again, hard, good or easy")),
    };
    let row: Option<(f32, f32, i32)> = sqlx::query_as(
        "SELECT interval_days, ease, reps FROM review_cards WHERE id = $1 AND team_id = $2 AND user_id = $3",
    )
    .bind(id)
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .fetch_optional(&st.db)
    .await?;
    let (interval, ease, reps) = row.ok_or_else(ApiError::not_found)?;
    let (ni, ne, nr) = sm2(interval, ease, reps, grade);
    let minutes = if ni == 0.0 { 10.0 } else { ni * 24.0 * 60.0 };
    let (due,): (DateTime<Utc>,) = sqlx::query_as(
        "UPDATE review_cards SET interval_days = $4, ease = $5, reps = $6, due_at = now() + make_interval(mins => $7)
          WHERE id = $1 AND team_id = $2 AND user_id = $3 RETURNING due_at",
    )
    .bind(id)
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .bind(ni)
    .bind(ne)
    .bind(nr)
    .bind(minutes.round() as i32)
    .fetch_one(&st.db)
    .await?;
    Ok(Json(json!({ "due_at": due, "interval_days": ni })))
}

// ------------------------------------------------------------------ export (17 section 7.3)

#[derive(Deserialize)]
pub struct ExportParams {
    format: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ExportRow {
    id: Uuid,
    item_type: String,
    title: Option<String>,
    url: Option<String>,
    note: Option<String>,
    shared_text: Option<String>,
    tags: Vec<String>,
    author: Option<String>,
    summary: Option<String>,
    card: Option<Value>,
    created_at: DateTime<Utc>,
    published_at: Option<DateTime<Utc>>,
    saved_by: String,
}

#[derive(sqlx::FromRow)]
struct ExportChunk {
    item_id: Uuid,
    kind: String,
    heading: Option<String>,
    content: String,
    start_ms: Option<i32>,
}

fn clock(ms: i32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `GET /v1/export?format=json|markdown`: everything in the space. File links are signed for 15
/// minutes; download them right away.
pub async fn export(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<ExportParams>,
) -> Result<Response, ApiError> {
    let format = p.format.unwrap_or_else(|| "json".into());
    if !["json", "markdown"].contains(&format.as_str()) {
        return Err(ApiError::invalid("format must be json or markdown"));
    }
    let items: Vec<ExportRow> = sqlx::query_as(
        "SELECT id, type::text AS item_type, title, url, note, shared_text, tags, author, summary, card, created_at,
                published_at, saved_by FROM items WHERE team_id = $1 ORDER BY created_at",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    let chunks: Vec<ExportChunk> = sqlx::query_as(
        "SELECT item_id, kind::text AS kind, heading, content, start_ms FROM chunks
          WHERE team_id = $1 AND kind::text <> 'metadata' ORDER BY item_id, ord",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    let images: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "SELECT item_id, storage_key FROM images WHERE team_id = $1 ORDER BY item_id, frame_ms",
    )
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    let mut by_item: HashMap<Uuid, Vec<&ExportChunk>> = HashMap::new();
    for c in &chunks {
        by_item.entry(c.item_id).or_default().push(c);
    }
    let mut files: HashMap<Uuid, Vec<String>> = HashMap::new();
    for (item, key) in &images {
        if let Some(u) = key
            .as_deref()
            .and_then(|k| st.storage.as_ref()?.signed_get(k))
        {
            files.entry(*item).or_default().push(u);
        }
    }
    let stamp = Utc::now().format("%Y-%m-%d");
    if format == "markdown" {
        let mut md = format!("# HyperMind export ({stamp})\n\n{} items.\n\n", items.len());
        for it in &items {
            md += &format!(
                "---\n\n## {}\n\n",
                it.title
                    .as_deref()
                    .or(it.url.as_deref())
                    .unwrap_or("Untitled")
            );
            md += &format!(
                "- Type: {}\n- Saved: {}\n",
                it.item_type,
                it.created_at.format("%Y-%m-%d %H:%M UTC")
            );
            if let Some(u) = &it.url {
                md += &format!("- Source: <{u}>\n");
            }
            if let Some(a) = &it.author {
                md += &format!("- By: {a}\n");
            }
            if !it.tags.is_empty() {
                md += &format!(
                    "- Tags: {}\n",
                    it.tags
                        .iter()
                        .map(|t| format!("#{t}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            if let Some(n) = &it.note {
                md += &format!("\n> {}\n", n.replace('\n', "\n> "));
            }
            if let Some(s) = &it.summary {
                md += &format!("\n**Summary.** {s}\n");
            }
            md.push('\n');
            for c in by_item.get(&it.id).map(Vec::as_slice).unwrap_or(&[]) {
                let mut head = c.kind.clone();
                if let Some(h) = &c.heading {
                    head += &format!(" · {h}");
                }
                if let Some(ms) = c.start_ms {
                    head += &format!(" @ {}", clock(ms));
                }
                md += &format!("**[{head}]** {}\n\n", c.content);
            }
        }
        return Ok((
            [
                (
                    header::CONTENT_TYPE,
                    "text/markdown; charset=utf-8".to_string(),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"hypermind-{stamp}.md\""),
                ),
            ],
            md,
        )
            .into_response());
    }
    let out: Vec<Value> = items
        .iter()
        .map(|it| {
            json!({
                "id": it.id, "type": it.item_type, "title": it.title, "url": it.url, "note": it.note,
                "text": it.shared_text, "tags": it.tags, "author": it.author, "summary": it.summary, "card": it.card,
                "saved_by": it.saved_by, "created_at": it.created_at, "published_at": it.published_at,
                "passages": by_item.get(&it.id).map(|cs| cs.iter().map(|c| json!({
                    "kind": c.kind, "heading": c.heading, "start_ms": c.start_ms, "content": c.content
                })).collect::<Vec<_>>()).unwrap_or_default(),
                "files": files.get(&it.id).cloned().unwrap_or_default(),
            })
        })
        .collect();
    let body = json!({ "exported_at": Utc::now(), "team_id": ctx.team_id, "items": out });
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"hypermind-{stamp}.json\""),
            ),
        ],
        body.to_string(),
    )
        .into_response())
}

// ------------------------------------------------------------------ forget a time range (17 section 7.2)

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgetRange {
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    /// false = everyone's items (team owner only).
    #[serde(default = "yes")]
    only_mine: bool,
}

fn yes() -> bool {
    true
}

pub async fn forget_range(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Json(b): Json<ForgetRange>,
) -> Result<Json<Value>, ApiError> {
    if b.until <= b.since {
        return Err(ApiError::invalid("until must be after since"));
    }
    if !b.only_mine && !settings::is_owner(&st, &ctx).await? {
        return Err(ApiError::forbidden_msg(
            "only the team owner can forget everyone's items",
        ));
    }
    let ids: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT id FROM items WHERE team_id = $1 AND created_at >= $2 AND created_at < $3
            AND ($4 OR saved_by = $5) LIMIT 2000",
    )
    .bind(ctx.team_id)
    .bind(b.since)
    .bind(b.until)
    .bind(!b.only_mine)
    .bind(&ctx.user_id)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = ids.into_iter().map(|r| r.0).collect();
    let n = forget_items(&st, ctx.team_id, &ids).await?;
    Ok(Json(json!({ "deleted": n })))
}

// ------------------------------------------------------------------ bookmark import (17 section 3.6)

pub const MAX_IMPORT: usize = 2000;

/// Every http(s) URL in a Netscape bookmarks file, CSV export (Pocket, Raindrop, Reddit, X), JSON or
/// plain list, in order, without duplicates.
pub fn find_urls(content: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &content[i..];
        let start = if rest.starts_with("https://") || rest.starts_with("http://") {
            Some(i)
        } else {
            None
        };
        if let Some(s) = start {
            let end = content[s..]
                .find(|c: char| c.is_whitespace() || "\"'<>`,|]})".contains(c))
                .map(|e| s + e)
                .unwrap_or(content.len());
            let url = content[s..end]
                .trim_end_matches(['.', ';', ':', '!', '?'])
                .replace("&amp;", "&");
            if url.len() > 10 && url.len() <= 2000 && !out.contains(&url) {
                out.push(url);
            }
            i = end.max(i + 1);
        } else {
            i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
        }
    }
    out
}

/// When each link was bookmarked, from a Netscape bookmarks file (`<A HREF="..." ADD_DATE="1672531200">`, Unix seconds).
/// That is the best available "when I saw it" for an import (docs/18 section 4.2); other formats give none.
pub fn find_bookmark_dates(content: &str) -> std::collections::HashMap<String, DateTime<Utc>> {
    let lower = content.to_ascii_lowercase();
    let mut out = std::collections::HashMap::new();
    let mut from = 0;
    while let Some(p) = lower[from..].find("<a ") {
        let start = from + p;
        let end = lower[start..]
            .find('>')
            .map(|e| start + e)
            .unwrap_or(lower.len());
        let tag = &content[start..end];
        let tag_lower = &lower[start..end];
        let attr = |name: &str| -> Option<&str> {
            let key = format!("{name}=\"");
            let at = tag_lower.find(&key)? + key.len();
            let close = tag[at..].find('"')?;
            Some(&tag[at..at + close])
        };
        if let (Some(href), Some(secs)) = (attr("href"), attr("add_date"))
            && let Ok(secs) = secs.trim().parse::<i64>()
            && let Some(t) = DateTime::from_timestamp(secs, 0)
            && t.timestamp() > 631_152_000 // after 1990: some exporters write 0 or a placeholder
            && t <= Utc::now()
        {
            out.insert(href.replace("&amp;", "&"), t);
        }
        from = end.max(start + 3);
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportBody {
    content: String,
    #[serde(default)]
    tags: Vec<String>,
}

pub async fn import(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Json(b): Json<ImportBody>,
) -> Result<Json<Value>, ApiError> {
    if b.content.len() > 25 * 1024 * 1024 {
        return Err(ApiError::too_large("import files up to 25 MB"));
    }
    let found = crate::import_formats::parse_any(&b.content);
    if found.is_empty() {
        return Err(ApiError::invalid("no links found in this file"));
    }
    let (mut created, mut duplicates, mut invalid, mut dated) = (0, 0, 0, 0);
    // Saved / watched times become the time the person saw each link; only possible from migration 0009 on.
    let with_times = crate::schema::level(&st).await? >= 9;
    let mut stopped_by_quota = None;
    for f in found.iter().take(MAX_IMPORT) {
        let seen = f.when.filter(|_| with_times);
        let res = create_item_core(
            &st,
            ctx.team_id,
            &ctx.user_id,
            CreateItem {
                url: Some(f.url.clone()),
                tags: b.tags.clone(),
                occurred_at: seen,
                occurred_precision: seen.map(|_| f.precision.to_string()),
                ..Default::default()
            },
        )
        .await;
        match res {
            Ok(_) => {
                created += 1;
                dated += seen.is_some() as i32;
            }
            Err(e) if e.code() == "duplicate" => duplicates += 1,
            Err(e) if e.code() == "invalid_request" => invalid += 1,
            // The plan's monthly limit: stop here and say how many went in, rather than failing the whole file.
            Err(e) if e.code() == "quota_exceeded" => {
                stopped_by_quota = Some(e.message().to_string());
                break;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(Json(json!({
        "found": found.len(), "created": created, "with_times": dated, "duplicates": duplicates, "invalid": invalid,
        "skipped": found.len().saturating_sub(MAX_IMPORT.min(created as usize + duplicates as usize + invalid as usize)),
        "stopped_by_quota": stopped_by_quota,
    })))
}

// ------------------------------------------------------------------ forward-to email (17 section 3.5)

fn random_token() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    (0..32)
        .map(|_| {
            let i = rng.random_range(0..36u8);
            (if i < 10 { b'0' + i } else { b'a' + i - 10 }) as char
        })
        .collect()
}

/// `GET /v1/inbound`: the caller's forward-to address in this space (created on first use).
pub async fn inbound_address(
    State(st): State<AppState>,
    ctx: TeamCtx,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 8).await?;
    let existing: Option<(String,)> =
        sqlx::query_as("SELECT token FROM inbound_addresses WHERE team_id = $1 AND user_id = $2")
            .bind(ctx.team_id)
            .bind(&ctx.user_id)
            .fetch_optional(&st.db)
            .await?;
    let token = match existing {
        Some((t,)) => t,
        None => {
            let t = random_token();
            sqlx::query(
                "INSERT INTO inbound_addresses (token, team_id, user_id) VALUES ($1, $2, $3)",
            )
            .bind(&t)
            .bind(ctx.team_id)
            .bind(&ctx.user_id)
            .execute(&st.db)
            .await?;
            t
        }
    };
    let domain = std::env::var("INBOUND_EMAIL_DOMAIN")
        .ok()
        .filter(|d| !d.is_empty());
    Ok(Json(json!({
        "address": domain.as_ref().map(|d| format!("save+{token}@{d}")),
        "configured": domain.is_some() && std::env::var("INBOUND_EMAIL_SECRET").is_ok_and(|s| s.len() >= 32),
    })))
}

#[derive(Deserialize)]
pub struct InboundEmail {
    to: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    text: String,
}

/// Token from `save+<token>@domain` (also accepts a list of recipients).
pub fn token_from_address(to: &str) -> Option<String> {
    to.split([',', ';', ' ', '<', '>'])
        .filter_map(|a| a.trim().strip_prefix("save+"))
        .filter_map(|a| a.split('@').next())
        .find(|t| t.len() >= 24 && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_lowercase)
}

/// `POST /v1/inbound/email`: called by the mail provider's webhook (Cloudflare Email Workers,
/// Postmark, ...), authenticated with `X-Inbound-Secret` = INBOUND_EMAIL_SECRET.
pub async fn inbound_email(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(m): Json<InboundEmail>,
) -> Result<StatusCode, ApiError> {
    let secret = std::env::var("INBOUND_EMAIL_SECRET").unwrap_or_default();
    let sent = headers
        .get("x-inbound-secret")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if secret.len() < 32 || !crate::auth::constant_time_eq(sent.as_bytes(), secret.as_bytes()) {
        return Err(ApiError::unauthenticated());
    }
    schema::require(&st, 8).await?;
    let token = token_from_address(&m.to).ok_or_else(ApiError::not_found)?;
    let owner: Option<(Uuid, String)> =
        sqlx::query_as("SELECT team_id, user_id FROM inbound_addresses WHERE token = $1")
            .bind(&token)
            .fetch_optional(&st.db)
            .await?;
    let (team, user) = owner.ok_or_else(ApiError::not_found)?;
    let body: String = format!("{}\n\n{}", m.subject.trim(), m.text.trim())
        .chars()
        .take(100_000)
        .collect();
    if body.trim().is_empty() {
        return Err(ApiError::invalid("empty email"));
    }
    create_item_core(
        &st,
        team,
        &user,
        CreateItem {
            url: None,
            upload_id: None,
            text: Some(body),
            shared_text: None,
            note: None,
            tags: vec!["email".into()],
            type_hint: None,
            collection_id: None,
            ..Default::default()
        },
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

#[cfg(test)]
mod tests {
    #[test]
    fn bookmark_dates_are_read_from_netscape_files() {
        let html = r#"<DL><p><DT><A HREF="https://example.com/a?x=1&amp;y=2" ADD_DATE="1676268600" ICON="x">A</A>
            <DT><A HREF="https://example.com/b" ADD_DATE="0">B</A><DT><a href="https://example.com/c">C</a>"#;
        let d = super::find_bookmark_dates(html);
        assert_eq!(
            d.get("https://example.com/a?x=1&y=2")
                .map(|t| t.timestamp()),
            Some(1_676_268_600)
        );
        assert!(
            !d.contains_key("https://example.com/b"),
            "a zero date is a placeholder"
        );
        assert!(!d.contains_key("https://example.com/c"), "no date given");
    }

    use super::*;

    #[test]
    fn finds_urls_in_exports() {
        let html = r#"<DT><A HREF="https://a.dev/x?a=1&amp;b=2" ADD_DATE="1">A</A><DT><A HREF="https://b.io">B</A>"#;
        assert_eq!(
            find_urls(html),
            vec!["https://a.dev/x?a=1&b=2", "https://b.io"]
        );
        let csv =
            "title,url,time\nX,https://c.com/p,1\nY,\"https://d.com/q\",2\nX,https://c.com/p,3";
        assert_eq!(find_urls(csv), vec!["https://c.com/p", "https://d.com/q"]);
        assert_eq!(
            find_urls("see https://e.org/a. and ftp://no"),
            vec!["https://e.org/a"]
        );
        assert!(find_urls("नमस्ते no links").is_empty());
    }

    #[test]
    fn sm2_schedules() {
        let (i, e, r) = sm2(0.0, 2.5, 0, 4);
        assert_eq!((i, r), (1.0, 1));
        assert!((e - 2.5).abs() < 1e-6);
        let (i, _, r) = sm2(1.0, 2.5, 1, 4);
        assert_eq!((i, r), (6.0, 2));
        let (i, _, r) = sm2(6.0, 2.5, 2, 4);
        assert_eq!((i, r), (15.0, 3));
        let (i, e, r) = sm2(15.0, 2.5, 3, 0);
        assert_eq!((i, r), (0.0, 0));
        assert!((1.3..2.5).contains(&e));
    }

    #[test]
    fn inbound_tokens() {
        let t = "a".repeat(24);
        assert_eq!(
            token_from_address(&format!("Me <save+{t}@in.example>")),
            Some(t.clone())
        );
        assert_eq!(token_from_address("save+short@in.example"), None);
        assert_eq!(token_from_address("other@in.example"), None);
        assert_eq!(random_token().len(), 32);
    }
}
