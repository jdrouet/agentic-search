use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::index::{Article, Index};
use crate::search::{Filters, Sort};

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct SearchParams {
    /// Search terms, required and non-empty.
    #[schemars(required)]
    q: Option<String>,
    /// Results per page, default 10, max 50.
    limit: Option<usize>,
    /// Results to skip. Use pagination.next_offset.
    offset: Option<usize>,
    /// Earliest date, YYYY-MM-DD, inclusive.
    since: Option<String>,
    /// Latest date, YYYY-MM-DD, inclusive.
    until: Option<String>,
    /// Exact category, case-insensitive. See list_categories.
    category: Option<String>,
    /// relevance (default) or date, newest first.
    #[serde(default)]
    sort: Sort,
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

fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|s| !s.is_empty())
}

fn date_param<'a>(name: &str, value: &'a Option<String>) -> Result<Option<&'a str>, ApiError> {
    match present(value) {
        Some(d) if !crate::load::is_date(d) => Err(ApiError {
            code: "invalid_parameter",
            message: format!("{name} must be a date as YYYY-MM-DD, got {d:?}"),
        }),
        d => Ok(d),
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
    let since = date_param("since", &params.since)?;
    let until = date_param("until", &params.until)?;
    let category = present(&params.category);
    let limit = params.limit.unwrap_or(10).clamp(1, 50);
    let offset = params.offset.unwrap_or(0);

    let index = index.read().expect("index lock poisoned");
    let filters = Filters {
        since,
        until,
        category,
    };
    let found = crate::search::search_filtered(&index, q, &filters, params.sort, limit, offset);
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

#[derive(Serialize)]
pub(crate) struct Categories {
    categories: Vec<String>,
}

pub(crate) async fn categories(State(index): State<Arc<RwLock<Index>>>) -> Json<Categories> {
    let index = index.read().expect("index lock poisoned");
    // ponytail: O(n) scan per call, cache in Index if it shows up in profiles
    let distinct: BTreeSet<&str> = (0..index.len())
        .map(|i| index.document(i as u32).article.category.as_str())
        .filter(|c| !c.is_empty())
        .collect();
    Json(Categories {
        categories: distinct.into_iter().map(String::from).collect(),
    })
}

const MAX_BATCH: usize = 1000;

#[derive(Deserialize)]
pub(crate) struct IngestRequest {
    articles: Vec<serde_json::Value>,
}

#[derive(Serialize)]
pub(crate) struct IngestResponse {
    results: Vec<IngestResult>,
}

#[derive(Serialize)]
pub(crate) struct IngestResult {
    index: usize,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ApiError>,
}

fn parse_article(value: serde_json::Value) -> Result<Article, ApiError> {
    let article: Article = serde_json::from_value(value).map_err(|e| ApiError {
        code: "invalid_schema",
        message: format!("article must match the dataset schema: {e}"),
    })?;
    crate::load::validate(&article).map_err(|message| ApiError {
        code: "invalid_field",
        message,
    })?;
    Ok(article)
}

pub(crate) async fn ingest(
    State(index): State<Arc<RwLock<Index>>>,
    body: Result<Json<IngestRequest>, JsonRejection>,
) -> Result<Json<IngestResponse>, (StatusCode, ApiError)> {
    let Json(request) = body.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                ApiError {
                    code: "body_too_large",
                    message: "body exceeds the 2 MB limit; split the batch into smaller requests"
                        .into(),
                },
            );
        }
        (
            StatusCode::BAD_REQUEST,
            ApiError {
                code: "invalid_body",
                message: rejection.body_text(),
            },
        )
    })?;
    let n = request.articles.len();
    if n > MAX_BATCH {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            ApiError {
                code: "batch_too_large",
                message: format!(
                    "a batch holds at most {MAX_BATCH} articles, got {n}; split it into smaller batches"
                ),
            },
        ));
    }
    let parsed: Vec<_> = request.articles.into_iter().map(parse_article).collect();

    let mut index = index.write().expect("index lock poisoned");
    let results = parsed
        .into_iter()
        .enumerate()
        .map(|(position, parsed)| match parsed {
            Ok(article) => {
                let updated = index.contains_link(&article.link);
                IngestResult {
                    index: position,
                    status: if updated { "updated" } else { "inserted" },
                    id: Some(index.insert(article)),
                    error: None,
                }
            }
            Err(error) => IngestResult {
                index: position,
                status: "rejected",
                id: None,
                error: Some(error),
            },
        })
        .collect();
    Ok(Json(IngestResponse { results }))
}
