//! Client for the worker's private `POST /internal/embed` (04 section 4).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub const TEXT_MODEL: &str = "ibm-granite/granite-embedding-small-english-r2";
pub const IMAGE_MODEL: &str = "google/siglip2-base-patch16-224";

#[derive(Clone)]
pub struct WorkerClient {
    http: reqwest::Client,
    base: String,
    key: String,
}

#[derive(Serialize)]
struct EmbedRequest<'a> {
    texts: [&'a str; 1],
    kinds: &'a [&'a str],
}

#[derive(Deserialize)]
struct EmbedResponse {
    #[serde(default)]
    text: Vec<Vec<f32>>,
    #[serde(default)]
    image_text: Vec<Vec<f32>>,
    models: HashMap<String, String>,
}

pub struct QueryVectors {
    pub text: Option<Vec<f32>>,
    pub image_text: Option<Vec<f32>>,
}

impl WorkerClient {
    pub fn new(base: String, key: String) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("reqwest client");
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            key,
        }
    }

    /// Embeds one query. Fails loudly if the worker uses other models than the collections (04 section 4).
    pub async fn embed_query(
        &self,
        q: &str,
        text: bool,
        image: bool,
    ) -> Result<QueryVectors, String> {
        let mut kinds = Vec::new();
        if text {
            kinds.push("text");
        }
        if image {
            kinds.push("image_text");
        }
        let res = self
            .http
            .post(format!("{}/internal/embed", self.base))
            .header("X-Internal-Key", &self.key)
            .json(&EmbedRequest {
                texts: [q],
                kinds: &kinds,
            })
            .send()
            .await
            .map_err(|e| format!("worker unreachable: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("worker returned {}", res.status()));
        }
        let body: EmbedResponse = res
            .json()
            .await
            .map_err(|e| format!("worker response: {e}"))?;
        // Development and tests may run the worker's hash stand-in (EMBEDDINGS_PROVIDER=hash on both sides).
        let hash =
            std::env::var("EMBEDDINGS_PROVIDER").is_ok_and(|v| v.eq_ignore_ascii_case("hash"));
        let wants = if hash {
            [("text", "hash-384"), ("image_text", "hash-768")]
        } else {
            [("text", TEXT_MODEL), ("image_text", IMAGE_MODEL)]
        };
        for (kind, want) in wants {
            if let Some(got) = body.models.get(kind)
                && got != want
            {
                return Err(format!("worker model mismatch for {kind}: {got} != {want}"));
            }
        }
        Ok(QueryVectors {
            text: text.then(|| body.text.into_iter().next()).flatten(),
            image_text: image.then(|| body.image_text.into_iter().next()).flatten(),
        })
    }

    pub async fn healthy(&self) -> bool {
        matches!(self.http.get(format!("{}/healthz", self.base)).send().await, Ok(r) if r.status().is_success())
    }

    // ------------------------------------------------------------ LLM proxy (decision D1)

    async fn llm_json<T: serde::de::DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<T, LlmCallError> {
        let res = req
            .header("X-Internal-Key", &self.key)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    LlmCallError::Unavailable("the model did not answer in time".into())
                } else {
                    LlmCallError::Internal(format!("worker unreachable: {e}"))
                }
            })?;
        let status = res.status();
        if status.is_success() {
            return res
                .json()
                .await
                .map_err(|e| LlmCallError::Internal(format!("worker response: {e}")));
        }
        // FastAPI puts our {code, message} under "detail"; the message is user-safe by design.
        let message = res
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v["detail"]["message"].as_str().map(str::to_string));
        match (status.as_u16(), message) {
            (503, Some(m)) => Err(LlmCallError::Unavailable(m)),
            (400, Some(m)) => Err(LlmCallError::Invalid(m)),
            _ => Err(LlmCallError::Internal(format!("worker returned {status}"))),
        }
    }

    pub async fn llm_providers(&self) -> Result<Vec<LlmProvider>, LlmCallError> {
        Ok(self.capabilities().await?.providers)
    }

    /// Providers plus audio / video engines the worker can use (docs/16 sections 4-5).
    pub async fn capabilities(&self) -> Result<Capabilities, LlmCallError> {
        self.llm_json(
            self.http
                .get(format!("{}/internal/llm/providers", self.base)),
        )
        .await
    }

    /// Secret kinds, detected text kind and links in a text (never the secret values).
    pub async fn text_check(
        &self,
        text: &str,
        type_hint: Option<&str>,
    ) -> Result<TextCheck, LlmCallError> {
        self.llm_json(
            self.http
                .post(format!("{}/internal/text/check", self.base))
                .json(&serde_json::json!({ "text": text, "type_hint": type_hint })),
        )
        .await
    }

    /// Deletes Qdrant points and stored files of forgotten items (the API key is read-only).
    pub async fn forget(
        &self,
        team: uuid::Uuid,
        items: &[uuid::Uuid],
        keys: &[String],
    ) -> Result<(), LlmCallError> {
        for batch in items.chunks(1000) {
            let _: serde_json::Value = self
                .llm_json(
                    self.http
                        .post(format!("{}/internal/forget", self.base))
                        .timeout(std::time::Duration::from_secs(50))
                        .json(&serde_json::json!({ "team_id": team, "item_ids": batch, "storage_keys": keys })),
                )
                .await?;
        }
        Ok(())
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub async fn llm_models(&self, provider: &str) -> Result<Vec<LlmModel>, LlmCallError> {
        #[derive(Deserialize)]
        struct R {
            models: Vec<LlmModel>,
        }
        let url = format!("{}/internal/llm/providers/{provider}/models", self.base);
        let r: R = self
            .llm_json(self.http.get(url).timeout(LLM_LIST_TIMEOUT))
            .await?;
        Ok(r.models)
    }

    pub async fn llm_generate(&self, req: &GenerateRequest<'_>) -> Result<String, LlmCallError> {
        #[derive(Deserialize)]
        struct R {
            text: String,
        }
        let r: R = self
            .llm_json(
                self.http
                    .post(format!("{}/internal/llm/generate", self.base))
                    .timeout(LLM_GENERATE_TIMEOUT)
                    .json(req),
            )
            .await?;
        Ok(r.text)
    }
}

/// The worker gives providers 50 s; the API's whole request limit is 60 s.
const LLM_GENERATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(55);
const LLM_LIST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

pub const LLM_PROVIDERS: &[&str] = &["openai", "anthropic", "gemini", "ollama"];

#[derive(Serialize, Deserialize, Clone)]
pub struct LlmProvider {
    pub id: String,
    pub label: String,
    pub configured: bool,
}

#[derive(Serialize, Deserialize)]
pub struct LlmModel {
    pub id: String,
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Engines {
    #[serde(default)]
    pub elevenlabs: bool,
    #[serde(default)]
    pub gemini: bool,
    #[serde(default)]
    pub local: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Capabilities {
    pub providers: Vec<LlmProvider>,
    #[serde(default)]
    pub audio: Engines,
    #[serde(default)]
    pub video: Engines,
}

#[derive(Deserialize)]
pub struct TextCheck {
    pub secrets: Vec<String>,
    #[allow(dead_code)]
    pub kind: String,
    #[allow(dead_code)]
    pub links: Vec<String>,
}

#[derive(Serialize)]
pub struct GenerateRequest<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub system: &'a str,
    pub prompt: &'a str,
    pub max_tokens: u32,
}

#[derive(Debug)]
pub enum LlmCallError {
    /// Provider not configured, rejected the call, or timed out. Message is safe to show.
    Unavailable(String),
    /// The worker rejected the input. Message is safe to show.
    Invalid(String),
    /// Anything else; logged, not shown.
    Internal(String),
}

impl From<LlmCallError> for crate::error::ApiError {
    fn from(e: LlmCallError) -> Self {
        match e {
            LlmCallError::Unavailable(m) => Self::llm_unavailable(m),
            LlmCallError::Invalid(m) => Self::invalid(m),
            LlmCallError::Internal(m) => Self::internal(m),
        }
    }
}
