//! Token sign-in, session cookies, and request authorization.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{ApiError, AppState};

/// Name of the session cookie.
pub(crate) const SESSION_COOKIE: &str = "veyqo_session";
/// Lifetime of one browser session.
const SESSION_HOURS: i64 = 12;
/// Failed sign-in attempts allowed before a short lockout.
const MAX_FAILURES: u32 = 5;
/// How long sign-in stays locked after too many failures.
const LOCKOUT: Duration = Duration::from_secs(30);

/// In-memory browser sessions and sign-in rate limit.
#[derive(Default)]
pub(crate) struct SessionStore {
    sessions: HashMap<String, DateTime<Utc>>,
    failures: u32,
    locked_until: Option<Instant>,
}

impl SessionStore {
    fn create(&mut self) -> (String, DateTime<Utc>) {
        self.remove_expired();
        let id = Uuid::new_v4().simple().to_string();
        let expires_at = Utc::now() + ChronoDuration::hours(SESSION_HOURS);
        self.sessions.insert(id.clone(), expires_at);
        (id, expires_at)
    }

    fn valid(&mut self, id: &str) -> bool {
        let Some(expires_at) = self.sessions.get(id).copied() else {
            return false;
        };
        if expires_at <= Utc::now() {
            self.sessions.remove(id);
            return false;
        }
        true
    }

    fn revoke(&mut self, id: &str) {
        self.sessions.remove(id);
    }

    fn remove_expired(&mut self) {
        let now = Utc::now();
        self.sessions.retain(|_, expires_at| *expires_at > now);
    }

    fn is_locked(&mut self) -> bool {
        match self.locked_until {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                self.locked_until = None;
                false
            }
            None => false,
        }
    }

    fn record_failure(&mut self) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= MAX_FAILURES {
            self.failures = 0;
            self.locked_until = Some(Instant::now() + LOCKOUT);
        }
    }

    fn reset_failures(&mut self) {
        self.failures = 0;
        self.locked_until = None;
    }
}

/// How the caller authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthMode {
    Bearer,
    Cookie,
}

impl AuthMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Bearer => "bearer",
            Self::Cookie => "cookie",
        }
    }
}

/// Compare two strings without an early exit on the first differing byte.
pub(crate) fn secure_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left, right) in a.iter().zip(b) {
        diff |= left ^ right;
    }
    diff == 0
}

/// Read one cookie value from the request headers.
pub(crate) fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            let pair = pair.trim();
            if let Some((key, value)) = pair.split_once('=')
                && key.trim() == name
            {
                return Some(value.trim().to_owned());
            }
        }
    }
    None
}

/// Allow only same-origin browser writes. Requests without an `Origin` header
/// (command-line scripts) are allowed; their cookie is not ambient in a
/// browser, and bearer tokens are checked separately.
pub(crate) fn check_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
    else {
        return Ok(());
    };
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return Err(ApiError::forbidden("request has an Origin but no Host"));
    };
    let without_scheme = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    if without_scheme.eq_ignore_ascii_case(host) {
        Ok(())
    } else {
        Err(ApiError::forbidden("cross-origin requests are not allowed"))
    }
}

/// Check the bearer token or the session cookie. Takes `&HeaderMap` so both
/// plain handlers and streaming handlers can use it.
pub(crate) fn authorize(state: &AppState, headers: &HeaderMap) -> Result<AuthMode, ApiError> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        && let Some(token) = value.strip_prefix("Bearer ")
        && secure_eq(token.trim(), state.token())
    {
        return Ok(AuthMode::Bearer);
    }
    if let Some(session_id) = cookie(headers, SESSION_COOKIE)
        && state.sessions().valid(&session_id)
    {
        return Ok(AuthMode::Cookie);
    }
    Err(ApiError::unauthorized())
}

/// Request body for `POST /api/v1/auth/session`.
#[derive(Deserialize)]
pub(crate) struct LoginRequest {
    token: String,
}

/// Return true when the request reached us over HTTPS, directly or through a
/// reverse proxy.
fn request_is_https(headers: &HeaderMap) -> bool {
    let forwarded = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("https"));
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("https://"));
    forwarded || origin
}

/// Sign in with the server token and start a browser session.
pub(crate) async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let is_https = request_is_https(&headers);
    let mut sessions = state.sessions();
    if sessions.is_locked() {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            format!(
                "too many failed sign-in attempts; wait {} seconds",
                LOCKOUT.as_secs()
            ),
        ));
    }
    if !secure_eq(body.token.trim(), state.token()) {
        sessions.record_failure();
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "the token does not match",
        ));
    }
    sessions.reset_failures();
    let (session_id, expires_at) = sessions.create();
    drop(sessions);

    let secure = if is_https { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE}={session_id}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}{secure}",
        SESSION_HOURS * 3600
    );
    let header_value = HeaderValue::from_str(&cookie)
        .map_err(|_| ApiError::internal("cannot build the session cookie"))?;
    let mut response = Json(json!({ "ok": true, "expires_at": expires_at })).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, header_value);
    Ok(response)
}

/// Report whether the caller is signed in.
pub(crate) async fn session_info(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let mode = authorize(&state, &headers)?;
    Ok(Json(json!({ "authenticated": true, "mode": mode.as_str() })).into_response())
}

/// Sign out: revoke the cookie session and clear the cookie.
pub(crate) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    if let Some(session_id) = cookie(&headers, SESSION_COOKIE) {
        state.sessions().revoke(&session_id);
    }
    let secure = if request_is_https(&headers) {
        "; Secure"
    } else {
        ""
    };
    let clear = format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}");
    let mut response = Json(json!({ "ok": true })).into_response();
    if let Ok(value) = HeaderValue::from_str(&clear) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    Ok(response)
}
