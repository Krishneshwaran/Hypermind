//! Sign in with Google and GitHub (docs/18 section 8.1): the OAuth 2.0 authorization-code flow with PKCE.
//!
//! 1. `GET /v1/auth/oauth/{provider}/start` returns the provider's sign-in URL (with a one-use `state` and a PKCE challenge).
//! 2. The provider sends the browser back to `{APP_URL}/auth/callback/{provider}?code=...&state=...`, and the web app posts
//!    both to `POST /v1/auth/oauth/{provider}/callback`.
//! 3. We exchange the code, read the person's verified email and stable id, and either sign in the linked account, link an
//!    existing account with the same verified email, or create a new one.
//!
//! Only a **verified** email is ever used to link or create. A pre-registered, unverified password account with that email is
//! neutralised first (its password is replaced and its sessions revoked), so nobody can park an account on someone else's
//! address and inherit them when they sign in with Google.
//! Endpoints are overridable (`OAUTH_<PROVIDER>_AUTH_URL`, `_TOKEN_URL`, `_USERINFO_URL`, `_EMAILS_URL`) so tests can use a stand-in.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use data_encoding::BASE64URL_NOPAD;
use rand::RngExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    AppState,
    authflows::{ClientIp, audit, issue_session},
    error::ApiError,
    sessions::LoginUser,
    tokens,
};

#[derive(Clone, Debug)]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    client_id: String,
    client_secret: String,
    auth_url: String,
    token_url: String,
    userinfo_url: String,
    emails_url: Option<String>,
    scope: &'static str,
}

/// The providers that have a client id and secret set. Read from the environment on each call (cheap, and testable).
pub fn providers() -> Vec<Provider> {
    let env = |k: String| std::env::var(k).ok().filter(|v| !v.is_empty());
    let mut out = Vec::new();
    for (id, name, auth, token, info, emails, scope) in [
        (
            "google",
            "Google",
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://oauth2.googleapis.com/token",
            "https://openidconnect.googleapis.com/v1/userinfo",
            None,
            "openid email profile",
        ),
        (
            "github",
            "GitHub",
            "https://github.com/login/oauth/authorize",
            "https://github.com/login/oauth/access_token",
            "https://api.github.com/user",
            Some("https://api.github.com/user/emails"),
            "read:user user:email",
        ),
    ] {
        let up = id.to_uppercase();
        if let (Some(client_id), Some(client_secret)) = (
            env(format!("OAUTH_{up}_CLIENT_ID")),
            env(format!("OAUTH_{up}_CLIENT_SECRET")),
        ) {
            out.push(Provider {
                id,
                name,
                client_id,
                client_secret,
                auth_url: env(format!("OAUTH_{up}_AUTH_URL")).unwrap_or_else(|| auth.into()),
                token_url: env(format!("OAUTH_{up}_TOKEN_URL")).unwrap_or_else(|| token.into()),
                userinfo_url: env(format!("OAUTH_{up}_USERINFO_URL"))
                    .unwrap_or_else(|| info.into()),
                emails_url: env(format!("OAUTH_{up}_EMAILS_URL"))
                    .or_else(|| emails.map(str::to_string)),
                scope,
            });
        }
    }
    out
}

fn find(id: &str) -> Result<Provider, ApiError> {
    providers()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(ApiError::not_found)
}

/// PKCE (RFC 7636): the challenge is the unpadded base64url SHA-256 of the verifier.
pub fn pkce_challenge(verifier: &str) -> String {
    BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()))
}

fn random_urlsafe(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::rng().fill(&mut b[..]);
    BASE64URL_NOPAD.encode(&b)
}

pub fn redirect_uri(app_url: &str, provider: &str) -> String {
    format!("{app_url}/auth/callback/{provider}")
}

pub fn authorize_url(p: &Provider, redirect: &str, state: &str, challenge: &str) -> String {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", &p.client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", p.scope)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .finish();
    let sep = if p.auth_url.contains('?') { '&' } else { '?' };
    format!("{}{sep}{q}", p.auth_url)
}

/// `GET /v1/auth/oauth/providers`: which sign-in buttons to show.
pub async fn list() -> Json<Value> {
    Json(
        json!({ "providers": providers().iter().map(|p| json!({ "id": p.id, "name": p.name })).collect::<Vec<_>>() }),
    )
}

/// `GET /v1/auth/oauth/{provider}/start`
pub async fn start(
    State(st): State<AppState>,
    Path(provider): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 13).await?;
    let p = find(&provider)?;
    let state = random_urlsafe(32);
    let verifier = random_urlsafe(48);
    sqlx::query("INSERT INTO oauth_states (state_hash, provider, verifier, expires_at) VALUES ($1, $2, $3, now() + interval '10 minutes')")
        .bind(tokens::hash(&state))
        .bind(p.id)
        .bind(&verifier)
        .execute(&st.db)
        .await?;
    let url = authorize_url(
        &p,
        &redirect_uri(&st.auth.app_url, p.id),
        &state,
        &pkce_challenge(&verifier),
    );
    Ok(Json(json!({ "url": url })))
}

/// What a provider tells us about the person.
#[derive(Debug, PartialEq)]
pub struct Profile {
    pub subject: String,
    pub email: String,
    pub name: String,
}

/// GitHub may list several addresses: use the primary one that GitHub has verified.
pub fn pick_github_email(emails: &Value) -> Option<String> {
    let list = emails.as_array()?;
    let ok = |e: &&Value| e["verified"].as_bool() == Some(true);
    list.iter()
        .filter(ok)
        .find(|e| e["primary"].as_bool() == Some(true))
        .or_else(|| list.iter().find(ok))?["email"]
        .as_str()
        .map(str::to_lowercase)
}

async fn fetch_profile(
    st: &AppState,
    p: &Provider,
    code: &str,
    verifier: &str,
) -> Result<Profile, ApiError> {
    let http = &st.billing.http;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("redirect_uri", &redirect_uri(&st.auth.app_url, p.id))
        .append_pair("client_id", &p.client_id)
        .append_pair("client_secret", &p.client_secret)
        .append_pair("code_verifier", verifier)
        .finish();
    let bad = |m: &str| ApiError::coded(StatusCode::BAD_REQUEST, "oauth_failed", m.to_string());
    let tok: Value = http
        .post(&p.token_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| ApiError::internal(format!("{} unreachable: {e}", p.name)))?
        .json()
        .await
        .map_err(|_| bad("the sign-in provider sent an unexpected answer"))?;
    let access = tok["access_token"]
        .as_str()
        .ok_or_else(|| bad("the sign-in was refused or the code expired; try again"))?;
    let get = |url: &str| {
        http.get(url)
            .bearer_auth(access)
            .header("Accept", "application/json")
            .header("User-Agent", "hypermind")
    };
    let info: Value = get(&p.userinfo_url)
        .send()
        .await
        .map_err(|e| ApiError::internal(format!("{} unreachable: {e}", p.name)))?
        .json()
        .await
        .map_err(|_| bad("the sign-in provider sent an unexpected answer"))?;
    match p.id {
        "google" => {
            if info["email_verified"].as_bool() != Some(true) {
                return Err(bad("your Google email address is not verified"));
            }
            Ok(Profile {
                subject: info["sub"]
                    .as_str()
                    .ok_or_else(|| bad("no account id from Google"))?
                    .to_string(),
                email: info["email"]
                    .as_str()
                    .ok_or_else(|| bad("no email from Google"))?
                    .to_lowercase(),
                name: info["name"].as_str().unwrap_or("").to_string(),
            })
        }
        _ => {
            let emails: Value = match &p.emails_url {
                Some(u) => get(u)
                    .send()
                    .await
                    .map_err(|e| ApiError::internal(e.to_string()))?
                    .json()
                    .await
                    .map_err(|_| bad("unexpected answer"))?,
                None => Value::Null,
            };
            let email = pick_github_email(&emails).ok_or_else(|| bad("GitHub has no verified email for this account; verify one on GitHub and try again"))?;
            let subject = info["id"]
                .as_i64()
                .map(|n| n.to_string())
                .or_else(|| info["id"].as_str().map(str::to_string))
                .ok_or_else(|| bad("no account id from GitHub"))?;
            Ok(Profile {
                subject,
                email,
                name: info["name"]
                    .as_str()
                    .or(info["login"].as_str())
                    .unwrap_or("")
                    .to_string(),
            })
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Callback {
    code: String,
    state: String,
    /// Two-factor code, if the account has it on.
    mfa_code: Option<String>,
}

/// `POST /v1/auth/oauth/{provider}/callback`
pub async fn callback(
    State(st): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Path(provider): Path<String>,
    Json(b): Json<Callback>,
) -> Result<Json<Value>, ApiError> {
    crate::schema::require(&st, 13).await?;
    let p = find(&provider)?;
    if !st.auth.limits.allow(
        &format!("oauth:{ip}"),
        30,
        std::time::Duration::from_secs(900),
    ) {
        return Err(ApiError::rate_limited(
            "too many attempts; try again in a few minutes",
        ));
    }
    // One use: the state row is deleted as it is read.
    let row: Option<(String,)> = sqlx::query_as(
        "DELETE FROM oauth_states WHERE state_hash = $1 AND provider = $2 AND expires_at > now() RETURNING verifier",
    )
    .bind(tokens::hash(&b.state))
    .bind(p.id)
    .fetch_optional(&st.db)
    .await?;
    let Some((verifier,)) = row else {
        return Err(ApiError::coded(
            StatusCode::BAD_REQUEST,
            "oauth_failed",
            "this sign-in link expired or was already used; start again",
        ));
    };
    let profile = fetch_profile(&st, &p, &b.code, &verifier).await?;

    // 1. A known identity.
    let linked: Option<(Uuid,)> =
        sqlx::query_as("SELECT user_id FROM oauth_identities WHERE provider = $1 AND subject = $2")
            .bind(p.id)
            .bind(&profile.subject)
            .fetch_optional(&st.db)
            .await?;
    let (uid, name, email, created) = if let Some((uid,)) = linked {
        let (email, name): (String, String) =
            sqlx::query_as("SELECT email, display_name FROM users WHERE id = $1")
                .bind(uid)
                .fetch_one(&st.db)
                .await?;
        (uid, name, email, false)
    } else {
        // 2. An existing account with the same verified email, or 3. a new account.
        let existing: Option<(Uuid, String, String, bool)> =
            sqlx::query_as("SELECT id, email, display_name, email_verified_at IS NOT NULL FROM users WHERE lower(email) = $1")
                .bind(&profile.email)
                .fetch_optional(&st.db)
                .await?;
        match existing {
            Some((uid, email, name, verified)) => {
                if !verified {
                    // Someone registered this address without proving they own it. The real owner has just proved it
                    // through the provider, so cut off whatever password and sessions the squatter holds.
                    let junk = random_urlsafe(32);
                    let phc = tokio::task::spawn_blocking(move || {
                        crate::authflows::hash_password_pub(&junk)
                    })
                    .await
                    .map_err(ApiError::internal)??;
                    sqlx::query("UPDATE users SET password_hash = $2, email_verified_at = now(), password_changed_at = now(),
                                    mfa_secret_enc = NULL, mfa_enabled_at = NULL, mfa_recovery_hashes = '{}' WHERE id = $1")
                        .bind(uid)
                        .bind(phc)
                        .execute(&st.db)
                        .await?;
                    sqlx::query("UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL").bind(uid).execute(&st.db).await?;
                    audit(
                        &st,
                        Some(uid),
                        None,
                        "oauth_reclaimed_unverified_account",
                        json!({ "provider": p.id }),
                        &ip,
                    )
                    .await;
                }
                (uid, name, email, false)
            }
            None => {
                let display = if profile.name.trim().is_empty() {
                    profile.email.split('@').next().unwrap_or("Me").to_string()
                } else {
                    profile.name.trim().chars().take(80).collect()
                };
                let junk = random_urlsafe(32);
                let phc =
                    tokio::task::spawn_blocking(move || crate::authflows::hash_password_pub(&junk))
                        .await
                        .map_err(ApiError::internal)??;
                let mut tx = st.db.begin().await?;
                let (uid,): (Uuid,) = sqlx::query_as("INSERT INTO users (email, password_hash, display_name, email_verified_at) VALUES ($1, $2, $3, now()) RETURNING id")
                    .bind(&profile.email)
                    .bind(&phc)
                    .bind(&display)
                    .fetch_one(&mut *tx)
                    .await?;
                let (team,): (Uuid,) = sqlx::query_as(
                    "INSERT INTO teams (name, kind) VALUES ('My mind', 'personal') RETURNING id",
                )
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO members (team_id, user_id, display_name, role) VALUES ($1, $2, $3, 'owner')")
                    .bind(team)
                    .bind(uid.to_string())
                    .bind(&display)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                (uid, display, profile.email.clone(), true)
            }
        }
    };
    // Our own two-factor still applies: the provider proved who they are, not that the account owner approved this sign-in.
    let sf = crate::authflows::load_second_factor(&st, uid).await?;
    if sf.enabled {
        let Some(code) = b.mfa_code.as_deref().filter(|c| !c.trim().is_empty()) else {
            // Keep the identity link only after the second factor passes: roll back by not inserting it yet.
            return Err(ApiError::coded(
                StatusCode::UNAUTHORIZED,
                "mfa_required",
                "enter the 6-digit code from your authenticator app",
            ));
        };
        if !crate::authflows::check_second_factor(&st, uid, &sf, code).await? {
            return Err(ApiError::coded(
                StatusCode::UNAUTHORIZED,
                "invalid_code",
                "that code is not right or was already used",
            ));
        }
    }
    sqlx::query(
        "INSERT INTO oauth_identities (provider, subject, user_id, email, last_login_at) VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (provider, subject) DO UPDATE SET last_login_at = now(), email = EXCLUDED.email",
    )
    .bind(p.id)
    .bind(&profile.subject)
    .bind(uid)
    .bind(&profile.email)
    .execute(&st.db)
    .await?;
    let _ = sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(uid)
        .execute(&st.db)
        .await;
    let (token, expires_at) = issue_session(&st, uid, &headers, &ip).await?;
    audit(
        &st,
        Some(uid),
        None,
        if created {
            "signup_oauth"
        } else {
            "login_oauth"
        },
        json!({ "provider": p.id }),
        &ip,
    )
    .await;
    Ok(Json(json!({
        "token": token, "expires_at": expires_at, "created": created, "email_verified": true,
        "user": LoginUser::new(uid.to_string(), email, name),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_rfc7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorize_url_carries_state_pkce_and_exact_redirect() {
        let p = Provider {
            id: "google",
            name: "Google",
            client_id: "cid".into(),
            client_secret: "sec".into(),
            auth_url: "https://accounts.example/auth".into(),
            token_url: String::new(),
            userinfo_url: String::new(),
            emails_url: None,
            scope: "openid email",
        };
        let u = authorize_url(
            &p,
            "https://app.example/auth/callback/google",
            "STATE",
            "CHAL",
        );
        let parsed = url::Url::parse(&u).unwrap();
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(parsed.path(), "/auth");
        assert_eq!(q["state"], "STATE");
        assert_eq!(q["code_challenge"], "CHAL");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(
            q["redirect_uri"],
            "https://app.example/auth/callback/google"
        );
        assert_eq!(q["response_type"], "code");
        assert!(
            !u.contains("sec"),
            "the client secret never goes in the browser URL"
        );
    }

    #[test]
    fn github_email_choice() {
        let e = json!([
            { "email": "Old@x.com", "primary": false, "verified": true },
            { "email": "main@x.com", "primary": true, "verified": false },
            { "email": "Work@x.com", "primary": false, "verified": true },
        ]);
        assert_eq!(
            pick_github_email(&e).as_deref(),
            Some("old@x.com"),
            "no verified primary: first verified one"
        );
        let e = json!([{ "email": "Main@x.com", "primary": true, "verified": true }, { "email": "b@x.com", "primary": false, "verified": true }]);
        assert_eq!(pick_github_email(&e).as_deref(), Some("main@x.com"));
        assert_eq!(
            pick_github_email(&json!([{ "email": "a@x.com", "primary": true, "verified": false }])),
            None,
            "never an unverified address"
        );
        assert_eq!(pick_github_email(&json!(null)), None);
    }

    #[test]
    fn state_and_verifier_are_long_and_fresh() {
        let (a, b) = (random_urlsafe(32), random_urlsafe(32));
        assert!(a.len() >= 43 && a != b);
        assert_eq!(
            redirect_uri("https://app.example", "github"),
            "https://app.example/auth/callback/github"
        );
    }
}
