//! Native sharing client. The only image input is a flattened PNG.
use axum::{
    Router,
    extract::Query,
    http::{HeaderMap, Method, StatusCode, header},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use protocol::{Gallery, RenderedPng, Share, ShareReceipt};
use reqwest::{Body, RequestBuilder, Response};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    future::IntoFuture,
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;
use tokio::{net::TcpListener, sync::oneshot, time::timeout};
use url::{Host, Url};
use uuid::Uuid;

pub const DEFAULT_ORIGIN: &str = "http://127.0.0.1:8787";
const CLIENT_ID: &str = "lumenshot-desktop";
const MAX_REPLY: usize = 1_048_576;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("Use an HTTPS server address with no path. HTTP works only on localhost.")]
    Origin,
    #[error("Cannot reach the server. Check your connection and server address.")]
    Connection,
    #[error("The server returned an unexpected response. Check its public address.")]
    InvalidResponse,
    #[error("Sign in again to continue.")]
    Unauthorized,
    #[error("Access denied. The server may require sign-in or a different account.")]
    Forbidden,
    #[error("The link is no longer available.")]
    Missing,
    #[error("The server rejected this request (HTTP {0}).")]
    Rejected(u16),
    #[error("This selection is too large for the server. Try a smaller crop.")]
    Size,
    #[error("Too many requests. Wait a moment and retry.")]
    RateLimit,
    #[error("The server has no storage space left.")]
    Full,
    #[error("Unable to receive a browser sign-in on this computer.")]
    Callback,
    #[error("Sign-in timed out. Start again from LumenShot.")]
    LoginTimeout,
    #[error("The guest deletion key is no longer available.")]
    NoKey,
}

type Result<T> = std::result::Result<T, ClientError>;

/// Return a canonical, origin-only address before displaying it or saving settings.
pub fn normalize_origin(value: &str) -> Result<String> {
    let value = value.trim();
    let invalid = || ClientError::Origin;
    if value.len() > 512 || value.contains(['@', '\\']) || value.chars().any(char::is_whitespace) {
        return Err(invalid());
    }
    let url = Url::parse(value).map_err(|_| invalid())?;
    let local = loopback(&url);
    if !(url.scheme() == "https" || (local && url.scheme() == "http"))
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
    {
        return Err(invalid());
    }
    Ok(url.origin().ascii_serialization())
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

// No Debug or Serialize on credentials, in-flight login state or the client.
#[derive(Deserialize)]
struct Session {
    username: String,
    access_token: String,
    expires_in: u64,
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    local: bool,
    origin: String,
    session: Option<Arc<Session>>,
    // The same unpredictable deletion secret must survive a lost HTTP response.
    // Only the client instance that initiated the upload has the mapping.
    guest_keys: Arc<Mutex<HashMap<Uuid, String>>>,
}

impl Client {
    pub fn new(origin: &str) -> Result<Self> {
        let origin = normalize_origin(origin)?;
        let local = loopback(&Url::parse(&origin).map_err(|_| ClientError::Origin)?);
        let builder = reqwest::Client::builder();
        let http = (if local { builder.no_proxy() } else { builder })
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90))
            .build()
            .map_err(|_| ClientError::Connection)?;
        Ok(Self {
            http,
            local,
            origin,
            session: None,
            guest_keys: Default::default(),
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn is_loopback(&self) -> bool {
        self.local
    }

    pub fn username(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.username.as_str())
    }

    fn authorized(&self, req: RequestBuilder) -> Result<RequestBuilder> {
        let session = self.session.as_ref().ok_or(ClientError::Unauthorized)?;
        Ok(req.bearer_auth(&session.access_token))
    }

    pub async fn share(&self, png: &RenderedPng, request_id: Uuid) -> Result<ShareReceipt> {
        self.share_with_progress(png, request_id, |_, _| {}).await
    }

    /// Progress measures bytes handed to the HTTP stack. Only a valid receipt means success.
    pub async fn share_with_progress(
        &self,
        png: &RenderedPng,
        request_id: Uuid,
        progress: impl Fn(usize, usize) + Send + 'static,
    ) -> Result<ShareReceipt> {
        let request = self
            .http
            .post(format!("{}/v1/shares", self.origin))
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CONTENT_LENGTH, png.as_bytes().len())
            .header("Idempotency-Key", request_id.to_string());
        let request = if self.session.is_some() {
            self.authorized(request)?
        } else {
            let mut keys = self.guest_keys.lock().map_err(|_| ClientError::NoKey)?;
            let key = keys.entry(request_id).or_insert_with(|| {
                let bytes: [u8; 32] = rand::random();
                bytes.iter().map(|b| format!("{b:02x}")).collect()
            });
            guest_request(request, key)?
        };
        let bytes = axum::body::Bytes::copy_from_slice(png.as_bytes());
        let body = Body::wrap_stream(async_stream::stream! {
            for start in (0..bytes.len()).step_by(65536) {
                let end = (start + 65536).min(bytes.len());
                progress(end, bytes.len());
                yield Ok::<_, std::io::Error>(bytes.slice(start..end));
            }
        });
        let receipt: ShareReceipt = reply(request.body(body)).await?;
        self.check_link(&receipt.id, &receipt.url)?;
        Ok(receipt)
    }

    fn check_link(&self, id: &str, link: &str) -> Result<()> {
        // Never open a URL selected by an untrusted JSON response.
        check_id(id)?;
        if link != format!("{}/s/{id}", self.origin) {
            return Err(ClientError::InvalidResponse);
        }
        Ok(())
    }

    /// For guests, pass the UUID originally given to share(). Signed-in accounts
    /// authorize deletion by ownership and can delete links from other devices.
    pub async fn revoke(&self, id: &str, request_id: Uuid) -> Result<()> {
        check_id(id)?;
        let request = self.http.delete(format!("{}/v1/shares/{id}", self.origin));
        let request = if self.session.is_some() {
            self.authorized(request)?
        } else {
            let keys = self.guest_keys.lock().map_err(|_| ClientError::NoKey)?;
            guest_request(request, keys.get(&request_id).ok_or(ClientError::NoKey)?)?
        };
        empty(request).await
    }

    pub async fn gallery(&self, limit: u32, offset: u64) -> Result<Gallery> {
        let request = self.http.get(format!(
            "{}/v1/me/shares?limit={limit}&offset={offset}",
            self.origin
        ));
        let gallery: Gallery = reply(self.authorized(request)?).await?;
        for item in &gallery.items {
            self.check_link(&item.id, &item.url)?;
        }
        Ok(gallery)
    }

    pub async fn caption(&self, id: &str, caption: &str) -> Result<Share> {
        check_id(id)?;
        let request = self
            .http
            .patch(format!("{}/v1/shares/{id}", self.origin))
            .json(&json!({"caption":caption}));
        let share: Share = reply(self.authorized(request)?).await?;
        self.check_link(&share.id, &share.url)?;
        if share.id != id {
            return Err(ClientError::InvalidResponse);
        }
        Ok(share)
    }

    pub async fn logout(&self) -> Result<()> {
        empty(self.authorized(self.http.post(format!("{}/v1/logout", self.origin)))?).await
    }

    pub async fn begin_login(&self) -> Result<Login> {
        let socket = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| ClientError::Callback)?;
        let host = socket
            .local_addr()
            .map_err(|_| ClientError::Callback)?
            .to_string();
        let redirect = format!("http://{host}/callback");
        let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
        let verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url =
            Url::parse(&format!("{}/authorize", self.origin)).map_err(|_| ClientError::Origin)?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", CLIENT_ID)
            .append_pair("redirect_uri", &redirect)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state);
        Ok(Login {
            client: self.clone(),
            socket,
            host,
            redirect,
            verifier,
            state,
            url,
        })
    }
}

fn guest_request(request: RequestBuilder, secret: &str) -> Result<RequestBuilder> {
    let mut value = header::HeaderValue::from_str(secret).map_err(|_| ClientError::NoKey)?;
    value.set_sensitive(true);
    Ok(request.header("X-Guest-Key", value))
}

fn check_id(id: &str) -> Result<()> {
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

async fn send(request: RequestBuilder) -> Result<Response> {
    // Avoid returning reqwest errors (which may contain private URLs) or
    // displaying arbitrary error bodies supplied by the configured host.
    let response = request.send().await.map_err(|_| ClientError::Connection)?;
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 => Err(ClientError::Unauthorized),
        403 => Err(ClientError::Forbidden),
        404 | 410 => Err(ClientError::Missing),
        413 => Err(ClientError::Size),
        429 => Err(ClientError::RateLimit),
        507 => Err(ClientError::Full),
        status => Err(ClientError::Rejected(status)),
    }
}

async fn empty(request: RequestBuilder) -> Result<()> {
    if send(request).await?.status() != StatusCode::NO_CONTENT {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

async fn reply<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let mut response = send(request).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ClientError::Connection)?
    {
        if bytes.len() + chunk.len() > MAX_REPLY {
            return Err(ClientError::InvalidResponse);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| ClientError::InvalidResponse)
}

pub struct Login {
    client: Client,
    socket: TcpListener,
    host: String,
    redirect: String,
    verifier: String,
    state: String,
    url: Url,
}

#[derive(Deserialize)]
struct Callback {
    code: String,
    state: String,
}

impl Login {
    pub fn authorization_url(&self) -> &str {
        self.url.as_str()
    }

    /// Drop this future to cancel sign-in and immediately release the loopback port.
    pub async fn finish(self) -> Result<Client> {
        let Self {
            mut client,
            socket,
            host,
            redirect,
            verifier,
            state,
            ..
        } = self;
        let code = timeout(Duration::from_secs(180), receive_code(socket, host, state))
            .await
            .map_err(|_| ClientError::LoginTimeout)??;
        let session: Session = reply(
            client
                .http
                .post(format!("{}/v1/token", client.origin))
                .json(&json!({
                    "client_id": CLIENT_ID, "redirect_uri":redirect,
                    "code_verifier":verifier, "code":code, "grant_type":"authorization_code"
                })),
        )
        .await?;
        if session.expires_in == 0
            || session.access_token.len() != 64
            || !session.access_token.bytes().all(|c| c.is_ascii_hexdigit())
            || session.username.is_empty()
            || session.username.len() > 128
            || session.username.chars().any(char::is_control)
        {
            return Err(ClientError::InvalidResponse);
        }
        client.session = Some(Arc::new(session));
        Ok(client)
    }
}

async fn receive_code(socket: TcpListener, host: String, state: String) -> Result<String> {
    let (tx, rx) = oneshot::channel();
    let tx = Arc::new(Mutex::new(Some(tx)));
    let app = Router::new().route(
        "/callback",
        get(
            move |method: Method, headers: HeaderMap, Query(cb): Query<Callback>| async move {
                let valid = method == Method::GET
                    && headers
                        .get(header::HOST)
                        .is_some_and(|h| h == host.as_str())
                    && cb.state == state
                    && cb.code.len() == 64
                    && cb.code.bytes().all(|c| c.is_ascii_hexdigit());
                let (status, message) = if valid
                    && let Some(sender) = tx.lock().ok().and_then(|mut slot| slot.take())
                    && sender.send(cb.code).is_ok()
                {
                    (
                        StatusCode::OK,
                        "Return to LumenShot to finish signing in. You may close this tab.",
                    )
                } else {
                    (
                        StatusCode::BAD_REQUEST,
                        "Invalid or expired sign-in. Return to LumenShot.",
                    )
                };
                (
                    status,
                    [
                        (header::CACHE_CONTROL, "no-store"),
                        (header::REFERRER_POLICY, "no-referrer"),
                        (header::CONNECTION, "close"),
                    ],
                    message,
                )
            },
        ),
    );
    let (stop, stopped) = oneshot::channel();
    let server = axum::serve(socket, app)
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .into_future();
    tokio::pin!(server);
    let code = tokio::select! {
        code = rx => code.map_err(|_| ClientError::Callback)?,
        _ = &mut server => return Err(ClientError::Callback),
    };
    let _ = stop.send(());
    // Allow the successful response to flush, even if a browser pre-connects.
    let _ = timeout(Duration::from_secs(1), server).await;
    Ok(code)
}
