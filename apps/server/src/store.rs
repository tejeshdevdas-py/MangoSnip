//! SQLite serializes publishers, removals and maintenance, including the operator CLI.
//! Revocation markers live separately so restoring an old database cannot undo a deletion
//! when the newest markers are kept. They contain no image, caption or viewing URL.
use crate::{ApiError, AppState, Config, Result, digest, now, random_key};
use axum::http::StatusCode;
use protocol::{Share, ShareReceipt};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

pub(crate) enum Principal {
    Account(i64),
    Guest(String), // digest only
}

impl Principal {
    fn request_hash(&self, request_id: Uuid) -> String {
        match self {
            Self::Account(id) => digest(&format!("account:{id}:{request_id}")),
            Self::Guest(hash) => digest(&format!("guest:{hash}:{request_id}")),
        }
    }

    fn owns(&self, entry: &Entry) -> bool {
        match self {
            Self::Account(id) => entry.owner == Some(*id),
            Self::Guest(hash) => entry
                .guest_hash
                .as_ref()
                .is_some_and(|stored| bool::from(stored.as_bytes().ct_eq(hash.as_bytes()))),
        }
    }
}

pub(crate) struct Upload {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub payload_hash: [u8; 32],
}

pub(crate) struct Entry {
    pub share: Share,
    pub owner: Option<i64>,
    guest_hash: Option<String>,
    request_hash: String,
}

impl Entry {
    pub(crate) fn from_row(config: &Config, row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let id: String = row.get("id")?;
        Ok(Self {
            share: Share {
                url: format!("{}/s/{id}", config.public_url),
                id,
                width: row.get("width")?,
                height: row.get("height")?,
                created_at: row.get("created_at")?,
                caption: row.get("caption")?,
            },
            owner: row.get("owner_id")?,
            guest_hash: row.get("guest_hash")?,
            request_hash: row.get("request_hash")?,
        })
    }

    pub(crate) fn available(&self, config: &Config) -> Result<bool> {
        Ok(!marker(config, &self.request_hash).try_exists()?
            && image_path(config, &self.share.id).try_exists()?)
    }
}

pub(crate) fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn image_path(config: &Config, id: &str) -> PathBuf {
    config.data_dir.join("images").join(format!("{id}.png"))
}

fn marker(config: &Config, request_hash: &str) -> PathBuf {
    config.data_dir.join("revoked").join(request_hash)
}

pub(crate) fn cutoff(config: &Config) -> i64 {
    if config.retention_secs > 0 {
        now().saturating_sub(config.retention_secs)
    } else {
        i64::MIN
    }
}

pub(crate) fn load(db: &Connection, config: &Config, id: &str) -> Result<Entry> {
    if !is_hex(id, 32) {
        return Err(ApiError::missing());
    }
    let entry = db
        .prepare_cached("SELECT * FROM shares WHERE id=?1 AND created_at>?2")?
        .query_row(params![id, cutoff(config)], |row| {
            Entry::from_row(config, row)
        })
        .optional()?
        .ok_or_else(ApiError::missing)?;
    if !entry.available(config)? {
        return Err(ApiError::missing());
    }
    Ok(entry)
}

pub(crate) fn open_png(db: &Connection, config: &Config, id: &str) -> Result<(Share, fs::File)> {
    let share = load(db, config, id)?.share;
    let file = fs::File::open(image_path(config, id)).map_err(|error| {
        if error.kind() == ErrorKind::NotFound {
            ApiError::missing()
        } else {
            error.into()
        }
    })?;
    Ok((share, file))
}

pub(crate) fn read_png(db: &Connection, config: &Config, id: &str) -> Result<Vec<u8>> {
    let (_, mut file) = open_png(db, config, id)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

fn private_write() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn publish(
    db: &mut Connection,
    config: &Config,
    principal: Principal,
    request_id: Uuid,
    upload: Upload,
) -> Result<(StatusCode, ShareReceipt)> {
    let hash = principal.request_hash(request_id);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if marker(config, &hash).try_exists()? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This share was revoked",
        ));
    }
    let previous = tx
        .query_row(
            "SELECT id,payload_hash FROM shares WHERE request_hash=?1",
            [&hash],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?;
    if let Some((id, previous_hash)) = previous {
        if previous_hash != upload.payload_hash {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "This request was used for a different image",
            ));
        }
        let share = load(&tx, config, &id)?.share;
        return Ok((
            StatusCode::OK,
            ShareReceipt {
                id,
                url: share.url,
                width: share.width,
                height: share.height,
                created_at: share.created_at,
            },
        ));
    }

    let used: u64 = tx.query_row("SELECT COALESCE(SUM(byte_count),0) FROM shares", [], |r| {
        r.get(0)
    })?;
    if upload.png.len() as u64 > config.max_storage.saturating_sub(used) {
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "Image storage is full",
        ));
    }
    let (owner, guest_hash) = match principal {
        Principal::Account(id) => (Some(id), None),
        Principal::Guest(hash) => (None, Some(hash)),
    };
    let id = random_key()[..32].to_owned();
    let created_at = now();
    tx.execute(
        "INSERT INTO shares (id,owner_id,guest_hash,request_hash,payload_hash,width,height,byte_count,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![id, owner, guest_hash, hash, upload.payload_hash.as_slice(), upload.width, upload.height,
                upload.png.len(), created_at],
    )?;
    // The uncommitted row is invisible. A crash here leaves at most a private orphan,
    // identified by its server-generated name during reconciliation.
    let path = image_path(config, &id);
    let mut file = private_write().create_new(true).open(&path)?;
    let result = (|| -> Result<()> {
        file.write_all(&upload.png)?;
        file.sync_all()?;
        drop(file);
        sync_dir(&config.data_dir.join("images"))?;
        tx.commit()?;
        Ok(())
    })();
    if let Err(error) = result {
        remove_if_present(&path)?;
        return Err(error);
    }
    Ok((
        StatusCode::CREATED,
        ShareReceipt {
            url: format!("{}/s/{id}", config.public_url),
            id,
            width: upload.width,
            height: upload.height,
            created_at,
        },
    ))
}

fn erase(db: &Connection, config: &Config, id: &str, request_hash: &str) -> Result<()> {
    // Write the marker first. A failed unlink/commit still blocks both reads and replays,
    // and maintenance can finish the interrupted removal.
    let path = marker(config, request_hash);
    private_write()
        .create(true)
        .truncate(false)
        .open(path)?
        .sync_all()?;
    sync_dir(&config.data_dir.join("revoked"))?;
    remove_if_present(&image_path(config, id))?;
    db.execute("DELETE FROM shares WHERE id=?1", [id])?;
    Ok(())
}

pub(crate) async fn revoke(
    state: &AppState,
    id: String,
    principal: Option<Principal>,
) -> Result<()> {
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let entry = load(&tx, &config, &id)?;
            if principal.is_some_and(|p| !p.owns(&entry)) {
                return Err(ApiError::forbidden());
            }
            erase(&tx, &config, &id, &entry.request_hash)?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn takedown(state: &AppState, id: &str) -> Result<()> {
    revoke(state, id.to_owned(), None).await
}

pub async fn reports(state: &AppState) -> Result<Vec<String>> {
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let mut stmt = db.prepare(
                "SELECT share_id,reported_at,reason FROM reports JOIN shares ON shares.id=share_id
             WHERE created_at>?1 ORDER BY reported_at,share_id",
            )?;
            let rows = stmt.query_map([cutoff(&config)], |r| {
                let id: String = r.get(0)?;
                let at: i64 = r.get(1)?;
                let reason: String = r.get(2)?;
                Ok(format!("{id} {at} {reason:?}"))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
}

pub async fn reconcile(state: &AppState) -> Result<()> {
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let images = config.data_dir.join("images");
            fs::create_dir_all(&images)?;
            fs::create_dir_all(config.data_dir.join("revoked"))?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let cutoff = cutoff(&config);
            let mut expired = Vec::new();
            {
                let mut stmt = tx.prepare("SELECT id,request_hash,created_at FROM shares")?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    let hash: String = row.get(1)?;
                    if row.get::<_, i64>(2)? <= cutoff
                        || marker(&config, &hash).try_exists()?
                        || !image_path(&config, &id).try_exists()?
                    {
                        expired.push((id, hash));
                    }
                }
            }
            for (id, hash) in expired {
                erase(&tx, &config, &id, &hash)?;
            }
            {
                let mut exists = tx.prepare("SELECT 1 FROM shares WHERE id=?1")?;
                for entry in fs::read_dir(images)? {
                    let file = entry?;
                    let name = file.file_name();
                    let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".png")) else {
                        continue;
                    };
                    if is_hex(id, 32) && !exists.exists([id])? {
                        remove_if_present(&file.path())?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
}
