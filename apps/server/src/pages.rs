use crate::{AppState, shares};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/", get(page))
        .route("/gallery", get(page))
        .route("/login", get(page))
        .route("/authorize", get(page))
        .route("/s/{id}", get(view))
        .route("/assets/gallery.css", get(styles))
        .route("/assets/gallery.js", get(script))
        .route("/assets/mangosnip.svg", get(app_icon))
        .route("/v1/info", get(info))
}

async fn app_icon() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        include_str!("../../assets/mangosnip.svg"),
    )
}

async fn styles() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../web/gallery.css"),
    )
}

async fn script() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/gallery.js"),
    )
}

async fn info(State(state): State<AppState>) -> Json<serde_json::Value> {
    let config = state.config;
    Json(serde_json::json!({
        "allow_guests": config.allow_guests,
        "max_bytes": config.max_bytes,
        "max_pixels": config.max_pixels,
        "retention_secs": config.retention_secs,
    }))
}

async fn page() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}

async fn view(State(s): State<AppState>, Path(id): Path<String>) -> Response {
    match shares::lookup(&s, &id).await {
        Ok(_) => page().await.into_response(),
        Err(e) if e.status == StatusCode::NOT_FOUND => (
            StatusCode::NOT_FOUND,
            Html(include_str!("../web/missing.html")),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}
