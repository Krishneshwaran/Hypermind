//! File uploads (api/openapi.yaml "uploads"; docs/16 sections 6-7, docs/17 section 3).
//!
//! 1. `POST /v1/uploads` reserves a key `hypermind/<team>/uploads/<uuid>/<name>` and returns a
//!    presigned PUT URL (for clients that can PUT to R2 directly).
//! 2. `PUT /v1/uploads/{id}/content` uploads through the API instead (browsers: R2 needs bucket CORS
//!    rules for direct PUTs).
//! 3. `POST /v1/uploads/{id}/complete` checks the object exists with the declared size.
//! 4. `POST /v1/items` with `upload_id` queues it for the worker.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AppState, auth::TeamCtx, error::ApiError};

/// D13 / D32: 100 MB for audio and video, 25 MB for everything else.
pub const MAX_MEDIA_BYTES: i64 = 100 * 1024 * 1024;
pub const MAX_OTHER_BYTES: i64 = 25 * 1024 * 1024;

const ALLOWED: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/heic",
    "image/gif",
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "text/markdown",
    "text/plain",
    "audio/mpeg",
    "audio/mp4",
    "audio/x-m4a",
    "audio/m4a",
    "audio/wav",
    "audio/x-wav",
    "audio/ogg",
    "audio/opus",
    "audio/webm",
    "audio/aac",
    "audio/flac",
    "video/mp4",
    "video/quicktime",
    "video/webm",
];

pub fn limit_for(content_type: &str) -> i64 {
    if content_type.starts_with("audio/") || content_type.starts_with("video/") {
        MAX_MEDIA_BYTES
    } else {
        MAX_OTHER_BYTES
    }
}

/// Base content type without parameters (`audio/webm;codecs=opus` -> `audio/webm`).
pub fn base_type(ct: &str) -> String {
    ct.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// File name safe for an object key: letters, digits, `._-`; at most 80 characters.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('.').to_string();
    let s = if s.len() > 80 {
        s[s.len() - 80..].to_string()
    } else {
        s
    };
    if s.is_empty() { "file".into() } else { s }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateUpload {
    filename: String,
    content_type: String,
    size_bytes: i64,
}

#[derive(Serialize)]
pub struct UploadTicket {
    upload_id: Uuid,
    upload_url: String,
    expires_at: DateTime<Utc>,
    headers: serde_json::Value,
}

pub async fn create(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Json(b): Json<CreateUpload>,
) -> Result<(StatusCode, Json<UploadTicket>), ApiError> {
    let storage = st
        .storage
        .as_ref()
        .ok_or_else(|| ApiError::unsupported("file storage is not configured on the server"))?;
    let ct = base_type(&b.content_type);
    if !ALLOWED.contains(&ct.as_str()) {
        return Err(ApiError::unsupported(format!(
            "files of type {ct} are not accepted"
        )));
    }
    if b.size_bytes <= 0 {
        return Err(ApiError::invalid("size_bytes must be positive"));
    }
    if b.size_bytes > limit_for(&ct) {
        return Err(ApiError::too_large(format!(
            "at most {} MB for this file type",
            limit_for(&ct) / 1024 / 1024
        )));
    }
    crate::billing::check_storage(&st, ctx.team_id, b.size_bytes).await?;
    let name = b.filename.trim();
    if name.is_empty() || name.chars().count() > 255 {
        return Err(ApiError::invalid("filename must be 1-255 characters"));
    }
    let id = Uuid::new_v4();
    let key = format!("hypermind/{}/uploads/{id}/{}", ctx.team_id, safe_name(name));
    sqlx::query(
        "INSERT INTO uploads (id, team_id, user_id, storage_key, filename, content_type, size_bytes)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .bind(&key)
    .bind(name)
    .bind(&ct)
    .bind(b.size_bytes)
    .execute(&st.db)
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(UploadTicket {
            upload_id: id,
            upload_url: storage
                .signed_put(&key)
                .ok_or_else(|| ApiError::internal("bad key"))?,
            expires_at: Utc::now() + chrono::Duration::minutes(15),
            headers: serde_json::json!({ "Content-Type": ct }),
        }),
    ))
}

#[derive(sqlx::FromRow)]
struct UploadRow {
    storage_key: String,
    content_type: String,
    size_bytes: i64,
    completed: bool,
}

async fn own_upload(st: &AppState, ctx: &TeamCtx, id: Uuid) -> Result<UploadRow, ApiError> {
    sqlx::query_as::<_, UploadRow>(
        "SELECT storage_key, content_type, size_bytes, completed FROM uploads
          WHERE id = $1 AND team_id = $2 AND user_id = $3",
    )
    .bind(id)
    .bind(ctx.team_id)
    .bind(&ctx.user_id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(ApiError::not_found)
}

/// `PUT /v1/uploads/{id}/content`: the body is the file (route body limit = 100 MB).
pub async fn put_content(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let storage = st
        .storage
        .as_ref()
        .ok_or_else(|| ApiError::unsupported("file storage is not configured on the server"))?;
    let up = own_upload(&st, &ctx, id).await?;
    if up.completed {
        return Err(ApiError::invalid("this upload is already complete"));
    }
    let sent = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(base_type);
    if sent.as_deref().is_some_and(|s| s != up.content_type) {
        return Err(ApiError::invalid(
            "Content-Type differs from the declared type",
        ));
    }
    if body.len() as i64 != up.size_bytes {
        return Err(ApiError::invalid("the file size differs from size_bytes"));
    }
    storage
        .put_bytes(st.worker.http(), &up.storage_key, &up.content_type, body)
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Completed {
    upload_id: Uuid,
}

pub async fn complete(
    State(st): State<AppState>,
    ctx: TeamCtx,
    Path(id): Path<Uuid>,
) -> Result<Json<Completed>, ApiError> {
    let storage = st
        .storage
        .as_ref()
        .ok_or_else(|| ApiError::unsupported("file storage is not configured on the server"))?;
    let up = own_upload(&st, &ctx, id).await?;
    if !up.completed {
        let size = storage
            .head_size(st.worker.http(), &up.storage_key)
            .await
            .map_err(ApiError::internal)?;
        match size {
            None => return Err(ApiError::invalid("the file has not been uploaded yet")),
            Some(s) if s as i64 != up.size_bytes => {
                return Err(ApiError::invalid(
                    "the uploaded file size differs from size_bytes",
                ));
            }
            _ => {}
        }
        sqlx::query("UPDATE uploads SET completed = true WHERE id = $1 AND team_id = $2")
            .bind(id)
            .bind(ctx.team_id)
            .execute(&st.db)
            .await?;
    }
    Ok(Json(Completed { upload_id: id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_types_and_limits() {
        assert_eq!(safe_name("My Voice memo (1).m4a"), "My_Voice_memo__1_.m4a");
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name(""), "file");
        assert_eq!(base_type("audio/webm;codecs=opus"), "audio/webm");
        assert_eq!(limit_for("video/mp4"), MAX_MEDIA_BYTES);
        assert_eq!(limit_for("application/pdf"), MAX_OTHER_BYTES);
        assert!(ALLOWED.contains(&"audio/webm"));
    }
}
