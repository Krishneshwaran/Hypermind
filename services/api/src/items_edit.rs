//! Item changes: `PATCH`/`DELETE /v1/items/{id}`, share to another space, mark opened, similar items
//! (api/openapi.yaml; docs/16 section 7, docs/17 sections 4.3, 5.2, 7.1, 7.2).

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use qdrant_client::qdrant::{Condition, Filter, Query as QQuery, QueryPointsBuilder, VectorInput};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    AppState,
    auth::TeamCtx,
    error::ApiError,
    items::{CreateItem, ItemEnvelope, ItemSummary, create_item_core, load_summaries},
    schema, search, settings,
};

const MAX_TEXT: usize = 100_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateItem {
    #[serde(default, with = "double_option")]
    note: Option<Option<String>>,
    tags: Option<Vec<String>>,
    title: Option<String>,
    /// New body for text items (notes, snippets, pasted text); re-processes the item.
    text: Option<String>,
    /// Display names for speaker labels, e.g. {"Speaker 1": "Ravi"} (docs/16 section 6).
    speaker_names: Option<HashMap<String, String>>,
    /// Correct when this was seen (docs/18 section 4.2); sets the precision to `minute` unless one is given.
    occurred_at: Option<chrono::DateTime<chrono::Utc>>,
    occurred_precision: Option<String>,
    time_zone: Option<String>,
}

/// Distinguishes a missing field (no change) from `null` (clear).
mod double_option {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<String>>, D::Error> {
        Ok(Some(Option::<String>::deserialize(d)?))
    }
}

#[derive(sqlx::FromRow)]
struct Owner {
    saved_by: String,
    source_kind: String,
    shared_text: Option<String>,
}

async fn owner_row(st: &AppState, team: Uuid, id: Uuid) -> Result<Owner, ApiError> {
    sqlx::query_as::<_, Owner>(
        "SELECT saved_by, source_kind::text AS source_kind, shared_text FROM items WHERE id = $1 AND team_id = $2",
    )
    .bind(id)
    .bind(team)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(ApiError::not_found)
}

/// The person who saved an item, or the team owner, may change its content or delete it.
async fn may_change(st: &AppState, ctx: &TeamCtx, saved_by: &str) -> Result<(), ApiError> {
    if saved_by == ctx.user_id || settings::is_owner(st, ctx).await? {
        Ok(())
    } else {
        Err(ApiError::forbidden_msg(
            "only the person who saved it or the team owner can do this",
        ))
    }
}

pub async fn update(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateItem>,
) -> Result<Json<ItemEnvelope<ItemSummary>>, ApiError> {
    let row = owner_row(&st, ctx.team_id, id).await?;
    if let Some(tags) = &b.tags
        && (tags.len() > 20
            || tags
                .iter()
                .any(|t| t.trim().is_empty() || t.chars().count() > 50))
    {
        return Err(ApiError::invalid("at most 20 tags of 1-50 characters"));
    }
    if let Some(Some(n)) = &b.note
        && n.chars().count() > 2000
    {
        return Err(ApiError::invalid("note is longer than 2000 characters"));
    }
    if let Some(t) = &b.title
        && (t.trim().is_empty() || t.chars().count() > 300)
    {
        return Err(ApiError::invalid("title must be 1-300 characters"));
    }
    let time_edit =
        b.occurred_at.is_some() || b.occurred_precision.is_some() || b.time_zone.is_some();
    let time = if time_edit {
        schema::require(&st, 9).await?;
        if b.occurred_at.is_none() && b.occurred_precision.is_none() && b.time_zone.is_none() {
            None
        } else {
            Some(crate::timeline::validate_occurred(
                b.occurred_at,
                b.occurred_precision.as_deref(),
                b.time_zone.as_deref(),
                chrono::Utc::now(),
            )?)
        }
    } else {
        None
    };
    if b.text.is_some() || b.speaker_names.is_some() || b.title.is_some() || time_edit {
        may_change(&st, &ctx, &row.saved_by).await?;
    }
    let mut tx = st.db.begin().await?;
    if let Some(note) = &b.note {
        let note = note.as_deref().map(str::trim).filter(|s| !s.is_empty());
        sqlx::query(
            "UPDATE items SET note = $3, updated_at = now() WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(note)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(tags) = &b.tags {
        let tags: Vec<String> = tags.iter().map(|t| t.trim().to_string()).collect();
        sqlx::query(
            "UPDATE items SET tags = $3, updated_at = now() WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(&tags)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(title) = &b.title {
        sqlx::query(
            "UPDATE items SET title = $3, updated_at = now() WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(title.trim())
        .execute(&mut *tx)
        .await?;
    }
    if let Some((at, precision, zone)) = &time {
        // Only the fields that were sent change; the precision always follows an edit of the time.
        sqlx::query(
            "UPDATE items SET occurred_at = COALESCE($3, occurred_at), occurred_precision = $4,
                    occurred_tz = COALESCE($5, occurred_tz), updated_at = now()
              WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(at)
        .bind(precision)
        .bind(zone)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(names) = &b.speaker_names {
        schema::require(&st, 8).await?;
        if names.len() > 32
            || names.iter().any(|(k, v)| {
                k.chars().count() > 40 || v.trim().is_empty() || v.chars().count() > 60
            })
        {
            return Err(ApiError::invalid(
                "speaker names: at most 32, each 1-60 characters",
            ));
        }
        sqlx::query(
            "UPDATE items SET source_meta = jsonb_set(source_meta, '{speaker_names}', $3), updated_at = now()
              WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(serde_json::to_value(names).map_err(ApiError::internal)?)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(text) = &b.text {
        let text = text.trim();
        if row.source_kind != "text" {
            return Err(ApiError::invalid("only text items can be edited"));
        }
        if text.is_empty() || text.chars().count() > MAX_TEXT {
            return Err(ApiError::invalid("text must be 1-100000 characters"));
        }
        if let Ok(chk) = st.worker.text_check(text, None).await
            && !chk.secrets.is_empty()
        {
            return Err(ApiError::secret_detected(chk.secrets));
        }
        if schema::level(&st).await? >= 8 {
            if let Some(old) = &row.shared_text {
                sqlx::query("INSERT INTO item_edits (item_id, team_id, edited_by, old_text) VALUES ($1, $2, $3, $4)")
                    .bind(id)
                    .bind(ctx.team_id)
                    .bind(&ctx.user_id)
                    .bind(old)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query("UPDATE items SET edited_at = now() WHERE id = $1 AND team_id = $2")
                .bind(id)
                .bind(ctx.team_id)
                .execute(&mut *tx)
                .await?;
        }
        // Back to the queue: the worker re-chunks and re-embeds the new text.
        sqlx::query(
            "UPDATE items SET shared_text = $3, status = 'queued', attempts = 0, next_attempt_at = NULL,
                    locked_at = NULL, error = NULL, updated_at = now()
              WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .bind(text)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO events (team_id, kind, item_id) VALUES ($1, 'item.updated', $2)")
        .bind(ctx.team_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let item = load_summaries(&st, ctx.team_id, &[id])
        .await?
        .pop()
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(ItemEnvelope::new(item)))
}

#[derive(sqlx::FromRow)]
pub struct EditRow {
    edited_by: String,
    edited_at: chrono::DateTime<chrono::Utc>,
    old_text: String,
}

impl serde::Serialize for EditRow {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        serde_json::json!({"edited_by": self.edited_by, "edited_at": self.edited_at, "old_text": self.old_text}).serialize(s)
    }
}

/// `GET /v1/items/{id}/edits`: earlier versions of a note (D36).
pub async fn edits(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    schema::require(&st, 8).await?;
    owner_row(&st, ctx.team_id, id).await?;
    let rows: Vec<EditRow> = sqlx::query_as(
        "SELECT edited_by, edited_at, old_text FROM item_edits WHERE item_id = $1 AND team_id = $2
          ORDER BY edited_at DESC LIMIT 50",
    )
    .bind(id)
    .bind(ctx.team_id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(serde_json::json!({ "edits": rows })))
}

/// Deletes items with their passages, frames, vectors and files (docs/17 section 7.2).
/// Vectors and files first (through the worker); rows only if that succeeded.
pub async fn forget_items(st: &AppState, team: Uuid, ids: &[Uuid]) -> Result<usize, ApiError> {
    if ids.is_empty() {
        return Ok(0);
    }
    let level = schema::level(st).await?;
    let mut keys: Vec<String> = sqlx::query_as::<_, (String,)>(
        "SELECT storage_key FROM images WHERE team_id = $1 AND item_id = ANY($2) AND storage_key IS NOT NULL
         UNION ALL SELECT thumbnail_key FROM items WHERE team_id = $1 AND id = ANY($2) AND thumbnail_key IS NOT NULL
         UNION ALL SELECT u.storage_key FROM items i JOIN uploads u ON u.id = i.upload_id AND u.team_id = i.team_id
                   WHERE i.team_id = $1 AND i.id = ANY($2)",
    )
    .bind(team)
    .bind(ids)
    .fetch_all(&st.db)
    .await?
    .into_iter()
    .map(|r| r.0)
    .collect();
    if level >= 8 {
        let more: Vec<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT original_key, source_meta->>'raw_key' FROM items WHERE team_id = $1 AND id = ANY($2)",
        )
        .bind(team)
        .bind(ids)
        .fetch_all(&st.db)
        .await?;
        keys.extend(more.into_iter().flat_map(|(a, b)| [a, b]).flatten());
    }
    st.worker.forget(team, ids, &keys).await?;
    let mut tx = st.db.begin().await?;
    let upload_ids: Vec<(Option<Uuid>,)> =
        sqlx::query_as("SELECT upload_id FROM items WHERE team_id = $1 AND id = ANY($2)")
            .bind(team)
            .bind(ids)
            .fetch_all(&mut *tx)
            .await?;
    let n = sqlx::query("DELETE FROM items WHERE team_id = $1 AND id = ANY($2)")
        .bind(team)
        .bind(ids)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let uploads: Vec<Uuid> = upload_ids.into_iter().filter_map(|r| r.0).collect();
    sqlx::query("DELETE FROM uploads WHERE team_id = $1 AND id = ANY($2)")
        .bind(team)
        .bind(&uploads)
        .execute(&mut *tx)
        .await?;
    for id in ids {
        sqlx::query("INSERT INTO events (team_id, kind, item_id) VALUES ($1, 'item.deleted', $2)")
            .bind(team)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(n as usize)
}

pub async fn delete(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let row = owner_row(&st, ctx.team_id, id).await?;
    may_change(&st, &ctx, &row.saved_by).await?;
    forget_items(&st, ctx.team_id, &[id]).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShareBody {
    team_id: Uuid,
}

/// `POST /v1/items/{id}/share`: copy a link or text item into another space the caller belongs to
/// (D42: each space owns its copy, so every query stays filtered by one team).
pub async fn share(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
    Json(b): Json<ShareBody>,
) -> Result<(StatusCode, Json<ItemEnvelope<ItemSummary>>), ApiError> {
    #[derive(sqlx::FromRow)]
    struct Src {
        url: Option<String>,
        shared_text: Option<String>,
        note: Option<String>,
        tags: Vec<String>,
        source_kind: String,
        type_hint: Option<String>,
    }
    let src: Src = sqlx::query_as(
        "SELECT url, shared_text, note, tags, source_kind::text AS source_kind, type_hint::text AS type_hint
           FROM items WHERE id = $1 AND team_id = $2",
    )
    .bind(id)
    .bind(ctx.team_id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    if b.team_id == ctx.team_id {
        return Err(ApiError::invalid("the item is already in this space"));
    }
    let member: Option<(String,)> =
        sqlx::query_as("SELECT role FROM members WHERE team_id = $1 AND user_id = $2")
            .bind(b.team_id)
            .bind(&ctx.user_id)
            .fetch_optional(&st.db)
            .await?;
    member.ok_or_else(ApiError::forbidden)?;
    if src.source_kind == "upload" {
        return Err(ApiError::unsupported(
            "uploaded files cannot be shared yet; upload them in that space",
        ));
    }
    let is_text = src.source_kind == "text";
    let (text, shared_text) = if is_text {
        (src.shared_text, None)
    } else {
        (None, src.shared_text)
    };
    let item = create_item_core(
        &st,
        b.team_id,
        &ctx.user_id,
        CreateItem {
            url: if is_text { None } else { src.url },
            upload_id: None,
            text,
            shared_text,
            note: src.note,
            tags: src.tags,
            type_hint: src.type_hint,
            collection_id: None,
            ..Default::default()
        },
    )
    .await?;
    Ok((StatusCode::CREATED, Json(ItemEnvelope::new(item))))
}

/// `POST /v1/items/{id}/opened`: remembers the first time someone opened the item (resurfacing).
pub async fn opened(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if schema::level(&st).await? >= 8 {
        let r = sqlx::query(
            "UPDATE items SET first_opened_at = COALESCE(first_opened_at, now()) WHERE id = $1 AND team_id = $2",
        )
        .bind(id)
        .bind(ctx.team_id)
        .execute(&st.db)
        .await?;
        // An id from another team (or none) must look the same as any other missing item.
        if r.rows_affected() == 0 {
            return Err(ApiError::not_found());
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SimilarParams {
    limit: Option<u64>,
}

/// `GET /v1/items/{id}/similar`: nearest items by item vector, same team only (docs/17 section 4.3).
pub async fn similar(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
    Query(p): Query<SimilarParams>,
) -> Result<Json<Value>, ApiError> {
    let limit = p.limit.unwrap_or(8).clamp(1, 30);
    owner_row(&st, ctx.team_id, id).await?;
    let filter = Filter {
        must: vec![Condition::matches("team_id", ctx.team_id.to_string())],
        must_not: vec![Condition::matches("item_id", id.to_string())],
        ..Default::default()
    };
    let res = st
        .qdrant
        .query(
            QueryPointsBuilder::new(search::items())
                .query(QQuery::new_nearest(VectorInput::new_id(id.to_string())))
                .using("text")
                .filter(filter)
                .limit(limit)
                .with_payload(false),
        )
        .await;
    let points = match res {
        Ok(r) => r.result,
        // The item has no vector yet (still processing): no neighbours.
        Err(e) if e.to_string().contains("Not found") || e.to_string().contains("No point") => {
            vec![]
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    let ids: Vec<Uuid> = points
        .iter()
        .filter_map(|p| match p.id.as_ref()?.point_id_options.as_ref()? {
            qdrant_client::qdrant::point_id::PointIdOptions::Uuid(u) => Uuid::parse_str(u).ok(),
            _ => None,
        })
        .collect();
    let mut by_id: HashMap<Uuid, ItemSummary> = load_summaries(&st, ctx.team_id, &ids)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let items: Vec<ItemSummary> = ids.iter().filter_map(|i| by_id.remove(i)).collect();
    Ok(Json(serde_json::json!({ "items": items })))
}
