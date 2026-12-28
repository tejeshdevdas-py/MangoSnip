use crate::{ApiError, AppState, Result};
use axum::{
    body::{Body, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

struct Bucket {
    start: Instant,
    writes: u32,
    auth: u32,
    reads: u32,
}

pub(crate) struct Guard {
    counters: Mutex<HashMap<IpAddr, Bucket>>,
    uploads: Semaphore,
}
impl Guard {
    pub fn new() -> Self {
        Self {
            counters: Mutex::new(HashMap::new()),
            uploads: Semaphore::new(4),
        }
    }
    fn check(&self, ip: IpAddr, write: bool, login: bool, max: u32) -> Result<()> {
        let busy = || {
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests. Retry in a minute.",
            )
        };
        let mut counters = self.counters.lock().map_err(|_| ApiError::internal())?;
        let now = Instant::now();
        let minute = Duration::from_secs(60);
        if counters.len() >= 8192 && !counters.contains_key(&ip) {
            counters.retain(|_, b| now.duration_since(b.start) < minute);
            if counters.len() >= 8192 {
                return Err(busy());
            }
        }
        let empty = || Bucket {
            start: now,
            writes: 0,
            auth: 0,
            reads: 0,
        };
        let b = counters.entry(ip).or_insert_with(empty);
        if now.duration_since(b.start) >= minute {
            *b = empty();
        }
        let (count, limit) = if login {
            (&mut b.auth, max.min(12))
        } else if write {
            (&mut b.writes, max)
        } else {
            (&mut b.reads, 900)
        };
        if *count >= limit {
            return Err(busy());
        }
        *count += 1;
        Ok(())
    }
}

pub(crate) async fn protect(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let mut res = match filter(&state, req, next).await {
        Ok(resp) => resp,
        Err(e) => e.into_response(),
    };
    let h = res.headers_mut();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(concat!(
            "default-src 'none'; script-src 'self'; style-src 'self'; ",
            "img-src 'self' data:; connect-src 'self'; base-uri 'none'; ",
            "form-action 'self'; frame-ancestors 'none'"
        )),
    );
    h.insert(
        "x-robots-tag",
        HeaderValue::from_static("noindex, nofollow, noarchive"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    res
}
async fn filter(s: &AppState, mut req: Request, next: Next) -> Result<Response> {
    let conf = &s.config;
    let path = req.uri().path();
    if path == "/healthz" && req.method() == Method::GET {
        return Ok(next.run(req).await);
    }
    let write = !matches!(*req.method(), Method::GET | Method::HEAD);
    let login = path == "/v1/login";
    let uploading = path == "/v1/shares" && req.method() == Method::POST;
    let h = req.headers();
    let expected = conf.public_url.split_once("://").unwrap().1;
    let host = h
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    if host.is_some_and(|v| !v.eq_ignore_ascii_case(expected))
        || (host.is_none() && req.extensions().get::<ConnectInfo<SocketAddr>>().is_some())
    {
        return Err(ApiError::bad(
            "Unexpected server address. Use the configured public URL.",
        ));
    }
    if write
        && (h
            .get_all(header::ORIGIN)
            .iter()
            .any(|o| o.as_bytes() != conf.public_url.as_bytes())
            || h.get("sec-fetch-site").is_some_and(|v| v == "cross-site"))
    {
        return Err(ApiError::forbidden());
    }
    if let Some(peer) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
        let ip = if conf.trust_proxy {
            h.get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .ok_or_else(ApiError::forbidden)?
        } else {
            peer.0.ip()
        };
        s.guard.check(ip, write, login, conf.mutations_per_minute)?;
    }
    let _permit = if uploading {
        Some(s.guard.uploads.try_acquire().map_err(|_| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server busy. Try again shortly.",
            )
        })?)
    } else {
        None
    };
    if write {
        let max = if uploading { conf.max_bytes } else { 16 * 1024 };
        let too_large = || {
            ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "Request exceeds the configured limit.",
            )
        };
        if h.get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|n| n > max as u64)
        {
            return Err(too_large());
        }
        let (parts, body) = req.into_parts();
        let bytes = tokio::time::timeout(Duration::from_secs(60), to_bytes(body, max))
            .await
            .map_err(|_| ApiError::new(StatusCode::REQUEST_TIMEOUT, "Request timed out."))?
            .map_err(|_| too_large())?;
        req = Request::from_parts(parts, Body::from(bytes));
    }
    Ok(next.run(req).await)
}
