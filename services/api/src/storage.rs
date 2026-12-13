//! Signed download links for frames and thumbnails in object storage (Cloudflare R2, S3 API).
//! Links expire after 15 minutes (D14 default); keys are never sent without a signature.

use std::time::Duration;

use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};

const LINK_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
pub struct Storage {
    bucket: Bucket,
    credentials: Credentials,
}

impl Storage {
    /// Reads STORAGE_ENDPOINT, STORAGE_BUCKET, STORAGE_ACCESS_KEY_ID, STORAGE_SECRET_ACCESS_KEY.
    /// Returns None when they are not all set (files are then simply not linked).
    pub fn from_env() -> Option<Self> {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let endpoint =
            url::Url::parse(&get("STORAGE_ENDPOINT")?).expect("STORAGE_ENDPOINT must be a URL");
        // R2 expects path-style URLs and the region "auto" (Cloudflare R2 S3 API docs).
        let bucket = Bucket::new(endpoint, UrlStyle::Path, get("STORAGE_BUCKET")?, "auto")
            .expect("valid bucket config");
        let credentials = Credentials::new(
            get("STORAGE_ACCESS_KEY_ID")?,
            get("STORAGE_SECRET_ACCESS_KEY")?,
        );
        Some(Self {
            bucket,
            credentials,
        })
    }

    /// Presigned GET URL for a key written by the worker (only keys under `hypermind/`).
    pub fn signed_get(&self, key: &str) -> Option<String> {
        if !key.starts_with("hypermind/") {
            return None;
        }
        Some(
            self.bucket
                .get_object(Some(&self.credentials), key)
                .sign(LINK_TTL)
                .to_string(),
        )
    }

    /// Presigned PUT URL for an upload (only keys under `hypermind/`).
    pub fn signed_put(&self, key: &str) -> Option<String> {
        if !key.starts_with("hypermind/") {
            return None;
        }
        Some(
            self.bucket
                .put_object(Some(&self.credentials), key)
                .sign(LINK_TTL)
                .to_string(),
        )
    }

    /// Size of a stored object, or None if it does not exist.
    pub async fn head_size(
        &self,
        http: &reqwest::Client,
        key: &str,
    ) -> Result<Option<u64>, String> {
        let url = self
            .bucket
            .head_object(Some(&self.credentials), key)
            .sign(Duration::from_secs(60));
        let res = http
            .head(url.as_str())
            .send()
            .await
            .map_err(|e| format!("storage head: {e}"))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !res.status().is_success() {
            return Err(format!("storage head answered {}", res.status()));
        }
        Ok(res
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok()))
    }

    /// Uploads bytes through the API (browsers cannot PUT to R2 without bucket CORS rules).
    pub async fn put_bytes(
        &self,
        http: &reqwest::Client,
        key: &str,
        content_type: &str,
        body: bytes::Bytes,
    ) -> Result<(), String> {
        let url = self.signed_put(key).ok_or("bad key")?;
        let res = http
            .put(url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .send()
            .await
            .map_err(|e| format!("storage put: {e}"))?;
        if res.status().is_success() {
            Ok(())
        } else {
            Err(format!("storage put answered {}", res.status()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_only_hypermind_keys() {
        let s = Storage {
            bucket: Bucket::new(
                url::Url::parse("https://acct.r2.example").unwrap(),
                UrlStyle::Path,
                "b",
                "auto",
            )
            .unwrap(),
            credentials: Credentials::new("k", "s"),
        };
        let u = s.signed_get("hypermind/t/i/x.jpg").unwrap();
        assert!(
            u.starts_with("https://acct.r2.example/b/hypermind/t/i/x.jpg?")
                && u.contains("X-Amz-Signature=")
        );
        assert!(u.contains("X-Amz-Expires=900"));
        assert!(s.signed_get("other/x.jpg").is_none());
    }
}
