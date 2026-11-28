use std::collections::{BTreeSet, HashMap};

use uuid::Uuid;

use crate::index::{Document, Index};
use crate::tokenize::tokenize;

const K1: f64 = 1.2;
const B: f64 = 0.75;
const HEADLINE_WEIGHT: f64 = 2.0;
const DESCRIPTION_WEIGHT: f64 = 1.0;

pub struct Hit<'a> {
    pub doc: &'a Document,
    pub score: f64,
}

pub struct SearchResults<'a> {
    pub hits: Vec<Hit<'a>>,
    pub total: usize,
}

fn bm25(tf: u32, len: u32, avg: f64) -> f64 {
    if tf == 0 {
        return 0.0;
    }
    let tf = f64::from(tf);
    tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * f64::from(len) / avg))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Relevance,
    Date,
}

#[derive(Default)]
pub struct Filters<'a> {
    pub since: Option<&'a str>,
    pub until: Option<&'a str>,
    pub category: Option<&'a str>,
}

pub fn search<'a>(index: &'a Index, query: &str, limit: usize, offset: usize) -> SearchResults<'a> {
    search_filtered(
        index,
        query,
        &Filters::default(),
        Sort::Relevance,
        limit,
        offset,
    )
}

pub fn search_filtered<'a>(
    index: &'a Index,
    query: &str,
    filters: &Filters,
    sort: Sort,
    limit: usize,
    offset: usize,
) -> SearchResults<'a> {
    let mut terms = tokenize(query);
    terms.sort();
    terms.dedup();

    let n = index.len() as f64;
    let avg_h = index.avg_headline_len();
    let avg_d = index.avg_description_len();
    let mut scores: HashMap<u32, f64> = HashMap::new();
    for term in &terms {
        let postings = index.postings(term);
        let df = postings.len() as f64;
        let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
        for p in postings {
            let doc = index.document(p.doc_id);
            *scores.entry(p.doc_id).or_default() +=
                HEADLINE_WEIGHT * idf * bm25(p.tf_headline, doc.headline_len, avg_h)
                    + DESCRIPTION_WEIGHT * idf * bm25(p.tf_description, doc.description_len, avg_d);
        }
    }

    let category = filters.category.map(str::to_lowercase);
    scores.retain(|&doc_id, _| {
        let article = &index.document(doc_id).article;
        filters.since.is_none_or(|s| s <= article.date.as_str())
            && filters.until.is_none_or(|u| article.date.as_str() <= u)
            && category
                .as_ref()
                .is_none_or(|c| article.category.to_lowercase() == *c)
    });

    let total = scores.len();
    let mut ranked: Vec<(u32, f64)> = scores.into_iter().collect();
    match sort {
        Sort::Relevance => ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0))),
        Sort::Date => ranked.sort_by(|a, b| {
            let date = |id: u32| index.document(id).article.date.as_str();
            date(b.0)
                .cmp(date(a.0))
                .then(b.1.total_cmp(&a.1))
                .then(a.0.cmp(&b.0))
        }),
    }
    let hits = ranked
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(doc_id, score)| Hit {
            doc: index.document(doc_id),
            score,
        })
        .collect();
    SearchResults { hits, total }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct SearchParams {
    /// Search terms, required and non-empty.
    #[schemars(required)]
    q: Option<String>,
    /// Results per page, default 10, max 50.
    #[schemars(with = "Option<usize>", transform = nullable_any_of)]
    limit: Option<serde_json::Value>,
    /// Results to skip. Use pagination.next_offset.
    #[schemars(with = "Option<usize>", transform = nullable_any_of)]
    offset: Option<serde_json::Value>,
    /// Earliest date, YYYY-MM-DD, inclusive.
    #[schemars(transform = nullable_any_of)]
    since: Option<String>,
    /// Latest date, YYYY-MM-DD, inclusive.
    #[schemars(transform = nullable_any_of)]
    until: Option<String>,
    /// Exact category, case-insensitive. See list_categories.
    #[schemars(transform = nullable_any_of)]
    category: Option<String>,
    /// relevance (default) or date, newest first.
    #[schemars(with = "Option<Sort>")]
    sort: Option<String>,
}

// Some clients only map a single `type`, so spell `[T, "null"]` as anyOf branches.
fn nullable_any_of(schema: &mut schemars::Schema) {
    if let Some(serde_json::Value::Array(types)) = schema.remove("type") {
        let branches = types
            .into_iter()
            .map(|t| serde_json::json!({ "type": t }))
            .collect();
        schema.insert("anyOf".into(), serde_json::Value::Array(branches));
    }
}

#[derive(serde::Serialize)]
pub(crate) struct SearchResponse {
    results: Vec<SearchResult>,
    pagination: Pagination,
}

#[derive(serde::Serialize)]
pub(crate) struct SearchResult {
    #[serde(flatten)]
    article: ArticleResponse,
    score: f64,
}

#[derive(serde::Serialize)]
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

impl From<&Document> for ArticleResponse {
    fn from(doc: &Document) -> Self {
        let article = &doc.article;
        Self {
            id: doc.id,
            url: article.link.clone(),
            headline: article.headline.clone(),
            source: article.source(),
            short_description: article.short_description.clone(),
            category: article.category.clone(),
            authors: article.authors.clone(),
            date: article.date.clone(),
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct Pagination {
    limit: usize,
    offset: usize,
    total: usize,
    next_offset: Option<usize>,
}

#[derive(serde::Serialize)]
pub(crate) struct Categories {
    categories: Vec<String>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Error {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|s| !s.is_empty())
}

fn date_param<'a>(name: &str, value: &'a Option<String>) -> Result<Option<&'a str>, Error> {
    match present(value) {
        Some(d) if !crate::load::is_date(d) => Err(Error {
            code: "invalid_parameter",
            message: format!("{name} must be a date as YYYY-MM-DD, got {d:?}"),
        }),
        d => Ok(d),
    }
}

fn count_param(name: &str, value: &Option<serde_json::Value>) -> Result<Option<usize>, Error> {
    use serde_json::Value;
    let Some(v) = value.as_ref().filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let parsed = match v {
        Value::Number(n) => n.as_u64().and_then(|n| usize::try_from(n).ok()),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    parsed.map(Some).ok_or_else(|| Error {
        code: "invalid_parameter",
        message: format!("{name} must be a non-negative integer, got {v}"),
    })
}

fn sort_param(value: &Option<String>) -> Result<Sort, Error> {
    match value.as_deref() {
        None | Some("relevance") => Ok(Sort::Relevance),
        Some("date") => Ok(Sort::Date),
        Some(s) => Err(Error {
            code: "invalid_parameter",
            message: format!("sort must be relevance or date, got {s:?}"),
        }),
    }
}

pub(crate) fn query(index: &Index, params: &SearchParams) -> Result<SearchResponse, Error> {
    let sort = sort_param(&params.sort)?;
    let q = params.q.as_deref().map(str::trim).unwrap_or_default();
    if q.is_empty() {
        return Err(Error {
            code: "empty_query",
            message: "q must be a non-empty search query".into(),
        });
    }
    let since = date_param("since", &params.since)?;
    let until = date_param("until", &params.until)?;
    let category = present(&params.category);
    let limit = count_param("limit", &params.limit)?
        .unwrap_or(10)
        .clamp(1, 50);
    let offset = count_param("offset", &params.offset)?.unwrap_or(0);

    let filters = Filters {
        since,
        until,
        category,
    };
    let found = search_filtered(index, q, &filters, sort, limit, offset);
    let results = found
        .hits
        .iter()
        .map(|hit| SearchResult {
            article: hit.doc.into(),
            score: hit.score,
        })
        .collect();
    let total = found.total;
    Ok(SearchResponse {
        results,
        pagination: Pagination {
            limit,
            offset,
            total,
            next_offset: (offset.saturating_add(limit) < total).then(|| offset + limit),
        },
    })
}

pub(crate) fn article(index: &Index, id: Uuid) -> Result<ArticleResponse, Error> {
    let doc = index.document_by_id(id).ok_or_else(|| Error {
        code: "article_not_found",
        message: format!("no article with id {id}"),
    })?;
    Ok(doc.into())
}

pub(crate) fn categories(index: &Index) -> Categories {
    // ponytail: O(n) scan per call, cache in Index if it shows up in profiles
    let distinct: BTreeSet<&str> = (0..index.len())
        .map(|i| index.document(i as u32).article.category.as_str())
        .filter(|c| !c.is_empty())
        .collect();
    Categories {
        categories: distinct.into_iter().map(String::from).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Article;

    fn index(docs: &[(&str, &str)]) -> Index {
        let mut index = Index::default();
        for (i, (headline, description)) in docs.iter().enumerate() {
            index.insert(Article {
                link: i.to_string(),
                headline: (*headline).into(),
                category: String::new(),
                short_description: (*description).into(),
                authors: String::new(),
                date: String::new(),
            });
        }
        index
    }

    #[test]
    fn scores_match_bm25() {
        let index = index(&[("cat", "dog"), ("dog", "cat cat")]);
        let r = search(&index, "cat", 10, 0);
        assert_eq!(r.hits.len(), 2);
        assert!((r.hits[0].score - 0.364643).abs() < 1e-6);
        assert!((r.hits[1].score - 0.229204).abs() < 1e-6);
        assert_eq!(r.hits[0].doc.headline_len, 1);
    }

    #[test]
    fn multi_word_is_or_and_both_rank_first() {
        let index = index(&[("cat", ""), ("cat dog", ""), ("dog", ""), ("bird", "")]);
        let r = search(&index, "cat dog", 10, 0);
        assert_eq!(r.total, 3);
        assert_eq!(r.hits[0].doc.article.headline, "cat dog");
    }

    #[test]
    fn word_forms_match() {
        let index = index(&[("election night", "")]);
        assert_eq!(search(&index, "elections", 10, 0).total, 1);
    }

    #[test]
    fn paging() {
        let index = index(&[("cat", ""), ("cat", ""), ("cat", "")]);
        let r = search(&index, "cat", 2, 1);
        assert_eq!(r.total, 3);
        assert_eq!(r.hits.len(), 2);
        let r = search(&index, "cat", 10, 5);
        assert_eq!(r.total, 3);
        assert!(r.hits.is_empty());
    }

    #[test]
    fn stopword_query_is_empty() {
        let index = index(&[("the cat", "")]);
        let r = search(&index, "the", 10, 0);
        assert_eq!(r.total, 0);
        assert!(r.hits.is_empty());
    }

    // link holds the insert position so tests can tell equal hits apart
    fn dated(docs: &[(&str, &str, &str)]) -> Index {
        let mut index = Index::default();
        for (i, (headline, category, date)) in docs.iter().enumerate() {
            index.insert(Article {
                link: i.to_string(),
                headline: (*headline).into(),
                category: (*category).into(),
                short_description: String::new(),
                authors: String::new(),
                date: (*date).into(),
            });
        }
        index
    }

    fn links<'a>(r: &'a SearchResults) -> Vec<&'a str> {
        r.hits.iter().map(|h| h.doc.article.link.as_str()).collect()
    }

    #[test]
    fn date_range_is_inclusive() {
        let index = dated(&[
            ("cat", "", "2022-01-01"),
            ("cat", "", "2022-01-02"),
            ("cat", "", "2022-01-03"),
            ("cat", "", "2022-01-04"),
        ]);
        let run = |since, until| {
            let f = Filters {
                since,
                until,
                category: None,
            };
            search_filtered(&index, "cat", &f, Sort::Date, 10, 0)
        };
        let r = run(Some("2022-01-02"), Some("2022-01-03"));
        assert_eq!(r.total, 2);
        assert_eq!(links(&r), ["2", "1"]);
        assert_eq!(run(Some("2022-01-03"), None).total, 2);
        assert_eq!(run(None, Some("2022-01-02")).total, 2);
    }

    #[test]
    fn category_is_case_insensitive() {
        let index = dated(&[
            ("cat", "POLITICS", "2022-01-01"),
            ("cat", "SPORTS", "2022-01-01"),
            ("cat", "Politics", "2022-01-01"),
        ]);
        let f = Filters {
            category: Some("politics"),
            ..Filters::default()
        };
        let r = search_filtered(&index, "cat", &f, Sort::Relevance, 10, 0);
        assert_eq!(r.total, 2);
        assert_eq!(links(&r), ["0", "2"]);
    }

    #[test]
    fn sort_by_date_newest_first() {
        let index = dated(&[
            ("cat", "", "2022-01-01"),
            ("cat", "", "2022-01-03"),
            ("cat dog", "", "2022-01-02"),
            ("cat", "", "2022-01-02"),
            ("cat", "", "2022-01-02"),
        ]);
        let r = search_filtered(&index, "cat", &Filters::default(), Sort::Date, 10, 0);
        // same date: shorter headline scores higher, then earlier insert first
        assert_eq!(links(&r), ["1", "3", "4", "2", "0"]);
    }

    #[test]
    fn query_and_article_validate_input() {
        let index = index(&[("cat", "dog")]);
        let params =
            |q: Option<&str>, since: Option<&str>, sort: Option<&str>, limit| SearchParams {
                q: q.map(Into::into),
                limit,
                offset: None,
                since: since.map(Into::into),
                until: None,
                category: None,
                sort: sort.map(Into::into),
            };
        let code = |p: SearchParams| query(&index, &p).err().unwrap().code;
        assert_eq!(code(params(None, None, None, None)), "empty_query");
        assert_eq!(code(params(Some("  "), None, None, None)), "empty_query");
        assert_eq!(
            code(params(Some("cat"), Some("2022/01/01"), None, None)),
            "invalid_parameter"
        );
        let bad_sort = query(&index, &params(Some("cat"), None, Some("newest"), None))
            .err()
            .unwrap();
        assert_eq!(bad_sort.code, "invalid_parameter");
        for word in ["sort", "relevance", "date"] {
            assert!(bad_sort.message.contains(word));
        }
        assert_eq!(
            code(params(None, None, Some("newest"), None)),
            "invalid_parameter"
        );
        let clamped = query(&index, &params(Some("cat"), None, None, Some(100.into()))).unwrap();
        assert_eq!(clamped.pagination.limit, 50);
        let mut bad_offset = params(Some("cat"), None, None, None);
        bad_offset.offset = Some("abc".into());
        let bad_offset = query(&index, &bad_offset).err().unwrap();
        assert_eq!(bad_offset.code, "invalid_parameter");
        assert!(
            bad_offset
                .message
                .contains("offset must be a non-negative integer")
        );
        assert_eq!(
            article(&index, uuid::Uuid::new_v4()).err().unwrap().code,
            "article_not_found"
        );
    }
}
