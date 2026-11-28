use std::sync::{Arc, RwLock};

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::index::Index;

#[derive(Deserialize)]
pub(crate) struct SearchParams {
    q: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Serialize)]
pub(crate) struct SearchResponse {
    results: Vec<SearchResult>,
    pagination: Pagination,
}

#[derive(Serialize)]
pub(crate) struct SearchResult {
    id: Uuid,
    url: String,
    headline: String,
    source: String,
    short_description: String,
    category: String,
    authors: String,
    date: String,
    score: f64,
}

#[derive(Serialize)]
pub(crate) struct ArticleResponse {
    id: Uuid,
    url: String,
    headline: String,
    source: String,
    short_description: String,
    category: String,
    authors: String,
    date: String,
}

#[derive(Serialize)]
pub(crate) struct Pagination {
    limit: usize,
    offset: usize,
    total: usize,
    next_offset: Option<usize>,
}

#[derive(Serialize)]
pub(crate) struct ApiError {
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(self)).into_response()
    }
}

pub(crate) async fn search(
    State(index): State<Arc<RwLock<Index>>>,
    params: Result<Query<SearchParams>, QueryRejection>,
) -> Result<Json<SearchResponse>, ApiError> {
    let Query(params) = params.map_err(|rejection| ApiError {
        code: "invalid_parameter",
        message: rejection.body_text(),
    })?;
    let q = params.q.as_deref().map(str::trim).unwrap_or_default();
    if q.is_empty() {
        return Err(ApiError {
            code: "empty_query",
            message: "q must be a non-empty search query".into(),
        });
    }
    let limit = params.limit.unwrap_or(10).clamp(1, 50);
    let offset = params.offset.unwrap_or(0);

    let index = index.read().expect("index lock poisoned");
    let found = crate::search::search(&index, q, limit, offset);
    let results = found
        .hits
        .iter()
        .map(|hit| {
            let article = &hit.doc.article;
            SearchResult {
                id: hit.doc.id,
                url: article.link.clone(),
                headline: article.headline.clone(),
                source: article.source(),
                short_description: article.short_description.clone(),
                category: article.category.clone(),
                authors: article.authors.clone(),
                date: article.date.clone(),
                score: hit.score,
            }
        })
        .collect();
    let total = found.total;
    Ok(Json(SearchResponse {
        results,
        pagination: Pagination {
            limit,
            offset,
            total,
            next_offset: (offset.saturating_add(limit) < total).then(|| offset + limit),
        },
    }))
}

pub(crate) async fn article(
    State(index): State<Arc<RwLock<Index>>>,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ArticleResponse>, (StatusCode, ApiError)> {
    let Path(id) = id.map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            ApiError {
                code: "invalid_id",
                message: "id must be a UUID".into(),
            },
        )
    })?;
    let index = index.read().expect("index lock poisoned");
    let doc = index.document_by_id(id).ok_or_else(|| {
        (
            StatusCode::NOT_FOUND,
            ApiError {
                code: "article_not_found",
                message: format!("no article with id {id}"),
            },
        )
    })?;
    let article = &doc.article;
    Ok(Json(ArticleResponse {
        id: doc.id,
        url: article.link.clone(),
        headline: article.headline.clone(),
        source: article.source(),
        short_description: article.short_description.clone(),
        category: article.category.clone(),
        authors: article.authors.clone(),
        date: article.date.clone(),
    }))
}
