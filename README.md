# agentic-search

A news search service over the HuffPost News Category Dataset. It has a hand-written in-memory BM25 index, and serves an HTTP JSON API and an MCP server from one process.

The exercise is in [docs/brief.md](docs/brief.md) and the reasoning behind each choice is in [docs/decisions.md](docs/decisions.md).

## Requirements

- Stable Rust 1.89 or later (the `uuid` dependency requires it). It was tested with rustc 1.95.0.
- `curl`, for the examples below.

## Run

```sh
cargo run --release
```

This serves `data/sample.jsonl` (1,500 articles, committed) on `127.0.0.1:3000`. The default data path is relative, so run it from the repo root.

| Flag | Default | Meaning |
|---|---|---|
| `--data <PATH>` | `data/sample.jsonl` | JSON Lines file loaded at startup |
| `--addr <ADDR>` | `127.0.0.1:3000` | Address to listen on |

The `RUST_LOG` environment variable sets the log filter. The default is `info,tower_http=debug`.

The server is ready when it has logged both of these lines:

```
INFO agentic_search: loaded articles=1500 data=data/sample.jsonl
INFO agentic_search: listening addr=127.0.0.1:3000
```

## Try it with curl

Start the server in one terminal and run these in another. Long outputs are trimmed with `...`.

Search, three results:

```sh
curl -s 'http://127.0.0.1:3000/search?q=covid+boosters&limit=3'
```

```
{"results":[{"id":"82311bab-...","url":"https://www.huffpost.com/entry/covid-boosters-uptake-us_n_632d719ee4b087fae6feaac9","headline":"Over 4 Million Americans Roll Up Sleeves For Omicron-Targeted COVID Boosters","source":"huffpost.com","short_description":"Health experts said it is too early to predict ...","category":"U.S. NEWS","authors":"Carla K. Johnson, AP","date":"2022-09-23","score":21.78042944103623},{"id":"2c7c526d-...","headline":"FDA Authorizes Second COVID Booster For Those 50 And Older", ...},{"id":"56311400-...","headline":"Fauci Says Those Who Want To Be 'Optimally Protected' Should Get COVID-19 Booster", ...}],"pagination":{"limit":3,"offset":0,"total":68,"next_offset":3}}
```

List the categories:

```sh
curl -s http://127.0.0.1:3000/categories
```

```
{"categories":["BLACK VOICES","BUSINESS","COMEDY","CRIME","CULTURE & ARTS","EDUCATION","ENTERTAINMENT","ENVIRONMENT","FOOD & DRINK","HOME & LIVING","MEDIA","PARENTING","POLITICS","QUEER VOICES","SCIENCE","SPORTS","STYLE & BEAUTY","TECH","TRAVEL","U.S. NEWS","WEIRD NEWS","WELLNESS","WOMEN","WORLD NEWS"]}
```

Ingest an article:

```sh
curl -s -X POST http://127.0.0.1:3000/articles -H 'Content-Type: application/json' -d '{"articles":[{"link":"https://example.com/news/zorbulator-launch","headline":"Zorbulator launch stuns local engineers","category":"TECH","short_description":"A new zorbulator prototype was shown at a small demo day.","authors":"Jane Doe","date":"2024-05-01"}]}'
```

```
{"results":[{"index":0,"status":"inserted","id":"1e31fb1e-..."}]}
```

The `id` is a UUID that differs on each run. Search for the new word, which finds the article right away:

```sh
curl -s 'http://127.0.0.1:3000/search?q=zorbulator'
```

```
{"results":[{"id":"1e31fb1e-...","url":"https://example.com/news/zorbulator-launch","headline":"Zorbulator launch stuns local engineers","source":"example.com","short_description":"A new zorbulator prototype was shown at a small demo day.","category":"TECH","authors":"Jane Doe","date":"2024-05-01","score":25.908400546376743}],"pagination":{"limit":10,"offset":0,"total":1,"next_offset":null}}
```

Fetch it by id. Copy the `id` from the ingest response and replace `<id>`:

```sh
curl -s http://127.0.0.1:3000/articles/<id>
```

```
{"id":"<id>","url":"https://example.com/news/zorbulator-launch","headline":"Zorbulator launch stuns local engineers","source":"example.com","short_description":"A new zorbulator prototype was shown at a small demo day.","category":"TECH","authors":"Jane Doe","date":"2024-05-01"}
```

Filter by category and date, newest first:

```sh
curl -s 'http://127.0.0.1:3000/search?q=election&category=POLITICS&since=2022-01-01&sort=date&limit=2'
```

```
{"results":[{"id":"882d0eb4-...","headline":"Democrats Nominate Seth Magaziner In Key Rhode Island House Race","category":"POLITICS","date":"2022-09-14", ...},{"id":"691a7b04-...","headline":"Electability Is On The Ballot In Key Rhode Island House Primary","category":"POLITICS","date":"2022-09-12", ...}],"pagination":{"limit":2,"offset":0,"total":36,"next_offset":2}}
```

An empty query is rejected:

```sh
curl -s -i 'http://127.0.0.1:3000/search?q='
```

```
HTTP/1.1 400 Bad Request
content-type: application/json
content-length: 69
date: ...

{"code":"empty_query","message":"q must be a non-empty search query"}
```

## API

### `GET /search`

| Parameter | Meaning |
|---|---|
| `q` | Required, non-empty. Terms are lowercased, stemmed as English and combined with OR. See [decision 14](docs/decisions.md#14-query-terms-combine-with-or) and [decision 9](docs/decisions.md#9-tokenisation-lowercase-split-stopwords-snowball-stemmer). |
| `limit` | Results per page. Default 10, clamped to 1..=50. |
| `offset` | Results to skip. Default 0. |
| `since`, `until` | `YYYY-MM-DD`, both inclusive. |
| `category` | Exact match, case-insensitive. |
| `sort` | `relevance` (default) or `date` (newest first). |

The response has a `results` array and a `pagination` object. Each result has `id`, `url`, `headline`, `source`, `short_description`, `category`, `authors`, `date` and `score`. `pagination` has `limit` and `offset` (as applied), `total` (all matches) and `next_offset`, which is `null` on the last page. See [decision 15](docs/decisions.md#15-search-contract) and [decision 18](docs/decisions.md#18-pagination-object).

### `GET /articles/{id}`

Returns one article with the same fields as a search result, without `score`. It returns `400 invalid_id` if the id is not a UUID and `404 article_not_found` if no article has that id. Ids are generated at startup and change on every restart ([decision 16](docs/decisions.md#16-public-article-ids-are-uuid-v4)).

### `GET /categories`

Returns `{"categories": [...]}`, the values accepted by the `category` filter.

### `POST /articles`

The body is `{"articles": [...]}` with at most 1,000 articles. Each article needs six string fields: `link`, `headline`, `category`, `short_description`, `authors` and `date`. `link` and `headline` must be non-empty and `date` must be a valid `YYYY-MM-DD`. There is no `source` field: it is derived from the host of `link` ([decision 17](docs/decisions.md#17-source-is-derived-from-the-article-url)).

Articles are upserted by `link` ([decision 7](docs/decisions.md#7-ingesting-a-known-link-replaces-the-article)). The response has one entry per input article, with `index`, a `status` of `inserted`, `updated` or `rejected`, and an `id` or an `error`. The status is 200 even when some items are rejected. The request fails as a whole in these cases:

- `400 invalid_body`: the body is not valid JSON or does not match `{"articles": [...]}`.
- `413 batch_too_large`: more than 1,000 articles.
- `413 body_too_large`: the body is larger than 2 MB.

A rejected item carries an `error` with a `code` (`invalid_schema` or `invalid_field`) and a `message`. See [decision 19](docs/decisions.md#19-ingest-contract).

### Errors

Errors are `{"code": "...", "message": "..."}`. Search errors use `empty_query` (missing or blank `q`) and `invalid_parameter` (for example a malformed date, an unknown `sort` or a non-numeric `limit`).

## Connect an MCP client

The MCP endpoint is `http://127.0.0.1:3000/mcp`. It uses streamable HTTP with stateless JSON responses, in the same process as the HTTP API, so clients see articles ingested at runtime ([decision 13](docs/decisions.md#13-mcp-runs-over-streamable-http-at-mcp)).

Tools:

- `search_news`: same arguments as `GET /search`.
- `get_article`: takes `{id}`.
- `list_categories`: takes no arguments.

Claude Code:

```sh
claude mcp add --transport http agentic-search http://127.0.0.1:3000/mcp
```

Clients that only speak stdio can use a bridge:

```sh
npx mcp-remote http://127.0.0.1:3000/mcp
```

With raw curl, initialize first:

```sh
curl -s -X POST http://127.0.0.1:3000/mcp -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"curl","version":"0"}}}'
```

```
{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"agentic-search","version":"0.1.0"},"instructions":"Search a news corpus: list_categories, then search_news, then get_article for details."}}
```

Then call a tool:

```sh
curl -s -X POST http://127.0.0.1:3000/mcp -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"search_news","arguments":{"q":"election"}}}'
```

```
{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"{\"pagination\":{\"limit\":10,\"next_offset\":10,\"offset\":0,\"total\":50},\"results\":[{\"authors\":\"Kate Brumback, AP\",\"category\":\"POLITICS\",\"date\":\"2022-08-25\",\"headline\":\"Gov. Brian Kemp Fights Subpoena In Georgia Election Probe\", ...
```

The server accepts only `Host` headers for `localhost`, `127.0.0.1` and `::1`. If you bind `0.0.0.0` and connect through a LAN name or IP, `/mcp` answers `403 Forbidden`.

## Full dataset

Download the dataset from <https://www.kaggle.com/datasets/rmisra/news-category-dataset>. A Kaggle account is needed. The zip contains `News_Category_Dataset_v3.json`, which is already JSON Lines.

Six rows have an empty headline, and the loader stops at the first invalid row, so filter them out first:

```sh
grep -v '"headline": ""' News_Category_Dataset_v3.json > /tmp/news.jsonl
cargo run --release -- --data /tmp/news.jsonl
```

This takes the file from 209,527 to 209,521 rows. The server logs `loaded articles=209480`: 41 rows share a link with a later row, so they are upserted. Do not commit the file.

## Design

- Hand-written inverted index with BM25, instead of an external engine: [decision 4](docs/decisions.md#4-hand-written-inverted-index-with-bm25) and [decision 10](docs/decisions.md#10-score-is-a-weighted-sum-of-bm25-per-field).
- The index lives in memory and is rebuilt at startup: [decision 5](docs/decisions.md#5-index-lives-in-memory-rebuilt-at-startup).
- Runtime upsert by `link`, behind a read/write lock: [decision 6](docs/decisions.md#6-articles-can-be-ingested-at-runtime) and [decision 7](docs/decisions.md#7-ingesting-a-known-link-replaces-the-article).
- A document matches if it contains any query term: [decision 14](docs/decisions.md#14-query-terms-combine-with-or).
- The agent controls recency with `since`, `until` and `sort`, with no decay in the score: [decision 11](docs/decisions.md#11-recency-is-controlled-by-the-agent-not-by-a-decay).
- HTTP and MCP are thin adapters over one search function: [decision 12](docs/decisions.md#12-ingestion-over-http-search-over-http-and-mcp).
- Article ids are UUIDs that change on restart: [decision 16](docs/decisions.md#16-public-article-ids-are-uuid-v4).
- Ingestion is synchronous: [decision 20](docs/decisions.md#20-ingestion-is-synchronous-in-this-iteration).

## Performance

| Dataset | Rows | Articles | Startup to ready (median of 5) | Peak RSS (max of 5) |
|---|---|---|---|---|
| sample | 1,500 | 1,500 | 0.048 s | 7.4 MiB |
| full (filtered) | 209,521 | 209,480 | 4.34 s | 211.5 MiB |

Measured on the author's machine: Apple M4, 32 GiB, macOS 27.2.1, rustc 1.95.0, `cargo build --release`. The binary ran under `/usr/bin/time -l` (the macOS flag), and peak RSS is its "maximum resident set size". Ready is the wall time from launch to the `listening` log line, which includes reading, parsing, validating and indexing the file. Each dataset had one warm-up run, which is excluded, then five runs, all with a warm page cache.

Relevance: on `data/sample.jsonl`, 18 hand-judged queries (`tests/relevance.json`) give mean recall@10 0.848 and MRR 0.907. Reproduce with:

```sh
cargo test --test relevance -- --nocapture
```

The test fails if recall@10 drops below 0.79 or MRR below 0.85. The judgments are subjective ([decision 21](docs/decisions.md#21-tests-at-three-levels-with-a-relevance-evaluation)).

## Left out

- ML ranking, embeddings and production ops: [decision 1](docs/decisions.md#1-accent-on-backend).
- Live sources such as RSS or news APIs: [decision 2](docs/decisions.md#2-articles-come-from-a-static-kaggle-corpus).
- Article bodies, since the dataset has none: [decision 3](docs/decisions.md#3-corpus-is-the-huffpost-news-category-dataset).
- External engines such as tantivy or SQLite FTS5: [decision 4](docs/decisions.md#4-hand-written-inverted-index-with-bm25).
- Persistence: [decision 5](docs/decisions.md#5-index-lives-in-memory-rebuilt-at-startup).
- N-grams, synonyms and fuzzy matching: [decision 9](docs/decisions.md#9-tokenisation-lowercase-split-stopwords-snowball-stemmer).
- BM25F and parameter tuning: [decision 10](docs/decisions.md#10-score-is-a-weighted-sum-of-bm25-per-field).
- Recency decay: [decision 11](docs/decisions.md#11-recency-is-controlled-by-the-agent-not-by-a-decay).
- MCP over stdio: [decision 13](docs/decisions.md#13-mcp-runs-over-streamable-http-at-mcp).
- AND queries, operators and phrases: [decision 14](docs/decisions.md#14-query-terms-combine-with-or).
- Stable ids: [decision 16](docs/decisions.md#16-public-article-ids-are-uuid-v4).
- A real `source` field: [decision 17](docs/decisions.md#17-source-is-derived-from-the-article-url).
- Asynchronous ingestion: [decision 20](docs/decisions.md#20-ingestion-is-synchronous-in-this-iteration).
- A workspace split: [decision 23](docs/decisions.md#23-one-crate-with-a-library-and-a-binary).

## Next steps

- Asynchronous ingestion with a durable queue ([decision 20](docs/decisions.md#20-ingestion-is-synchronous-in-this-iteration)).
- Persistence and stable ids ([decision 5](docs/decisions.md#5-index-lives-in-memory-rebuilt-at-startup), [decision 16](docs/decisions.md#16-public-article-ids-are-uuid-v4)).
- Scorer and ranker strategy enums with recency decay ([decision 11](docs/decisions.md#11-recency-is-controlled-by-the-agent-not-by-a-decay)).
- Query operators and phrases ([decision 14](docs/decisions.md#14-query-terms-combine-with-or)).
- Live sources ([decision 2](docs/decisions.md#2-articles-come-from-a-static-kaggle-corpus)).
- Fuzzy matching ([decision 9](docs/decisions.md#9-tokenisation-lowercase-split-stopwords-snowball-stemmer)).
- A source filter ([decision 17](docs/decisions.md#17-source-is-derived-from-the-article-url)).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/check-mcp.sh
```

CI runs the same four commands. `scripts/check-mcp.sh` starts the server and drives `/mcp` with the MCP inspector CLI. It needs Node 24.22.1 or later and `jq`, and reads the port from `PORT` (default 3917).
