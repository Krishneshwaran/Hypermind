//! HyperMind Rust API (docs/architecture/04-api-spec.md, api/openapi.yaml).

mod account;
mod admin;
mod ask;
mod auth;
mod authflows;
mod billing;
mod error;
mod events;
mod import_formats;
mod items;
mod items_edit;
mod library;
mod mailer;
mod map;
mod mcp;
mod metrics;
mod oauth;
mod recall;
mod schema;
mod search;
mod sessions;
mod settings;
mod storage;
mod team_admin;
mod timeline;
mod tokens;
mod totp;
mod uploads;
mod urls;
mod worker;

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use qdrant_client::Qdrant;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use crate::{auth::DevAuth, worker::WorkerClient};

#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::PgPool,
    pub qdrant: Arc<Qdrant>,
    pub worker: WorkerClient,
    pub dev_auth: Option<DevAuth>,
    pub members: Arc<auth::MemberCache>,
    pub mcp_limits: Arc<mcp::RateLimiter>,
    pub login_limits: Arc<sessions::LoginLimiter>,
    pub ask_limits: Arc<ask::AskLimiter>,
    pub storage: Option<storage::Storage>,
    pub auth: Arc<authflows::AuthRuntime>,
    pub billing: Arc<billing::BillingRuntime>,
}

/// Builds the HTTP router. Kept separate from `main` so tests can call it directly.
pub fn app(state: AppState) -> Router {
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    };
    // Stateless JSON responses (no MCP sessions to keep). Host validation stays at the rmcp
    // default (loopback only, DNS-rebinding protection) until the API has a public host (D2).
    let mut config = StreamableHttpServerConfig::default();
    config.legacy_session_mode = false;
    config.json_response = true;
    let mcp_state = state.clone();
    let mcp_service = StreamableHttpService::new(
        move || Ok(mcp::HyperMindMcp::new(mcp_state.clone())),
        LocalSessionManager::default().into(),
        config,
    );
    // route_layer: the token check applies to /mcp only, not to the fallback of the merged router.
    let mcp_routes = Router::new()
        .route_service("/mcp", mcp_service)
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            mcp::auth_layer,
        ));

    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics::scrape))
        .route("/v1/auth/login", post(sessions::login))
        .route("/v1/auth/logout", post(sessions::logout))
        .route("/v1/auth/signup", post(authflows::signup))
        .route("/v1/auth/oauth/providers", get(oauth::list))
        .route("/v1/auth/oauth/{provider}/start", get(oauth::start))
        .route("/v1/auth/oauth/{provider}/callback", post(oauth::callback))
        .route("/v1/auth/verify-email", post(authflows::verify_email))
        .route(
            "/v1/auth/resend-verification",
            post(authflows::resend_verification),
        )
        .route("/v1/auth/forgot-password", post(authflows::forgot_password))
        .route("/v1/auth/reset-password", post(authflows::reset_password))
        .route("/v1/auth/change-password", post(authflows::change_password))
        .route("/v1/auth/sessions", get(authflows::list_sessions))
        .route(
            "/v1/auth/sessions/{id}",
            axum::routing::delete(authflows::revoke_session),
        )
        .route("/v1/auth/logout-all", post(authflows::logout_all))
        .route("/v1/auth/mfa", get(authflows::mfa_status))
        .route("/v1/auth/mfa/setup", post(authflows::mfa_setup))
        .route("/v1/auth/mfa/enable", post(authflows::mfa_enable))
        .route("/v1/auth/mfa/disable", post(authflows::mfa_disable))
        .route("/v1/me", get(account::me).delete(authflows::delete_account))
        .route("/v1/admin/overview", get(admin::overview))
        .route("/v1/admin/users", get(admin::users))
        .route("/v1/admin/failures", get(admin::failures))
        .route("/v1/admin/teams/{team}/plan", post(admin::grant_plan))
        .route("/v1/admin/items/{id}/retry", post(admin::retry_item))
        .route("/v1/billing", get(billing::current))
        .route("/v1/billing/plans", get(billing::list_plans))
        .route("/v1/billing/checkout", post(billing::checkout))
        .route("/v1/billing/portal", post(billing::portal))
        .route("/v1/billing/webhook", post(billing::webhook))
        .route("/v1/teams", post(account::create_team))
        .route("/v1/teams/{team}/invites", post(team_admin::create_invite))
        .route("/v1/teams/{team}/members", get(team_admin::list_members))
        .route(
            "/v1/teams/{team}/members/{member}",
            axum::routing::delete(team_admin::remove_member).patch(team_admin::set_role),
        )
        .route("/v1/invites/{code}/accept", post(team_admin::accept_invite))
        .route("/v1/events", get(events::stream_events))
        .route("/v1/items", post(items::create_item).get(items::list_items))
        .route(
            "/v1/items/{id}",
            get(items::get_item)
                .patch(items_edit::update)
                .delete(items_edit::delete),
        )
        .route("/v1/items/{id}/retry", post(items::retry_item))
        .route("/v1/items/{id}/edits", get(items_edit::edits))
        .route("/v1/items/{id}/share", post(items_edit::share))
        .route("/v1/items/{id}/opened", post(items_edit::opened))
        .route("/v1/items/{id}/similar", get(items_edit::similar))
        .route("/v1/uploads", post(uploads::create))
        .route(
            "/v1/uploads/{id}/content",
            axum::routing::put(uploads::put_content).layer(axum::extract::DefaultBodyLimit::max(
                uploads::MAX_MEDIA_BYTES as usize,
            )),
        )
        .route("/v1/uploads/{id}/complete", post(uploads::complete))
        .route("/v1/spaces/personal", post(library::personal_space))
        .route("/v1/timeline", get(timeline::zoom))
        .route("/v1/timeline/near", get(timeline::near))
        .route("/v1/timeline/day", get(timeline::day))
        .route("/v1/recall", get(recall::recall))
        .route("/v1/people", get(library::people))
        .route("/v1/topics", get(library::topics))
        .route("/v1/topics/{id}", get(library::topic))
        .route("/v1/recaps", get(library::recaps))
        .route("/v1/resurface", get(library::resurface))
        .route("/v1/review", get(library::review_due))
        .route("/v1/review/{id}", post(library::review_grade))
        .route("/v1/export", get(library::export))
        .route("/v1/forget", post(library::forget_range))
        .route(
            "/v1/import",
            post(library::import).layer(axum::extract::DefaultBodyLimit::max(30 * 1024 * 1024)),
        )
        .route("/v1/inbound", get(library::inbound_address))
        .route("/v1/inbound/email", post(library::inbound_email))
        .route("/v1/search", get(search::search))
        .route("/v1/ask", post(ask::ask))
        .route(
            "/v1/settings",
            get(settings::get_settings).put(settings::put_settings),
        )
        .route("/v1/llm/providers", get(settings::list_providers))
        .route(
            "/v1/llm/providers/{provider}/models",
            get(settings::list_models),
        )
        .route("/v1/map", get(map::get_map))
        .route("/v1/tokens", get(tokens::list).post(tokens::create))
        .route("/v1/tokens/{id}", axum::routing::delete(tokens::revoke))
        .with_state(state)
        .merge(mcp_routes)
        // Browser extension (docs/17 section 3.1): only chrome-extension:// / moz-extension:// origins,
        // and only extension IDs listed in HYPERMIND_EXTENSION_IDS when it is set. No cookies are used
        // (bearer tokens), so credentials stay off.
        .layer(extension_cors())
        // Safe defaults for every response (the API serves JSON and event streams, never pages): no sniffing, no
        // framing, no referrers, no caching of account data; HSTS in production (docs/18 section 10).
        .layer(axum::middleware::from_fn(metrics::track))
        .layer(set_header(
            axum::http::header::X_CONTENT_TYPE_OPTIONS,
            "nosniff",
        ))
        .layer(set_header(axum::http::header::X_FRAME_OPTIONS, "DENY"))
        .layer(set_header(
            axum::http::header::REFERRER_POLICY,
            "no-referrer",
        ))
        .layer(set_header(axum::http::header::CACHE_CONTROL, "no-store"))
        // Nothing may hang forever: any request still running after 60 s gets 408.
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(60),
        ))
}

/// Adds a response header unless the handler already set it.
fn set_header(
    name: axum::http::HeaderName,
    value: &'static str,
) -> tower_http::set_header::SetResponseHeaderLayer<axum::http::HeaderValue> {
    tower_http::set_header::SetResponseHeaderLayer::if_not_present(
        name,
        axum::http::HeaderValue::from_static(value),
    )
}

/// CORS for the browser extension only (the web app is same-origin through the Vite proxy).
fn extension_cors() -> tower_http::cors::CorsLayer {
    use axum::http::{HeaderName, HeaderValue, Method, header};
    use tower_http::cors::{AllowOrigin, CorsLayer};
    let ids: Vec<String> = std::env::var("HYPERMIND_EXTENSION_IDS")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _| {
            extension_origin_allowed(origin.to_str().unwrap_or(""), &ids)
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-team-id"),
        ])
        .max_age(Duration::from_secs(600))
}

fn extension_origin_allowed(origin: &str, ids: &[String]) -> bool {
    let id = origin
        .strip_prefix("chrome-extension://")
        .or_else(|| origin.strip_prefix("moz-extension://"));
    match id {
        Some(id) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
            ids.is_empty() || ids.iter().any(|x| x == id)
        }
        _ => false,
    }
}

/// `GET /healthz`: 200 `ok` while the process is up (04 section 3.10).
async fn healthz() -> &'static str {
    "ok"
}

/// `GET /readyz`: 200 if Neon, Qdrant and the worker are reachable, else 503.
async fn readyz(State(st): State<AppState>) -> StatusCode {
    let limit = Duration::from_secs(5);
    let db = matches!(
        tokio::time::timeout(limit, sqlx::query("SELECT 1").execute(&st.db)).await,
        Ok(Ok(_))
    );
    let qd = matches!(
        tokio::time::timeout(limit, st.qdrant.collection_exists(search::chunks())).await,
        Ok(Ok(true))
    );
    let wk = tokio::time::timeout(limit, st.worker.healthy())
        .await
        .unwrap_or(false);
    if db && qd && wk {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} must be set (see .env.example)"))
}

fn is_private_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

/// Neon connection string with `channel_binding` removed: sqlx does not support channel
/// binding, and the parameter would otherwise be rejected. TLS stays required (`sslmode`).
fn pg_options(url: &str) -> PgConnectOptions {
    let mut u = url::Url::parse(url).expect("DATABASE_URL must be a URL");
    let pairs: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| k != "channel_binding")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    u.query_pairs_mut().clear().extend_pairs(pairs);
    u.as_str().parse().expect("DATABASE_URL")
}

#[tokio::main]
async fn main() {
    // RUST_LOG controls verbosity, e.g. RUST_LOG=info,hypermind_api=debug (default: info).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // HYPERMIND_API_ADDR is optional; the default only listens on this machine.
    let addr: SocketAddr = std::env::var("HYPERMIND_API_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_string())
        .parse()
        .expect("HYPERMIND_API_ADDR must be host:port");

    let production =
        std::env::var("HYPERMIND_ENV").is_ok_and(|v| v.eq_ignore_ascii_case("production"));
    assert!(
        !(production && std::env::var("HYPERMIND_DEV_AUTH").as_deref() == Ok("1")),
        "HYPERMIND_DEV_AUTH=1 is refused when HYPERMIND_ENV=production: the development token is a master key"
    );
    let dev_auth = if std::env::var("HYPERMIND_DEV_AUTH").as_deref() == Ok("1") {
        let allow_private_lan = std::env::var("HYPERMIND_DEV_AUTH_ALLOW_LAN").as_deref() == Ok("1");
        assert!(
            addr.ip().is_loopback() || (allow_private_lan && is_private_lan_ip(addr.ip())),
            "development auth requires loopback, or a private IP and HYPERMIND_DEV_AUTH_ALLOW_LAN=1"
        );
        let token = env("HYPERMIND_DEV_TOKEN");
        assert!(
            token.len() >= 32,
            "HYPERMIND_DEV_TOKEN must be at least 32 characters"
        );
        if addr.ip().is_loopback() {
            tracing::warn!(
                "development auth is ON (loopback only); Neon Auth is not implemented yet"
            );
        } else {
            tracing::warn!(
                "development auth is exposed over unencrypted HTTP on a private LAN; do not use outside a trusted network"
            );
        }
        Some(DevAuth {
            token,
            user_id: env("HYPERMIND_DEV_USER_ID"),
        })
    } else {
        None
    };

    // Neon closes idle connections and its compute can scale to zero. Short-lived pooled
    // connections plus a ping before use avoid requests waiting on a dead socket.
    let db = PgPoolOptions::new()
        .max_connections(10)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(8))
        .idle_timeout(Some(Duration::from_secs(60)))
        .max_lifetime(Some(Duration::from_secs(15 * 60)))
        .test_before_acquire(true)
        .connect_with(pg_options(&env("DATABASE_URL")))
        .await
        .expect("cannot connect to DATABASE_URL");
    // The Rust client uses gRPC (port 6334); QDRANT_URL in .env is the REST URL (6333).
    let qdrant_url = env("QDRANT_URL").replace(":6333", ":6334");
    let qdrant = Qdrant::from_url(&qdrant_url)
        .api_key(env("QDRANT_API_KEY"))
        .build()
        .expect("qdrant client");
    let worker = WorkerClient::new(env("WORKER_URL"), env("INTERNAL_KEY"));

    let state = AppState {
        db,
        qdrant: Arc::new(qdrant),
        worker,
        dev_auth,
        members: Arc::default(),
        mcp_limits: Arc::default(),
        login_limits: Arc::default(),
        ask_limits: Arc::default(),
        storage: storage::Storage::from_env(),
        auth: Arc::new(authflows::AuthRuntime::from_env()),
        billing: Arc::new(billing::BillingRuntime::from_env()),
    };
    billing::sync_price_ids(&state.db).await;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind HYPERMIND_API_ADDR");
    tracing::info!(%addr, "hypermind-api listening");
    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await
    .expect("server error");
}

#[cfg(test)]
mod network_tests {
    use super::{extension_origin_allowed, is_private_lan_ip};
    use std::net::IpAddr;

    #[test]
    fn cors_only_for_extensions() {
        assert!(extension_origin_allowed("chrome-extension://abcdefgh", &[]));
        assert!(extension_origin_allowed("moz-extension://1b2c-3d", &[]));
        assert!(!extension_origin_allowed("https://evil.example", &[]));
        assert!(!extension_origin_allowed("chrome-extension://", &[]));
        assert!(!extension_origin_allowed("chrome-extension://a/b", &[]));
        let ids = vec!["abc".to_string()];
        assert!(extension_origin_allowed("chrome-extension://abc", &ids));
        assert!(!extension_origin_allowed("chrome-extension://xyz", &ids));
    }

    #[test]
    fn private_lan_check_rejects_loopback_and_public_addresses() {
        assert!(is_private_lan_ip("192.168.1.10".parse::<IpAddr>().unwrap()));
        assert!(is_private_lan_ip("fd00::1".parse::<IpAddr>().unwrap()));
        assert!(!is_private_lan_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(!is_private_lan_ip("8.8.8.8".parse::<IpAddr>().unwrap()));
        assert!(!is_private_lan_ip(
            "2001:4860:4860::8888".parse::<IpAddr>().unwrap()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// State whose database and services are never contacted by these tests.
    fn offline_state() -> AppState {
        let db = PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/none")
            .unwrap();
        let qdrant = Qdrant::from_url("http://127.0.0.1:1").build().unwrap();
        AppState {
            db,
            qdrant: Arc::new(qdrant),
            worker: WorkerClient::new("http://127.0.0.1:1".into(), "k".into()),
            dev_auth: Some(DevAuth {
                token: "t".repeat(32),
                user_id: "dev".into(),
            }),
            members: Arc::default(),
            mcp_limits: Arc::default(),
            login_limits: Arc::default(),
            ask_limits: Arc::default(),
            auth: Arc::default(),
            billing: Arc::default(),
            storage: None,
        }
    }

    async fn call(req: Request<Body>) -> (StatusCode, String) {
        let res = app(offline_state()).oneshot(req).await.unwrap();
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn healthz_returns_ok() {
        let (s, b) = call(Request::get("/healthz").body(Body::empty()).unwrap()).await;
        assert_eq!((s, b.as_str()), (StatusCode::OK, "ok"));
    }

    #[tokio::test]
    async fn unknown_route_is_404() {
        let (s, _) = call(Request::get("/v1/nope").body(Body::empty()).unwrap()).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn search_without_token_is_401_with_error_shape() {
        let (s, b) = call(Request::get("/v1/search?q=x").body(Body::empty()).unwrap()).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        assert!(b.contains(r#""code":"unauthenticated""#), "{b}");
    }

    #[tokio::test]
    async fn wrong_token_is_401() {
        let req = Request::get("/v1/search?q=x")
            .header("authorization", "Bearer wrong")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(req).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn missing_team_header_is_400() {
        let req = Request::get("/v1/search?q=x")
            .header("authorization", format!("Bearer {}", "t".repeat(32)))
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(req).await.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn ask_and_settings_require_auth() {
        for (method, path) in [
            ("POST", "/v1/ask"),
            ("GET", "/v1/settings"),
            ("PUT", "/v1/settings"),
            ("GET", "/v1/llm/providers"),
            ("GET", "/v1/llm/providers/openai/models"),
            ("PATCH", "/v1/items/00000000-0000-0000-0000-000000000001"),
            ("DELETE", "/v1/items/00000000-0000-0000-0000-000000000001"),
            ("POST", "/v1/uploads"),
            (
                "PUT",
                "/v1/uploads/00000000-0000-0000-0000-000000000001/content",
            ),
            ("POST", "/v1/spaces/personal"),
            ("GET", "/v1/timeline"),
            ("GET", "/v1/timeline/near"),
            ("GET", "/v1/timeline/day"),
            ("GET", "/v1/recall"),
            ("GET", "/v1/topics"),
            ("GET", "/v1/recaps"),
            ("GET", "/v1/resurface"),
            ("GET", "/v1/review"),
            ("GET", "/v1/export"),
            ("POST", "/v1/forget"),
            ("POST", "/v1/import"),
            ("GET", "/v1/people"),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap();
            assert_eq!(
                call(req).await.0,
                StatusCode::UNAUTHORIZED,
                "{method} {path}"
            );
        }
    }

    #[tokio::test]
    async fn inbound_email_needs_the_secret() {
        let req = Request::post("/v1/inbound/email")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"to":"save+x@y","text":"hi"}"#))
            .unwrap();
        assert_eq!(call(req).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn mcp_without_token_is_401() {
        let req = Request::post("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            ))
            .unwrap();
        assert_eq!(call(req).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn mcp_rejects_non_hm_token_without_db() {
        let req = Request::post("/mcp")
            .header("authorization", format!("Bearer {}", "t".repeat(32)))
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(req).await.0, StatusCode::UNAUTHORIZED);
    }
    #[test]
    fn strips_channel_binding_only() {
        let o = pg_options("postgresql://u:p@h.example/db?sslmode=require&channel_binding=require");
        assert_eq!(o.get_host(), "h.example");
        assert_eq!(o.get_database(), Some("db"));
    }
}
