//! Recall by vague memory (docs/18-saas-plan.md section 5): "black screen with a countdown, about 3 months ago".
//!
//! A person remembers a picture, a rough time and a kind of thing, not the words. This module reads those clues
//! out of the question, then ranks with all of them together:
//! - meaning + keywords (the normal hybrid search),
//! - what the frames look like (dark screen, red background, countdown ... from migration 0010),
//! - when it was seen (a soft time hint that never hides anything),
//! - what kind of item it is (a soft hint: "reel", "screenshot", ...).
//!
//! Every result says why it matched, so the person can tell a good guess from a lucky one.
//!
//! The visual tag names are a contract with the worker (`services/worker/src/hypermind_worker/visual.py`).

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    AppState,
    auth::TeamCtx,
    error::ApiError,
    items::load_summaries,
    schema,
    search::{Match, SearchQuery, SearchResult, search_core},
};

#[derive(Debug, Clone, PartialEq)]
pub struct TimeHint {
    pub center: DateTime<Utc>,
    pub spread_days: f64,
    /// The words that were read as a time, e.g. "3 months ago".
    pub phrase: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Hints {
    /// The question without the time words (the visual words stay: the frame captions contain them).
    pub query: String,
    pub visual: Vec<&'static str>,
    pub time: Option<TimeHint>,
    pub types: Vec<&'static str>,
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const COLOURS: [(&str, &str); 8] = [
    ("red", "colour_red"),
    ("orange", "colour_orange"),
    ("yellow", "colour_yellow"),
    ("green", "colour_green"),
    ("blue", "colour_blue"),
    ("purple", "colour_purple"),
    ("violet", "colour_purple"),
    ("pink", "colour_pink"),
];
const SCREENISH: [&str; 7] = [
    "screen",
    "background",
    "slide",
    "frame",
    "page",
    "card",
    "backdrop",
];
const PREPOSITIONS: [&str; 7] = ["in", "on", "around", "during", "from", "about", "early"];

fn tokens(q: &str) -> Vec<String> {
    q.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn word_number(w: &str) -> Option<u32> {
    match w {
        "a" | "an" | "one" => Some(1),
        "two" | "couple" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        other => other.parse().ok().filter(|n| (1..=1000).contains(n)),
    }
}

fn month_of(w: &str) -> Option<u32> {
    if w == "sept" {
        return Some(9);
    }
    MONTHS
        .iter()
        .position(|m| *m == w || (w.len() == 3 && m.starts_with(w)))
        .map(|i| i as u32 + 1)
}

fn at_noon(y: i32, m: u32, d: u32) -> Option<DateTime<Utc>> {
    NaiveDate::from_ymd_opt(y, m, d)?
        .and_hms_opt(12, 0, 0)
        .map(|n| Utc.from_utc_datetime(&n))
}

fn year_of(w: &str) -> Option<i32> {
    w.parse::<i32>()
        .ok()
        .filter(|y| (1990..=2100).contains(y) && w.len() == 4)
}

/// The most recent occurrence of a month that is not in the future (this month counts).
fn last_month_occurrence(month: u32, now: DateTime<Utc>) -> i32 {
    if month <= now.month() {
        now.year()
    } else {
        now.year() - 1
    }
}

/// Reads one time phrase out of the words. Returns the hint and the token range it used.
fn find_time(t: &[String], now: DateTime<Utc>) -> Option<(TimeHint, std::ops::Range<usize>)> {
    let hint = |center, spread_days, words: &[String]| TimeHint {
        center,
        spread_days,
        phrase: words.join(" "),
    };
    for i in 0..t.len() {
        let w = t[i].as_str();
        let next = t.get(i + 1).map(String::as_str);
        let after = t.get(i + 2).map(String::as_str);
        // "yesterday"
        if w == "yesterday" {
            return Some((hint(now - Duration::days(1), 1.5, &t[i..=i]), i..i + 1));
        }
        // "3 months ago", "a week ago", "two years ago"
        if let (Some(n), Some(unit), Some("ago")) = (word_number(w), next, after) {
            let days = match unit.trim_end_matches('s') {
                "day" => 1.0,
                "week" => 7.0,
                "month" => 30.4,
                "year" => 365.25,
                _ => 0.0,
            };
            if days > 0.0 {
                let center = now - Duration::seconds((n as f64 * days * 86_400.0) as i64);
                let spread = (0.35 * n as f64 * days).max(1.5);
                return Some((hint(center, spread, &t[i..i + 3]), i..i + 3));
            }
        }
        // "last week / month / year"
        if matches!(w, "last" | "past") {
            match next {
                Some("week") => {
                    return Some((hint(now - Duration::days(7), 5.0, &t[i..i + 2]), i..i + 2));
                }
                Some("month") => {
                    let (y, m) = if now.month() == 1 {
                        (now.year() - 1, 12)
                    } else {
                        (now.year(), now.month() - 1)
                    };
                    return at_noon(y, m, 15).map(|c| (hint(c, 16.0, &t[i..i + 2]), i..i + 2));
                }
                Some("year") => {
                    return at_noon(now.year() - 1, 7, 1)
                        .map(|c| (hint(c, 183.0, &t[i..i + 2]), i..i + 2));
                }
                _ => {}
            }
        }
        // "last summer", "in winter" (northern hemisphere)
        if matches!(w, "last" | "this" | "in" | "during") {
            let season = match next {
                Some("summer") => Some((7u32, 0i32)),
                Some("autumn") | Some("fall") => Some((10, 0)),
                Some("winter") => Some((1, 0)),
                Some("spring") => Some((4, 0)),
                _ => None,
            };
            if let Some((m, _)) = season {
                let y = last_month_occurrence(m, now);
                // "this summer" in summer is now; otherwise the most recent one
                if let Some(c) = at_noon(y, m, 15) {
                    return Some((hint(c, 50.0, &t[i..i + 2]), i..i + 2));
                }
            }
        }
        // "march 2023", "in march", "last march"
        if let Some(m) = month_of(w) {
            let prep = i > 0
                && (PREPOSITIONS.contains(&t[i - 1].as_str())
                    || matches!(t[i - 1].as_str(), "last" | "this"));
            let year = next.and_then(year_of);
            if year.is_some() || prep {
                let y = year.unwrap_or_else(|| last_month_occurrence(m, now));
                let start = if prep && i > 0 { i - 1 } else { i };
                let end = if year.is_some() { i + 2 } else { i + 1 };
                if let Some(c) = at_noon(y, m, 15) {
                    return Some((hint(c, 16.0, &t[start..end]), start..end));
                }
            }
        }
        // "in 2022", "2023"
        if let Some(y) = year_of(w) {
            let start = if i > 0 && PREPOSITIONS.contains(&t[i - 1].as_str()) {
                i - 1
            } else {
                i
            };
            return at_noon(y, 7, 1).map(|c| (hint(c, 183.0, &t[start..=i]), start..i + 1));
        }
    }
    None
}

fn has_phrase(joined: &str, phrase: &str) -> bool {
    // `joined` is " word word word "; phrases match whole words only.
    joined.contains(&format!(" {phrase} "))
}

fn find_visual(t: &[String]) -> Vec<&'static str> {
    let joined = format!(" {} ", t.join(" "));
    let mut out: Vec<&'static str> = Vec::new();
    let mut add = |tag: &'static str| {
        if !out.contains(&tag) {
            out.push(tag);
        }
    };
    for s in SCREENISH {
        for dark in ["black", "dark", "blank black"] {
            if has_phrase(&joined, &format!("{dark} {s}")) {
                add("dark_screen");
            }
        }
        for light in ["white", "bright", "light", "blank white"] {
            if has_phrase(&joined, &format!("{light} {s}")) {
                add("light_screen");
            }
        }
        for (name, tag) in COLOURS {
            if has_phrase(&joined, &format!("{name} {s}")) {
                add(tag);
            }
        }
    }
    for w in [
        "countdown",
        "timer",
        "stopwatch",
        "clock",
        "ticking",
        "count down",
    ] {
        if has_phrase(&joined, w) {
            add("timer");
        }
    }
    for p in [
        "big numbers",
        "large numbers",
        "huge numbers",
        "big digits",
        "digits",
    ] {
        if has_phrase(&joined, p) {
            add("numbers_only");
        }
    }
    for p in [
        "lots of text",
        "wall of text",
        "text heavy",
        "full of text",
        "a lot of text",
    ] {
        if has_phrase(&joined, p) {
            add("text_heavy");
        }
    }
    for p in [
        "code on screen",
        "code on the screen",
        "code editor",
        "code snippet on screen",
    ] {
        if has_phrase(&joined, p) {
            add("code_like");
        }
    }
    for p in ["title card", "intro card", "title screen"] {
        if has_phrase(&joined, p) {
            add("title_card");
        }
    }
    out
}

fn find_types(t: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for w in t {
        let ty = match w.trim_end_matches('s') {
            "reel" => "reel",
            "video" | "clip" => "video",
            "article" | "blog" => "article",
            "screenshot" | "photo" | "image" | "picture" => "ui_reference",
            "note" => "note",
            "podcast" | "recording" | "memo" => "audio",
            "repo" | "repository" => "repo",
            "pdf" | "document" => "document",
            "tweet" | "post" => "social_post",
            _ => continue,
        };
        if !out.contains(&ty) {
            out.push(ty);
        }
    }
    out
}

/// Reads the clues out of a vague question. Pure: the same words and the same `now` give the same hints.
pub fn parse(q: &str, now: DateTime<Utc>) -> Hints {
    let mut t = tokens(q);
    let time = find_time(&t, now).map(|(h, range)| {
        t.drain(range);
        h
    });
    // "seen", "saw", "about" left dangling after a time phrase carry no meaning for the search
    while t.last().is_some_and(|w| PREPOSITIONS.contains(&w.as_str())) {
        t.pop();
    }
    Hints {
        visual: find_visual(&t),
        types: find_types(&t),
        time,
        query: t.join(" "),
    }
}

// ------------------------------------------------------------------ ranking

/// Weights of the clues (docs/18 section 5). A full visual match is worth more than any single other clue, because
/// "what it looked like" is the thing people remember best and the one signal the words cannot supply.
const W_MEANING: f64 = 1.0;
/// Used when the question's words are only the picture clues themselves ("black screen", "countdown").
const W_MEANING_ECHO: f64 = 0.35;
const W_VISUAL: f64 = 1.2;
const W_TIME: f64 = 0.8;
const W_KIND: f64 = 0.15;

const STOPWORDS: [&str; 40] = [
    "a",
    "an",
    "the",
    "with",
    "i",
    "saw",
    "seen",
    "see",
    "watched",
    "that",
    "this",
    "of",
    "in",
    "on",
    "at",
    "and",
    "or",
    "it",
    "my",
    "some",
    "something",
    "thing",
    "one",
    "remember",
    "was",
    "were",
    "about",
    "there",
    "is",
    "had",
    "where",
    "which",
    "who",
    "me",
    "for",
    "to",
    "from",
    "by",
    "like",
    "video",
];
/// Words that describe the picture, not the topic.
const PICTURE_WORDS: [&str; 24] = [
    "black",
    "dark",
    "white",
    "bright",
    "light",
    "red",
    "orange",
    "yellow",
    "green",
    "blue",
    "purple",
    "violet",
    "pink",
    "screen",
    "background",
    "slide",
    "frame",
    "page",
    "card",
    "backdrop",
    "countdown",
    "timer",
    "clock",
    "text",
];

/// True if the question has words about the topic itself, beyond picture clues and filler.
fn has_content_words(q: &str) -> bool {
    q.split_whitespace()
        .any(|w| !STOPWORDS.contains(&w) && !PICTURE_WORDS.contains(&w))
}

#[derive(Serialize)]
pub struct Why {
    kind: &'static str,
    detail: String,
}

#[derive(Serialize)]
pub struct RecallResult {
    #[serde(flatten)]
    result: SearchResult,
    why: Vec<Why>,
}

#[derive(Deserialize)]
pub struct RecallParams {
    q: String,
    limit: Option<u64>,
}

fn tag_label(tag: &str) -> String {
    tag.replace("colour_", "").replace('_', " ")
}

/// `GET /v1/recall`: find something from a vague memory (picture, time, kind of thing, words).
pub async fn recall(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Query(p): Query<RecallParams>,
) -> Result<Json<Value>, ApiError> {
    let q = p.q.trim();
    if q.is_empty() || q.chars().count() > 500 {
        return Err(ApiError::invalid("q must be 1-500 characters"));
    }
    let wanted = p.limit.unwrap_or(10);
    if !(1..=30).contains(&wanted) {
        return Err(ApiError::invalid("limit must be 1-30"));
    }
    let level = schema::level(&st).await?;
    let now = Utc::now();
    let mut hints = parse(q, now);
    if level < 9 {
        hints.time = None; // no occurred_at before migration 0009
    }
    let use_visual = level >= 10 && !hints.visual.is_empty();

    // 1. Meaning + keywords. A question that was only clues ("black screen, 3 months ago") still searches on its words.
    let text_query = if hints.query.is_empty() {
        q.to_string()
    } else {
        hints.query.clone()
    };
    let pool = (wanted * 4).min(100);
    // A question that is only a time ("3 months ago") has no words to match: go straight to the time lookup below.
    let only_time = hints.query.is_empty() && hints.time.is_some();
    let mut results: Vec<SearchResult> = if only_time {
        Vec::new()
    } else {
        search_core(
            &st,
            ctx.team_id,
            &SearchQuery {
                q: text_query,
                text: true,
                image: true,
                limit: pool,
                keyword: true,
                ..Default::default()
            },
        )
        .await?
    };

    // 2. Frames that look like the memory, even if no words matched.
    let mut visual_only: HashSet<Uuid> = HashSet::new(); // found by how a frame looks, not by words
    let mut tag_hits: HashMap<Uuid, Vec<String>> = HashMap::new();
    let mut captions: HashMap<Uuid, String> = HashMap::new();
    if use_visual {
        let tags: Vec<String> = hints.visual.iter().map(|s| s.to_string()).collect();
        let rows: Vec<(Uuid, Vec<String>, Option<String>)> = sqlx::query_as(
            "SELECT i.item_id, array_agg(DISTINCT t.tag)::text[], max(i.visual_caption)
               FROM images i CROSS JOIN LATERAL unnest(i.visual_tags) AS t(tag)
              WHERE i.team_id = $1 AND t.tag = ANY($2)
              GROUP BY i.item_id
              ORDER BY count(DISTINCT t.tag) DESC, max(i.id::text) LIMIT 60",
        )
        .bind(ctx.team_id)
        .bind(&tags)
        .fetch_all(&st.db)
        .await?;
        for (id, matched, caption) in rows {
            tag_hits.insert(id, matched);
            if let Some(c) = caption {
                captions.insert(id, c);
            }
        }
        let known: HashSet<Uuid> = results.iter().map(|r| r.item.id).collect();
        let extra: Vec<Uuid> = tag_hits
            .keys()
            .copied()
            .filter(|id| !known.contains(id))
            .collect();
        if !extra.is_empty() {
            let mut by_id: HashMap<Uuid, _> = load_summaries(&st, ctx.team_id, &extra)
                .await?
                .into_iter()
                .map(|i| (i.id, i))
                .collect();
            for id in extra {
                if let Some(item) = by_id.remove(&id) {
                    visual_only.insert(id);
                    results.push(SearchResult {
                        item,
                        score: 0.0,
                        matched: Match {
                            kind: "visual".into(),
                            snippet: captions.get(&id).cloned().unwrap_or_default(),
                            chunk_id: None,
                            image_id: None,
                            start_ms: None,
                        },
                    });
                }
            }
        }
    }

    // 3. Only a time ("what did I see 3 months ago"): the items closest to it.
    if results.is_empty()
        && let Some(th) = &hints.time
    {
        let near: Vec<(Uuid,)> = sqlx::query_as(
            "SELECT id FROM items WHERE team_id = $1 ORDER BY abs(extract(epoch FROM occurred_at - $2)) LIMIT $3",
        )
        .bind(ctx.team_id)
        .bind(th.center)
        .bind(pool as i64)
        .fetch_all(&st.db)
        .await?;
        let ids: Vec<Uuid> = near.into_iter().map(|r| r.0).collect();
        results = load_summaries(&st, ctx.team_id, &ids)
            .await?
            .into_iter()
            .map(|item| SearchResult {
                item,
                score: 0.0,
                matched: Match {
                    kind: "time".into(),
                    snippet: String::new(),
                    chunk_id: None,
                    image_id: None,
                    start_ms: None,
                },
            })
            .collect();
    }

    // 4. Blend the clues. Each clue gives a score in 0..1 and they are added with fixed weights, so every clue
    //    that was asked for counts and one noisy signal cannot outvote the rest (the meaning score is relative:
    //    the top hit is always 1.0, however weak).
    let echo_only = !has_content_words(&hints.query);
    let mut why: HashMap<Uuid, Vec<Why>> = HashMap::new();
    for r in results.iter_mut() {
        let id = r.item.id;
        let w = why.entry(id).or_default();
        let mut total = 0.0;
        if r.matched.kind != "time" && !visual_only.contains(&id) {
            // "black screen" in the question is a clue about the picture, already counted below
            total += if echo_only { W_MEANING_ECHO } else { W_MEANING } * r.score;
            if !echo_only {
                w.push(Why {
                    kind: "meaning",
                    detail: format!("matches your words ({})", r.matched.kind),
                });
            }
        }
        if use_visual {
            let found = tag_hits.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            if !found.is_empty() {
                total += W_VISUAL * found.len() as f64 / hints.visual.len() as f64;
                w.push(Why {
                    kind: "visual",
                    detail: format!(
                        "a frame looks like it: {}",
                        found
                            .iter()
                            .map(|t| tag_label(t))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
            }
        }
        if let Some(th) = &hints.time {
            let gap = (r.item.occurred_at - th.center).num_seconds().abs() as f64 / 86_400.0;
            total += W_TIME * (-gap / th.spread_days).exp();
            if gap <= th.spread_days * 2.0 {
                w.push(Why {
                    kind: "time",
                    detail: format!(
                        "seen {} day{} from \"{}\"",
                        gap.round(),
                        if gap.round() == 1.0 { "" } else { "s" },
                        th.phrase
                    ),
                });
            }
        }
        if hints.types.contains(&r.item.item_type.as_str()) {
            total += W_KIND;
            w.push(Why {
                kind: "kind",
                detail: format!("it is a {}", r.item.item_type),
            });
        }
        r.score = total;
    }
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    results.truncate(wanted as usize);
    let out: Vec<RecallResult> = results
        .into_iter()
        .map(|r| {
            let mut w = why.remove(&r.item.id).unwrap_or_default();
            if w.is_empty() {
                w.push(Why {
                    kind: "meaning",
                    detail: "closest in meaning".into(),
                });
            }
            RecallResult { result: r, why: w }
        })
        .collect();
    Ok(Json(json!({
        "interpreted": {
            "query": hints.query,
            "visual": hints.visual,
            "kinds": hints.types,
            "time": hints.time.as_ref().map(|t| json!({
                "phrase": t.phrase, "center": t.center, "spread_days": t.spread_days
            })),
            "visual_available": level >= 10,
        },
        "results": out,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-15T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn the_countdown_memory() {
        let h = parse("a black screen with a countdown I saw 3 months ago", now());
        assert_eq!(h.visual, vec!["dark_screen", "timer"]);
        let t = h.time.expect("time");
        assert_eq!(t.phrase, "3 months ago");
        assert_eq!((now() - t.center).num_days(), 91);
        assert_eq!(
            h.query, "a black screen with a countdown i saw",
            "time words removed, visual words kept"
        );
    }

    #[test]
    fn relative_times() {
        let p = |q: &str| {
            parse(q, now())
                .time
                .map(|t| (t.phrase, t.center.format("%Y-%m-%d").to_string()))
        };
        assert_eq!(
            p("reel yesterday"),
            Some(("yesterday".into(), "2026-12-14".into()))
        );
        assert_eq!(
            p("something a week ago"),
            Some(("a week ago".into(), "2026-12-08".into()))
        );
        assert_eq!(
            p("two years ago"),
            Some(("two years ago".into(), "2024-12-15".into()))
        );
        assert_eq!(
            p("last month docker"),
            Some(("last month".into(), "2026-11-15".into()))
        );
        assert_eq!(
            p("last year"),
            Some(("last year".into(), "2025-07-01".into()))
        );
        assert_eq!(p("nothing about time here"), None);
    }

    #[test]
    fn calendar_times() {
        let p = |q: &str| {
            parse(q, now())
                .time
                .map(|t| (t.phrase, t.center.format("%Y-%m-%d").to_string()))
        };
        assert_eq!(
            p("in march 2023"),
            Some(("in march 2023".into(), "2023-03-15".into()))
        );
        assert_eq!(
            p("march 2023 docker talk"),
            Some(("march 2023".into(), "2023-03-15".into()))
        );
        assert_eq!(
            p("in march"),
            Some(("in march".into(), "2026-03-15".into())),
            "latest past March"
        );
        assert_eq!(
            p("last december"),
            Some(("last december".into(), "2026-12-15".into())),
            "this month counts"
        );
        assert_eq!(
            p("during 2022"),
            Some(("during 2022".into(), "2022-07-01".into()))
        );
        assert_eq!(
            p("last summer"),
            Some(("last summer".into(), "2026-07-15".into()))
        );
        // "may" and "march" as ordinary words are not dates
        assert_eq!(p("it may help"), None);
        assert_eq!(p("the march of progress"), None);
        // numbers that are not years
        assert_eq!(p("top 10 tips 12345"), None);
    }

    #[test]
    fn visual_clues() {
        let v = |q: &str| parse(q, now()).visual;
        assert_eq!(v("white screen"), vec!["light_screen"]);
        assert_eq!(v("a red background slide"), vec!["colour_red"]);
        assert_eq!(v("blue frame and a timer"), vec!["colour_blue", "timer"]);
        assert_eq!(v("lots of text"), vec!["text_heavy"]);
        assert_eq!(v("code on the screen"), vec!["code_like"]);
        assert!(
            v("a guy in a red hoodie").is_empty(),
            "a red hoodie is not a red screen"
        );
        assert!(v("black friday deals").is_empty());
    }

    #[test]
    fn kind_clues() {
        assert_eq!(parse("that reel about docker", now()).types, vec!["reel"]);
        assert_eq!(
            parse("the screenshot of pricing cards", now()).types,
            vec!["ui_reference"]
        );
        assert!(parse("pricing cards", now()).types.is_empty());
    }

    #[test]
    fn content_words_ignore_picture_clues_and_filler() {
        assert!(!has_content_words("a black screen with a countdown i saw"));
        assert!(has_content_words("a black screen with docker commands"));
        assert!(!has_content_words(""));
    }

    #[test]
    fn only_clues_leaves_an_empty_query() {
        let h = parse("3 months ago", now());
        assert_eq!(h.query, "");
        assert!(h.time.is_some());
    }
}
