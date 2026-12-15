//! HTTP-level protection: origin check for state-changing requests and security headers.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use data_encoding::BASE64;
use sha2::{Digest, Sha256};

use crate::error::ApiError;
use crate::state::AppState;

/// CSP without `unsafe-inline`: exactly the start script that trunk writes into index.html is allowed,
/// via its hash. WebAssembly needs `wasm-unsafe-eval`.
pub fn content_security_policy(dist: &Path) -> HeaderValue {
    let html = std::fs::read_to_string(dist.join("index.html")).unwrap_or_else(|_| {
        tracing::warn!("{} missing; the UI will not be served", dist.join("index.html").display());
        String::new()
    });
    let mut hashes = Vec::new();
    let mut rest = html.as_str();
    while let Some(start) = rest.find("<script") {
        let after = &rest[start..];
        let Some(open_end) = after.find('>') else { break };
        let tag = &after[..open_end];
        let body_start = open_end + 1;
        let Some(close) = after[body_start..].find("</script>") else { break };
        let body = &after[body_start..body_start + close];
        if !tag.contains("src=") && !body.trim().is_empty() {
            hashes.push(format!("'sha256-{}'", BASE64.encode(&Sha256::digest(body.as_bytes()))));
        }
        rest = &after[body_start + close + "</script>".len()..];
    }
    let policy = format!(
        "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' {}; style-src 'self'; font-src 'self'; \
         img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        hashes.join(" ")
    );
    HeaderValue::from_str(&policy).expect("CSP contains only printable characters")
}

/// Behind a trusted reverse proxy (`PAKT_TRUST_PROXY=1`): the address the proxy appended
/// last to `X-Forwarded-For` counts as the client. This way login throttling applies per person instead
/// of to everyone via the proxy's address, and the audit log and session list show the real address.
pub async fn real_ip(State(st): State<AppState>, mut request: Request, next: Next) -> Response {
    if st.config.trust_proxy {
        let forwarded = request
            .headers()
            .get("x-forwarded-for")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.rsplit(',').next())
            .and_then(|value| value.trim().parse::<IpAddr>().ok());
        if let (Some(ip), Some(ConnectInfo(addr))) =
            (forwarded, request.extensions().get::<ConnectInfo<SocketAddr>>().copied())
        {
            request.extensions_mut().insert(ConnectInfo(SocketAddr::new(ip, addr.port())));
        }
    }
    next.run(request).await
}

pub async fn guard(State(st): State<AppState>, request: Request, next: Next) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS) && !same_origin(&request) {
        return ApiError::forbidden("Anfrage von fremder Herkunft abgelehnt.").into_response();
    }
    // PostgreSQL cannot store or compare a NUL character; otherwise it would be a 500 with a log entry.
    if request.uri().query().is_some_and(|query| query.to_ascii_lowercase().contains("%00")) {
        return ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid",
            "Die Anfrage enthält ein ungültiges Zeichen.",
        )
        .into_response();
    }
    let path = request.uri().path();
    let is_api = path.starts_with("/api/");
    // The start page references files with a checksum in their name; after an update the old ones
    // no longer exist. Without this, the browser would keep an old start page and stay blank.
    let is_page = path == "/" || path.ends_with(".html");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, st.csp.clone());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    headers.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
    if st.config.secure {
        headers
            .insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=63072000; includeSubDomains"));
    }
    if is_api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    } else if is_page {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    response
}

/// If `Origin` is missing, SameSite=Strict on the cookie decides. If present, it must match the host.
fn same_origin(request: &Request) -> bool {
    let Some(origin) = request.headers().get(header::ORIGIN) else { return true };
    let host = request.headers().get(header::HOST).and_then(|value| value.to_str().ok()).unwrap_or("");
    origin
        .to_str()
        .ok()
        .and_then(|value| value.split_once("://"))
        .is_some_and(|(_, rest)| !host.is_empty() && rest == host)
}
