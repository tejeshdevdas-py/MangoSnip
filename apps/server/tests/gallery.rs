//! Exercise the real desktop client against an ephemeral local server and a separate browser session.
use client::Client;
use editor::{FrameSet, Rect, flatten, plan_crop};
use image::{Rgba, RgbaImage};
use reqwest::{Client as Browser, StatusCode as Status, header};
use serde_json::{Value, json};
use server::{AppState, Config, auth};
use std::{collections::HashMap, net::SocketAddr, time::Duration};
use tempfile::{TempDir, tempdir};
use tokio::{net::TcpListener, task::JoinHandle};
use uuid::Uuid;

const PASSWORD: &str = "a local test account passphrase";

struct Site {
    origin: String,
    browser: Browser,
    task: JoinHandle<()>,
    state: AppState,
    dir: TempDir,
}
impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Site {
    async fn start() -> Self {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = Config::local(dir.path().into());
        config.bind = listener.local_addr().unwrap();
        config.public_url = format!("http://{}", config.bind);
        let origin = config.public_url.clone();
        let state = server::open(config).await.unwrap();
        let service =
            server::app(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let task = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let browser = Browser::builder()
            .no_proxy()
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap();
        Self {
            origin,
            browser,
            task,
            state,
            dir,
        }
    }
    fn guest(&self) -> Client {
        Client::new(&self.origin).unwrap()
    }
    fn url(&self, path: &str) -> String {
        format!("{}{}", self.origin, path)
    }
    async fn login(&self, name: &str) -> (String, String) {
        auth::create_user(&self.state, name, PASSWORD)
            .await
            .unwrap();
        let response = self
            .browser
            .post(self.url("/v1/login"))
            .json(&json!({"username":name,"password":PASSWORD}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let cookie = response.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let json = response.json::<Value>().await.unwrap();
        (cookie, json["csrf_token"].as_str().unwrap().to_string())
    }
    async fn desktop(&self, cookie: &str, csrf: &str) -> Client {
        let login = self.guest().begin_login().await.unwrap();
        let url = url::Url::parse(login.authorization_url()).unwrap();
        let input: HashMap<_, _> = url.query_pairs().into_owned().collect();
        let grant = self
            .browser
            .post(self.url("/v1/authorize"))
            .header(header::COOKIE, cookie)
            .header("X-CSRF-Token", csrf)
            .json(&input)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let callback = self
            .browser
            .get(grant["redirect_url"].as_str().unwrap())
            .send();
        let (desktop, response) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(login.finish(), callback)
        })
        .await
        .unwrap();
        assert_eq!(response.unwrap().status(), Status::OK);
        desktop.unwrap()
    }
    async fn unavailable(&self, id: &str) {
        for path in [
            format!("/s/{id}"),
            format!("/i/{id}.png"),
            format!("/t/{id}.png"),
            format!("/v1/shares/{id}"),
        ] {
            let r = self.browser.get(self.url(&path)).send().await.unwrap();
            assert_eq!(r.status(), Status::NOT_FOUND, "{path}");
            assert!(
                r.headers()[header::CACHE_CONTROL]
                    .to_str()
                    .unwrap()
                    .contains("no-store")
            );
        }
    }
}

fn crop() -> protocol::RenderedPng {
    let frame = FrameSet::single(RgbaImage::from_fn(20, 25, |x, y| {
        Rgba([x as u8, y as u8, 32, 255])
    }))
    .unwrap();
    let plan = plan_crop(&frame, Rect::new(4, 6, 14, 18)).unwrap();
    flatten(&frame, &plan, &[]).png().unwrap()
}

#[tokio::test]
async fn guest_stays_out_of_gallery() {
    let site = Site::start().await;
    let (cookie, csrf) = site.login("maya").await;
    let owner = site.desktop(&cookie, &csrf).await;
    assert_eq!(owner.username(), Some("maya"));
    let guest = site.guest();
    let key = Uuid::new_v4();
    let first = guest.share(&crop(), key).await.unwrap();
    let retry = guest.share(&crop(), key).await.unwrap();
    assert_eq!(first, retry);
    assert_eq!(first.url, site.url(&format!("/s/{}", first.id)));
    assert_eq!(owner.gallery(48, 0).await.unwrap().total, 0);
    assert!(site.guest().revoke(&first.id, key).await.is_err());
    let bytes = site
        .browser
        .get(site.url(&format!("/i/{}.png", first.id)))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!(img.dimensions(), (10, 12));
    assert_eq!(img.get_pixel(0, 0), &Rgba([4, 6, 32, 255]));
    guest.revoke(&first.id, key).await.unwrap();
    site.unavailable(&first.id).await;
}

#[tokio::test]
async fn other_user_cannot_edit() {
    let site = Site::start().await;
    let (cookie, csrf) = site.login("sam").await;
    let owner = site.desktop(&cookie, &csrf).await;
    let (other, other_csrf) = site.login("casey").await;
    let stranger = site.desktop(&other, &other_csrf).await;
    let key = Uuid::new_v4();
    let item = owner.share(&crop(), key).await.unwrap();
    let path = site.url(&format!("/v1/shares/{}", item.id));
    let caption = "A & B <notes>";
    assert_eq!(
        site.browser
            .patch(&path)
            .header(header::COOKIE, &cookie)
            .json(&json!({"caption":caption}))
            .send()
            .await
            .unwrap()
            .status(),
        Status::FORBIDDEN
    );
    assert!(stranger.caption(&item.id, "no").await.is_err());
    assert!(stranger.revoke(&item.id, key).await.is_err());
    assert_eq!(stranger.gallery(48, 0).await.unwrap().total, 0);
    owner.caption(&item.id, caption).await.unwrap();
    let listed = site
        .browser
        .get(site.url("/v1/me/shares?limit=1&offset=0"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap()
        .json::<protocol::Gallery>()
        .await
        .unwrap();
    assert_eq!(listed.items[0].caption, caption);
    assert_eq!(
        owner.gallery(48, 0).await.unwrap().items[0],
        listed.items[0]
    );
    assert_eq!(
        site.browser
            .delete(path)
            .header(header::COOKIE, &cookie)
            .header("X-CSRF-Token", &csrf)
            .send()
            .await
            .unwrap()
            .status(),
        Status::NO_CONTENT
    );
    assert_eq!(owner.gallery(48, 0).await.unwrap().total, 0);
    site.unavailable(&item.id).await;
}

#[tokio::test]
async fn logout_revokes_session() {
    let site = Site::start().await;
    let (cookie, csrf) = site.login("kai").await;
    let owner = site.desktop(&cookie, &csrf).await;
    owner.logout().await.unwrap();
    assert!(owner.gallery(48, 0).await.is_err());
    assert!(owner.share(&crop(), Uuid::new_v4()).await.is_err());
    let second = site.desktop(&cookie, &csrf).await;
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_lumenshot-server"))
        .env("LUMENSHOT_BIND", "127.0.0.1:8787")
        .env("LUMENSHOT_PUBLIC_URL", "http://127.0.0.1:8787")
        .env("LUMENSHOT_TRUST_PROXY", "false")
        .env("LUMENSHOT_DATA_DIR", site.dir.path())
        .arg("invalidate-sessions")
        .status()
        .unwrap();
    assert!(status.success());
    assert!(second.gallery(48, 0).await.is_err());
    assert_eq!(
        site.browser
            .get(site.url("/v1/me"))
            .header(header::COOKIE, cookie)
            .send()
            .await
            .unwrap()
            .status(),
        Status::UNAUTHORIZED
    );
}

#[tokio::test]
async fn deleted_link_stays_gone_after_restart() {
    let site = Site::start().await;
    let guest = site.guest();
    let key = Uuid::new_v4();
    let shot = guest.share(&crop(), key).await.unwrap();
    assert_eq!(
        site.browser.get(&shot.url).send().await.unwrap().status(),
        Status::OK
    );
    guest.revoke(&shot.id, key).await.unwrap();
    site.task.abort();
    let reopened = server::open((*site.state.config).clone()).await.unwrap();
    use tower::ServiceExt;
    let app = server::app(reopened);
    for path in [
        format!("/s/{}", shot.id),
        format!("/i/{}.png", shot.id),
        format!("/v1/shares/{}", shot.id),
    ] {
        let req = axum::http::Request::builder()
            .uri(path)
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            app.clone().oneshot(req).await.unwrap().status(),
            Status::NOT_FOUND
        );
    }
}
