//! MangoSnip. A single-instance, self-hosted screenshot service.
pub mod auth;
mod config;
mod gallery;
mod guard;
mod pages;
mod shares;
pub mod store;
pub use config::Config;

use axum::{
    Json, Router,
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

pub type Result<T> = std::result::Result<T, ApiError>;
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}
impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The server could not complete this request.",
        )
    }
    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "Sign in to continue.")
    }
    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "This operation is not permitted.")
    }
    pub fn missing() -> Self {
        Self::new(StatusCode::NOT_FOUND, "Screenshot not found.")
    }
}
impl From<io::Error> for ApiError {
    fn from(e: io::Error) -> Self {
        eprintln!("Storage operation failed ({:?}).", e.kind());
        Self::internal()
    }
}
impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("Database operation failed ({:?}).", e.sqlite_error_code());
        Self::internal()
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({"error":self.message}))).into_response()
    }
}
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
pub fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
pub fn random_key() -> String {
    use rand::TryRngCore;
    use std::fmt::Write;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .expect("OS randomness unavailable");
    bytes.iter().fold(String::with_capacity(64), |mut s, byte| {
        write!(s, "{byte:02x}").unwrap();
        s
    })
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: Arc<Mutex<Connection>>,
    pub decoders: Arc<Semaphore>,
    pub logins: Arc<Semaphore>,
    guard: Arc<guard::Guard>,
}
impl AppState {
    /// Keep SQLite transactions and their matching file operations off the event loop.
    pub async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let mut connection = db.lock().map_err(|_| ApiError::internal())?;
            f(&mut connection)
        })
        .await
        .map_err(|_| ApiError::internal())?
    }
}

fn open_database(dir: &Path) -> Result<Connection> {
    let current = dir.join("mangosnip.sqlite3");
    let legacy = dir.join("lumenshot.sqlite3");
    if !legacy.try_exists()? {
        return Ok(Connection::open(current)?);
    }
    // Choosing the wrong database would make cleanup delete the other one's images.
    if current.try_exists()? {
        return Err(ApiError::bad(
            "Two screenshot databases found. Keep only the database matching the images in this data directory.",
        ));
    }
    // Keep an existing database and its SQLite WAL together under their original names.
    Ok(Connection::open_with_flags(
        legacy,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?)
}

pub async fn open(mut config: Config) -> Result<AppState> {
    config.validate()?;
    let data_dir = config.data_dir.clone();
    let db=tokio::task::spawn_blocking(move||->Result<Connection>{
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)] { use std::os::unix::fs::DirBuilderExt; builder.mode(0o700); }
        builder.recursive(true).create(&data_dir)?;
        for dir in ["images","revoked"] {builder.create(data_dir.join(dir))?;}
        let mut db=open_database(&data_dir)?;
        db.busy_timeout(Duration::from_secs(8))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;")?;
        let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("../migrations/002_accounts.sql"))?;
        tx.execute_batch(include_str!("../migrations/001_shares.sql"))?;
        tx.commit()?;
        Ok(db)
    }).await.map_err(|_|ApiError::internal())??;
    let state = AppState {
        config: Arc::new(config),
        db: Arc::new(Mutex::new(db)),
        decoders: Arc::new(Semaphore::new(2)),
        logins: Arc::new(Semaphore::new(2)),
        guard: Arc::new(guard::Guard::new()),
    };
    housekeeping(&state).await?;
    Ok(state)
}

pub async fn housekeeping(state: &AppState) -> Result<()> {
    auth::cleanup(state).await?;
    store::reconcile(state).await
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route(
            "/healthz",
            get(|| async { Json(serde_json::json!({"status":"ok"})) }),
        )
        .merge(pages::routes())
        .merge(auth::routes())
        .merge(shares::routes())
        .fallback(|| async { ApiError::missing() })
        .layer(axum::extract::DefaultBodyLimit::max(
            state.config.max_bytes.max(16384),
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            guard::protect,
        ))
        .with_state(state)
}
