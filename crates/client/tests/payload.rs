use axum::{
    Json, Router,
    body::Bytes,
    http::{HeaderMap, StatusCode},
    routing::{delete, post},
};
use client::Client;
use editor::{Document, Edit, FrameSet, Rect, flatten, plan_crop};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use uuid::Uuid;

const ID: &str = "0123456789abcdef0123456789abcdef";

#[tokio::test]
async fn only_the_marked_crop_arrives_and_retries_reuse_guest_credentials() {
    let bounds = Rect::new(4, 5, 68, 53);
    let outside = Rgba([255, 0, 170, 255]);
    let paper = Rgba([245, 245, 240, 255]);
    let frames = FrameSet::single(RgbaImage::from_fn(80, 60, |x, y| {
        if bounds.contains([x as i32, y as i32]) {
            paper
        } else {
            outside
        }
    }))
    .unwrap();
    let mut doc = Document::default();
    doc.apply(Edit::Line {
        from: [0, 20],
        to: [80, 20],
        color: [60, 70, 80],
        width: 3.,
    });
    doc.apply(Edit::Text {
        at: [8, 7],
        text: "hidden undo history".into(),
        font: editor::TextFont::default(),
        color: [0; 3],
        size: 12.,
    });
    assert!(doc.undo());
    let crop = flatten(&frames, &plan_crop(&frames, bounds).unwrap(), doc.edits());
    let png = crop.png().unwrap();
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", socket.local_addr().unwrap());
    let url = format!("{origin}/s/{ID}");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let delete_tx = tx.clone();
    let receipt = json!({"id":ID,"url":url,"width":64,"height":48,"created_at":1});
    let app = Router::new()
        .route(
            "/v1/shares",
            post(move |headers: HeaderMap, bytes: Bytes| async move {
                tx.send((headers, bytes)).unwrap();
                Json(receipt)
            }),
        )
        .route(
            "/v1/shares/{id}",
            delete(move |headers: HeaderMap| async move {
                delete_tx.send((headers, Bytes::new())).unwrap();
                StatusCode::NO_CONTENT
            }),
        );
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });

    let client = Client::new(&origin).unwrap();
    let request_id = Uuid::new_v4();
    let (progress_tx, mut progress) = tokio::sync::mpsc::unbounded_channel();
    let first = client
        .share_with_progress(&png, request_id, move |sent, total| {
            progress_tx.send((sent, total)).unwrap();
        })
        .await
        .unwrap();
    let len = png.as_bytes().len();
    assert_eq!(progress.try_recv().unwrap(), (len, len));
    assert_eq!(first.url, url);
    let (headers, body) = rx.recv().await.unwrap();
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["idempotency-key"], request_id.to_string());
    assert!(!headers.contains_key("authorization"));
    let secret = headers["x-guest-key"].to_str().unwrap();
    assert_eq!(secret.len(), 64);
    assert!(
        secret
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(body.as_ref(), png.as_bytes());
    let decoded = image::load_from_memory(&body).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (64, 48));
    assert_eq!(decoded, crop.pixels);
    assert!(decoded.pixels().all(|p| *p != outside));
    assert_eq!(decoded.get_pixel(10, 15).0, [60, 70, 80, 255]);
    assert_eq!(decoded.get_pixel(10, 5), &paper);

    let retry = client.clone().share(&png, request_id).await.unwrap();
    assert_eq!(retry, first);
    let (retry_headers, retry_body) = rx.recv().await.unwrap();
    assert_eq!(retry_headers["x-guest-key"], secret);
    assert_eq!(retry_headers["idempotency-key"], request_id.to_string());
    assert_eq!(retry_body, body);
    client.share(&png, Uuid::new_v4()).await.unwrap();
    assert_ne!(rx.recv().await.unwrap().0["x-guest-key"], secret);
    client.revoke(&first.id, request_id).await.unwrap();
    assert_eq!(rx.recv().await.unwrap().0["x-guest-key"], secret);
}

#[test]
fn origin_must_be_https_or_loopback_and_cannot_contain_credentials_or_paths() {
    for local in [
        "https://localhost",
        "http://127.0.0.1:8787",
        "http://[::1]:8000",
    ] {
        assert!(Client::new(local).unwrap().is_loopback());
    }
    assert!(
        !Client::new("https://photos.example.org")
            .unwrap()
            .is_loopback()
    );
    for bad in [
        "http://example.org",
        "https://you:secret@example.org",
        "https://example.org/other",
        "https://example.org/?token=0",
        "https://example.org/#secret",
        "javascript:alert(1)",
        "http://localhost.example.org",
    ] {
        assert!(Client::new(bad).is_err(), "{bad}");
    }
    for good in [
        "http://127.0.0.1:9000",
        "http://[::1]:8000/",
        "http://localhost",
        "https://photos.example.org/",
    ] {
        assert!(Client::new(good).is_ok(), "{good}");
    }
}

#[tokio::test]
async fn browser_login_requires_state_and_exchanges_the_matching_verifier() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    use std::{collections::HashMap, time::Duration};
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", socket.local_addr().unwrap());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let app = Router::new().route(
        "/v1/token",
        post(move |Json(payload): Json<Value>| async move {
            tx.send(payload).unwrap();
            Json(json!({"access_token":"f".repeat(64),"expires_in":3600,"username":"demo"}))
        }),
    );
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let client = Client::new(&origin).unwrap();
    let login = client.begin_login().await.unwrap();
    let url = url::Url::parse(login.authorization_url()).unwrap();
    assert_eq!(url.origin().ascii_serialization(), origin);
    assert_eq!(url.path(), "/authorize");
    let query: HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(query["client_id"], "mangosnip-desktop");
    assert_eq!(query["state"].len(), 43);
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(!query.contains_key("code_verifier"));
    let redirect = &query["redirect_uri"];
    assert!(redirect.starts_with("http://127.0.0.1:"));
    let task = tokio::spawn(login.finish());
    let browser = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let code = "c".repeat(64);
    let callback = format!("{redirect}?code={code}&state={}", query["state"]);
    for invalid in [
        browser.get(&callback).header("host", "other.invalid"),
        browser.get(format!("{redirect}?code={code}&state=no")),
        browser.get(format!("{callback}&state=no")),
    ] {
        assert_eq!(
            invalid.send().await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        assert!(rx.try_recv().is_err());
    }
    let ok = browser.get(&callback).send().await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(ok.headers()["cache-control"], "no-store");
    let account = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(account.username(), Some("demo"));
    assert_eq!(client.username(), None);
    let token = rx.recv().await.unwrap();
    assert_eq!(token["grant_type"], "authorization_code");
    assert_eq!(token["code"], code);
    assert_eq!(token["redirect_uri"], redirect.as_ref());
    let verifier = token["code_verifier"].as_str().unwrap();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        query["code_challenge"]
    );
}

#[tokio::test]
async fn rejects_redirects_and_untrusted_links() {
    use axum::response::Redirect;
    use client::ClientError;
    use protocol::RenderedPng;
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", socket.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/v1/shares",
            post(|| async { Redirect::temporary("/elsewhere") }),
        )
        .route("/elsewhere", post(|| async { StatusCode::FORBIDDEN }));
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let png = RenderedPng::from_encoded(vec![0; 4]);
    let client = Client::new(&origin).unwrap();
    assert!(matches!(
        client.share(&png, Uuid::new_v4()).await,
        Err(ClientError::Rejected(307))
    ));

    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", socket.local_addr().unwrap());
    let app = Router::new().route("/v1/shares", post(|| async {
        Json(json!({"id":ID,"url":format!("https://other.invalid/s/{ID}"),"width":1,"height":1,"created_at":1}))
    }));
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let client = Client::new(&origin).unwrap();
    assert!(matches!(
        client.share(&png, Uuid::new_v4()).await,
        Err(ClientError::InvalidResponse)
    ));
}
