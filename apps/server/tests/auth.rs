use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use server::{AppState, Config, app, auth, open};
use sha2::{Digest, Sha256};
use tower::ServiceExt;
use url::Url;

const PASSWORD: &str = "test-only passphrase";
const CALLBACK: &str = "http://127.0.0.1:49153/callback";
const CLIENT: &str = "lumenshot-desktop";

async fn request(state: &AppState, path: &str, headers: &[(&str, &str)], body: Value) -> Response {
    let mut req = if path == "/v1/me" {
        Request::get(path)
    } else {
        Request::post(path)
    };
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        req = req.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    };
    app(state.clone())
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap()
}

async fn success(reply: Response) -> Value {
    assert_eq!(reply.status(), StatusCode::OK);
    let body = to_bytes(reply.into_body(), 8192).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

async fn login(state: &AppState) -> (String, String) {
    let reply = request(
        state,
        "/v1/login",
        &[],
        json!({"username":"alex","password":PASSWORD}),
    )
    .await;
    let set = reply.headers()[header::SET_COOKIE].to_str().unwrap();
    for attr in ["HttpOnly", "SameSite=Strict", "Max-Age="] {
        assert!(set.contains(attr));
    }
    if state.config.public_url.starts_with("https://") {
        assert!(set.starts_with("__Host-"));
        assert!(set.contains("Secure"));
        assert!(set.split("; ").any(|p| p == "Path=/"));
        assert!(!set.contains("Domain="));
    } else {
        assert!(set.split("; ").any(|p| p == "Path=/v1/"));
    }
    let cookie = set.split_once(';').unwrap().0.to_owned();
    let data = success(reply).await;
    assert_eq!(data["username"], "Alex");
    (cookie, data["csrf_token"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn local_account_cookie_csrf_and_session_expiry() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    config.public_url = "https://shots.example".into();
    let state = open(config).await.unwrap();
    assert!(
        auth::create_user(&state, "bad name", PASSWORD)
            .await
            .is_err()
    );
    assert!(auth::create_user(&state, "Alex", "short").await.is_err());
    auth::create_user(&state, "Alex", PASSWORD).await.unwrap();
    assert!(auth::create_user(&state, "alex", PASSWORD).await.is_err());
    let reply = request(
        &state,
        "/v1/login",
        &[("content-type", "text/plain")],
        Value::Null,
    )
    .await;
    assert_eq!(reply.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    for name in ["Alex", "unknown"] {
        let reply = request(
            &state,
            "/v1/login",
            &[],
            json!({"username":name,"password":"incorrect password"}),
        )
        .await;
        assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
        assert!(!reply.headers().contains_key(header::SET_COOKIE));
    }
    let (cookie, csrf) = login(&state).await;
    let browser = [("cookie", cookie.as_str())];
    let me = success(request(&state, "/v1/me", &browser, Value::Null).await).await;
    assert_eq!(me["csrf_token"], csrf);
    for added in [("authorization", "Bearer invalid"), ("cookie", &cookie)] {
        let reply = request(&state, "/v1/me", &[browser[0], added], Value::Null).await;
        assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    }
    let secret = cookie.split_once('=').unwrap().1;
    let bearer = format!("Bearer {secret}");
    let reply = request(&state, "/v1/me", &[("authorization", &bearer)], Value::Null).await;
    assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    for headers in [
        vec![browser[0]],
        vec![browser[0], ("x-csrf-token", "invalid")],
    ] {
        let reply = request(&state, "/v1/logout", &headers, Value::Null).await;
        assert_eq!(reply.status(), StatusCode::FORBIDDEN);
    }
    {
        let db = state.db.lock().unwrap();
        let hash: String = db
            .query_row("SELECT password_hash FROM users", [], |r| r.get(0))
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));
        let stored: String = db
            .query_row("SELECT token_hash FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored, secret);
        assert_ne!(stored, csrf);
        db.execute("UPDATE sessions SET expires_at = 0", [])
            .unwrap();
    }
    assert_eq!(
        request(&state, "/v1/me", &browser, Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    auth::cleanup(&state).await.unwrap();
    let left: i64 = state
        .db
        .lock()
        .unwrap()
        .query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

fn grant(verifier: &str) -> Value {
    json!({
        "client_id": CLIENT, "redirect_uri": CALLBACK, "state": URL_SAFE_NO_PAD.encode([10u8;32]),
        "code_challenge": URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        "code_challenge_method":"S256", "response_type":"code"
    })
}

#[tokio::test]
async fn login_rejects_cross_origin_and_rotates_the_presented_browser_session() {
    let dir = tempfile::tempdir().unwrap();
    let state = open(Config::local(dir.path().into())).await.unwrap();
    auth::create_user(&state, "Alex", PASSWORD).await.unwrap();
    let credentials = json!({"username":"alex","password":PASSWORD});
    let foreign = request(
        &state,
        "/v1/login",
        &[("origin", "https://other.example")],
        credentials.clone(),
    )
    .await;
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
    assert!(!foreign.headers().contains_key(header::SET_COOKIE));
    let (old, old_csrf) = login(&state).await;
    let prior = [("cookie", old.as_str())];
    let reply = request(&state, "/v1/login", &prior, credentials).await;
    let new = reply.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split_once(';')
        .unwrap()
        .0
        .to_owned();
    let profile = success(reply).await;
    assert_ne!(old, new);
    assert_ne!(old_csrf, profile["csrf_token"]);
    assert_eq!(
        request(&state, "/v1/me", &prior, Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let stale = [
        ("cookie", new.as_str()),
        ("x-csrf-token", old_csrf.as_str()),
    ];
    assert_eq!(
        request(&state, "/v1/logout", &stale, Value::Null)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&state, "/v1/me", &stale[..1], Value::Null)
            .await
            .status(),
        StatusCode::OK
    );
}

async fn authorize(state: &AppState, browser: &[(&str, &str)], verifier: &str) -> Value {
    let params = grant(verifier);
    let reply = success(request(state, "/v1/authorize", browser, params.clone()).await).await;
    let redirect = Url::parse(reply["redirect_url"].as_str().unwrap()).unwrap();
    assert_eq!(redirect.as_str().split_once('?').unwrap().0, CALLBACK);
    let pairs = redirect
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs["state"], params["state"].as_str().unwrap());
    json!({
        "client_id":CLIENT, "grant_type":"authorization_code", "redirect_uri":CALLBACK,
        "code":pairs["code"], "code_verifier":verifier,
    })
}

#[tokio::test]
async fn desktop_pkce_code_is_single_use_and_bound_to_browser_client_and_callback() {
    let dir = tempfile::tempdir().unwrap();
    let state = open(Config::local(dir.path().into())).await.unwrap();
    auth::create_user(&state, "Alex", PASSWORD).await.unwrap();
    let (cookie, csrf) = login(&state).await;
    let browser = [("cookie", cookie.as_str()), ("x-csrf-token", csrf.as_str())];
    let verifier = URL_SAFE_NO_PAD.encode([7u8; 32]);
    let reply = request(&state, "/v1/authorize", &browser[..1], grant(&verifier)).await;
    assert_eq!(reply.status(), StatusCode::FORBIDDEN);
    for (key, value) in [
        ("code_challenge_method", "plain"),
        ("code_challenge", "invalid"),
        ("state", "invalid"),
        ("client_id", "other"),
        ("redirect_uri", "http://127.0.0.1:0/callback"),
        (
            "redirect_uri",
            "http://127.0.0.1:49153@other.example/callback",
        ),
        ("redirect_uri", "http://localhost:49153/callback"),
        ("redirect_uri", "http://127.0.0.1:49153/other/../callback"),
        (
            "redirect_uri",
            "http://127.0.0.1:49153/callback?query=extra",
        ),
    ] {
        let mut bad = grant(&verifier);
        bad[key] = json!(value);
        assert_eq!(
            request(&state, "/v1/authorize", &browser, bad)
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let exchange = authorize(&state, &browser, &verifier).await;
    for (key, value) in [
        ("redirect_uri", "http://127.0.0.1:49154/callback"),
        ("client_id", "other"),
        ("code_verifier", &URL_SAFE_NO_PAD.encode([8u8; 32])),
    ] {
        let mut invalid = exchange.clone();
        invalid[key] = json!(value);
        assert!(
            request(&state, "/v1/token", &[], invalid)
                .await
                .status()
                .is_client_error()
        );
    }
    let (first, second) = tokio::join!(
        request(&state, "/v1/token", &[], exchange.clone()),
        request(&state, "/v1/token", &[], exchange),
    );
    let (ok, replay) = if first.status().is_success() {
        (first, second)
    } else {
        (second, first)
    };
    assert!(replay.status().is_client_error());
    let token = success(ok).await;
    assert_eq!(token["username"], "Alex");
    assert!(token["expires_in"].as_u64().unwrap() > 0);
    let bearer = format!("Bearer {}", token["access_token"].as_str().unwrap());
    let desktop = [("authorization", bearer.as_str())];
    let me = success(request(&state, "/v1/me", &desktop, Value::Null).await).await;
    assert_eq!(me["username"], "Alex");
    assert_eq!(
        request(&state, "/v1/authorize", &desktop, grant(&verifier))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&state, "/v1/logout", &desktop, Value::Null)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&state, "/v1/me", &desktop, Value::Null)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let stale = authorize(&state, &browser, &verifier).await;
    state
        .db
        .lock()
        .unwrap()
        .execute("UPDATE authorization_codes SET expires_at = 0", [])
        .unwrap();
    assert!(
        request(&state, "/v1/token", &[], stale)
            .await
            .status()
            .is_client_error()
    );
    let pending = authorize(&state, &browser, &verifier).await;
    assert_eq!(
        request(&state, "/v1/logout", &browser, Value::Null)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert!(
        request(&state, "/v1/token", &[], pending)
            .await
            .status()
            .is_client_error()
    );
}

#[tokio::test]
async fn password_reset_invalidates_browser_desktop_and_unredeemed_codes() {
    let dir = tempfile::tempdir().unwrap();
    let state = open(Config::local(dir.path().into())).await.unwrap();
    auth::create_user(&state, "Alex", PASSWORD).await.unwrap();
    let (cookie, csrf) = login(&state).await;
    let browser = [("cookie", cookie.as_str()), ("x-csrf-token", csrf.as_str())];
    let verifier = URL_SAFE_NO_PAD.encode([99u8; 32]);
    let exchange = authorize(&state, &browser, &verifier).await;
    let token = success(request(&state, "/v1/token", &[], exchange).await).await;
    let bearer = format!("Bearer {}", token["access_token"].as_str().unwrap());
    let pending = authorize(&state, &browser, &verifier).await;
    auth::reset_password(&state, "Alex", "replacement passphrase")
        .await
        .unwrap();
    for header in [browser[0], ("authorization", &bearer)] {
        assert_eq!(
            request(&state, "/v1/me", &[header], Value::Null)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert!(
        request(&state, "/v1/token", &[], pending)
            .await
            .status()
            .is_client_error()
    );
    for (password, expected) in [
        (PASSWORD, StatusCode::UNAUTHORIZED),
        ("replacement passphrase", StatusCode::OK),
    ] {
        let reply = request(
            &state,
            "/v1/login",
            &[],
            json!({"username":"Alex","password":password}),
        )
        .await;
        assert_eq!(reply.status(), expected);
    }
}
