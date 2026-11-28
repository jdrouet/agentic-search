mod api;
pub mod index;
pub mod load;
mod mcp;
pub mod search;
pub mod tokenize;

use std::sync::{Arc, RwLock};

use axum::Router;
use axum::routing::{get, post};
use tower_http::trace::TraceLayer;

use crate::index::Index;

pub fn app(index: Index) -> Router {
    let index = Arc::new(RwLock::new(index));
    Router::new()
        .route("/search", get(api::search))
        .route("/articles/{id}", get(api::article))
        .route("/articles", post(api::ingest))
        .route("/categories", get(api::categories))
        .nest_service("/mcp", mcp::service(index.clone()))
        .with_state(index)
        .layer(TraceLayer::new_for_http())
}
