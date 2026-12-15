//! Transactional email (docs/18 section 8.1). Every message is recorded in `email_outbox`, then handed to a provider:
//! `EMAIL_PROVIDER=log` (default; nothing leaves the machine, for development and tests) or `resend` (the Resend HTTP
//! API: `RESEND_API_KEY`, `EMAIL_FROM`). Sending never makes the request fail: the person can ask for the email again.

use sqlx::PgPool;

#[derive(Clone)]
pub enum Mailer {
    Log,
    Resend {
        key: String,
        from: String,
        http: reqwest::Client,
    },
}

impl Mailer {
    pub fn from_env() -> Self {
        match std::env::var("EMAIL_PROVIDER")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "resend" => Self::Resend {
                key: std::env::var("RESEND_API_KEY")
                    .expect("RESEND_API_KEY is required for EMAIL_PROVIDER=resend"),
                from: std::env::var("EMAIL_FROM")
                    .expect("EMAIL_FROM is required for EMAIL_PROVIDER=resend"),
                http: reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(10))
                    .build()
                    .expect("http client"),
            },
            "" | "log" => Self::Log,
            other => panic!("EMAIL_PROVIDER must be log or resend, not {other}"),
        }
    }

    pub fn is_log(&self) -> bool {
        matches!(self, Self::Log)
    }

    /// Records and sends one email. Errors are logged and stored on the outbox row, not returned.
    pub async fn send(&self, db: &PgPool, to: &str, kind: &str, subject: &str, body: &str) {
        let id: Result<(uuid::Uuid,), _> = sqlx::query_as(
            "INSERT INTO email_outbox (to_email, kind, subject, body) VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(to)
        .bind(kind)
        .bind(subject)
        .bind(body)
        .fetch_one(db)
        .await;
        let Ok((id,)) = id else {
            tracing::error!("could not record outgoing email");
            return;
        };
        let result: Result<Option<String>, String> = match self {
            Self::Log => Ok(None),
            Self::Resend { key, from, http } => http
                .post("https://api.resend.com/emails")
                .bearer_auth(key)
                .json(&serde_json::json!({ "from": from, "to": [to], "subject": subject, "text": body }))
                .send()
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| if r.status().is_success() { Ok(r) } else { Err(format!("provider answered {}", r.status())) })
                .map(|_| None),
        };
        let (sent, err) = match result {
            Ok(_) => (true, None),
            Err(e) => (false, Some(e)),
        };
        if let Some(e) = &err {
            tracing::warn!(kind, error = %e, "email not sent");
        }
        let _ = sqlx::query("UPDATE email_outbox SET sent_at = CASE WHEN $2 THEN now() END, error = $3 WHERE id = $1")
            .bind(id)
            .bind(sent)
            .bind(err)
            .execute(db)
            .await;
    }
}
