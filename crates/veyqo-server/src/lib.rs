//! VEYQO web dashboard server.
//!
//! It serves the embedded browser client, a JSON API under `/api/v1`, and a
//! Server-Sent Events stream for live updates. Access is protected by a token:
//! the browser signs in with the token and gets an HttpOnly session cookie;
//! scripts can send `Authorization: Bearer <token>` instead.
//!
//! The server binds to loopback by default. Binding to another address needs
//! `[server] remote_access` set in the config.

mod api;
mod auth;
mod web;

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Context;
use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::json;
use tokio::net::TcpListener;
use uuid::Uuid;
use veyqo_core::{Config, HarnessError, RunId};
use veyqo_storage::Database;

use crate::auth::SessionStore;

/// Shared server state. Cloning it is cheap; all clones share one store.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    project_dir: PathBuf,
    config: Config,
    db: Database,
    token: String,
    sessions: Mutex<SessionStore>,
    active_runs: Mutex<HashSet<RunId>>,
}

impl AppState {
    /// Build server state for one project.
    pub fn new(
        project_dir: impl Into<PathBuf>,
        config: Config,
        db: Database,
        token: impl Into<String>,
    ) -> Self {
        Self(Arc::new(Inner {
            project_dir: project_dir.into(),
            config,
            db,
            token: token.into(),
            sessions: Mutex::new(SessionStore::default()),
            active_runs: Mutex::new(HashSet::new()),
        }))
    }

    /// Open database handle shared by all requests.
    pub fn db(&self) -> &Database {
        &self.0.db
    }

    /// Loaded project configuration.
    pub fn config(&self) -> &Config {
        &self.0.config
    }

    /// Project folder (parent of the config file).
    pub fn project_dir(&self) -> &Path {
        &self.0.project_dir
    }

    /// Access token that signs in browsers and authorizes API calls.
    pub fn token(&self) -> &str {
        &self.0.token
    }

    pub(crate) fn sessions(&self) -> MutexGuard<'_, SessionStore> {
        self.0
            .sessions
            .lock()
            .expect("session store lock is not poisoned")
    }

    /// Mark a run as executing in this process. Returns false if it already is.
    pub(crate) fn begin_run(&self, run_id: RunId) -> bool {
        self.0
            .active_runs
            .lock()
            .expect("active run lock is not poisoned")
            .insert(run_id)
    }

    /// Clear the executing mark after background work finishes.
    pub(crate) fn end_run(&self, run_id: RunId) {
        self.0
            .active_runs
            .lock()
            .expect("active run lock is not poisoned")
            .remove(&run_id);
    }
}

/// Error returned by API handlers as JSON.
pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    pub(crate) fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "sign in first with the server token",
        )
    }

    pub(crate) fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub(crate) fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", message)
    }
}

impl std::fmt::Debug for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ApiError({}, {})", self.status, self.message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({
            "error": {
                "code": self.code,
                "message": self.message,
            }
        });
        (self.status, axum::Json(body)).into_response()
    }
}

impl From<HarnessError> for ApiError {
    fn from(error: HarnessError) -> Self {
        let message = error.to_string();
        match error {
            HarnessError::NotFound { .. } => ApiError::not_found(message),
            HarnessError::InvalidInput { .. }
            | HarnessError::InvalidId { .. }
            | HarnessError::InvalidTransition { .. } => ApiError::bad_request(message),
            HarnessError::Config(_) => ApiError::internal(message),
            HarnessError::Storage(_) | HarnessError::Io(_) => ApiError::internal(message),
            HarnessError::Adapter(_) | HarnessError::Model(_) => {
                ApiError::new(StatusCode::BAD_GATEWAY, "upstream_error", message)
            }
        }
    }
}

/// Add no-store and sniffing headers to every API response.
async fn api_security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    response
}

/// All routes for the dashboard server.
pub fn router(state: AppState) -> Router {
    let pages = Router::new()
        .route("/", get(web::index))
        .route("/styles.css", get(web::styles))
        .route("/app.js", get(web::script))
        .route("/sw.js", get(web::service_worker))
        .route("/manifest.webmanifest", get(web::manifest))
        .route("/favicon.png", get(web::favicon))
        .route("/icon-256.png", get(web::icon));
    let api = Router::new()
        .route("/api/v1/health", get(api::health))
        .route(
            "/api/v1/auth/session",
            post(auth::login)
                .get(auth::session_info)
                .delete(auth::logout),
        )
        .route("/api/v1/runs", get(api::list_runs).post(api::create_run))
        .route("/api/v1/runs/{id}", get(api::get_run))
        .route("/api/v1/runs/{id}/cancel", post(api::cancel_run))
        .route("/api/v1/runs/{id}/pause", post(api::pause_run))
        .route("/api/v1/runs/{id}/resume", post(api::resume_run))
        .route("/api/v1/tasks", get(api::list_tasks))
        .route("/api/v1/tasks/{id}", get(api::get_task))
        .route("/api/v1/employees", get(api::list_employees))
        .route("/api/v1/setup", get(api::setup_info))
        .route("/api/v1/setup/test-model", post(api::test_model))
        .route("/api/v1/approvals", get(api::list_approvals))
        .route(
            "/api/v1/approvals/{task_id}/decision",
            post(api::decide_approval),
        )
        .route("/api/v1/reports/{run_id}", get(api::get_report))
        .route("/api/v1/events", get(api::list_events))
        .route("/api/v1/events/stream", get(api::event_stream))
        .layer(middleware::from_fn(api_security_headers));
    pages.merge(api).with_state(state)
}

/// Bind the listener for a server address.
pub async fn bind(address: &str, port: u16) -> anyhow::Result<TcpListener> {
    TcpListener::bind((address, port))
        .await
        .with_context(|| format!("cannot listen on {address}:{port}"))
}

/// Local address of a bound listener, for printing the dashboard URL.
pub fn local_addr(listener: &TcpListener) -> anyhow::Result<SocketAddr> {
    listener
        .local_addr()
        .context("cannot read listener address")
}

/// Serve the dashboard on a bound listener until Ctrl+C or SIGTERM.
pub async fn serve(listener: TcpListener, state: AppState) -> anyhow::Result<()> {
    let app = router(state);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server stopped with an error")
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

/// True for `localhost`, `127.0.0.0/8`, and `::1`.
pub fn is_loopback(address: &str) -> bool {
    let trimmed = address.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed
        .parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// Generate a random access token.
pub fn generate_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
