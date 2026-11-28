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

pub fn search<'a>(index: &'a Index, query: &str, limit: usize, offset: usize) -> SearchResults<'a> {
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

    let total = scores.len();
    let mut ranked: Vec<(u32, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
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
        for (headline, description) in docs {
            index.insert(Article {
                link: String::new(),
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
}
