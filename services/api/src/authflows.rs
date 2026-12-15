//! Accounts for strangers (docs/18-saas-plan.md section 8.1): sign-up, email verification, password reset and
//! change, the list of signed-in devices, two-factor (TOTP), and deleting the account.
//!
//! Sign-in itself stays in `sessions.rs`; it calls `check_second_factor` and `issue_session` from here.
//! Passwords are argon2id; session, verification and reset tokens are stored only as SHA-256.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, SaltString},
};
use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, request::Parts},
};
use chrono::{DateTime, Utc};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::ApiError,
    mailer::Mailer,
    sessions::{self, LoginUser, SESSION_PREFIX, bearer},
    tokens, totp,
};

const SESSION_DAYS: i32 = 30;
const VERIFY_HOURS: i32 = 48;
const RESET_HOURS: i32 = 1;
pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 128;

// ------------------------------------------------------------------ runtime config

/// Settings and in-memory state of the account flows. Built once at startup (`from_env`).
pub struct AuthRuntime {
    /// 32-byte key that seals stored two-factor secrets. `APP_ENCRYPTION_KEY` (64 hex characters); in development
    /// it is derived from `INTERNAL_KEY`, which production refuses (see `from_env`).
    pub enc_key: [u8; 32],
    /// Public address of the web app, for links in emails (no trailing slash).
    pub app_url: String,
    pub mailer: Mailer,
    pub limits: KeyedLimiter,
    /// Trust `X-Forwarded-For` (set when the API runs behind the host's proxy).
    pub trust_proxy: bool,
    /// How many trusted proxies sit in front (`TRUSTED_PROXY_HOPS`, default 1): the client address is that many entries from the right of `X-Forwarded-For`.
    pub proxy_hops: usize,
    /// Show where a person can verify their email by returning nothing secret; true in development only.
    pub production: bool,
}

impl Default for AuthRuntime {
    fn default() -> Self {
        Self {
            enc_key: [7u8; 32],
            app_url: "http://127.0.0.1:3000".into(),
            mailer: Mailer::Log,
            limits: KeyedLimiter::default(),
            trust_proxy: false,
            proxy_hops: 1,
            production: false,
        }
    }
}

impl AuthRuntime {
    pub fn from_env() -> Self {
        let production =
            std::env::var("HYPERMIND_ENV").is_ok_and(|v| v.eq_ignore_ascii_case("production"));
        let enc_key = match std::env::var("APP_ENCRYPTION_KEY") {
            Ok(hex) => {
                let raw = data_encoding::HEXLOWER_PERMISSIVE
                    .decode(hex.trim().as_bytes())
                    .expect("APP_ENCRYPTION_KEY must be 64 hex characters");
                <[u8; 32]>::try_from(raw.as_slice())
                    .expect("APP_ENCRYPTION_KEY must be 32 bytes (64 hex characters)")
            }
            Err(_) => {
                assert!(
                    !production,
                    "APP_ENCRYPTION_KEY is required when HYPERMIND_ENV=production"
                );
                tracing::warn!(
                    "APP_ENCRYPTION_KEY not set: deriving a development key from INTERNAL_KEY"
                );
                use sha2::{Digest, Sha256};
                let mut h = Sha256::new();
                h.update(b"hypermind-dev-encryption-key:");
                h.update(std::env::var("INTERNAL_KEY").unwrap_or_default().as_bytes());
                h.finalize().into()
            }
        };
        let mailer = Mailer::from_env();
        assert!(
            !(production
                && mailer.is_log()
                && std::env::var("ALLOW_LOG_EMAIL_IN_PRODUCTION").as_deref() != Ok("1")),
            "EMAIL_PROVIDER=log would silently drop every email; set EMAIL_PROVIDER=resend in production"
        );
        Self {
            enc_key,
            app_url: std::env::var("APP_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:3000".into())
                .trim_end_matches('/')
                .to_string(),
            mailer,
            limits: KeyedLimiter::default(),
            trust_proxy: std::env::var("TRUST_PROXY").as_deref() == Ok("1"),
            proxy_hops: std::env::var("TRUSTED_PROXY_HOPS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|n| (1..=5).contains(n))
                .unwrap_or(1),
            production,
        }
    }
}

/// Counts events per key inside a sliding window (sign-ups per address, reset mails per account, ...).
#[derive(Default)]
pub struct KeyedLimiter {
    hits: Mutex<HashMap<String, Vec<Instant>>>,
}

impl KeyedLimiter {
    /// Records one event and returns false if the key already had `max` events within `window`.
    pub fn allow(&self, key: &str, max: usize, window: Duration) -> bool {
        let mut map = self.hits.lock().expect("limiter lock");
        if map.len() > 50_000 {
            map.retain(|_, v| {
                v.last()
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(3600))
            });
        }
        let v = map.entry(key.to_string()).or_default();
        v.retain(|t| t.elapsed() < window);
        if v.len() >= max {
            return false;
        }
        v.push(Instant::now());
        true
    }
}

// ------------------------------------------------------------------ client address

/// The caller's address, for rate limits (never stored in full: see `ip_prefix`).
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if state.auth.trust_proxy
            && let Some(ip) = parts
                .headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| forwarded_client(v, state.auth.proxy_hops))
        {
            return Ok(Self(ip));
        }
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0.ip().to_string())
                .unwrap_or_else(|| "unknown".into()),
        ))
    }
}

/// The client address from `X-Forwarded-For`, counting `hops` trusted proxies from the RIGHT. Each proxy appends the address
/// it saw, so the left side is whatever the client claims and can be forged; the right side is what our own proxies saw.
pub fn forwarded_client(header: &str, hops: usize) -> Option<String> {
    header
        .rsplit(',')
        .nth(hops.max(1) - 1)
        .map(str::trim)
        .filter(|s| s.parse::<IpAddr>().is_ok())
        .map(str::to_string)
}

/// `203.0.113.0/24` for IPv4, the first 48 bits for IPv6: enough to tell devices apart, not to identify a person.
pub fn ip_prefix(ip: &str) -> Option<String> {
    match ip.parse::<IpAddr>().ok()? {
        IpAddr::V4(v) => {
            let o = v.octets();
            Some(format!("{}.{}.{}.0/24", o[0], o[1], o[2]))
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            Some(format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2]))
        }
    }
}

// ------------------------------------------------------------------ validation

pub fn normalize_email(raw: &str) -> Result<String, ApiError> {
    let e = raw.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.chars().filter(|c| *c == '@').count() == 1
        && e.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && local.len() <= 64
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !domain.contains("..")
        })
        && !e.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';' | '"')
        });
    if ok {
        Ok(e)
    } else {
        Err(ApiError::invalid("enter a valid email address"))
    }
}

const COMMON_PASSWORDS: &[&str] = &[
    "password",
    "password1",
    "password12",
    "password123",
    "passw0rd123",
    "1234567890",
    "12345678910",
    "123456789012",
    "qwertyuiop",
    "qwerty12345",
    "qwerty123456",
    "iloveyou123",
    "letmein1234",
    "welcome1234",
    "admin12345",
    "administrator",
    "abc1234567",
    "abcdefghij",
    "1q2w3e4r5t",
    "1qaz2wsx3edc",
    "changeme123",
    "trustno1234",
    "monkey12345",
    "dragon12345",
    "football123",
    "baseball123",
    "sunshine123",
    "princess123",
    "superman123",
    "master12345",
    "hello12345",
    "freedom123",
    "whatever123",
    "starwars123",
    "computer123",
    "internet123",
    "123123123123",
    "000000000000",
    "111111111111",
    "aaaaaaaaaaaa",
];

/// Length matters more than composition (NIST 800-63B): at least 10 characters, not a well-known password, not the
/// email address or the name, not one repeated character. Returns a message a person can act on.
pub fn check_password(password: &str, email: &str, display_name: &str) -> Result<(), ApiError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(ApiError::invalid(format!(
            "use at least {MIN_PASSWORD} characters"
        )));
    }
    if n > MAX_PASSWORD {
        return Err(ApiError::invalid(format!(
            "use at most {MAX_PASSWORD} characters"
        )));
    }
    let lower = password.to_lowercase();
    let local = email.split('@').next().unwrap_or("");
    if COMMON_PASSWORDS.contains(&lower.as_str())
        || lower.chars().all(|c| lower.starts_with(c))
        || (!local.is_empty() && lower == local)
        || lower == email
        || (display_name.chars().count() >= 4 && lower == display_name.to_lowercase())
    {
        return Err(ApiError::invalid(
            "that password is too easy to guess; choose another",
        ));
    }
    Ok(())
}

fn hash_password(password: &str) -> Result<String, ApiError> {
    let mut salt = [0u8; 16];
    rand::rng().fill(&mut salt[..]);
    let salt = SaltString::encode_b64(&salt).map_err(ApiError::internal)?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(ApiError::internal)
}

/// `hash_password` for modules that already run it on a blocking thread.
pub fn hash_password_pub(password: &str) -> Result<String, ApiError> {
    hash_password(password)
}

async fn hash_blocking(password: String) -> Result<String, ApiError> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(ApiError::internal)?
}

fn random_token(prefix: &str) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    let body: String = (0..40)
        .map(|_| A[rng.random_range(0..A.len())] as char)
        .collect();
    format!("{prefix}{body}")
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(200).collect())
}

pub async fn audit(
    st: &AppState,
    user: Option<Uuid>,
    team: Option<Uuid>,
    action: &str,
    detail: Value,
    ip: &str,
) {
    let r = sqlx::query("INSERT INTO audit_log (team_id, user_id, action, detail, ip_prefix) VALUES ($1, $2, $3, $4, $5)")
        .bind(team)
        .bind(user)
        .bind(action)
        .bind(detail)
        .bind(ip_prefix(ip))
        .execute(&st.db)
        .await;
    if let Err(e) = r {
        tracing::warn!(error = %e, action, "audit log write failed");
    }
}

// ------------------------------------------------------------------ sessions

#[derive(Serialize)]
pub struct SessionOut {
    token: String,
    expires_at: DateTime<Utc>,
    user: LoginUser,
    email_verified: bool,
}

/// Creates a session for a user who has proven who they are, and returns its token (shown once).
pub async fn issue_session(
    st: &AppState,
    user_id: Uuid,
    headers: &HeaderMap,
    ip: &str,
) -> Result<(String, DateTime<Utc>), ApiError> {
    let token = format!("{SESSION_PREFIX}{}", random_token(""));
    let sql = if crate::schema::level(st).await? >= 11 {
        "INSERT INTO sessions (user_id, token_hash, user_agent, expires_at, last_used_at, ip_prefix)
         VALUES ($1, $2, $3, now() + make_interval(days => $4), now(), $5) RETURNING expires_at"
    } else {
        "INSERT INTO sessions (user_id, token_hash, user_agent, expires_at)
         VALUES ($1, $2, $3, now() + make_interval(days => $4)) RETURNING expires_at"
    };
    let mut q = sqlx::query_as(sql)
        .bind(user_id)
        .bind(tokens::hash(&token))
        .bind(user_agent(headers))
        .bind(SESSION_DAYS);
    if crate::schema::level(st).await? >= 11 {
        q = q.bind(ip_prefix(ip));
    }
    let (expires_at,): (DateTime<Utc>,) = q.fetch_one(&st.db).await?;
    Ok((token, expires_at))
}

fn current_session_hash(headers: &HeaderMap) -> Option<String> {
    bearer(headers)
        .filter(|t| t.starts_with(SESSION_PREFIX))
        .map(tokens::hash)
}

fn user_uuid(user: &AuthUser) -> Result<Uuid, ApiError> {
    // The development token maps to a non-UUID user id; account flows need a real account.
    Uuid::parse_str(&user.user_id)
        .map_err(|_| ApiError::forbidden_msg("this needs a signed-in account"))
}

// ------------------------------------------------------------------ sign-up

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignupRequest {
    email: String,
    password: String,
    display_name: String,
}

/// `POST /v1/auth/signup`: creates the account, a private "My mind" space, and signs the person in.
pub async fn signup(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(b): Json<SignupRequest>,
) -> Result<(StatusCode, Json<SessionOut>), ApiError> {
    crate::schema::require(&st, 11).await?;
    if !st
        .auth
        .limits
        .allow(&format!("signup:{ip}"), 8, Duration::from_secs(3600))
    {
        return Err(ApiError::rate_limited(
            "too many sign-ups from this network; try again later",
        ));
    }
    let email = normalize_email(&b.email)?;
    let name = b.display_name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::invalid("name must be 1-80 characters"));
    }
    check_password(&b.password, &email, name)?;
    let taken: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM users WHERE lower(email) = $1")
        .bind(&email)
        .fetch_optional(&st.db)
        .await?;
    if taken.is_some() {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "email_taken",
            "an account with this email already exists; sign in or reset the password",
        ));
    }
    let phc = hash_blocking(b.password).await?;

    let mut tx = st.db.begin().await?;
    let inserted: Result<(Uuid,), sqlx::Error> = sqlx::query_as(
        "INSERT INTO users (email, password_hash, display_name) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(&email)
    .bind(&phc)
    .bind(name)
    .fetch_one(&mut *tx)
    .await;
    let (uid,) = match inserted {
        Ok(v) => v,
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(ApiError::coded(
                StatusCode::CONFLICT,
                "email_taken",
                "an account with this email already exists; sign in or reset the password",
            ));
        }
        Err(e) => return Err(e.into()),
    };
    if crate::schema::level(&st).await? >= 8 {
        let (team,): (Uuid,) = sqlx::query_as(
            "INSERT INTO teams (name, kind) VALUES ('My mind', 'personal') RETURNING id",
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO members (team_id, user_id, display_name, role) VALUES ($1, $2, $3, 'owner')")
            .bind(team)
            .bind(uid.to_string())
            .bind(name)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    send_verification(&st, uid, &email, name).await?;
    let (token, expires_at) = issue_session(&st, uid, &headers, &ip).await?;
    audit(&st, Some(uid), None, "signup", json!({}), &ip).await;
    Ok((
        StatusCode::CREATED,
        Json(SessionOut {
            token,
            expires_at,
            user: LoginUser::new(uid.to_string(), email, name.to_string()),
            email_verified: false,
        }),
    ))
}

// ------------------------------------------------------------------ email verification

async fn send_verification(
    st: &AppState,
    uid: Uuid,
    email: &str,
    name: &str,
) -> Result<(), ApiError> {
    let token = random_token("hv_");
    sqlx::query("UPDATE auth_tokens SET used_at = now() WHERE user_id = $1 AND kind = 'verify_email' AND used_at IS NULL")
        .bind(uid)
        .execute(&st.db)
        .await?;
    sqlx::query(
        "INSERT INTO auth_tokens (user_id, kind, token_hash, expires_at) VALUES ($1, 'verify_email', $2, now() + make_interval(hours => $3))",
    )
    .bind(uid)
    .bind(tokens::hash(&token))
    .bind(VERIFY_HOURS)
    .execute(&st.db)
    .await?;
    let link = format!("{}/verify-email?token={}", st.auth.app_url, token);
    st.auth
        .mailer
        .send(
            &st.db,
            email,
            "verify_email",
            "Confirm your email for HyperMind",
            &format!("Hi {name},\n\nConfirm your email address to finish setting up HyperMind:\n\n{link}\n\nThe link works for {VERIFY_HOURS} hours. If you did not create an account, ignore this email.\n"),
        )
        .await;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenBody {
    token: String,
}

/// `POST /v1/auth/verify-email`: the link from the email.
pub async fn verify_email(
    State(st): State<AppState>,
    Json(b): Json<TokenBody>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "UPDATE auth_tokens SET used_at = now()
          WHERE token_hash = $1 AND kind = 'verify_email' AND used_at IS NULL AND expires_at > now()
          RETURNING id, user_id",
    )
    .bind(tokens::hash(b.token.trim()))
    .fetch_optional(&st.db)
    .await?;
    let Some((_, uid)) = row else {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_token",
            "this link is invalid or has expired; ask for a new one",
        ));
    };
    sqlx::query(
        "UPDATE users SET email_verified_at = COALESCE(email_verified_at, now()) WHERE id = $1",
    )
    .bind(uid)
    .execute(&st.db)
    .await?;
    audit(&st, Some(uid), None, "email_verified", json!({}), "").await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/auth/resend-verification`
pub async fn resend_verification(
    State(st): State<AppState>,
    user: AuthUser,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if !st
        .auth
        .limits
        .allow(&format!("resend:{uid}"), 3, Duration::from_secs(3600))
    {
        return Err(ApiError::rate_limited("too many requests; try again later"));
    }
    let row: Option<(String, String, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT email, display_name, email_verified_at FROM users WHERE id = $1")
            .bind(uid)
            .fetch_optional(&st.db)
            .await?;
    if let Some((email, name, None)) = row {
        send_verification(&st, uid, &email, &name).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ password reset and change

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgotRequest {
    email: String,
}

/// `POST /v1/auth/forgot-password`: always answers 202, so it cannot be used to find out who has an account.
pub async fn forgot_password(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(b): Json<ForgotRequest>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let email = normalize_email(&b.email)?;
    if !st
        .auth
        .limits
        .allow(&format!("forgot-ip:{ip}"), 10, Duration::from_secs(3600))
        || !st
            .auth
            .limits
            .allow(&format!("forgot:{email}"), 3, Duration::from_secs(3600))
    {
        return Ok(StatusCode::ACCEPTED); // same answer: do not reveal the limit either
    }
    let row: Option<(Uuid, String)> =
        sqlx::query_as("SELECT id, display_name FROM users WHERE lower(email) = $1")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;
    if let Some((uid, name)) = row {
        let token = random_token("hr_");
        sqlx::query("UPDATE auth_tokens SET used_at = now() WHERE user_id = $1 AND kind = 'reset_password' AND used_at IS NULL")
            .bind(uid)
            .execute(&st.db)
            .await?;
        sqlx::query(
            "INSERT INTO auth_tokens (user_id, kind, token_hash, expires_at) VALUES ($1, 'reset_password', $2, now() + make_interval(hours => $3))",
        )
        .bind(uid)
        .bind(tokens::hash(&token))
        .bind(RESET_HOURS)
        .execute(&st.db)
        .await?;
        let link = format!("{}/reset-password?token={}", st.auth.app_url, token);
        st.auth
            .mailer
            .send(
                &st.db,
                &email,
                "reset_password",
                "Reset your HyperMind password",
                &format!("Hi {name},\n\nUse this link to choose a new password:\n\n{link}\n\nIt works once, for {RESET_HOURS} hour. If you did not ask for this, ignore this email: your password has not changed.\n"),
            )
            .await;
        audit(
            &st,
            Some(uid),
            None,
            "password_reset_requested",
            json!({}),
            &ip,
        )
        .await;
    }
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetRequest {
    token: String,
    new_password: String,
}

/// `POST /v1/auth/reset-password`: sets the new password and signs the account out everywhere.
pub async fn reset_password(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(b): Json<ResetRequest>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let hash = tokens::hash(b.token.trim());
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT u.id, u.email, u.display_name FROM auth_tokens t JOIN users u ON u.id = t.user_id
          WHERE t.token_hash = $1 AND t.kind = 'reset_password' AND t.used_at IS NULL AND t.expires_at > now()",
    )
    .bind(&hash)
    .fetch_optional(&st.db)
    .await?;
    let Some((uid, email, name)) = row else {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_token",
            "this link is invalid or has expired; ask for a new one",
        ));
    };
    check_password(&b.new_password, &email, &name)?;
    let phc = hash_blocking(b.new_password).await?;
    let mut tx = st.db.begin().await?;
    // Claim the token first so two concurrent uses cannot both succeed.
    let claimed = sqlx::query(
        "UPDATE auth_tokens SET used_at = now() WHERE token_hash = $1 AND used_at IS NULL",
    )
    .bind(&hash)
    .execute(&mut *tx)
    .await?;
    if claimed.rows_affected() == 0 {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_token",
            "this link is invalid or has expired; ask for a new one",
        ));
    }
    sqlx::query("UPDATE users SET password_hash = $2, password_changed_at = now(), email_verified_at = COALESCE(email_verified_at, now()) WHERE id = $1")
        .bind(uid)
        .bind(&phc)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    st.login_limits.clear(&email);
    st.auth
        .mailer
        .send(&st.db, &email, "password_changed", "Your HyperMind password was changed", "Your password was just reset, and every device was signed out. If this was not you, reset it again and turn on two-factor sign-in.\n")
        .await;
    audit(&st, Some(uid), None, "password_reset", json!({}), &ip).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePassword {
    current_password: String,
    new_password: String,
}

/// `POST /v1/auth/change-password`: needs the current password; signs out every other device.
pub async fn change_password(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    user: AuthUser,
    headers: HeaderMap,
    Json(b): Json<ChangePassword>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if !st
        .auth
        .limits
        .allow(&format!("chpw:{uid}"), 10, Duration::from_secs(900))
    {
        return Err(ApiError::rate_limited(
            "too many attempts; try again in 15 minutes",
        ));
    }
    let (email, name, phc): (String, String, String) =
        sqlx::query_as("SELECT email, display_name, password_hash FROM users WHERE id = $1")
            .bind(uid)
            .fetch_one(&st.db)
            .await?;
    if !sessions::verify_blocking(b.current_password, phc).await? {
        return Err(ApiError::unauthenticated_msg(
            "the current password is wrong",
        ));
    }
    check_password(&b.new_password, &email, &name)?;
    let new_phc = hash_blocking(b.new_password).await?;
    let keep = current_session_hash(&headers);
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE users SET password_hash = $2, password_changed_at = now() WHERE id = $1")
        .bind(uid)
        .bind(&new_phc)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL AND ($2::text IS NULL OR token_hash <> $2)")
        .bind(uid)
        .bind(&keep)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    st.auth
        .mailer
        .send(&st.db, &email, "password_changed", "Your HyperMind password was changed", "Your password was just changed, and your other devices were signed out. If this was not you, reset your password now.\n")
        .await;
    audit(&st, Some(uid), None, "password_changed", json!({}), &ip).await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ devices (sessions)

#[derive(Serialize, sqlx::FromRow)]
struct DeviceRow {
    id: Uuid,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    user_agent: Option<String>,
    ip_prefix: Option<String>,
    token_hash: String,
}

/// `GET /v1/auth/sessions`: the devices that are signed in, the current one marked.
pub async fn list_sessions(
    State(st): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    let rows: Vec<DeviceRow> = sqlx::query_as(
        "SELECT id, created_at, last_used_at, user_agent, ip_prefix, token_hash FROM sessions
          WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() ORDER BY coalesce(last_used_at, created_at) DESC LIMIT 100",
    )
    .bind(uid)
    .fetch_all(&st.db)
    .await?;
    let cur = current_session_hash(&headers);
    let out: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({ "id": r.id, "created_at": r.created_at, "last_used_at": r.last_used_at, "user_agent": r.user_agent,
                    "ip_prefix": r.ip_prefix, "current": cur.as_deref() == Some(r.token_hash.as_str()) })
        })
        .collect();
    Ok(Json(json!({ "sessions": out })))
}

/// `DELETE /v1/auth/sessions/{id}`: signs one device out.
pub async fn revoke_session(
    State(st): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    let r = sqlx::query("UPDATE sessions SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL")
        .bind(id)
        .bind(uid)
        .execute(&st.db)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    audit(
        &st,
        Some(uid),
        None,
        "session_revoked",
        json!({ "session": id }),
        "",
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/auth/logout-all`: signs out every device, this one included.
pub async fn logout_all(
    State(st): State<AppState>,
    user: AuthUser,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(uid)
        .execute(&st.db)
        .await?;
    audit(&st, Some(uid), None, "logout_all", json!({}), "").await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ two-factor

/// What sign-in needs to know about a user's second factor.
pub struct SecondFactor {
    pub enabled: bool,
    secret_enc: Option<String>,
    recovery: Vec<String>,
}

pub async fn load_second_factor(st: &AppState, uid: Uuid) -> Result<SecondFactor, ApiError> {
    let row: (Option<chrono::DateTime<Utc>>, Option<String>, Vec<String>) = sqlx::query_as(
        "SELECT mfa_enabled_at, mfa_secret_enc, mfa_recovery_hashes FROM users WHERE id = $1",
    )
    .bind(uid)
    .fetch_one(&st.db)
    .await?;
    Ok(SecondFactor {
        enabled: row.0.is_some() && row.1.is_some(),
        secret_enc: row.1,
        recovery: row.2,
    })
}

/// Checks a 6-digit code or a recovery code. A code from an authenticator can be used once; a recovery code is
/// consumed. Returns false for a wrong code.
pub async fn check_second_factor(
    st: &AppState,
    uid: Uuid,
    sf: &SecondFactor,
    code: &str,
) -> Result<bool, ApiError> {
    let code = code.trim();
    if code.contains('-') {
        let want = tokens::hash(&totp::normalize_recovery(code));
        if sf.recovery.contains(&want) {
            let r = sqlx::query("UPDATE users SET mfa_recovery_hashes = array_remove(mfa_recovery_hashes, $2) WHERE id = $1 AND $2 = ANY(mfa_recovery_hashes)")
                .bind(uid)
                .bind(&want)
                .execute(&st.db)
                .await?;
            return Ok(r.rows_affected() == 1);
        }
        return Ok(false);
    }
    let Some(sealed) = &sf.secret_enc else {
        return Ok(false);
    };
    let secret = totp::open(&st.auth.enc_key, sealed).map_err(ApiError::internal)?;
    let now = Utc::now().timestamp().max(0) as u64;
    let Some(step) = totp::verify(&secret, code, now) else {
        return Ok(false);
    };
    // The same 30-second step must not be accepted twice (a shoulder-surfed or intercepted code).
    let r = sqlx::query("UPDATE users SET mfa_last_step = $2 WHERE id = $1 AND (mfa_last_step IS NULL OR mfa_last_step < $2)")
        .bind(uid)
        .bind(step as i64)
        .execute(&st.db)
        .await?;
    Ok(r.rows_affected() == 1)
}

/// `GET /v1/auth/mfa`
pub async fn mfa_status(
    State(st): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    let sf = load_second_factor(&st, user_uuid(&user)?).await?;
    Ok(Json(
        json!({ "enabled": sf.enabled, "recovery_codes_left": if sf.enabled { sf.recovery.len() } else { 0 } }),
    ))
}

/// `POST /v1/auth/mfa/setup`: makes a secret and returns it for an authenticator app. Nothing changes at sign-in
/// until `mfa/enable` is called with a valid code.
pub async fn mfa_setup(
    State(st): State<AppState>,
    user: AuthUser,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if load_second_factor(&st, uid).await?.enabled {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "mfa_already_enabled",
            "two-factor sign-in is already on",
        ));
    }
    let (email,): (String,) = sqlx::query_as("SELECT email FROM users WHERE id = $1")
        .bind(uid)
        .fetch_one(&st.db)
        .await?;
    let secret = totp::generate_secret();
    let sealed = totp::seal(&st.auth.enc_key, &secret).map_err(ApiError::internal)?;
    sqlx::query("UPDATE users SET mfa_secret_enc = $2, mfa_enabled_at = NULL, mfa_last_step = NULL WHERE id = $1")
        .bind(uid)
        .bind(&sealed)
        .execute(&st.db)
        .await?;
    Ok(Json(
        json!({ "secret": totp::secret_base32(&secret), "otpauth_url": totp::otpauth_url("HyperMind", &email, &secret) }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeBody {
    code: String,
}

/// `POST /v1/auth/mfa/enable`: confirms the app works, turns the second factor on, and returns the recovery codes once.
pub async fn mfa_enable(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    user: AuthUser,
    Json(b): Json<CodeBody>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if !st
        .auth
        .limits
        .allow(&format!("mfa:{uid}"), 10, Duration::from_secs(900))
    {
        return Err(ApiError::rate_limited(
            "too many attempts; try again in 15 minutes",
        ));
    }
    let sf = load_second_factor(&st, uid).await?;
    if sf.enabled {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "mfa_already_enabled",
            "two-factor sign-in is already on",
        ));
    }
    if sf.secret_enc.is_none() {
        return Err(ApiError::invalid("start with mfa/setup"));
    }
    if !check_second_factor(&st, uid, &sf, &b.code).await? {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_code",
            "that code is not right; check the time on your phone and try the next one",
        ));
    }
    let codes = totp::recovery_codes();
    let hashes: Vec<String> = codes
        .iter()
        .map(|c| tokens::hash(&totp::normalize_recovery(c)))
        .collect();
    sqlx::query("UPDATE users SET mfa_enabled_at = now(), mfa_recovery_hashes = $2 WHERE id = $1")
        .bind(uid)
        .bind(&hashes)
        .execute(&st.db)
        .await?;
    audit(&st, Some(uid), None, "mfa_enabled", json!({}), &ip).await;
    Ok(Json(json!({ "recovery_codes": codes })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisableMfa {
    password: String,
    code: String,
}

/// `POST /v1/auth/mfa/disable`: needs the password and a current code (or a recovery code).
pub async fn mfa_disable(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    user: AuthUser,
    Json(b): Json<DisableMfa>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if !st
        .auth
        .limits
        .allow(&format!("mfa:{uid}"), 10, Duration::from_secs(900))
    {
        return Err(ApiError::rate_limited(
            "too many attempts; try again in 15 minutes",
        ));
    }
    let (phc,): (String,) = sqlx::query_as("SELECT password_hash FROM users WHERE id = $1")
        .bind(uid)
        .fetch_one(&st.db)
        .await?;
    if !sessions::verify_blocking(b.password, phc).await? {
        return Err(ApiError::unauthenticated_msg("the password is wrong"));
    }
    let sf = load_second_factor(&st, uid).await?;
    if !sf.enabled || !check_second_factor(&st, uid, &sf, &b.code).await? {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "invalid_code",
            "that code is not right",
        ));
    }
    sqlx::query("UPDATE users SET mfa_secret_enc = NULL, mfa_enabled_at = NULL, mfa_recovery_hashes = '{}', mfa_last_step = NULL WHERE id = $1")
        .bind(uid)
        .execute(&st.db)
        .await?;
    audit(&st, Some(uid), None, "mfa_disabled", json!({}), &ip).await;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ delete the account

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteAccount {
    password: String,
    /// Must be exactly `delete my account`.
    confirm: String,
}

/// `DELETE /v1/me`: erases the account and everything in the person's private spaces (items, passages, frames,
/// vectors and stored files). Refused while the person owns a team that other people still use: transfer or delete
/// that team first. Items saved into shared teams stay with the team.
pub async fn delete_account(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    user: AuthUser,
    Json(b): Json<DeleteAccount>,
) -> Result<StatusCode, ApiError> {
    crate::schema::require(&st, 11).await?;
    let uid = user_uuid(&user)?;
    if b.confirm != "delete my account" {
        return Err(ApiError::invalid("type exactly: delete my account"));
    }
    if !st
        .auth
        .limits
        .allow(&format!("delete:{uid}"), 5, Duration::from_secs(900))
    {
        return Err(ApiError::rate_limited(
            "too many attempts; try again in 15 minutes",
        ));
    }
    let (phc, email): (String, String) =
        sqlx::query_as("SELECT password_hash, email FROM users WHERE id = $1")
            .bind(uid)
            .fetch_one(&st.db)
            .await?;
    if !sessions::verify_blocking(b.password, phc).await? {
        return Err(ApiError::unauthenticated_msg("the password is wrong"));
    }
    let shared: Vec<(String,)> = sqlx::query_as(
        "SELECT t.name FROM members m JOIN teams t ON t.id = m.team_id
          WHERE m.user_id = $1 AND m.role = 'owner' AND t.kind = 'team'
            AND EXISTS (SELECT 1 FROM members o WHERE o.team_id = t.id AND o.user_id <> $1)",
    )
    .bind(uid.to_string())
    .fetch_all(&st.db)
    .await?;
    if !shared.is_empty() {
        let names: Vec<String> = shared.into_iter().map(|r| r.0).collect();
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            "owns_shared_team",
            format!(
                "you own teams that others use ({}); make someone else the owner or remove the members first",
                names.join(", ")
            ),
        ));
    }
    // Spaces where this person is the only member: everything in them goes (vectors and files through the worker).
    let own: Vec<(Uuid,)> = sqlx::query_as(
        "SELECT m.team_id FROM members m WHERE m.user_id = $1
            AND NOT EXISTS (SELECT 1 FROM members o WHERE o.team_id = m.team_id AND o.user_id <> $1)",
    )
    .bind(uid.to_string())
    .fetch_all(&st.db)
    .await?;
    for (team,) in &own {
        let ids: Vec<(Uuid,)> = sqlx::query_as("SELECT id FROM items WHERE team_id = $1")
            .bind(team)
            .fetch_all(&st.db)
            .await?;
        let ids: Vec<Uuid> = ids.into_iter().map(|r| r.0).collect();
        for chunk in ids.chunks(200) {
            crate::items_edit::forget_items(&st, *team, chunk).await?;
        }
    }
    let mut tx = st.db.begin().await?;
    for (team,) in &own {
        sqlx::query("DELETE FROM teams WHERE id = $1")
            .bind(team)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM members WHERE user_id = $1")
        .bind(uid.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM api_tokens WHERE user_id = $1")
        .bind(uid.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(uid)
        .execute(&mut *tx)
        .await?; // sessions and tokens cascade
    tx.commit().await?;
    st.members.remove_user(&uid.to_string());
    st.auth
        .mailer
        .send(&st.db, &email, "account_deleted", "Your HyperMind account was deleted", "Your account and the data in your private spaces were deleted, as you asked. Backups are purged on the schedule in the privacy policy.\n")
        .await;
    audit(
        &st,
        None,
        None,
        "account_deleted",
        json!({ "spaces_erased": own.len() }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_normalisation() {
        assert_eq!(
            normalize_email("  Dev@Example.COM ").unwrap(),
            "dev@example.com"
        );
        for bad in [
            "", "a", "a@b", "a@@b.co", "@b.co", "a b@c.co", "a@.co", "a@b..co", "a@b.co,",
            "<a>@b.co",
        ] {
            assert!(normalize_email(bad).is_err(), "{bad}");
        }
        assert!(
            normalize_email(&format!("{}@x.co", "a".repeat(70))).is_err(),
            "local part too long"
        );
    }

    #[test]
    fn password_policy() {
        let e = "sam@example.com";
        assert!(check_password("a long and unusual pass phrase", e, "Sam Jones").is_ok());
        for (p, why) in [
            ("short", "too short"),
            ("password123", "common"),
            ("aaaaaaaaaaaa", "one repeated character"),
            ("sam@example.com", "the email"),
            ("Sam Jones Sam", "x"), // fine: not equal to the name
        ] {
            let r = check_password(p, e, "Sam Jones");
            if why == "x" {
                assert!(r.is_ok(), "{p}");
            } else {
                assert!(r.is_err(), "{p} ({why})");
            }
        }
        assert!(
            check_password("samjones", "x@y.co", "samjones").is_err(),
            "equals the name"
        );
        assert!(
            check_password(&"x1".repeat(70), e, "Sam").is_err(),
            "too long"
        );
    }

    #[test]
    fn password_hash_verifies() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(sessions::verify("correct horse battery", &h));
        assert!(!sessions::verify("wrong", &h));
        assert_ne!(
            h,
            hash_password("correct horse battery").unwrap(),
            "fresh salt"
        );
    }

    #[test]
    fn ip_prefixes_keep_only_the_network() {
        assert_eq!(ip_prefix("203.0.113.77").as_deref(), Some("203.0.113.0/24"));
        assert_eq!(
            ip_prefix("2001:db8:abcd:12::1").as_deref(),
            Some("2001:db8:abcd::/48")
        );
        assert_eq!(ip_prefix("unknown"), None);
    }

    #[test]
    fn limiter_counts_per_key_and_window() {
        let l = KeyedLimiter::default();
        let w = Duration::from_secs(60);
        assert!(l.allow("a", 2, w) && l.allow("a", 2, w));
        assert!(!l.allow("a", 2, w), "third in the window is refused");
        assert!(l.allow("b", 2, w), "other keys are independent");
        assert!(l.allow("c", 1, Duration::from_millis(1)));
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            l.allow("c", 1, Duration::from_millis(1)),
            "the window slid past the old event"
        );
    }

    #[test]
    fn forwarded_for_trusts_only_our_own_proxies() {
        // a client that forges the left side cannot choose the address we use
        assert_eq!(
            forwarded_client("6.6.6.6, 203.0.113.9", 1).as_deref(),
            Some("203.0.113.9")
        );
        assert_eq!(
            forwarded_client("203.0.113.9", 1).as_deref(),
            Some("203.0.113.9")
        );
        // a CDN in front of our proxy: two hops, the client is second from the right
        assert_eq!(
            forwarded_client("6.6.6.6, 198.51.100.7, 10.0.0.2", 2).as_deref(),
            Some("198.51.100.7")
        );
        assert_eq!(forwarded_client("not-an-ip", 1), None);
        assert_eq!(
            forwarded_client("203.0.113.9", 3),
            None,
            "fewer entries than trusted hops"
        );
    }

    #[test]
    fn tokens_look_right() {
        let t = random_token("hv_");
        assert!(t.starts_with("hv_") && t.len() == 43);
        assert_ne!(t, random_token("hv_"));
    }
}
