//! Operator-created accounts, cookie sessions, and a single registered desktop client.

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{ApiError, AppState, Result, digest, now, random_key};

const CLIENT_ID: &str = "mangosnip-desktop";
const GRANT_SECONDS: i64 = 120;
const MAX_PASSWORD_BYTES: usize = 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/login", post(login))
        .route("/v1/me", get(me))
        .route("/v1/logout", post(logout))
        .route("/v1/authorize", post(authorize))
        .route("/v1/token", post(exchange))
        .layer(DefaultBodyLimit::max(8192))
}

// Keep JSON decoding errors (which may contain input values) out of responses.
type Body<T> = std::result::Result<Json<T>, JsonRejection>;

fn decode<T>(body: Body<T>) -> Result<T> {
    body.map(|Json(value)| value)
        .map_err(|error| ApiError::new(error.status(), "Invalid JSON request"))
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn hash_password(password: &str) -> Result<String> {
    let salt =
        SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(|_| ApiError::internal())?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|phc| phc.to_string())
        .map_err(|_| ApiError::internal())
}

// Never hold SQLite's lock while doing expensive password work. The permit
// stays with the blocking task even if the HTTP request is cancelled.
async fn password_work<T: Send + 'static>(
    state: &AppState,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = state.logins.clone().try_acquire_owned().map_err(|_| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Sign-in is busy. Try again shortly.",
        )
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| ApiError::internal())?
}

async fn new_password(state: &AppState, username: &str, password: &str) -> Result<String> {
    if !valid_name(username) {
        return Err(ApiError::bad(
            "Use 1–64 ASCII letters, numbers, dots, underscores or hyphens",
        ));
    }
    if password.len() > MAX_PASSWORD_BYTES || password.chars().count() < 15 {
        return Err(ApiError::bad(
            "Use at least 15 characters and at most 1024 bytes for the password",
        ));
    }
    let password = password.to_owned();
    password_work(state, move || hash_password(&password)).await
}

pub async fn create_user(state: &AppState, username: &str, password: &str) -> Result<()> {
    let hash = new_password(state, username, password).await?;
    let username = username.to_owned();
    state
        .blocking(move |db| {
            let created = db.execute(
                "INSERT INTO users(username,password_hash) VALUES(?1,?2)
                 ON CONFLICT(username) DO NOTHING",
                params![username, hash],
            )?;
            if created == 0 {
                return Err(ApiError::bad("Account already exists"));
            }
            Ok(())
        })
        .await
}

pub async fn reset_password(state: &AppState, username: &str, password: &str) -> Result<()> {
    let hash = new_password(state, username, password).await?;
    let username = username.to_owned();
    state
        .blocking(move |db| {
            let tx = db.transaction()?;
            let user_id: i64 = tx
                .query_row(
                    "UPDATE users SET password_hash=?1 WHERE username=?2 RETURNING id",
                    params![hash, username],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| ApiError::bad("Account does not exist"))?;
            tx.execute("DELETE FROM sessions WHERE user_id=?1", [user_id])?;
            tx.commit()?;
            Ok(())
        })
        .await
}

fn prune(db: &Connection, time: i64) -> Result<()> {
    db.execute(
        "DELETE FROM authorization_codes WHERE expires_at <= ?1",
        [time],
    )?;
    db.execute("DELETE FROM sessions WHERE expires_at <= ?1", [time])?;
    Ok(())
}

pub async fn cleanup(state: &AppState) -> Result<()> {
    state.blocking(|db| prune(db, now())).await
}

/// Run offline after restoring a backup. Pending desktop grants cascade from
/// their browser sessions, so one atomic delete invalidates both.
pub async fn invalidate_sessions(state: &AppState) -> Result<()> {
    state
        .blocking(|db| {
            db.execute("DELETE FROM sessions", [])?;
            Ok(())
        })
        .await
}

fn cookie_info(state: &AppState) -> (&'static str, &'static str) {
    if state.config.public_url.starts_with("https://") {
        ("__Host-mangosnip", "Path=/; Secure")
    } else {
        // On loopback, cookies are shared across ports. Keep the cookie off
        // the desktop client's /callback endpoint.
        ("mangosnip", "Path=/v1/")
    }
}

fn set_cookie(state: &AppState, token: &str, lifetime: i64) -> Result<HeaderValue> {
    let (name, scope) = cookie_info(state);
    HeaderValue::from_str(&format!(
        "{name}={token}; {scope}; HttpOnly; SameSite=Strict; Max-Age={lifetime}"
    ))
    .map_err(|_| ApiError::internal())
}

fn valid_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn cookie_token<'a>(state: &AppState, headers: &'a HeaderMap) -> Result<Option<&'a str>> {
    let (name, _) = cookie_info(state);
    let mut found = None;
    for header in headers.get_all(header::COOKIE) {
        let cookies = header.to_str().map_err(|_| ApiError::unauthorized())?;
        for pair in cookies.split(';').map(str::trim) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if key.trim() == name {
                if found.is_some() || !valid_key(value) {
                    return Err(ApiError::unauthorized());
                }
                found = Some(value);
            }
        }
    }
    Ok(found)
}

#[derive(Serialize)]
struct Profile {
    username: String,
    csrf_token: String,
}

// Separate domains keep a database lookup hash from acting as a CSRF token.
fn csrf_token(token: &str) -> String {
    digest(&format!("csrf:{token}"))
}

struct Session {
    user_id: i64,
    profile: Profile,
    token_hash: String,
    desktop: bool,
}

async fn session(state: &AppState, headers: &HeaderMap, mutation: bool) -> Result<Option<Session>> {
    let cookie = cookie_token(state, headers)?;
    let mut auth = headers.get_all(header::AUTHORIZATION).iter();
    let (token, desktop) = match (auth.next(), cookie) {
        (None, None) => return Ok(None),
        (None, Some(token)) => (token, false),
        (Some(header), None) if auth.next().is_none() => {
            let token = header
                .to_str()
                .ok()
                .and_then(|value| value.split_once(' '))
                .filter(|(scheme, key)| scheme.eq_ignore_ascii_case("bearer") && valid_key(key))
                .map(|(_, key)| key)
                .ok_or_else(ApiError::unauthorized)?;
            (token, true)
        }
        _ => return Err(ApiError::unauthorized()),
    };
    let token_hash = digest(token);
    let (user_id, username, token_hash) = state
        .blocking(move |db| {
            let (user_id, username) = db
                .query_row(
                    "SELECT u.id,u.username FROM sessions s JOIN users u ON u.id=s.user_id
                 WHERE s.token_hash=?1 AND s.desktop=?2 AND s.expires_at>?3",
                    params![token_hash, desktop, now()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or_else(ApiError::unauthorized)?;
            Ok((user_id, username, token_hash))
        })
        .await?;
    let csrf_token = csrf_token(token);
    if mutation && !desktop {
        let mut values = headers.get_all("x-csrf-token").iter();
        let given = values.next().ok_or_else(ApiError::forbidden)?;
        if values.next().is_some() || !bool::from(given.as_bytes().ct_eq(csrf_token.as_bytes())) {
            return Err(ApiError::forbidden());
        }
    }
    Ok(Some(Session {
        user_id,
        profile: Profile {
            username,
            csrf_token,
        },
        token_hash,
        desktop,
    }))
}

pub(crate) async fn identity(
    state: &AppState,
    headers: &HeaderMap,
    mutation: bool,
) -> Result<Option<i64>> {
    Ok(session(state, headers, mutation).await?.map(|s| s.user_id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
}

async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body<Login>,
) -> Result<Response> {
    let Login { username, password } = decode(body)?;
    if !valid_name(&username) || password.len() > MAX_PASSWORD_BYTES {
        return Err(ApiError::unauthorized());
    }
    let previous = cookie_token(&state, &headers)?.map(digest);
    let stored: Option<(i64, String)> = state
        .blocking(move |db| {
            Ok(db
                .query_row(
                    "SELECT id,password_hash FROM users WHERE username=?1",
                    [&username],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })
        .await?;
    let (id, verified) = password_work(&state, move || {
        let Some((id, hash)) = stored else {
            // Unknown users incur the same Argon2 work as existing users.
            hash_password(&password)?;
            return Err(ApiError::unauthorized());
        };
        let parsed = PasswordHash::new(&hash).map_err(|_| ApiError::internal())?;
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .map_err(|_| ApiError::unauthorized())?;
        Ok((id, hash))
    })
    .await?;
    let lifetime = state.config.session_secs;
    let token = random_key();
    let token_hash = digest(&token);
    let username: String = state
        .blocking(move |db| {
            let tx = db.transaction()?;
            let time = now();
            prune(&tx, time)?;
            // A concurrent password reset must also invalidate an in-flight login.
            let name: String = tx
                .query_row(
                    "SELECT username FROM users WHERE id=?1 AND password_hash=?2",
                    params![id, verified],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(ApiError::unauthorized)?;
            if let Some(old) = previous {
                tx.execute(
                    "DELETE FROM sessions WHERE token_hash=?1 AND desktop=0",
                    [old],
                )?;
            }
            tx.execute(
                "INSERT INTO sessions(token_hash,user_id,desktop,expires_at) VALUES(?1,?2,0,?3)",
                params![token_hash, id, time.saturating_add(lifetime)],
            )?;
            tx.commit()?;
            Ok(name)
        })
        .await?;
    let profile = Profile {
        username,
        csrf_token: csrf_token(&token),
    };
    Ok((
        [(header::SET_COOKIE, set_cookie(&state, &token, lifetime)?)],
        Json(profile),
    )
        .into_response())
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Profile>> {
    let active = session(&state, &headers, false)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(active.profile))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response> {
    let active = session(&state, &headers, true)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    state
        .blocking(move |db| {
            db.execute(
                "DELETE FROM sessions WHERE token_hash=?1",
                [active.token_hash],
            )?;
            Ok(())
        })
        .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    if !active.desktop {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, set_cookie(&state, "", 0)?);
    }
    Ok(response)
}

// Match the registered callback literally, allowing only the OS-selected port
// to vary. URL normalization must not turn a different path into a match.
fn valid_callback(redirect: &str) -> bool {
    redirect
        .strip_prefix("http://127.0.0.1:")
        .and_then(|s| s.strip_suffix("/callback"))
        .is_some_and(|s| {
            s.parse::<u16>()
                .is_ok_and(|port| port > 0 && s == port.to_string())
        })
}

fn base64_nonce(value: &str) -> bool {
    value.len() == 43
        && URL_SAFE_NO_PAD
            .decode(value)
            .is_ok_and(|bytes| bytes.len() == 32)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authorization {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: String,
    state: String,
}

#[derive(Serialize)]
struct Redirect {
    redirect_url: String,
}

async fn authorize(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body<Authorization>,
) -> Result<Json<Redirect>> {
    let req = decode(body)?;
    let browser = session(&state, &headers, true)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    if browser.desktop {
        return Err(ApiError::forbidden());
    }
    if req.response_type != "code"
        || req.client_id != CLIENT_ID
        || !valid_callback(&req.redirect_uri)
        || req.code_challenge_method != "S256"
        || !base64_nonce(&req.code_challenge)
        || !base64_nonce(&req.state)
    {
        return Err(ApiError::bad("Invalid desktop sign-in request"));
    }
    let code = random_key();
    let hash = digest(&code);
    let redirect_url = format!("{}?code={code}&state={}", req.redirect_uri, req.state);
    state.blocking(move |db| {
        let time = now();
        let issued = db.execute(
            "INSERT INTO authorization_codes(code_hash,browser_hash,redirect_uri,challenge,expires_at)
             SELECT ?1,token_hash,?2,?3,MIN(expires_at,?4) FROM sessions
             WHERE token_hash=?5 AND desktop=0 AND expires_at>?6",
            params![
                hash, req.redirect_uri, req.code_challenge,
                time + GRANT_SECONDS, browser.token_hash, time
            ],
        )?;
        if issued == 0 {
            return Err(ApiError::unauthorized());
        }
        Ok(())
    }).await?;
    Ok(Json(Redirect { redirect_url }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    grant_type: String,
    client_id: String,
    redirect_uri: String,
    code: String,
    code_verifier: String,
}

#[derive(Serialize)]
struct AccessToken {
    access_token: String,
    username: String,
    expires_in: u64,
}

async fn exchange(
    State(state): State<AppState>,
    body: Body<Exchange>,
) -> Result<Json<AccessToken>> {
    let req = decode(body)?;
    if req.grant_type != "authorization_code"
        || req.client_id != CLIENT_ID
        || !valid_callback(&req.redirect_uri)
        || !valid_key(&req.code)
        || !(43..=128).contains(&req.code_verifier.len())
        || !req
            .code_verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    {
        return Err(ApiError::bad("Invalid authorization grant"));
    }
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(req.code_verifier.as_bytes()));
    let access_token = random_key();
    let token_hash = digest(&access_token);
    let lifetime = state.config.session_secs;
    let username = state
        .blocking(move |db| {
            // Atomically consume a matching grant and issue exactly one token.
            let tx = db.transaction()?;
            let time = now();
            let browser_hash: String = tx
                .query_row(
                    "DELETE FROM authorization_codes
                     WHERE code_hash=?1 AND redirect_uri=?2 AND challenge=?3 AND expires_at>?4
                     RETURNING browser_hash",
                    params![digest(&req.code), req.redirect_uri, challenge, time],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(ApiError::unauthorized)?;
            let (user_id, username): (i64, String) = tx
                .query_row(
                    "SELECT u.id,u.username FROM sessions s JOIN users u ON u.id=s.user_id
                     WHERE s.token_hash=?1 AND s.desktop=0 AND s.expires_at>?2",
                    params![browser_hash, time],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or_else(ApiError::unauthorized)?;
            tx.execute(
                "INSERT INTO sessions(token_hash,user_id,desktop,expires_at) VALUES(?1,?2,1,?3)",
                params![token_hash, user_id, time.saturating_add(lifetime)],
            )?;
            tx.commit()?;
            Ok(username)
        })
        .await?;
    Ok(Json(AccessToken {
        access_token,
        username,
        expires_in: lifetime as u64,
    }))
}
