# Decisions

## 1. Accent on backend

The role is backend. Depth goes into the ingest, index and search pipeline, the API contract for agent clients, and tests. ML ranking, embeddings and production ops are out of scope for this iteration.

## 2. Articles come from a static Kaggle corpus

A fixed dataset makes runs repeatable and makes it possible to write a relevance evaluation set. The cost is stale news, and ingestion is a batch load, not a live pipeline. Live sources (RSS, news APIs) are a next step.

## 3. Corpus is the HuffPost News Category Dataset

About 210k articles from 2012 to 2022 in JSON Lines, with `link`, `headline`, `category`, `short_description`, `authors` and `date`. It is small enough to load in seconds, has filterable fields, and `link` is a stable identifier. It has no article body, so search runs on the headline and the short description. A sample of about 1 to 2k rows is committed for tests and the demo. The full file is downloaded from Kaggle.

## 4. Hand-written inverted index with BM25

The index and the ranking are written by hand instead of using tantivy, SQLite FTS5 or an external engine. This keeps the core of the exercise in our code, and every part of the ranking can be explained. The cost is time, and features such as phrase queries and fuzzy matching are missing.

## 5. Index lives in memory, rebuilt at startup

The server reads the JSONL file at startup and builds the index in memory. There is no file format to version and no rebuild logic for when the tokeniser changes. For 210k short articles we expect a build of a few seconds and tens of MB of RAM, to be measured. Persistence becomes worth it when the corpus no longer fits in RAM or startup gets too slow.

## 6. Articles can be ingested at runtime

On top of the startup load, the server accepts new articles while it runs. The index sits behind a `RwLock`: searches take a read lock and ingestion takes a write lock. BM25 statistics (document count, total length) are updated on each insert, so a new article can be found right after its insert returns.

## 7. Ingesting a known `link` replaces the article

`link` identifies an article. Ingesting an article whose `link` is already indexed replaces the old version (upsert), so corrections to an article reach the index.

## 8. Replaced articles are removed directly from the index

On upsert, the old text is tokenised again. Its entry is removed from each term's posting list, and its length is subtracted from the totals. The new version keeps the same doc ID, found through a `link` to doc ID map. Tombstones were rejected: they make document frequencies wrong until compaction, and they need a compaction step. Lucene uses them because its segments are immutable files on disk, which does not apply to a mutable index in memory.

## 9. Tokenisation: lowercase, split, stopwords, Snowball stemmer

Indexing and queries use the same function. Text is lowercased and split on non-alphanumeric characters (standard library). A short English stopword list is dropped, and each token goes through the Snowball English stemmer from the `rust-stemmers` crate. The index and the scoring are hand-written, and only the linguistics come from a library. There are no n-grams, synonyms or fuzzy matching: "U.S." becomes `u` and `s`, and typos do not match.

## 10. Score is a weighted sum of BM25 per field

`score = 2.0 * BM25(headline) + 1.0 * BM25(short_description)`, with each field normalised by its own average length. Each term has one posting list of `(doc_id, tf_headline, tf_description)`, so removal touches one list. Starting values are `k1 = 1.2` and `b = 0.75`, kept as constants and tuned against the evaluation set if time allows. BM25F was rejected: it is harder to explain and tune, for little gain on two short fields.

## 11. Recency is controlled by the agent, not by a decay

Search accepts `since` and `until` date filters and `sort=relevance|date`, with relevance as the default. There is no recency decay in the score: the corpus covers 2012 to 2022, and agents can state the time window they want more precisely than a fixed curve can guess. For now, ranking is plain BM25 with no abstraction. Later, search strategies will be selectable as enums, one for the scorer (how a document matches the query, BM25 today) and one for the ranker (how the score is adjusted, for example a recency decay).

## 12. Ingestion over HTTP, search over HTTP and MCP

The server uses `axum` with JSON. Ingestion is HTTP only. Search is available both as an HTTP endpoint and as an MCP tool, both thin adapters over the same search function. HTTP is easy to call from any agent framework and to test with `curl`. MCP lets agents such as Claude discover and call the search tool directly. Errors carry a machine-readable `code` and a message the agent can act on.

## 13. MCP runs over streamable HTTP at `/mcp`

The index lives in the memory of one process and changes at runtime, so MCP must run in the same process as the HTTP API. The MCP service is mounted at `/mcp` on the same `axum` router. stdio was rejected: each client would start its own process with its own index and would never see runtime ingests. Clients that only speak stdio can use a bridge such as `mcp-remote`.

## 14. Query terms combine with OR

A document matches if it contains any query term, and BM25 ranks documents that match more and rarer terms higher. AND was rejected because long natural-language queries from agents would often return nothing on short headlines. Operators (`+must`, `-exclude`) and phrase search are planned later. Phrases need term positions in the postings.

## 15. Search contract

`GET /search` takes `q` (required, non-empty), `limit` (default 10, max 50), `offset`, `since`, `until`, `category` (exact match, case-insensitive) and `sort=relevance|date`. `GET /categories` lists valid categories. The MCP `search_news` tool takes the same arguments and returns the same results.

Each result carries an internal `id`, the article `url`, `headline`, `source`, `short_description`, `category`, `authors`, `date` and `score`. `source` and `short_description` let agents judge relevance without fetching the article. There is no separate snippet: the descriptions are already one or two sentences. Stemming and query processing are internal: the response does not show stemmed terms or matched terms. Pagination is described by a `pagination` object, not a top-level `total`.

## 16. Public article IDs are UUID v4

Each article gets a UUID v4 when it is first inserted. An upsert keeps the existing UUID, found through `link`. Inside the index, documents are `u32` positions, and a map translates between the two. While the index is rebuilt at startup, IDs change on every restart. This is accepted because the in-memory rebuild is temporary: once the index is persisted, the IDs become stable.

## 17. `source` is derived from the article URL

For this exercise, `source` is the host of `link` without `www.`, for example `huffpost.com`, and the ingest payload has no `source` field. The dataset has no source column, and every row comes from HuffPost. In production, `source` would be a required ingest field: a domain is not a publisher name, and syndicated articles would get the wrong source.

## 18. Pagination object

Search responses carry `"pagination": { "limit", "offset", "total", "next_offset" }`. `limit` and `offset` are the values applied after defaults and the cap. `total` is the number of matching documents, which is known because every candidate is scored before sorting. `next_offset` is `null` on the last page, so agents do not compute the next page themselves.

## 19. Ingest contract

`POST /articles` takes `{ "articles": [...] }` in the dataset schema (`link`, `headline`, `short_description`, `category`, `authors`, `date`), up to 1,000 articles per batch. A larger batch gets `413`. Each article is checked with a simple structural validation and accepted or rejected on its own (partial success). The response lists one result per input `index`, with `status` set to `inserted`, `updated` or `rejected`, plus an `id` or an `error` with a `code` and a `message`. When a batch contains the same `link` twice, the last one wins. The startup loader goes through the same validation and insert function. At startup, a row that fails parsing or validation is skipped, logged at debug with its line number and reason, and counted in one warning. Startup stops only if the file cannot be read or has no valid row.

In the long run, ingestion is asynchronous: articles are put in a queue and indexed later.

## 20. Ingestion is synchronous in this iteration

`POST /articles` indexes the batch before it responds, so articles can be found as soon as the response returns. An in-process queue was rejected for now: it is not durable, it hides whether an article was inserted or updated, and it needs a job status endpoint. The target design is `202 Accepted` with a job ID, a durable queue feeding indexing workers, and a status endpoint. Upsert by `link` already makes retries safe.

Structural validation means: the JSON matches the schema, `link` and `headline` are not empty, and `date` parses as `YYYY-MM-DD`, because date filters need it.

## 21. Tests at three levels, with a relevance evaluation

Unit tests cover the tokeniser, BM25 on a tiny corpus with scores computed by hand, and upsert equivalence: after a replacement, the postings, document frequencies and total lengths must equal those of a fresh index built with the new version. Integration tests call the `axum` router in-process. A relevance set of about 15 to 20 hand-judged queries over the committed sample computes recall@10 and MRR, and asserts a minimum so a ranking change that makes results worse fails the build. The judgments are subjective.

## 22. Articles can be fetched by ID

`GET /articles/{id}` returns one article, or `404` with an error code for an unknown ID. The MCP server exposes three tools: `search_news`, `get_article` and `list_categories`. Because IDs change on restart (decision 16), an ID kept across a restart returns `404`, never a different article.

## 23. One crate with a library and a binary

`src/lib.rs` holds the modules `tokenize`, `index`, `search`, `api`, `mcp` and `load`. `src/main.rs` parses the configuration and starts the server. The index knows nothing about HTTP or MCP. Configuration is two `clap` flags: `--data` (default: the committed sample) and `--addr` (default `127.0.0.1:3000`). A workspace becomes worth it when the indexer and the query servers are deployed separately.
