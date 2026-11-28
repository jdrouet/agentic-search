use std::sync::{Arc, RwLock};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::index::Index;
use crate::search::{self, SearchParams};

#[derive(Clone)]
pub(crate) struct News {
    index: Arc<RwLock<Index>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct ArticleArgs {
    /// Article id from a search_news result.
    id: Uuid,
}

fn result<T: Serialize>(r: Result<T, search::Error>) -> CallToolResult {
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
    fn search_news(&self, Parameters(params): Parameters<SearchParams>) -> CallToolResult {
        result(search::query(
            &self.index.read().expect("index lock poisoned"),
            &params,
        ))
    }

    #[tool(
        description = "Fetch one article by the id from a search_news result. IDs change when the server restarts."
    )]
    fn get_article(
        &self,
        Parameters(ArticleArgs { id }): Parameters<ArticleArgs>,
    ) -> CallToolResult {
        result(search::article(
            &self.index.read().expect("index lock poisoned"),
            id,
        ))
    }

    #[tool(description = "List the category names accepted by the category filter of search_news.")]
    fn list_categories(&self) -> CallToolResult {
        result(Ok(search::categories(
            &self.index.read().expect("index lock poisoned"),
        )))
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
