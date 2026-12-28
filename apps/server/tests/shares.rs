use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use serde_json::{Value, json};
use server::{Config, app, auth, open, store};
use std::fs;
use tempfile::tempdir;
use tower::ServiceExt;
use uuid::Uuid;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn png() -> Vec<u8> {
    let mut buffer = vec![];
    PngEncoder::new(&mut buffer)
        .write_image(
            &[255, 0, 0, 255, 100, 200, 74, 0],
            2,
            1,
            ExtendedColorType::Rgba8,
        )
        .unwrap();
    buffer
}

fn upload(id: Uuid, key: &str, body: Vec<u8>) -> Request<Body> {
    Request::post("/v1/shares")
        .header(header::CONTENT_TYPE, "image/png")
        .header("Idempotency-Key", id.to_string())
        .header("X-Guest-Key", key)
        .body(body.into())
        .unwrap()
}

fn revoke(id: &str, key: &str) -> Request<Body> {
    Request::delete(format!("/v1/shares/{id}"))
        .header("X-Guest-Key", key)
        .body(Body::empty())
        .unwrap()
}

async fn request(app: &Router, req: Request<Body>) -> Response {
    app.clone().oneshot(req).await.unwrap()
}

async fn get(app: &Router, path: &str) -> Response {
    request(app, Request::get(path).body(Body::empty()).unwrap()).await
}

async fn bytes(response: Response) -> Vec<u8> {
    to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap()
        .to_vec()
}

async fn created(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::CREATED);
    serde_json::from_slice(&bytes(response).await).unwrap()
}

#[tokio::test]
async fn lost_reply_one_object() {
    let dir = tempdir().unwrap();
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    let request_id = Uuid::new_v4();
    let first = created(request(&service, upload(request_id, KEY, png())).await).await;
    drop(service);
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    let retry = request(&service, upload(request_id, KEY, png())).await;
    assert_eq!(retry.status(), StatusCode::OK);
    assert_eq!(
        first,
        serde_json::from_slice::<Value>(&bytes(retry).await).unwrap()
    );
    assert_eq!(
        std::fs::read_dir(dir.path().join("images"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(first["width"], 2);
    assert_eq!(first["height"], 1);
    assert!(!first.to_string().contains(KEY));
    assert!(!first.to_string().contains(&request_id.to_string()));

    let mut different = png();
    different.extend(b"different");
    let conflict = request(&service, upload(request_id, KEY, different)).await;
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    let other = created(request(&service, upload(request_id, &"a".repeat(64), png())).await).await;
    assert_ne!(other["id"], first["id"]);
}

#[tokio::test]
async fn upgrade_keeps_shared_links_and_the_original_database() {
    let dir = tempdir().unwrap();
    let config = Config::local(dir.path().into());
    let service = app(open(config.clone()).await.unwrap());
    let posted = created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    let path = format!("/i/{id}.png");
    let image = bytes(get(&service, &path).await).await;
    drop(service);

    // Simulate a data directory from before the rename, after a clean shutdown.
    let current = dir.path().join("mangosnip.sqlite3");
    let legacy = dir.path().join("lumenshot.sqlite3");
    fs::rename(&current, &legacy).unwrap();
    let upgraded = app(open(config.clone()).await.unwrap());
    assert!(legacy.is_file() && !current.exists());
    assert_eq!(
        get(&upgraded, &format!("/s/{id}")).await.status(),
        StatusCode::OK
    );
    assert_eq!(bytes(get(&upgraded, &path).await).await, image);
    drop(upgraded);

    // A second database must not trigger cleanup against the wrong set of shares.
    fs::write(&current, []).unwrap();
    assert!(open(config).await.is_err());
    assert_eq!(
        fs::read(dir.path().join(format!("images/{id}.png"))).unwrap(),
        image
    );
}

#[tokio::test]
async fn revoke_hides_page_and_bytes() {
    let dir = tempdir().unwrap();
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    let request_id = Uuid::new_v4();
    let posted = created(request(&service, upload(request_id, KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    let paths = [
        format!("/s/{id}"),
        format!("/i/{id}.png"),
        format!("/t/{id}.png"),
        format!("/v1/shares/{id}"),
    ];
    assert_eq!(
        request(&service, revoke(id, &"a".repeat(64)))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    for path in &paths {
        let response = get(&service, path).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("no-store")
        );
    }
    assert_eq!(
        request(&service, revoke(id, KEY)).await.status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        std::fs::read_dir(dir.path().join("images"))
            .unwrap()
            .count(),
        0
    );
    for path in &paths {
        assert_eq!(get(&service, path).await.status(), StatusCode::NOT_FOUND);
    }
    let retry = request(&service, upload(request_id, KEY, png())).await;
    assert_eq!(retry.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn oversized_image_rejected() {
    let dir = tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    config.max_pixels = 1;
    config.max_bytes = png().len();
    let service = app(open(config).await.unwrap());
    for body in [png(), vec![0; png().len() + 1]] {
        let response = request(&service, upload(Uuid::new_v4(), KEY, body)).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
    assert_eq!(
        std::fs::read_dir(dir.path().join("images"))
            .unwrap()
            .count(),
        0
    );
}

#[tokio::test]
async fn reencodes_only_visible_pixels() {
    let dir = tempdir().unwrap();
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    let mut untrusted = png();
    untrusted.extend(b"extra content that must never be published");
    let posted = created(request(&service, upload(Uuid::new_v4(), KEY, untrusted)).await).await;
    let id = posted["id"].as_str().unwrap();
    let response = get(&service, &format!("/i/{id}.png")).await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    let served = bytes(response).await;
    assert!(!served.windows(13).any(|s| s == b"extra content"));
    let decoded = image::load_from_memory(&served).unwrap().to_rgba8();
    assert_eq!(decoded.as_raw(), &[255, 0, 0, 255, 0, 0, 0, 255]);
}

#[tokio::test]
async fn concurrent_retries_share_one_storage_allocation() {
    let dir = tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    config.max_storage = 128;
    let service = app(open(config).await.unwrap());
    let request_id = Uuid::new_v4();
    let (a, b) = tokio::join!(
        request(&service, upload(request_id, KEY, png())),
        request(&service, upload(request_id, KEY, png()))
    );
    let mut statuses = [a.status(), b.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CREATED]);
    let body = bytes(a).await;
    assert_eq!(body, bytes(b).await);
    let posted: Value = serde_json::from_slice(&body).unwrap();
    let id = posted["id"].as_str().unwrap();
    let full = request(&service, upload(Uuid::new_v4(), KEY, png())).await;
    assert_eq!(full.status(), StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(
        request(&service, revoke(id, KEY)).await.status(),
        StatusCode::NO_CONTENT
    );
    created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
}

#[tokio::test]
async fn older_backup_and_orphan_do_not_resurrect_a_revoked_share() {
    let dir = tempdir().unwrap();
    let config = Config::local(dir.path().into());
    let service = app(open(config.clone()).await.unwrap());
    let request_id = Uuid::new_v4();
    let posted = created(request(&service, upload(request_id, KEY, png())).await).await;
    let live = created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    let survivor = live["id"].as_str().unwrap();
    let images = dir.path().join("images");
    let image = images.join(format!("{id}.png"));
    let database = dir.path().join("mangosnip.sqlite3");
    drop(service); // close the last connection to checkpoint the database
    let old_db = fs::read(&database).unwrap();
    let old_image = fs::read(&image).unwrap();
    let service = app(open(config.clone()).await.unwrap());
    assert_eq!(
        request(&service, revoke(id, KEY)).await.status(),
        StatusCode::NO_CONTENT
    );
    drop(service);
    fs::write(&database, old_db).unwrap();
    fs::write(&image, old_image).unwrap();
    let orphan = images.join(format!("{}.png", "e".repeat(32)));
    fs::write(&orphan, b"partial upload").unwrap();

    let service = app(open(config).await.unwrap());
    assert!(!orphan.exists() && !image.exists());
    assert_eq!(
        get(&service, &format!("/s/{id}")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&service, &format!("/i/{id}.png")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&service, &format!("/s/{survivor}")).await.status(),
        StatusCode::OK
    );
    let retry = request(&service, upload(request_id, KEY, png())).await;
    assert_eq!(retry.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn retention_hides_immediately_and_reclaims_disk_during_maintenance() {
    let dir = tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    config.retention_secs = 3600;
    let state = open(config).await.unwrap();
    let service = app(state.clone());
    let request_id = Uuid::new_v4();
    let posted = created(request(&service, upload(request_id, KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    state
        .blocking(|db| {
            db.execute("UPDATE shares SET created_at=created_at-3601", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        get(&service, &format!("/s/{id}")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&service, &format!("/i/{id}.png")).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&service, &format!("/t/{id}.png")).await.status(),
        StatusCode::NOT_FOUND
    );
    store::reconcile(&state).await.unwrap();
    assert_eq!(fs::read_dir(dir.path().join("images")).unwrap().count(), 0);
    assert_eq!(
        request(&service, upload(request_id, KEY, png()))
            .await
            .status(),
        StatusCode::CONFLICT
    );
}

fn striped_image(width: u32, height: u32, green: u8) -> Vec<u8> {
    let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([
            if x % 2 == 0 { 0 } else { 200 },
            green,
            if y % 2 == 0 { 0 } else { 240 },
            255,
        ])
    });
    let mut buffer = vec![];
    PngEncoder::new(&mut buffer)
        .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
        .unwrap();
    buffer
}

#[tokio::test]
async fn thumbnails_preserve_proportions_and_average_pixels_without_upscaling() {
    let dir = tempdir().unwrap();
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    for (width, height, expected) in [
        (1600, 40, (800, 20)),
        (36, 1000, (18, 500)),
        (1601, 900, (800, 450)),
        (8, 6, (8, 6)),
        (1, 1050, (1, 500)),
    ] {
        let body = striped_image(width, height, 17);
        let posted = created(request(&service, upload(Uuid::new_v4(), KEY, body)).await).await;
        let id = posted["id"].as_str().unwrap();
        let path = format!("/t/{id}.png");
        let reply = get(&service, &path).await;
        assert_eq!(reply.status(), StatusCode::OK);
        assert_eq!(reply.headers()[header::CONTENT_TYPE], "image/png");
        let decoded = image::load_from_memory(&bytes(reply).await)
            .unwrap()
            .to_rgba8();
        assert_eq!(decoded.dimensions(), expected);
        if width == expected.0 * 2 && height == expected.1 * 2 {
            assert!(decoded.pixels().all(|pixel| pixel.0 == [100, 17, 120, 255]));
        }
        assert_eq!(
            request(&service, revoke(id, KEY)).await.status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(get(&service, &path).await.status(), StatusCode::NOT_FOUND);
    }
    assert_eq!(fs::read_dir(dir.path().join("images")).unwrap().count(), 0);
}

#[tokio::test]
async fn concurrent_gallery_thumbnails_queue_until_capacity_is_available() {
    let dir = tempdir().unwrap();
    let service = app(open(Config::local(dir.path().into())).await.unwrap());
    let mut ids = Vec::new();
    for green in 0..24 {
        let body = striped_image(1600, 8, green);
        let posted = created(request(&service, upload(Uuid::new_v4(), KEY, body)).await).await;
        ids.push(posted["id"].as_str().unwrap().to_owned());
    }
    let mut tasks = tokio::task::JoinSet::new();
    for (green, id) in ids.into_iter().enumerate() {
        let service = service.clone();
        tasks.spawn(async move {
            let reply = get(&service, &format!("/t/{id}.png")).await;
            assert_eq!(reply.status(), StatusCode::OK);
            let decoded = image::load_from_memory(&bytes(reply).await)
                .unwrap()
                .to_rgba8();
            assert_eq!(decoded.dimensions(), (800, 4));
            assert_eq!(decoded.get_pixel(799, 3).0, [100, green as u8, 120, 255]);
        });
    }
    while let Some(done) = tasks.join_next().await {
        done.unwrap();
    }
    assert_eq!(fs::read_dir(dir.path().join("images")).unwrap().count(), 24);
}

#[tokio::test]
async fn reported_share_can_be_taken_down_by_operator() {
    let dir = tempdir().unwrap();
    let state = open(Config::local(dir.path().into())).await.unwrap();
    let service = app(state.clone());
    let posted = created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    let report = || {
        Request::post("/v1/reports")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"id": id, "reason": "Private information"}).to_string(),
            ))
            .unwrap()
    };
    for _ in 0..2 {
        assert_eq!(
            request(&service, report()).await.status(),
            StatusCode::NO_CONTENT
        );
    }
    let queue = store::reports(&state).await.unwrap();
    assert_eq!(queue.len(), 1);
    assert!(queue[0].contains(id) && queue[0].contains("Private information"));
    store::takedown(&state, id).await.unwrap();
    assert!(store::reports(&state).await.unwrap().is_empty());
    assert_eq!(
        request(&service, report()).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&service, &format!("/s/{id}")).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn malformed_or_unauthorized_uploads_create_no_files() {
    let dir = tempdir().unwrap();
    let config = Config::local(dir.path().into());
    let service = app(open(config.clone()).await.unwrap());
    for req in [
        upload(Uuid::nil(), KEY, png()),
        upload(Uuid::new_v4(), "too-short", png()),
        upload(Uuid::new_v4(), KEY, b"invalid".to_vec()),
    ] {
        assert_eq!(
            request(&service, req).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let mut invalid_auth = upload(Uuid::new_v4(), KEY, png());
    invalid_auth
        .headers_mut()
        .insert(header::AUTHORIZATION, "Bearer invalid".parse().unwrap());
    assert_eq!(
        request(&service, invalid_auth).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let mut wrong_type = upload(Uuid::new_v4(), KEY, png());
    wrong_type.headers_mut().remove(header::CONTENT_TYPE);
    assert_eq!(
        request(&service, wrong_type).await.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    let service = app(open(Config {
        allow_guests: false,
        ..config
    })
    .await
    .unwrap());
    assert_eq!(
        request(&service, upload(Uuid::new_v4(), KEY, png()))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(fs::read_dir(dir.path().join("images")).unwrap().count(), 0);
}

#[tokio::test]
async fn guest_can_revoke_after_uploads_are_disabled_even_with_a_browser_cookie() {
    let dir = tempdir().unwrap();
    let mut config = Config::local(dir.path().into());
    let service = app(open(config.clone()).await.unwrap());
    let posted = created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
    let id = posted["id"].as_str().unwrap();
    drop(service);
    config.allow_guests = false;
    let service = app(open(config).await.unwrap());
    let mut invalid = revoke(id, KEY);
    invalid
        .headers_mut()
        .insert(header::AUTHORIZATION, "Bearer invalid".parse().unwrap());
    assert_eq!(
        request(&service, invalid).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let mut with_cookie = revoke(id, KEY);
    with_cookie
        .headers_mut()
        .insert(header::COOKIE, "mangosnip=expired".parse().unwrap());
    assert_eq!(
        request(&service, with_cookie).await.status(),
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn cli_cleanup_waits_for_an_active_publication() {
    let dir = tempdir().unwrap();
    let config = Config::local(dir.path().into());
    let state = open(config.clone()).await.unwrap();
    let cli = open(config.clone()).await.unwrap();
    let service = app(state.clone());
    let posted = created(request(&service, upload(Uuid::new_v4(), KEY, png())).await).await;
    let before = posted["id"].as_str().unwrap();
    let after = Uuid::new_v4().simple().to_string();
    let images = dir.path().join("images");
    // Hold a real writer transaction at the moment where the image file is present
    // but readers on other connections still see only the previously committed row.
    {
        let db = state.db.lock().unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        db.execute("UPDATE shares SET id=?1 WHERE id=?2", [&after, before])
            .unwrap();
        fs::rename(
            images.join(format!("{before}.png")),
            images.join(format!("{after}.png")),
        )
        .unwrap();
    }
    let mut cleanup = Box::pin(store::reconcile(&cli));
    let mut startup = Box::pin(open(config));
    let wait = std::time::Duration::from_millis(100);
    let (a, b) = tokio::join!(
        tokio::time::timeout(wait, &mut cleanup),
        tokio::time::timeout(wait, &mut startup)
    );
    assert!(a.is_err() && b.is_err());
    state.db.lock().unwrap().execute_batch("COMMIT").unwrap();
    cleanup.await.unwrap();
    let operator = startup.await.unwrap();
    let path = format!("/i/{after}.png");
    assert_eq!(get(&service, &path).await.status(), StatusCode::OK);
    store::takedown(&operator, &after).await.unwrap();
    assert_eq!(get(&service, &path).await.status(), StatusCode::NOT_FOUND);
    store::reconcile(&state).await.unwrap();
    assert_eq!(fs::read_dir(dir.path().join("revoked")).unwrap().count(), 1);
}

async fn gallery_with_images(
    dir: &tempfile::TempDir,
    images: &[(&str, u32, u32)],
) -> (Router, String) {
    let state = open(Config::local(dir.path().into())).await.unwrap();
    let password = "only for this local synthetic account";
    auth::create_user(&state, "owner", password).await.unwrap();
    let service = app(state.clone());
    let login = Request::post("/v1/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"username": "owner", "password": password}).to_string(),
        ))
        .unwrap();
    let reply = request(&service, login).await;
    let cookie = reply.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let profile: Value = serde_json::from_slice(&bytes(reply).await).unwrap();
    let csrf = profile["csrf_token"].as_str().unwrap();
    let start = server::now() - images.len() as i64;
    for (index, &(caption, width, height)) in images.iter().enumerate() {
        let post = Request::post("/v1/shares")
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::COOKIE, &cookie)
            .header("X-CSRF-Token", csrf)
            .header("Idempotency-Key", Uuid::new_v4().to_string())
            .body(striped_image(width, height, 0).into())
            .unwrap();
        let share = created(request(&service, post).await).await;
        let id = share["id"].as_str().unwrap();
        state
            .db
            .lock()
            .unwrap()
            .execute(
                "UPDATE shares SET created_at=?1 WHERE id=?2",
                (start + index as i64, id),
            )
            .unwrap();
        let patch = Request::patch(format!("/v1/shares/{id}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, &cookie)
            .header("X-CSRF-Token", csrf)
            .body(Body::from(json!({"caption":caption}).to_string()))
            .unwrap();
        assert_eq!(request(&service, patch).await.status(), StatusCode::OK);
    }
    (service, cookie)
}

fn gallery_request(cookie: &str, query: &str) -> Request<Body> {
    Request::get(format!("/v1/me/shares?{query}"))
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn gallery_orders_before_pagination_and_rejects_unknown_orders() {
    let dir = tempdir().unwrap();
    let (service, cookie) = gallery_with_images(
        &dir,
        &[("Bee", 7, 1), ("alpha", 2, 4), ("", 5, 2), ("Cat", 3, 2)],
    )
    .await;
    for (query, expected) in [
        ("", ["Cat", "", "alpha", "Bee"]),
        ("&order=newest", ["Cat", "", "alpha", "Bee"]),
        ("&order=oldest", ["Bee", "alpha", "", "Cat"]),
        ("&order=caption", ["alpha", "Bee", "Cat", ""]),
        ("&order=largest", ["", "alpha", "Bee", "Cat"]),
    ] {
        for offset in [0, 2] {
            let page = format!("limit=2&offset={offset}{query}");
            let reply = request(&service, gallery_request(&cookie, &page)).await;
            assert_eq!(reply.status(), StatusCode::OK);
            let gallery: protocol::Gallery = serde_json::from_slice(&bytes(reply).await).unwrap();
            assert_eq!(gallery.total, 4);
            let captions: Vec<_> = gallery
                .items
                .iter()
                .map(|item| item.caption.as_str())
                .collect();
            assert_eq!(captions, expected[offset..offset + 2], "{page}");
        }
    }
    let invalid = gallery_request(&cookie, "order=random");
    assert_eq!(
        request(&service, invalid).await.status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn caption_search_is_literal_and_paginates_matches() {
    let dir = tempdir().unwrap();
    let (service, cookie) = gallery_with_images(
        &dir,
        &[
            ("North Øre 3%_a", 2, 1),
            ("ordinary", 2, 1),
            ("South øre 3%_a", 2, 1),
            ("South øre 39za", 2, 1),
        ],
    )
    .await;
    let list = |query: &str| gallery_request(&cookie, query);
    let mut ids = Vec::new();
    for offset in 0..2 {
        let reply = request(
            &service,
            list(&format!(
                "q=%C3%B8RE%203%25_a&order=caption&limit=1&offset={offset}"
            )),
        )
        .await;
        assert_eq!(reply.status(), StatusCode::OK);
        let gallery: Value = serde_json::from_slice(&bytes(reply).await).unwrap();
        assert_eq!(gallery["total"], 2);
        assert_eq!(gallery["items"].as_array().unwrap().len(), 1);
        assert_eq!(
            gallery["items"][0]["caption"],
            ["North Øre 3%_a", "South øre 3%_a"][offset]
        );
        ids.push(gallery["items"][0]["id"].clone());
    }
    assert_ne!(ids[0], ids[1]);
    let all: Value =
        serde_json::from_slice(&bytes(request(&service, list("q=")).await).await).unwrap();
    assert_eq!(all["total"], 4);
    assert_eq!(
        request(&service, list(&format!("q={}", "x".repeat(501))))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
}
