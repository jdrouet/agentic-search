use std::path::Path;

use agentic_search::index::Index;
use agentic_search::load::load;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use serde_json::Value;
use tower::ServiceExt;

fn sample_app() -> axum::Router {
    let index = load(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/sample.jsonl"
    )))
    .unwrap();
    agentic_search::app(index)
}

async fn send(app: axum::Router, uri: &str) -> (StatusCode, Option<String>, Value) {
    let response = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, content_type, body)
}

async fn get(uri: &str) -> (StatusCode, Option<String>, Value) {
    send(sample_app(), uri).await
}

fn headlines(body: &Value) -> Vec<&str> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["headline"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn unknown_route_is_not_found() {
    let response = agentic_search::app(Index::default())
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn phrase_query_returns_shaped_ranked_results() {
    let (status, _, body) = get("/search?q=queen%20elizabeth").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headlines(&body)
            .iter()
            .take(3)
            .any(|h| h.contains("Queen Elizabeth"))
    );
    let results = body["results"].as_array().unwrap();
    let mut keys: Vec<&str> = results[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    let expected = [
        "authors",
        "category",
        "date",
        "headline",
        "id",
        "score",
        "short_description",
        "source",
        "url",
    ];
    assert_eq!(keys, expected);
    let scores: Vec<f64> = results
        .iter()
        .map(|r| r["score"].as_f64().unwrap())
        .collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]));
    assert!(results.iter().all(|r| r["source"] == "huffpost.com"));
}

#[tokio::test]
async fn word_forms_match() {
    let (_, _, body) = get("/search?q=elections").await;
    assert!(
        headlines(&body)
            .iter()
            .any(|h| h.to_lowercase().contains("election"))
    );
}

#[tokio::test]
async fn empty_query_is_bad_request() {
    for uri in ["/search?q=", "/search", "/search?q=%20"] {
        let (status, content_type, body) = get(uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert!(content_type.unwrap().starts_with("application/json"));
        assert_eq!(body["code"], "empty_query");
        assert!(!body["message"].as_str().unwrap().is_empty());
    }
}

#[tokio::test]
async fn malformed_limit_is_bad_request() {
    let (status, content_type, body) = get("/search?q=trump&limit=abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "invalid_parameter");
}

#[tokio::test]
async fn limit_is_clamped_and_last_page_has_no_next() {
    let (status, _, body) = get("/search?q=trump&limit=500").await;
    assert_eq!(status, StatusCode::OK);
    let total = body["pagination"]["total"].as_u64().unwrap();
    assert_eq!(body["pagination"]["limit"], 50);
    assert!(body["results"].as_array().unwrap().len() <= 50);
    assert!(total > 50);
    assert_eq!(body["pagination"]["next_offset"], 50);

    let (_, _, body) = get("/search?q=trump&offset=100000").await;
    assert!(body["pagination"]["next_offset"].is_null());
    assert!(body["results"].as_array().unwrap().is_empty());
    assert_eq!(body["pagination"]["total"].as_u64().unwrap(), total);
}

#[tokio::test]
async fn article_from_search_is_fetchable() {
    let app = sample_app();
    let (_, _, found) = send(app.clone(), "/search?q=queen%20elizabeth").await;
    let hit = found["results"][0].as_object().unwrap();
    let id = hit["id"].as_str().unwrap();

    let (status, _, body) = send(app, &format!("/articles/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    let article = body.as_object().unwrap();
    let mut keys: Vec<&str> = article.keys().map(String::as_str).collect();
    keys.sort();
    let expected = [
        "authors",
        "category",
        "date",
        "headline",
        "id",
        "short_description",
        "source",
        "url",
    ];
    assert_eq!(keys, expected);
    for key in expected {
        assert_eq!(article[key], hit[key], "{key}");
    }
}

#[tokio::test]
async fn unknown_article_is_not_found() {
    let (status, content_type, body) = get("/articles/6f1c2a3e-8b4d-4e5f-9a6b-7c8d9e0f1a2b").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "article_not_found");
    assert!(!body["message"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn malformed_article_id_is_bad_request() {
    let (status, content_type, body) = get("/articles/not-a-uuid").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "invalid_id");
    assert!(body["message"].as_str().unwrap().contains("UUID"));
}
