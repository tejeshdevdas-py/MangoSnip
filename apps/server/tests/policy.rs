use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode as Status, header},
};
use server::{Config, app, open};
use std::net::SocketAddr;
use tower::ServiceExt;

#[test]
fn server_settings_fall_back_to_the_previous_prefix_per_variable() {
    let old = tempfile::tempdir().unwrap();
    let new = tempfile::tempdir().unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_mangosnip-server"));
    command
        .env_clear()
        .env("LUMENSHOT_DATA_DIR", old.path())
        .env("LUMENSHOT_MAX_BYTES", "invalid")
        .arg("cleanup");
    let rejected = command.output().unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("LUMENSHOT_MAX_BYTES"));
    command.env("MANGOSNIP_MAX_BYTES", "1024");
    assert!(command.output().unwrap().status.success());
    assert!(old.path().join("mangosnip.sqlite3").is_file());
    command.env("MANGOSNIP_DATA_DIR", new.path());
    assert!(command.output().unwrap().status.success());
    assert!(new.path().join("mangosnip.sqlite3").is_file());
}

fn request(method: &str, path: &str, host: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host)
        .extension(ConnectInfo("127.0.0.1:2345".parse::<SocketAddr>().unwrap()))
}

#[tokio::test]
async fn browser_boundaries_and_pre_handler_limits() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    config.max_bytes = 32;
    let service = app(open(config).await.unwrap());
    let host = "127.0.0.1:8787";
    let response = service
        .clone()
        .oneshot(
            request("GET", "/gallery", host)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let headers = response.headers();
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(headers["x-robots-tag"], "noindex, nofollow, noarchive");
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    for (req, expected) in [
        (
            request("GET", "/gallery", "other.test"),
            Status::BAD_REQUEST,
        ),
        (
            request("POST", "/v1/login", host).header(header::ORIGIN, "https://other.test"),
            Status::FORBIDDEN,
        ),
        (
            request("POST", "/v1/reports", host).header("Sec-Fetch-Site", "cross-site"),
            Status::FORBIDDEN,
        ),
        (
            request("POST", "/v1/shares", host).header(header::CONTENT_LENGTH, "33"),
            Status::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let r = service
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), expected);
    }
    let body = Body::from(vec![0; 33]);
    assert_eq!(
        service
            .oneshot(request("POST", "/v1/shares", host).body(body).unwrap())
            .await
            .unwrap()
            .status(),
        Status::PAYLOAD_TOO_LARGE
    );
}

#[tokio::test]
async fn proxy_address_must_be_explicit_and_rates_follow_the_configured_peer() {
    for trusted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::local(dir.path().into());
        config.public_url = "https://images.example.test".to_owned();
        config.trust_proxy = trusted;
        config.mutations_per_minute = 1;
        let service = app(open(config).await.unwrap());
        let call = |ip: &'static str| {
            let req = request("POST", "/v1/logout", "images.example.test")
                .header("X-Forwarded-For", ip)
                .body(Body::empty())
                .unwrap();
            service.clone().oneshot(req)
        };
        if trusted {
            assert_eq!(
                call("192.0.2.1, 192.0.2.2").await.unwrap().status(),
                Status::FORBIDDEN
            );
        }
        assert_eq!(
            call("192.0.2.1").await.unwrap().status(),
            Status::UNAUTHORIZED
        );
        assert_eq!(
            call("192.0.2.1").await.unwrap().status(),
            Status::TOO_MANY_REQUESTS
        );
        assert_eq!(
            call("192.0.2.2").await.unwrap().status(),
            if trusted {
                Status::UNAUTHORIZED
            } else {
                Status::TOO_MANY_REQUESTS
            }
        );
    }
}
