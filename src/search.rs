use std::collections::HashMap;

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
}
