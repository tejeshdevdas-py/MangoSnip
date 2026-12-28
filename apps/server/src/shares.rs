use crate::{
    ApiError, AppState, Config, Result, auth, digest, gallery, now,
    store::{self, Principal, Upload},
};
use axum::{
    Extension, Json, Router,
    body::to_bytes,
    extract::{Path, Request, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, Limits,
    codecs::png::{PngDecoder, PngEncoder},
};
use protocol::{Share, ShareReceipt};
use rusqlite::{TransactionBehavior, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read},
    sync::Arc,
};
use tokio::sync::Semaphore;
use uuid::{Uuid, Variant, Version};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/shares", post(upload))
        .route(
            "/v1/shares/{id}",
            get(metadata).patch(gallery::caption).delete(delete),
        )
        .route("/v1/me/shares", get(gallery::list))
        .route("/i/{file}", get(image))
        .route(
            "/t/{file}",
            get(thumbnail).layer(Extension(Arc::new(Semaphore::new(2)))),
        )
        .route("/v1/reports", post(report))
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn guest(headers: &HeaderMap) -> Result<Principal> {
    let key = single(headers, "x-guest-key")
        .filter(|value| store::is_hex(value, 64))
        .ok_or_else(|| ApiError::bad("Supply a 32-byte guest key in lowercase hexadecimal"))?;
    Ok(Principal::Guest(digest(key)))
}

fn oversized() -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "The image exceeds this server's upload limits",
    )
}

fn decode(bytes: &[u8], config: &Config) -> Result<Upload> {
    let invalid = || ApiError::bad("Upload a valid, still PNG image");
    let mut limits = Limits::default();
    limits.max_image_width = Some(config.max_pixels as u32);
    limits.max_image_height = Some(config.max_pixels as u32);
    limits.max_alloc = Some((config.max_pixels * 8 + config.max_bytes as u64).max(64 * 1024));
    let decoder = PngDecoder::with_limits(Cursor::new(bytes), limits).map_err(|error| {
        if matches!(error, image::ImageError::Limits(_)) {
            oversized()
        } else {
            invalid()
        }
    })?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > config.max_pixels {
        return Err(oversized());
    }
    if decoder.is_apng().map_err(|_| invalid())? {
        return Err(invalid());
    }
    // Rebuild pixels instead of retaining hidden RGB, ancillary chunks or trailing bytes.
    let mut pixels = DynamicImage::from_decoder(decoder)
        .map_err(|_| invalid())?
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|_| ApiError::internal())?;
    if png.len() > config.max_bytes {
        return Err(oversized());
    }
    Ok(Upload {
        png,
        width,
        height,
        payload_hash: Sha256::digest(bytes).into(),
    })
}

async fn upload(
    State(state): State<AppState>,
    request: Request,
) -> Result<(StatusCode, Json<ShareReceipt>)> {
    let headers = request.headers();
    if !single(headers, "content-type").is_some_and(|v| v.eq_ignore_ascii_case("image/png")) {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Expected image/png",
        ));
    }
    let request_id = single(headers, "idempotency-key")
        .and_then(|v| Uuid::parse_str(v).ok())
        .filter(|id| {
            id.get_version() == Some(Version::Random) && id.get_variant() == Variant::RFC4122
        })
        .ok_or_else(|| ApiError::bad("Idempotency-Key must be a UUID v4"))?;
    let principal = match auth::identity(&state, headers, true).await? {
        Some(_) if headers.contains_key("x-guest-key") => {
            return Err(ApiError::bad("Use either an account or a guest key"));
        }
        Some(owner) => Principal::Account(owner),
        None if state.config.allow_guests => guest(headers)?,
        None => return Err(ApiError::unauthorized()),
    };
    // Reserve capacity before decoding. Move the permit into the blocking job so
    // a disconnected client cannot free capacity while its decoder is still running.
    let permit = state.decoders.clone().try_acquire_owned().map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Image processing is busy. Retry shortly.",
        )
    })?;
    let config = state.config.clone();
    let body = to_bytes(request.into_body(), config.max_bytes)
        .await
        .map_err(|_| oversized())?;
    let (upload, permit) = tokio::task::spawn_blocking(move || (decode(&body, &config), permit))
        .await
        .map_err(|_| ApiError::internal())?;
    let upload = upload?;
    let config = state.config.clone();
    let (status, receipt) = state
        .blocking(move |db| {
            let _permit = permit;
            store::publish(db, &config, principal, request_id, upload)
        })
        .await?;
    Ok((status, Json(receipt)))
}

pub(crate) async fn lookup(state: &AppState, id: &str) -> Result<Share> {
    let config = state.config.clone();
    let id = id.to_owned();
    state
        .blocking(move |db| Ok(store::load(db, &config, &id)?.share))
        .await
}

async fn metadata(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Share>> {
    Ok(Json(lookup(&state, &id).await?))
}

async fn image(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Result<impl axum::response::IntoResponse> {
    let config = state.config.clone();
    let png = state
        .blocking(move |db| {
            let id = file.strip_suffix(".png").ok_or_else(ApiError::missing)?;
            store::read_png(db, &config, id)
        })
        .await?;
    Ok(([(header::CONTENT_TYPE, "image/png")], png))
}

async fn thumbnail(
    State(state): State<AppState>,
    Path(file): Path<String>,
    Extension(workers): Extension<Arc<Semaphore>>,
) -> Result<impl axum::response::IntoResponse> {
    let id = file
        .strip_suffix(".png")
        .ok_or_else(ApiError::missing)?
        .to_owned();
    // Queue parallel gallery requests before opening any files. Keep upload slots free.
    let permit = workers
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal())?;
    let config = state.config.clone();
    let (share, source) = state
        .blocking(move |db| store::open_png(db, &config, &id))
        .await?;
    let (width, height) = (share.width, share.height);
    let png = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        preview(source, width, height)
    })
    .await
    .map_err(|_| ApiError::internal())??;
    // The operator or owner may have revoked the link during resampling.
    lookup(&state, &share.id).await?;
    Ok(([(header::CONTENT_TYPE, "image/png")], png))
}

fn preview(mut file: File, width: u32, height: u32) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if width <= 800 && height <= 500 {
        file.read_to_end(&mut bytes)?;
        return Ok(bytes);
    }

    // Stored images are opaque, non-interlaced RGBA8. Read scanlines and average
    // each source rectangle into one RGB pixel without a full-resolution buffer.
    let mut reader = png::Decoder::new(BufReader::new(file))
        .read_info()
        .map_err(|_| ApiError::internal())?;
    if reader.info().size() != (width, height)
        || reader.info().interlaced
        || reader.output_color_type() != (png::ColorType::Rgba, png::BitDepth::Eight)
    {
        return Err(ApiError::internal());
    }
    let scale = (800.0 / f64::from(width)).min(500.0 / f64::from(height));
    let bins = |size: u32| {
        let count = (f64::from(size) * scale).round().max(1.0) as u64;
        (0..=count)
            .map(|n| (n * u64::from(size) / count) as usize)
            .collect::<Vec<_>>()
    };
    let x = bins(width);
    let y = bins(height);
    let mut sums = vec![[0u64; 3]; x.len() - 1];
    let mut rgb = Vec::with_capacity((x.len() - 1) * (y.len() - 1) * 3);
    for band in y.windows(2) {
        sums.fill([0; 3]);
        for _ in band[0]..band[1] {
            let row = reader
                .next_row()
                .map_err(|_| ApiError::internal())?
                .ok_or_else(ApiError::internal)?;
            let (pixels, remainder) = row.data().as_chunks::<4>();
            if pixels.len() != width as usize || !remainder.is_empty() {
                return Err(ApiError::internal());
            }
            for (sum, range) in sums.iter_mut().zip(x.windows(2)) {
                for pixel in &pixels[range[0]..range[1]] {
                    sum[0] += u64::from(pixel[0]);
                    sum[1] += u64::from(pixel[1]);
                    sum[2] += u64::from(pixel[2]);
                }
            }
        }
        for (sum, range) in sums.iter().zip(x.windows(2)) {
            let count = ((band[1] - band[0]) * (range[1] - range[0])) as u64;
            rgb.extend(sum.map(|c| ((c + count / 2) / count) as u8));
        }
    }
    PngEncoder::new(&mut bytes)
        .write_image(
            &rgb,
            (x.len() - 1) as u32,
            (y.len() - 1) as u32,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|_| ApiError::internal())?;
    Ok(bytes)
}

async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    let principal =
        if headers.contains_key("x-guest-key") && !headers.contains_key(header::AUTHORIZATION) {
            // A guest deletion uses only its capability, even if a browser now has a session.
            guest(&headers)?
        } else {
            let account = auth::identity(&state, &headers, true)
                .await?
                .ok_or_else(ApiError::unauthorized)?;
            Principal::Account(account)
        };
    store::revoke(&state, id, Some(principal)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn text(input: &str) -> Result<&str> {
    let input = input.trim();
    if input.chars().count() > 500 || input.chars().any(char::is_control) {
        return Err(ApiError::bad("Use up to 500 characters on a single line"));
    }
    Ok(input)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    id: String,
    reason: String,
}

pub(crate) fn bad_json(error: JsonRejection) -> ApiError {
    ApiError::new(
        error.status(),
        "Expected valid JSON and Content-Type application/json",
    )
}

async fn report(
    State(state): State<AppState>,
    body: std::result::Result<Json<Report>, JsonRejection>,
) -> Result<StatusCode> {
    let Json(Report { id, reason }) = body.map_err(bad_json)?;
    let reason = text(&reason)?.to_owned();
    if reason.is_empty() {
        return Err(ApiError::bad("A report reason is required"));
    }
    let config = state.config.clone();
    state
        .blocking(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            store::load(&tx, &config, &id)?;
            tx.execute(
                "INSERT INTO reports (share_id,reason,reported_at) VALUES (?1,?2,?3)
             ON CONFLICT(share_id,reason) DO NOTHING",
                params![id, reason, now()],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
