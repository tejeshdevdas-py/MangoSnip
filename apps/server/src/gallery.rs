use crate::{ApiError, AppState, Result, auth, shares, store};
use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::HeaderMap,
};
use protocol::{Gallery, Share};
use rusqlite::{TransactionBehavior, params};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Order {
    #[default]
    Newest,
    Oldest,
    Caption,
    Largest,
}

impl Order {
    fn sql(self) -> &'static str {
        match self {
            Self::Newest => "created_at DESC, id DESC",
            Self::Oldest => "created_at ASC, id ASC",
            Self::Caption => "caption = '', caption COLLATE NOCASE, created_at DESC, id DESC",
            Self::Largest => "width * height DESC, created_at DESC, id DESC",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Page {
    limit: Option<u32>,
    offset: Option<u32>,
    q: Option<String>,
    #[serde(default)]
    order: Order,
}

pub(crate) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: std::result::Result<Query<Page>, QueryRejection>,
) -> Result<Json<Gallery>> {
    let owner = auth::identity(&state, &headers, false)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    let Query(page) = query.map_err(|_| ApiError::bad("Invalid gallery options"))?;
    let (limit, offset) = (page.limit.unwrap_or(48), page.offset.unwrap_or_default());
    if !(1..=100).contains(&limit) {
        return Err(ApiError::bad("Request between 1 and 100 images"));
    }
    let search = page.q.unwrap_or_default();
    if search.chars().count() > 500 {
        return Err(ApiError::bad("Search for up to 500 characters"));
    }
    let search = search.to_lowercase();
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let tx = db.transaction()?;
            let cutoff = store::cutoff(&config);
            // SQLite's built-in lower() is ASCII-only. Keep pagination in SQLite for
            // browsing, and stream only this owner's rows for literal Unicode searches.
            let mut total: u64 = 0;
            let (sql_limit, sql_offset) = if search.is_empty() {
                total = tx.query_row(
                    "SELECT count(*) FROM shares WHERE owner_id=?1 AND created_at>?2",
                    params![owner, cutoff],
                    |r| r.get(0),
                )?;
                (i64::from(limit), offset)
            } else {
                (-1, 0)
            };
            let mut stmt = tx.prepare(&format!(
                "SELECT * FROM shares WHERE owner_id=?1 AND created_at>?2
                 ORDER BY {} LIMIT ?3 OFFSET ?4",
                page.order.sql(),
            ))?;
            let mut rows = stmt.query(params![owner, cutoff, sql_limit, sql_offset])?;
            let mut items = Vec::new();
            while let Some(row) = rows.next()? {
                if !search.is_empty() {
                    let caption: String = row.get("caption")?;
                    if !caption.to_lowercase().contains(&search) {
                        continue;
                    }
                    total += 1;
                    if total <= u64::from(offset) || items.len() >= limit as usize {
                        continue;
                    }
                }
                let entry = store::Entry::from_row(&config, row)?;
                if entry.available(&config)? {
                    items.push(entry.share);
                } else {
                    total -= 1;
                }
            }
            Ok(Json(Gallery { items, total }))
        })
        .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Caption {
    caption: String,
}

pub(crate) async fn caption(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: std::result::Result<Json<Caption>, JsonRejection>,
) -> Result<Json<Share>> {
    let owner = auth::identity(&state, &headers, true)
        .await?
        .ok_or_else(ApiError::unauthorized)?;
    let Json(body) = body.map_err(shares::bad_json)?;
    let caption = shares::text(&body.caption)?.to_owned();
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let entry = store::load(&tx, &config, &id)?;
            if entry.owner != Some(owner) {
                return Err(ApiError::forbidden());
            }
            tx.execute(
                "UPDATE shares SET caption=?1 WHERE id=?2 AND owner_id=?3",
                params![caption, id, owner],
            )?;
            tx.commit()?;
            Ok(Json(Share {
                caption,
                ..entry.share
            }))
        })
        .await
}
