//! Reading the exports people already have (docs/18 section 6): bookmarks, read-later lists, watch and save histories.
//! Each format carries the time something was saved or watched, which becomes the item's `occurred_at`, so years of
//! history land on the right days of the timeline instead of all on the day of the import.
//!
//! Formats: Netscape bookmark HTML (Chrome, Firefox, Safari, Edge, Pocket's old export), Chrome and Firefox bookmark JSON,
//! Pocket CSV, Raindrop CSV, any CSV with a `url` column, YouTube watch history (Google Takeout JSON), Instagram saved and
//! liked posts (the "Download your information" JSON), and a plain list of links as the fallback.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

/// One link found in an export.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub url: String,
    pub when: Option<DateTime<Utc>>,
    /// `minute` when the export records the exact moment of watching, `estimated` when it records when it was saved.
    pub precision: &'static str,
}

const MAX_FOUND: usize = 5000;
const LINK_KEYS: [&str; 6] = ["url", "uri", "href", "titleUrl", "link", "URL"];
const TIME_KEYS: [&str; 11] = [
    "time",
    "date_added",
    "dateAdded",
    "created",
    "created_at",
    "timestamp",
    "added_at",
    "time_added",
    "added",
    "saved_at",
    "date",
];

/// A time from a number or a string, in any of the units these exports use. `None` for placeholders and nonsense.
pub fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    let n: f64 = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let s = s.trim();
            if let Ok(t) = DateTime::parse_from_rfc3339(s) {
                return sane(t.with_timezone(&Utc));
            }
            if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                return sane(d.and_hms_opt(12, 0, 0)?.and_utc());
            }
            if let Ok(t) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
                return sane(t.and_utc());
            }
            s.parse().ok()?
        }
        _ => return None,
    };
    // Unix seconds, milliseconds, or microseconds; Chrome counts microseconds from 1601-01-01.
    let secs = if (6.3e8..1.0e10).contains(&n) {
        n
    } else if (6.3e11..1.0e13).contains(&n) {
        n / 1e3
    } else if (6.3e14..1.0e16).contains(&n) {
        n / 1e6
    } else if (1.2e16..1.5e16).contains(&n) {
        n / 1e6 - 11_644_473_600.0
    } else {
        return None;
    };
    sane(DateTime::from_timestamp(secs as i64, 0)?)
}

/// After 1990 and not in the future: exporters write 0 or placeholders for "unknown".
fn sane(t: DateTime<Utc>) -> Option<DateTime<Utc>> {
    (t.timestamp() > 631_152_000 && t <= Utc::now() + chrono::Duration::days(1)).then_some(t)
}

fn is_http(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

/// Walks any JSON and collects every object that has a link and (optionally) a time. This one rule covers Chrome and
/// Firefox bookmarks, YouTube watch history and Instagram's nested `string_map_data`.
fn walk_json(v: &Value, out: &mut Vec<Found>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| walk_json(x, out)),
        Value::Object(o) => {
            let url = LINK_KEYS
                .iter()
                .find_map(|k| o.get(*k).and_then(Value::as_str))
                .filter(|u| is_http(u));
            if let Some(u) = url {
                let when = TIME_KEYS
                    .iter()
                    .find_map(|k| o.get(*k).and_then(parse_time));
                // Watch history records the moment of watching; everything else records when it was saved.
                let precision = if o.contains_key("titleUrl") {
                    "minute"
                } else {
                    "estimated"
                };
                out.push(Found {
                    url: u.to_string(),
                    when,
                    precision,
                });
            } else {
                o.values().for_each(|x| walk_json(x, out));
            }
        }
        _ => {}
    }
}

/// Splits one CSV record, honouring quotes and doubled quotes. Newlines inside quotes are kept.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => row.push(std::mem::take(&mut cell)),
            ('\n', false) | ('\r', false) => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if !cell.is_empty() || !row.is_empty() {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
            }
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// CSV with a `url` column (Pocket: `time_added`; Raindrop: `created`; others: a date-like column).
fn parse_csv(text: &str) -> Option<Vec<Found>> {
    let rows = csv_rows(text.trim_start_matches('\u{feff}'));
    let header: Vec<String> = rows
        .first()?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let url_col = header
        .iter()
        .position(|h| h == "url" || h == "link" || h == "href")?;
    let time_col = [
        "time_added",
        "created",
        "created_at",
        "date_added",
        "added",
        "date",
        "timestamp",
        "saved_at",
        "time",
    ]
    .iter()
    .find_map(|k| header.iter().position(|h| h == k));
    Some(
        rows[1..]
            .iter()
            .filter_map(|r| {
                let url = r.get(url_col)?.trim();
                is_http(url).then(|| Found {
                    url: url.to_string(),
                    when: time_col
                        .and_then(|c| r.get(c))
                        .and_then(|t| parse_time(&Value::String(t.to_string()))),
                    precision: "estimated",
                })
            })
            .collect(),
    )
}

/// Reads whatever the person uploaded. Never fails: an unknown format still yields its links, without times.
pub fn parse_any(content: &str) -> Vec<Found> {
    let trimmed = content.trim_start_matches('\u{feff}').trim_start();
    let mut found: Vec<Found> = Vec::new();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            walk_json(&v, &mut found);
        }
    } else if trimmed.to_ascii_lowercase().contains("<a ") && trimmed.contains("</") {
        let dates = crate::library::find_bookmark_dates(trimmed);
        found = crate::library::find_urls(trimmed)
            .into_iter()
            .map(|url| Found {
                when: dates.get(&url).copied(),
                url,
                precision: "estimated",
            })
            .collect();
    } else if let Some(c) = parse_csv(trimmed) {
        found = c;
    }
    if found.is_empty() {
        found = crate::library::find_urls(content)
            .into_iter()
            .map(|url| Found {
                url,
                when: None,
                precision: "estimated",
            })
            .collect();
    }
    // One entry per link: the earliest time wins (a page watched many times is first seen at its first watch).
    let mut best: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Found> = Vec::new();
    for f in found {
        match best.get(&f.url) {
            Some(&i) => {
                if let (Some(new), old) = (f.when, out[i].when)
                    && old.is_none_or(|o| new < o)
                {
                    out[i].when = Some(new);
                    out[i].precision = f.precision;
                }
            }
            None => {
                best.insert(f.url.clone(), out.len());
                out.push(f);
            }
        }
        if out.len() >= MAX_FOUND {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ts(s: &str) -> Option<DateTime<Utc>> {
        Some(DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc))
    }

    #[test]
    fn time_units() {
        assert_eq!(
            parse_time(&json!(1676268600)),
            ts("2023-02-13T06:10:00Z"),
            "unix seconds"
        );
        assert_eq!(
            parse_time(&json!(1676268600000u64)),
            ts("2023-02-13T06:10:00Z"),
            "milliseconds"
        );
        assert_eq!(
            parse_time(&json!(1676268600000000u64)),
            ts("2023-02-13T06:10:00Z"),
            "microseconds (Firefox)"
        );
        assert_eq!(
            parse_time(&json!("13320742200000000")),
            ts("2023-02-13T06:10:00Z"),
            "Chrome: microseconds since 1601"
        );
        assert_eq!(
            parse_time(&json!("2023-02-13T10:00:00.123Z")),
            ts("2023-02-13T10:00:00Z").map(|t| t + chrono::Duration::milliseconds(123))
        );
        assert_eq!(parse_time(&json!("2023-02-13")), ts("2023-02-13T12:00:00Z"));
        assert_eq!(parse_time(&json!(0)), None, "placeholder");
        assert_eq!(parse_time(&json!("0")), None);
        assert_eq!(parse_time(&json!("yesterday")), None);
    }

    #[test]
    fn youtube_watch_history() {
        let j = r#"[{"header":"YouTube","title":"Watched Rust in 100 seconds","titleUrl":"https://www.youtube.com/watch?v=abc","time":"2023-02-13T10:00:00.000Z"},
                    {"title":"Watched a post","time":"2023-02-14T10:00:00Z"},
                    {"title":"Watched Rust in 100 seconds","titleUrl":"https://www.youtube.com/watch?v=abc","time":"2022-01-01T10:00:00Z"}]"#;
        let f = parse_any(j);
        assert_eq!(
            f.len(),
            1,
            "a post without a link is skipped; a repeat is one item"
        );
        assert_eq!(
            f[0].when,
            ts("2022-01-01T10:00:00Z"),
            "the first watch wins"
        );
        assert_eq!(f[0].precision, "minute");
    }

    #[test]
    fn instagram_saved_posts() {
        let j = r#"{"saved_saved_media":[{"title":"someone","string_map_data":{"Saved on":{"href":"https://www.instagram.com/reel/AAA/","timestamp":1676268600}}},
                    {"title":"other","string_map_data":{"Saved on":{"href":"https://www.instagram.com/p/BBB/","timestamp":1600000000}}}]}"#;
        let f = parse_any(j);
        assert_eq!(f.len(), 2);
        assert_eq!(
            f[0],
            Found {
                url: "https://www.instagram.com/reel/AAA/".into(),
                when: ts("2023-02-13T06:10:00Z"),
                precision: "estimated"
            }
        );
        assert_eq!(f[1].when, ts("2020-09-13T12:26:40Z"));
    }

    #[test]
    fn browser_bookmark_json() {
        let chrome = r#"{"roots":{"bookmark_bar":{"children":[{"type":"url","name":"A","url":"https://a.example/x","date_added":"13320742200000000"},
                          {"type":"folder","name":"F","children":[{"type":"url","url":"https://b.example/","date_added":"0"}]}]}}}"#;
        let f = parse_any(chrome);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].when, ts("2023-02-13T06:10:00Z"));
        assert_eq!(f[1].when, None, "zero date is unknown");
        let firefox = r#"{"children":[{"title":"A","uri":"https://a.example/","dateAdded":1676268600000000},{"uri":"place:sort=8","dateAdded":1}]}"#;
        let f = parse_any(firefox);
        assert_eq!(
            (f.len(), f[0].when),
            (1, ts("2023-02-13T06:10:00Z")),
            "place: links are not web pages"
        );
    }

    #[test]
    fn pocket_and_raindrop_csv() {
        let pocket = "title,url,time_added,tags,status\nHello,https://a.example/1,1676268600,\"x,y\",unread\n\"Quote \"\"q\"\"\",https://a.example/2,1600000000,,archive\n";
        let f = parse_any(pocket);
        assert_eq!((f.len(), f[0].when), (2, ts("2023-02-13T06:10:00Z")));
        let raindrop = "title,note,excerpt,url,folder,tags,created,cover,highlights,favorite\nA,\"line1\nline2\",,https://r.example/a,Unsorted,,2023-02-13T06:10:00.000Z,,,false\n";
        let f = parse_any(raindrop);
        assert_eq!(
            (f.len(), f[0].url.as_str(), f[0].when),
            (1, "https://r.example/a", ts("2023-02-13T06:10:00Z")),
            "newline inside quotes stays in one record"
        );
    }

    #[test]
    fn netscape_html_and_plain_lists() {
        let html = r#"<DL><DT><A HREF="https://n.example/a" ADD_DATE="1676268600">A</A><DT><A HREF="https://n.example/b">B</A></DL>"#;
        let f = parse_any(html);
        assert_eq!(
            (f.len(), f[0].when, f[1].when),
            (2, ts("2023-02-13T06:10:00Z"), None)
        );
        let f = parse_any(
            "read these:\nhttps://p.example/1\nhttps://p.example/2 and https://p.example/1\n",
        );
        assert_eq!(
            f.iter().map(|x| x.url.as_str()).collect::<Vec<_>>(),
            vec!["https://p.example/1", "https://p.example/2"]
        );
        assert!(parse_any("nothing here").is_empty());
        assert!(parse_any("{not json at all").is_empty());
    }
}
