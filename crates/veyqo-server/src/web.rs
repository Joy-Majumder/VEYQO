//! Embedded browser dashboard assets.

use axum::body::Body;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

const INDEX: &str = include_str!("../../../apps/web/index.html");
const STYLES: &str = include_str!("../../../apps/web/styles.css");
const SCRIPT: &str = include_str!("../../../apps/web/app.js");
const SERVICE_WORKER: &str = include_str!("../../../apps/web/sw.js");
const MANIFEST: &str = include_str!("../../../apps/web/manifest.webmanifest");
const FAVICON: &[u8] = include_bytes!("../../../apps/web/favicon.png");
const ICON: &[u8] = include_bytes!("../../../assets/logo/veyqo-icon-256.png");

// Inline style attributes are allowed for width values in the progress bar and
// small spacing tweaks. Scripts must come from this server.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; worker-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

fn asset(content_type: &'static str, cache: &'static str, body: Body) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    response
}

fn text_asset(content_type: &'static str, body: &'static str) -> Response {
    asset(content_type, "no-cache", Body::from(body))
}

/// `GET /`
pub(crate) async fn index() -> Response {
    text_asset("text/html; charset=utf-8", INDEX)
}

/// `GET /styles.css`
pub(crate) async fn styles() -> Response {
    text_asset("text/css; charset=utf-8", STYLES)
}

/// `GET /app.js`
pub(crate) async fn script() -> Response {
    text_asset("text/javascript; charset=utf-8", SCRIPT)
}

/// `GET /sw.js`
pub(crate) async fn service_worker() -> Response {
    text_asset("text/javascript; charset=utf-8", SERVICE_WORKER)
}

/// `GET /manifest.webmanifest`
pub(crate) async fn manifest() -> Response {
    text_asset("application/manifest+json", MANIFEST)
}

/// `GET /favicon.png`
pub(crate) async fn favicon() -> Response {
    asset("image/png", "public, max-age=3600", Body::from(FAVICON))
}

/// `GET /icon-256.png`
pub(crate) async fn icon() -> Response {
    asset("image/png", "public, max-age=3600", Body::from(ICON))
}
