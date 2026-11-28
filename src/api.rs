use std::sync::{Arc, RwLock};

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::index::{Article, Index};
use crate::search::{ArticleResponse, Categories, SearchParams, SearchResponse};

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

impl From<crate::search::Error> for ApiError {
    fn from(e: crate::search::Error) -> Self {
        ApiError {
            code: e.code,
            message: e.message,
        }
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
    let index = index.read().expect("index lock poisoned");
    Ok(Json(crate::search::query(&index, &params)?))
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
    crate::search::article(&index, id)
        .map(Json)
        .map_err(|e| (StatusCode::NOT_FOUND, e.into()))
}

pub(crate) async fn categories(State(index): State<Arc<RwLock<Index>>>) -> Json<Categories> {
    Json(crate::search::categories(
        &index.read().expect("index lock poisoned"),
    ))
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
    const FIELDS: [&str; 6] = [
        "link",
        "headline",
        "short_description",
        "category",
        "authors",
        "date",
    ];
    let invalid = |message: String| ApiError {
        code: "invalid_schema",
        message,
    };
    let object = value
        .as_object()
        .ok_or_else(|| invalid("article must be a JSON object".into()))?;
    for field in FIELDS {
        match object.get(field) {
            None => return Err(invalid(format!("{field} is required"))),
            Some(v) if !v.is_string() => {
                return Err(invalid(format!("{field} must be a string")));
            }
            Some(_) => {}
        }
    }
    let article: Article = serde_json::from_value(value)
        .map_err(|_| invalid("article must match the dataset schema".into()))?;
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
                message: match rejection {
                    JsonRejection::MissingJsonContentType(_) => {
                        "Content-Type must be application/json".into()
                    }
                    _ => r#"body must be a JSON object of the form {"articles": [...]}"#.into(),
                },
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
