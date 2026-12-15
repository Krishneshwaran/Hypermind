//! `GET /v1/search`: hybrid search in Qdrant, then load matches from Neon
//! (docs/architecture/03-data-model.md section 5).

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::DateTime;
use qdrant_client::qdrant::{
    Condition, Filter, Fusion, PayloadIncludeSelector, PrefetchQueryBuilder, Query as QQuery,
    QueryPointsBuilder, Range, ScoredPoint, point_id::PointIdOptions,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    auth::TeamCtx,
    error::ApiError,
    items::{ItemSummary, load_summaries},
};

/// Qdrant collection names. `QDRANT_COLLECTION_SUFFIX` lets dev, staging and test environments share one
/// cluster without touching each other's data (docs/18 section 8.6).
fn collection(base: &str) -> &'static str {
    static SUFFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let suffix =
        SUFFIX.get_or_init(|| std::env::var("QDRANT_COLLECTION_SUFFIX").unwrap_or_default());
    // Leaked once per name: three short strings for the life of the process.
    Box::leak(format!("{base}{suffix}").into_boxed_str())
}
pub fn chunks() -> &'static str {
    static V: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    V.get_or_init(|| collection("chunks_v1"))
}
pub fn images() -> &'static str {
    static V: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    V.get_or_init(|| collection("images_v1"))
}
pub fn items() -> &'static str {
    static V: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    V.get_or_init(|| collection("items_v1"))
}
pub const ITEM_TYPES: &[&str] = &[
    "reel",
    "video",
    "social_post",
    "article",
    "docs",
    "skill",
    "ui_reference",
    "repo",
    "document",
    "page",
    "unknown",
    "audio",
    "note",
    "snippet",
];
const RRF_K: f64 = 60.0;
/// SigLIP text-to-frame cosine, measured on team root 2026-12-03: frames that match the query
/// scored 0.09-0.12, unrelated frames 0.02-0.07. Without a floor every query returned reel frames.
const MIN_IMAGE_SIMILARITY: f32 = 0.08;
const PREFETCH: u64 = 50;
const MAX_Q: usize = 500;

#[derive(Deserialize)]
pub struct SearchParams {
    q: String,
    mode: Option<String>,
    types: Option<String>,
    saved_by: Option<String>,
    since: Option<String>,
    until: Option<String>,
    creator: Option<String>,
    hashtag: Option<String>,
    limit: Option<u64>,
    /// A moment (RFC 3339) the memory is roughly from: results seen close to it rank higher, none are hidden
    /// (docs/18 section 4.3).
    near: Option<String>,
    /// How wide "close" is, in days (default 30).
    near_days: Option<f64>,
}

#[derive(Serialize)]
pub struct Match {
    pub kind: String,
    pub snippet: String,
    pub chunk_id: Option<i64>,
    pub image_id: Option<Uuid>,
    pub start_ms: Option<i64>,
}

#[derive(Serialize)]
pub struct SearchResult {
    pub item: ItemSummary,
    pub score: f64,
    #[serde(rename = "match")]
    pub matched: Match,
}

#[derive(Serialize)]
pub struct SearchResponse {
    results: Vec<SearchResult>,
}

/// Best hit of one item in one result list.
#[derive(Clone)]
struct Hit {
    item_id: Uuid,
    chunk_id: Option<i64>,
    image_id: Option<Uuid>,
    kind: String,
    start_ms: Option<i64>,
}

/// Every Qdrant query goes through this filter, which always contains the team (12 section 2).
fn team_filter(team: Uuid, sq: &SearchQuery) -> Filter {
    let mut must = vec![Condition::matches("team_id", team.to_string())];
    if !sq.types.is_empty() {
        must.push(Condition::matches("item_type", sq.types.to_vec()));
    }
    if let Some(u) = &sq.saved_by {
        must.push(Condition::matches("saved_by", u.to_string()));
    }
    if sq.since.is_some() || sq.until.is_some() {
        must.push(Condition::range(
            "created_ts",
            Range {
                gte: sq.since.map(|t| t as f64),
                lt: sq.until.map(|t| t as f64),
                ..Default::default()
            },
        ));
    }
    // Reel / audio details copied to points by the worker (docs/16 section 8).
    if let Some(c) = &sq.creator {
        must.push(Condition::matches(
            "creator",
            c.trim_start_matches('@').to_lowercase(),
        ));
    }
    if let Some(h) = &sq.hashtag {
        must.push(Condition::matches(
            "hashtags",
            h.trim_start_matches('#').to_lowercase(),
        ));
    }
    if !sq.item_ids.is_empty() {
        must.push(Condition::matches(
            "item_id",
            sq.item_ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
        ));
    }
    Filter::must(must)
}

fn payload_str(p: &ScoredPoint, key: &str) -> Option<String> {
    p.payload
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn payload_int(p: &ScoredPoint, key: &str) -> Option<i64> {
    p.payload.get(key).and_then(|v| v.as_integer())
}

/// First (best) hit per item, in score order.
fn best_per_item(points: &[ScoredPoint], image: bool) -> Vec<(Hit, f64)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in points {
        let Some(item_id) = payload_str(p, "item_id").and_then(|s| Uuid::parse_str(&s).ok()) else {
            continue;
        };
        if !seen.insert(item_id) {
            continue;
        }
        let id = p.id.as_ref().and_then(|i| i.point_id_options.clone());
        let (chunk_id, image_id) = match id {
            Some(PointIdOptions::Num(n)) if !image => (i64::try_from(n).ok(), None),
            Some(PointIdOptions::Uuid(u)) if image => (None, Uuid::parse_str(&u).ok()),
            _ => continue,
        };
        let kind = if image {
            "image".to_string()
        } else {
            payload_str(p, "kind").unwrap_or_else(|| "body".into())
        };
        let start_ms = if image {
            payload_int(p, "frame_ms")
        } else {
            payload_int(p, "start_ms")
        };
        out.push((
            Hit {
                item_id,
                chunk_id,
                image_id,
                kind,
                start_ms,
            },
            p.score as f64,
        ));
    }
    out
}

/// Reciprocal Rank Fusion over per-item lists, k = 60 (same formula as Qdrant's RRF).
fn fuse(lists: &[Vec<(Hit, f64)>]) -> Vec<(Hit, f64)> {
    let mut scores: HashMap<Uuid, (Hit, f64)> = HashMap::new();
    for list in lists {
        for (rank, (hit, _)) in list.iter().enumerate() {
            let add = 1.0 / (RRF_K + rank as f64 + 1.0);
            scores
                .entry(hit.item_id)
                .and_modify(|e| e.1 += add)
                .or_insert((hit.clone(), add));
        }
    }
    let mut v: Vec<_> = scores.into_values().collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

pub async fn search(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<SearchParams>,
) -> Result<Json<SearchResponse>, ApiError> {
    let q = p.q.trim();
    if q.is_empty() || q.chars().count() > MAX_Q {
        return Err(ApiError::invalid("q must be 1-500 characters"));
    }
    let mode = p.mode.as_deref().unwrap_or("all");
    let (use_text, use_image) = match mode {
        "all" => (true, true),
        "text" => (true, false),
        "image" => (false, true),
        _ => return Err(ApiError::invalid("mode must be all, text or image")),
    };
    let limit = p.limit.unwrap_or(20);
    if !(1..=50).contains(&limit) {
        return Err(ApiError::invalid("limit must be 1-50"));
    }
    let types: Vec<String> = p
        .types
        .as_deref()
        .map(|t| {
            t.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if types.iter().any(|t| !ITEM_TYPES.contains(&t.as_str())) {
        return Err(ApiError::invalid("unknown item type in types"));
    }
    let since = match p.since.as_deref() {
        Some(s) => Some(
            DateTime::parse_from_rfc3339(s)
                .map_err(|_| ApiError::invalid("since must be an ISO 8601 timestamp"))?
                .timestamp(),
        ),
        None => None,
    };
    let until = match p.until.as_deref() {
        Some(s) => Some(
            DateTime::parse_from_rfc3339(s)
                .map_err(|_| ApiError::invalid("until must be an ISO 8601 timestamp"))?
                .timestamp(),
        ),
        None => None,
    };
    let near = match p.near.as_deref() {
        Some(s) => Some(
            DateTime::parse_from_rfc3339(s)
                .map_err(|_| ApiError::invalid("near must be an ISO 8601 timestamp"))?
                .with_timezone(&chrono::Utc),
        ),
        None => None,
    };
    let near_days = p.near_days.unwrap_or(30.0);
    if !(0.01..=3650.0).contains(&near_days) {
        return Err(ApiError::invalid("near_days must be between 0.01 and 3650"));
    }
    // With a time hint, fetch a wider candidate list, re-rank by time, then cut to the asked size.
    let wanted = limit;
    let limit = if near.is_some() {
        (limit * 4).min(100)
    } else {
        limit
    };
    let mut results = search_core(
        &st,
        ctx.team_id,
        &SearchQuery {
            q: q.to_string(),
            text: use_text,
            image: use_image,
            types,
            saved_by: p.saved_by,
            since,
            until,
            creator: p.creator.filter(|c| !c.trim().is_empty()),
            hashtag: p.hashtag.filter(|h| !h.trim().is_empty()),
            limit,
            min_similarity: None,
            keyword: true,
            ..Default::default()
        },
    )
    .await?;
    if let Some(at) = near {
        crate::timeline::rerank_by_time(&mut results, at, near_days);
        results.truncate(wanted as usize);
    }
    Ok(Json(SearchResponse { results }))
}

/// Parameters of one search after validation (shared by REST, Ask and MCP).
#[derive(Default, Clone)]
pub struct SearchQuery {
    pub q: String,
    pub text: bool,
    pub image: bool,
    pub types: Vec<String>,
    pub saved_by: Option<String>,
    pub since: Option<i64>,
    /// Saved before (unix seconds).
    pub until: Option<i64>,
    pub creator: Option<String>,
    pub hashtag: Option<String>,
    /// Only these items (Ask on a selection: compare, outputs).
    pub item_ids: Vec<Uuid>,
    pub limit: u64,
    /// Minimum cosine similarity for the dense (meaning) prefetch. None = no minimum.
    pub min_similarity: Option<f32>,
    /// Also run the BM25 keyword prefetch (true for normal search).
    pub keyword: bool,
}

/// Hybrid search for one team: Qdrant (always team-filtered), then Neon by id and team.
pub async fn search_core(
    st: &AppState,
    team: Uuid,
    sq: &SearchQuery,
) -> Result<Vec<SearchResult>, ApiError> {
    let filter = team_filter(team, sq);
    let (q, use_text, use_image, limit) = (sq.q.as_str(), sq.text, sq.image, sq.limit);

    let t0 = std::time::Instant::now();
    let vectors = st
        .worker
        .embed_query(q, use_text, use_image)
        .await
        .map_err(ApiError::internal)?;
    let t_embed = t0.elapsed();

    // Text and image searches are independent: run them in parallel (each is a network round trip).
    let text_query = async {
        let Some(v) = vectors.text else {
            return Ok::<_, ApiError>(None);
        };
        let res = st
            .qdrant
            .query(
                {
                    let dense = PrefetchQueryBuilder::default()
                        .query(v)
                        .using("text")
                        .filter(filter.clone())
                        .limit(PREFETCH);
                    let dense = match sq.min_similarity {
                        Some(m) => dense.score_threshold(m),
                        None => dense,
                    };
                    let b = QueryPointsBuilder::new(chunks()).add_prefetch(dense);
                    if sq.keyword {
                        b.add_prefetch(
                            PrefetchQueryBuilder::default()
                                .query(QQuery::new_text(q))
                                .using("text")
                                .filter(filter.clone())
                                .limit(PREFETCH),
                        )
                    } else {
                        b
                    }
                }
                .query(Fusion::Rrf)
                .filter(filter.clone())
                .limit(100)
                .with_payload(PayloadIncludeSelector::from(vec![
                    "item_id".to_string(),
                    "kind".to_string(),
                    "start_ms".to_string(),
                ])),
            )
            .await
            .map_err(ApiError::internal)?;
        Ok(Some(best_per_item(&res.result, false)))
    };
    let image_query = async {
        let Some(v) = vectors.image_text else {
            return Ok::<_, ApiError>(None);
        };
        let res = st
            .qdrant
            .query(
                QueryPointsBuilder::new(images())
                    .query(v)
                    .using("image")
                    .filter(filter.clone())
                    .score_threshold(MIN_IMAGE_SIMILARITY)
                    .limit(PREFETCH)
                    .with_payload(PayloadIncludeSelector::from(vec![
                        "item_id".to_string(),
                        "frame_ms".to_string(),
                    ])),
            )
            .await
            .map_err(ApiError::internal)?;
        Ok(Some(best_per_item(&res.result, true)))
    };
    let (text_hits, image_hits) = tokio::try_join!(text_query, image_query)?;
    let t_qdrant = t0.elapsed() - t_embed;
    let mut lists: Vec<Vec<(Hit, f64)>> = [text_hits, image_hits]
        .into_iter()
        .flatten()
        .filter(|l| !l.is_empty())
        .collect();
    if lists.is_empty() {
        return Ok(vec![]);
    }
    let ranked: Vec<(Hit, f64)> = if lists.len() == 1 {
        lists.pop().unwrap()
    } else {
        fuse(&lists)
    };
    let ranked: Vec<(Hit, f64)> = ranked.into_iter().take(limit as usize).collect();

    // Load from Neon, again filtered by team (a Qdrant mistake cannot leak another team's rows).
    let ids: Vec<Uuid> = ranked.iter().map(|(h, _)| h.item_id).collect();
    let chunk_ids: Vec<i64> = ranked.iter().filter_map(|(h, _)| h.chunk_id).collect();
    let image_ids: Vec<Uuid> = ranked.iter().filter_map(|(h, _)| h.image_id).collect();
    let snippets_q = async {
        sqlx::query_as::<_, (i64, String)>(
            "SELECT id, left(content, 300) FROM chunks WHERE team_id = $1 AND id = ANY($2)",
        )
        .bind(team)
        .bind(&chunk_ids)
        .fetch_all(&st.db)
        .await
        .map_err(ApiError::from)
    };
    let images_q = async {
        if image_ids.is_empty() {
            return Ok(vec![]);
        }
        sqlx::query_as::<_, (Uuid, Option<String>, Option<String>)>(
            "SELECT id, ocr_text, description FROM images WHERE team_id = $1 AND id = ANY($2)",
        )
        .bind(team)
        .bind(&image_ids)
        .fetch_all(&st.db)
        .await
        .map_err(ApiError::from)
    };
    // Load from Neon, again filtered by team (a Qdrant mistake cannot leak another team's rows).
    let (summaries, snippets, images) =
        tokio::try_join!(load_summaries(st, team, &ids), snippets_q, images_q)?;
    tracing::debug!(
        embed_ms = t_embed.as_millis() as u64,
        qdrant_ms = t_qdrant.as_millis() as u64,
        neon_ms = (t0.elapsed() - t_embed - t_qdrant).as_millis() as u64,
        "search timing"
    );
    let mut summaries: HashMap<Uuid, ItemSummary> =
        summaries.into_iter().map(|s| (s.id, s)).collect();
    let snippets: HashMap<i64, String> = snippets.into_iter().collect();
    let image_text: HashMap<Uuid, String> = images
        .into_iter()
        .map(|(id, ocr, desc)| {
            (
                id,
                desc.or(ocr).unwrap_or_default().chars().take(300).collect(),
            )
        })
        .collect();
    let results: Vec<SearchResult> = ranked
        .into_iter()
        .filter_map(|(hit, score)| -> Option<SearchResult> {
            let item = summaries.remove(&hit.item_id)?; // skip if the item was deleted meanwhile
            let snippet = match (hit.chunk_id, hit.image_id) {
                (Some(c), _) => snippets.get(&c).cloned().unwrap_or_default(),
                (_, Some(i)) => image_text.get(&i).cloned().unwrap_or_default(),
                _ => String::new(),
            };
            Some(SearchResult {
                item,
                score,
                matched: Match {
                    kind: hit.kind,
                    snippet,
                    chunk_id: hit.chunk_id,
                    image_id: hit.image_id,
                    start_ms: hit.start_ms,
                },
            })
        })
        .collect();
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(n: u128) -> Hit {
        Hit {
            item_id: Uuid::from_u128(n),
            chunk_id: Some(n as i64),
            image_id: None,
            kind: "body".into(),
            start_ms: None,
        }
    }

    #[test]
    fn rrf_prefers_items_found_by_both_lists() {
        let text = vec![(hit(1), 0.0), (hit(2), 0.0)];
        let image = vec![(hit(2), 0.0), (hit(3), 0.0)];
        let fused = fuse(&[text, image]);
        assert_eq!(fused[0].0.item_id, Uuid::from_u128(2));
        assert!((fused[0].1 - (1.0 / 62.0 + 1.0 / 61.0)).abs() < 1e-12);
        assert_eq!(fused.len(), 3);
    }

    #[test]
    fn team_filter_always_has_team_condition() {
        let f = team_filter(Uuid::nil(), &SearchQuery::default());
        assert_eq!(f.must.len(), 1);
        let sq = SearchQuery {
            types: vec!["docs".into()],
            saved_by: Some("u".into()),
            since: Some(1),
            until: Some(2),
            creator: Some("@DevGuy".into()),
            hashtag: Some("#CSS".into()),
            item_ids: vec![Uuid::nil()],
            ..Default::default()
        };
        assert_eq!(team_filter(Uuid::nil(), &sq).must.len(), 7);
    }
}
