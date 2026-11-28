use std::path::Path;

use agentic_search::load::load;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

fn sample_app() -> axum::Router {
    let index = load(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/sample.jsonl"
    )))
    .unwrap();
    agentic_search::app(index)
}

async fn post(app: axum::Router, host: &str, body: &Value) -> (StatusCode, Value) {
    let response = app
        .oneshot(
            Request::post("/mcp")
                .header(header::HOST, host)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json, text/event-stream")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn rpc(app: axum::Router, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let (status, body) = post(app, "localhost", &body).await;
    assert_eq!(status, StatusCode::OK);
    body
}

async fn call(app: axum::Router, name: &str, args: Value) -> Value {
    let body = rpc(app, "tools/call", json!({"name": name, "arguments": args})).await;
    body["result"].clone()
}

async fn http_get(app: axum::Router, uri: &str) -> Value {
    let response = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn initialize_reports_server_info_and_tools_capability() {
    let body = rpc(
        sample_app(),
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}
        }),
    )
    .await;
    assert_eq!(body["result"]["serverInfo"]["name"], "agentic-search");
    assert!(body["result"]["capabilities"]["tools"].is_object());
}

#[tokio::test]
async fn tools_list_exposes_three_documented_tools() {
    let body = rpc(sample_app(), "tools/list", json!({})).await;
    let tools = body["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["get_article", "list_categories", "search_news"]);
    for tool in tools {
        assert!(!tool["description"].as_str().unwrap().is_empty());
        assert_eq!(tool["inputSchema"]["type"], "object");
    }
    let schema =
        |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"].clone();

    let search = schema("search_news");
    for key in ["q", "limit", "offset", "since", "until", "category", "sort"] {
        assert!(search["properties"][key].is_object(), "missing {key}");
    }
    for key in ["limit", "offset", "since", "until", "category"] {
        let field = &search["properties"][key];
        assert!(!field["type"].is_array(), "{key} type is an array");
        assert!(
            field["anyOf"]
                .as_array()
                .unwrap()
                .contains(&json!({"type": "null"})),
            "{key} drops null"
        );
    }
    assert_eq!(search["required"], json!(["q"]));
    assert_eq!(schema("get_article")["required"], json!(["id"]));
    assert_eq!(
        schema("list_categories"),
        json!({"type": "object", "properties": {}})
    );
}

#[tokio::test]
async fn search_news_matches_http_search() {
    let app = sample_app();
    let cases = [
        (
            json!({
                "q": "trump", "limit": 3, "offset": 1, "since": "2022-01-01",
                "until": "2022-12-31", "category": "politics", "sort": "date"
            }),
            "/search?q=trump&limit=3&offset=1&since=2022-01-01&until=2022-12-31&category=politics&sort=date",
        ),
        (
            json!({"q": "queen elizabeth"}),
            "/search?q=queen%20elizabeth",
        ),
        (
            json!({"q": "trump", "limit": 100}),
            "/search?q=trump&limit=100",
        ),
    ];
    for (args, uri) in cases {
        let result = call(app.clone(), "search_news", args).await;
        let expected = http_get(app.clone(), uri).await;
        assert_eq!(result["isError"], false, "{uri}");
        assert!(!expected["results"].as_array().unwrap().is_empty(), "{uri}");
        assert_eq!(result["structuredContent"], expected, "{uri}");
    }
    let clamped = call(app, "search_news", json!({"q": "trump", "limit": 100})).await;
    assert_eq!(clamped["structuredContent"]["pagination"]["limit"], 50);
}

#[tokio::test]
async fn get_article_and_list_categories_match_http() {
    let app = sample_app();
    let found = http_get(app.clone(), "/search?q=queen%20elizabeth&limit=1").await;
    let id = found["results"][0]["id"].as_str().unwrap();

    let article = call(app.clone(), "get_article", json!({"id": id})).await;
    assert_eq!(article["isError"], false);
    assert_eq!(
        article["structuredContent"],
        http_get(app.clone(), &format!("/articles/{id}")).await
    );

    let categories = call(app.clone(), "list_categories", json!({})).await;
    assert_eq!(categories["isError"], false);
    assert_eq!(
        categories["structuredContent"],
        http_get(app, "/categories").await
    );
}

#[tokio::test]
async fn invalid_arguments_are_tool_errors() {
    let app = sample_app();
    let missing = Uuid::new_v4().to_string();
    let code_cases = [
        ("search_news", json!({}), "empty_query", "q"),
        ("search_news", json!({"q": "  "}), "empty_query", "q"),
        (
            "search_news",
            json!({"q": "x", "since": "2022/01/01"}),
            "invalid_parameter",
            "since",
        ),
        (
            "search_news",
            json!({"q": "x", "sort": "bogus"}),
            "invalid_parameter",
            "sort",
        ),
        (
            "search_news",
            json!({"q": "x", "limit": "abc"}),
            "invalid_parameter",
            "limit must be a non-negative integer",
        ),
        (
            "search_news",
            json!({"q": "x", "offset": -1}),
            "invalid_parameter",
            "offset must be a non-negative integer",
        ),
        (
            "search_news",
            json!({"q": "x", "limit": 2.5}),
            "invalid_parameter",
            "limit must be a non-negative integer",
        ),
        (
            "get_article",
            json!({"id": missing}),
            "article_not_found",
            "id",
        ),
    ];
    for (name, args, code, word) in code_cases {
        let result = call(app.clone(), name, args.clone()).await;
        assert_eq!(result["isError"], true, "{args}");
        assert_eq!(result["structuredContent"]["code"], code, "{args}");
        let message = result["structuredContent"]["message"].as_str().unwrap();
        assert!(message.contains(word), "{args}: {message}");
        let text = result["content"][0]["text"].as_str().unwrap();
        let text: Value = serde_json::from_str(text).unwrap();
        assert_eq!(text["message"], message, "{args}");
    }

    let text_cases = [("get_article", json!({"id": "nope"}), "UUID")];
    for (name, args, expected) in text_cases {
        let result = call(app.clone(), name, args.clone()).await;
        assert_eq!(result["isError"], true, "{args}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(expected), "{args}: {text}");
    }
}

#[tokio::test]
async fn disallowed_host_is_forbidden() {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let (status, _) = post(sample_app(), "evil.example", &body).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

async fn http_post(app: axum::Router, uri: &str, body: &Value) -> (StatusCode, Value) {
    let response = app
        .oneshot(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn ingested_article_is_searchable_and_fetchable_over_mcp() {
    let app = sample_app();
    let batch = json!({"articles": [{
        "link": "https://example.com/news/zorblax",
        "headline": "Zorblax festival opens",
        "short_description": "A new festival",
        "category": "CULTURE & ARTS",
        "authors": "Jane Doe",
        "date": "2023-01-15"
    }]});
    let (status, body) = http_post(app.clone(), "/articles", &batch).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["results"][0]["status"], "inserted");
    let id = body["results"][0]["id"].as_str().unwrap();

    let found = call(app.clone(), "search_news", json!({"q": "zorblax"})).await;
    assert_eq!(found["isError"], false);
    let results = found["structuredContent"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["id"], id);

    let article = call(app, "get_article", json!({"id": id})).await;
    assert_eq!(article["isError"], false);
    assert_eq!(
        article["structuredContent"]["headline"],
        "Zorblax festival opens"
    );
}
