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
    for (query, name) in [
        ("limit=abc", "limit"),
        ("offset=abc", "offset"),
        ("limit=-1", "limit"),
    ] {
        let (status, content_type, body) = get(&format!("/search?q=trump&{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert!(content_type.unwrap().starts_with("application/json"));
        assert_eq!(body["code"], "invalid_parameter", "{query}");
        let message = body["message"].as_str().unwrap();
        let expected = format!("{name} must be a non-negative integer");
        assert!(message.contains(&expected), "{query}: {message}");
    }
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

fn field<'a>(body: &'a Value, key: &str) -> Vec<&'a str> {
    body["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[key].as_str().unwrap())
        .collect()
}

fn total(body: &Value) -> u64 {
    body["pagination"]["total"].as_u64().unwrap()
}

#[tokio::test]
async fn date_range_returns_nothing_outside() {
    let (status, _, body) = get("/search?q=trump&since=2022-03-01&until=2022-03-31&limit=50").await;
    assert_eq!(status, StatusCode::OK);
    assert!(total(&body) > 0);
    assert!(
        field(&body, "date")
            .iter()
            .all(|d| ("2022-03-01"..="2022-03-31").contains(d))
    );
}

#[tokio::test]
async fn category_is_case_insensitive_and_total_is_filtered() {
    let (_, _, lower) = get("/search?q=trump&category=politics&limit=2").await;
    let (_, _, upper) = get("/search?q=trump&category=POLITICS&limit=2").await;
    let (_, _, all) = get("/search?q=trump&limit=2").await;
    assert!(field(&lower, "category").iter().all(|c| *c == "POLITICS"));
    assert_eq!(total(&lower), total(&upper));
    assert!(total(&lower) < total(&all));
    assert!(total(&lower) > lower["results"].as_array().unwrap().len() as u64);
    assert_eq!(lower["pagination"]["next_offset"], 2);
}

#[tokio::test]
async fn sort_by_date_is_newest_first() {
    let (status, _, body) = get("/search?q=trump&sort=date&limit=50").await;
    assert_eq!(status, StatusCode::OK);
    let dates = field(&body, "date");
    assert!(dates.len() > 1);
    assert!(dates.windows(2).all(|w| w[0] >= w[1]));
}

#[tokio::test]
async fn malformed_date_is_bad_request() {
    for (uri, name) in [
        ("/search?q=trump&since=2022-13-01", "since"),
        ("/search?q=trump&until=yesterday", "until"),
    ] {
        let (status, content_type, body) = get(uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert!(content_type.unwrap().starts_with("application/json"));
        assert_eq!(body["code"], "invalid_parameter");
        let message = body["message"].as_str().unwrap();
        assert!(
            message.contains("YYYY-MM-DD") && message.contains(name),
            "{message}"
        );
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

#[tokio::test]
async fn unknown_sort_is_bad_request() {
    let (status, content_type, body) = get("/search?q=trump&sort=newest").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "invalid_parameter");
    let message = body["message"].as_str().unwrap();
    for word in ["sort", "relevance", "date"] {
        assert!(message.contains(word), "{message}");
    }
}

#[tokio::test]
async fn unknown_params_are_ignored() {
    let (status, _, _) = get("/search?q=trump&foo=bar").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn categories_lists_distinct_sorted() {
    let (status, content_type, body) = get("/categories").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.unwrap().starts_with("application/json"));
    let list: Vec<&str> = body["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    assert!(list.contains(&"POLITICS"));
    assert!(list.windows(2).all(|w| w[0] < w[1]));
    let (_, _, found) = get("/search?q=trump&limit=50").await;
    assert!(field(&found, "category").iter().all(|c| list.contains(c)));
}

async fn post(app: axum::Router, uri: &str, body: &Value) -> (StatusCode, Option<String>, Value) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, content_type, body)
}

fn article_json(headline: &str) -> Value {
    serde_json::json!({
        "link": format!("https://example.com/news/{headline}"),
        "headline": headline,
        "short_description": "A short description",
        "category": "SCIENCE",
        "authors": "Jane Doe",
        "date": "2022-05-01",
    })
}

#[tokio::test]
async fn ingested_article_is_found_by_search() {
    let app = sample_app();
    let batch = serde_json::json!({ "articles": [article_json("Zorblaxian visitors land")] });
    let (status, _, body) = post(app.clone(), "/articles", &batch).await;
    assert_eq!(status, StatusCode::OK);
    let result = &body["results"][0];
    assert_eq!(result["index"], 0);
    assert_eq!(result["status"], "inserted");
    let id = result["id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok());
    assert!(result.get("error").is_none());

    let (_, _, found) = send(app, "/search?q=zorblaxian").await;
    assert_eq!(field(&found, "id"), [id]);
}

#[tokio::test]
async fn invalid_articles_are_rejected_with_position() {
    let app = sample_app();
    let mut no_date = article_json("Quuxian headline");
    no_date.as_object_mut().unwrap().remove("date");
    let mut bad_date = article_json("Frobnitz headline");
    bad_date["date"] = "2022-13-01".into();
    let batch = serde_json::json!({ "articles": [
        article_json("Plughian alpha"),
        no_date,
        article_json("  "),
        bad_date,
        42,
        article_json("Wibblish beta"),
    ] });
    let (status, _, body) = post(app.clone(), "/articles", &batch).await;
    assert_eq!(status, StatusCode::OK);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 6);

    for (i, word) in [(0, "plughian"), (5, "wibblish")] {
        assert_eq!(results[i]["index"], i);
        assert_eq!(results[i]["status"], "inserted");
        let id = results[i]["id"].as_str().unwrap();
        let (_, _, found) = send(app.clone(), &format!("/search?q={word}")).await;
        assert_eq!(field(&found, "id"), [id]);
    }

    let rejected = [
        (1, "invalid_schema", "date"),
        (2, "invalid_field", "headline"),
        (3, "invalid_field", "YYYY-MM-DD"),
        (4, "invalid_schema", "object"),
    ];
    for (i, code, word) in rejected {
        assert_eq!(results[i]["index"], i);
        assert_eq!(results[i]["status"], "rejected");
        assert!(results[i].get("id").is_none());
        assert_eq!(results[i]["error"]["code"], code);
        let message = results[i]["error"]["message"].as_str().unwrap();
        assert!(message.contains(word), "{message}");
    }

    let (_, _, found) = send(app, "/search?q=frobnitz").await;
    assert_eq!(found["pagination"]["total"], 0);
}

#[tokio::test]
async fn malformed_ingest_body_is_bad_request() {
    let (status, content_type, body) = post(
        sample_app(),
        "/articles",
        &serde_json::json!({ "items": [] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "invalid_body");
    assert_eq!(
        body["message"],
        r#"body must be a JSON object of the form {"articles": [...]}"#
    );
}

#[tokio::test]
async fn invalid_ingest_body_messages_say_what_is_expected() {
    let shape = r#"body must be a JSON object of the form {"articles": [...]}"#;
    let cases = [
        (Some("application/json"), r#"{"articles": ["#, shape),
        (
            None,
            r#"{"articles": []}"#,
            "Content-Type must be application/json",
        ),
    ];
    for (content_type, raw, message) in cases {
        let mut request = Request::post("/articles");
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        let response = sample_app()
            .oneshot(request.body(Body::from(raw)).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{raw}");
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["code"], "invalid_body", "{raw}");
        assert_eq!(body["message"], message, "{raw}");
    }
}

#[tokio::test]
async fn batch_above_limit_is_refused_whole() {
    let app = sample_app();
    let batch = |n: usize| {
        let articles: Vec<Value> = (0..n)
            .map(|i| article_json(&format!("Glimmerfax story {i}")))
            .collect();
        serde_json::json!({ "articles": articles })
    };
    let (status, content_type, body) = post(app.clone(), "/articles", &batch(1001)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(content_type.unwrap().starts_with("application/json"));
    assert_eq!(body["code"], "batch_too_large");
    assert!(body["message"].as_str().unwrap().contains("1000"));

    let (_, _, found) = send(app.clone(), "/search?q=glimmerfax").await;
    assert_eq!(found["pagination"]["total"], 0);

    let (status, _, body) = post(app, "/articles", &batch(1000)).await;
    assert_eq!(status, StatusCode::OK);
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 1000);
    assert!(results.iter().all(|r| r["status"] == "inserted"));
}

fn versioned(link: &str, headline: &str) -> Value {
    let mut a = article_json(headline);
    a["link"] = link.into();
    a
}

async fn post_one(app: &axum::Router, article: Value) -> Value {
    let batch = serde_json::json!({ "articles": [article] });
    post(app.clone(), "/articles", &batch).await.2["results"][0].clone()
}

#[tokio::test]
async fn resent_link_replaces_article() {
    let app = sample_app();
    let link = "https://example.com/news/resend";
    let first = post_one(&app, versioned(link, "Snorfblat arrives")).await;
    assert_eq!(first["status"], "inserted");
    let second = post_one(&app, versioned(link, "Wumpleton arrives")).await;
    assert_eq!(second["status"], "updated");
    assert_eq!(second["id"], first["id"]);

    let id = second["id"].as_str().unwrap();
    let (_, _, found) = send(app.clone(), "/search?q=wumpleton").await;
    assert_eq!(field(&found, "id"), [id]);
    let (_, _, gone) = send(app, "/search?q=snorfblat").await;
    assert_eq!(gone["pagination"]["total"], 0);
}

#[tokio::test]
async fn same_link_twice_in_batch_last_wins() {
    let app = sample_app();
    let link = "https://example.com/news/twice";
    let batch = serde_json::json!({ "articles": [
        versioned(link, "Blorptastic first"),
        versioned(link, "Quibblesome second"),
    ] });
    let (_, _, body) = post(app.clone(), "/articles", &batch).await;
    let results = &body["results"];
    assert_eq!(results[0]["status"], "inserted");
    assert_eq!(results[1]["status"], "updated");
    assert_eq!(results[0]["id"], results[1]["id"]);

    let id = results[1]["id"].as_str().unwrap();
    let (_, _, found) = send(app.clone(), "/search?q=quibblesome").await;
    assert_eq!(field(&found, "id"), [id]);
    let (_, _, gone) = send(app, "/search?q=blorptastic").await;
    assert_eq!(gone["pagination"]["total"], 0);
}

#[tokio::test]
async fn rejected_resend_keeps_old_version() {
    let app = sample_app();
    let link = "https://example.com/news/keep";
    let first = post_one(&app, versioned(link, "Flibberwock original")).await;
    let mut bad = versioned(link, "Zonkulent replacement");
    bad["date"] = "2022-13-01".into();
    let second = post_one(&app, bad).await;
    assert_eq!(second["status"], "rejected");

    let id = first["id"].as_str().unwrap();
    let (_, _, found) = send(app.clone(), "/search?q=flibberwock").await;
    assert_eq!(field(&found, "id"), [id]);
    let (_, _, none) = send(app, "/search?q=zonkulent").await;
    assert_eq!(none["pagination"]["total"], 0);
}

#[tokio::test]
async fn invalid_schema_names_the_field() {
    let app = sample_app();
    for field in [
        "link",
        "headline",
        "short_description",
        "category",
        "authors",
        "date",
    ] {
        let mut missing = article_json("Schemafield headline");
        missing.as_object_mut().unwrap().remove(field);
        let mut number = article_json("Schemafield headline");
        number[field] = 42.into();
        for (article, expected) in [
            (missing, format!("{field} is required")),
            (number, format!("{field} must be a string")),
        ] {
            let result = post_one(&app, article).await;
            assert_eq!(result["status"], "rejected", "{expected}");
            assert_eq!(result["error"]["code"], "invalid_schema", "{expected}");
            assert_eq!(result["error"]["message"], expected);
        }
    }
}
