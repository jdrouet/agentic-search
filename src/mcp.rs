use std::sync::{Arc, RwLock};

use axum::Json;
use axum::extract::{Path, Query, State};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api;
use crate::index::Index;
use crate::search::SearchParams;

#[derive(Clone)]
pub(crate) struct News {
    index: Arc<RwLock<Index>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct ArticleArgs {
    /// Article id from a search_news result.
    id: Uuid,
}

fn result<T: Serialize, E: Serialize>(r: Result<T, E>) -> CallToolResult {
    match r {
        Ok(v) => CallToolResult::structured(serde_json::to_value(v).expect("response serializes")),
        Err(e) => {
            CallToolResult::structured_error(serde_json::to_value(e).expect("error serializes"))
        }
    }
}

#[tool_router]
impl News {
    #[tool(
        description = "Search news articles by keywords. Results are ranked by relevance, or newest first with sort=date. Narrow with since/until and category, page with limit/offset."
    )]
    async fn search_news(&self, Parameters(params): Parameters<SearchParams>) -> CallToolResult {
        result(
            api::search(State(self.index.clone()), Ok(Query(params)))
                .await
                .map(|Json(r)| r),
        )
    }

    #[tool(
        description = "Fetch one article by the id from a search_news result. IDs change when the server restarts."
    )]
    async fn get_article(
        &self,
        Parameters(ArticleArgs { id }): Parameters<ArticleArgs>,
    ) -> CallToolResult {
        result(
            api::article(State(self.index.clone()), Ok(Path(id)))
                .await
                .map(|Json(r)| r)
                .map_err(|(_, e)| e),
        )
    }

    #[tool(description = "List the category names accepted by the category filter of search_news.")]
    async fn list_categories(&self) -> CallToolResult {
        let Json(c) = api::categories(State(self.index.clone())).await;
        result::<_, ()>(Ok(c))
    }
}

pub(crate) fn service(
    index: Arc<RwLock<Index>>,
) -> StreamableHttpService<News, NeverSessionManager> {
    StreamableHttpService::new(
        move || {
            Ok(News {
                index: index.clone(),
            })
        },
        Default::default(),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true),
    )
}

#[tool_handler(
    name = "agentic-search",
    instructions = "Search a news corpus: list_categories, then search_news, then get_article for details."
)]
impl ServerHandler for News {}
