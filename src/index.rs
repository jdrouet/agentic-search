use std::collections::HashMap;

use uuid::Uuid;

use crate::tokenize::tokenize;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Article {
    pub link: String,
    pub headline: String,
    pub category: String,
    pub short_description: String,
    pub authors: String,
    pub date: String,
}

impl Article {
    pub fn source(&self) -> String {
        let rest = self.link.split_once("://").map_or(&*self.link, |(_, r)| r);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        let host = host.split(':').next().unwrap_or_default().to_lowercase();
        host.strip_prefix("www.").unwrap_or(&host).to_owned()
    }
}

#[derive(Debug)]
pub struct Document {
    pub id: Uuid,
    pub article: Article,
    pub headline_len: u32,
    pub description_len: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Posting {
    pub doc_id: u32,
    pub tf_headline: u32,
    pub tf_description: u32,
}

#[derive(Default)]
pub struct Index {
    docs: Vec<Document>,
    postings: HashMap<String, Vec<Posting>>,
    by_id: HashMap<Uuid, u32>,
    by_link: HashMap<String, u32>,
    total_headline_len: u64,
    total_description_len: u64,
}

impl Index {
    pub fn insert(&mut self, article: Article) -> Uuid {
        let known = self.by_link.get(&article.link).copied();
        if let Some(doc_id) = known {
            self.remove_postings(doc_id);
        }
        let doc_id = known.unwrap_or(self.docs.len() as u32);
        let headline = tokenize(&article.headline);
        let description = tokenize(&article.short_description);

        let mut tfs: HashMap<&str, (u32, u32)> = HashMap::new();
        for t in &headline {
            tfs.entry(t).or_default().0 += 1;
        }
        for t in &description {
            tfs.entry(t).or_default().1 += 1;
        }
        for (term, (tf_headline, tf_description)) in tfs {
            let list = self.postings.entry(term.to_owned()).or_default();
            let at = list.partition_point(|p| p.doc_id < doc_id);
            list.insert(
                at,
                Posting {
                    doc_id,
                    tf_headline,
                    tf_description,
                },
            );
        }

        self.total_headline_len += headline.len() as u64;
        self.total_description_len += description.len() as u64;
        let id = known.map_or_else(Uuid::new_v4, |d| self.docs[d as usize].id);
        let doc = Document {
            id,
            article,
            headline_len: headline.len() as u32,
            description_len: description.len() as u32,
        };
        if known.is_some() {
            self.docs[doc_id as usize] = doc;
        } else {
            self.by_id.insert(id, doc_id);
            self.by_link.insert(doc.article.link.clone(), doc_id);
            self.docs.push(doc);
        }
        id
    }

    fn remove_postings(&mut self, doc_id: u32) {
        let old = &self.docs[doc_id as usize];
        self.total_headline_len -= u64::from(old.headline_len);
        self.total_description_len -= u64::from(old.description_len);
        let terms = tokenize(&old.article.headline)
            .into_iter()
            .chain(tokenize(&old.article.short_description));
        for term in terms {
            let Some(list) = self.postings.get_mut(&term) else {
                continue;
            };
            if let Ok(at) = list.binary_search_by_key(&doc_id, |p| p.doc_id) {
                list.remove(at);
                if list.is_empty() {
                    self.postings.remove(&term);
                }
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn contains_link(&self, link: &str) -> bool {
        self.by_link.contains_key(link)
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn document(&self, doc_id: u32) -> &Document {
        &self.docs[doc_id as usize]
    }

    pub fn document_by_id(&self, id: Uuid) -> Option<&Document> {
        self.by_id.get(&id).map(|&doc_id| self.document(doc_id))
    }

    pub fn postings(&self, term: &str) -> &[Posting] {
        self.postings.get(term).map_or(&[], Vec::as_slice)
    }

    pub fn avg_headline_len(&self) -> f64 {
        self.average(self.total_headline_len)
    }

    pub fn avg_description_len(&self) -> f64 {
        self.average(self.total_description_len)
    }

    fn average(&self, total: u64) -> f64 {
        if self.docs.is_empty() {
            0.0
        } else {
            total as f64 / self.docs.len() as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn article(link: &str, headline: &str, description: &str) -> Article {
        Article {
            link: link.into(),
            headline: headline.into(),
            category: String::new(),
            short_description: description.into(),
            authors: String::new(),
            date: String::new(),
        }
    }

    #[test]
    fn shared_term_gives_sorted_postings() {
        let mut index = Index::default();
        index.insert(article("a", "Election news election", "results"));
        index.insert(article("b", "Weather", "election day"));

        let p = index.postings("elect");
        assert_eq!(
            p,
            [
                Posting {
                    doc_id: 0,
                    tf_headline: 2,
                    tf_description: 0
                },
                Posting {
                    doc_id: 1,
                    tf_headline: 0,
                    tf_description: 1
                },
            ]
        );
        assert!(index.postings("missing").is_empty());
    }

    #[test]
    fn lengths_and_averages() {
        let mut index = Index::default();
        assert_eq!(index.avg_headline_len(), 0.0);
        assert!(index.is_empty());

        let id = index.insert(article("a", "one two three", "four"));
        index.insert(article("b", "five", "six seven"));

        assert_eq!(index.len(), 2);
        assert_eq!(index.document(0).id, id);
        assert_eq!(index.document(0).headline_len, 3);
        assert_eq!(index.document(0).description_len, 1);
        assert_eq!(index.avg_headline_len(), 2.0);
        assert_eq!(index.avg_description_len(), 1.5);
    }

    #[test]
    fn document_by_id_resolves_each_uuid() {
        let mut index = Index::default();
        let a = index.insert(article("a", "First", ""));
        let b = index.insert(article("b", "Second", ""));

        assert_eq!(index.document_by_id(a).unwrap().article.headline, "First");
        assert_eq!(index.document_by_id(b).unwrap().article.headline, "Second");
        assert!(index.document_by_id(Uuid::new_v4()).is_none());
    }

    fn snapshot(index: &Index) -> impl PartialEq + std::fmt::Debug + use<> {
        let docs: Vec<_> = index
            .docs
            .iter()
            .map(|d| {
                let a = &d.article;
                let text = (a.headline.clone(), a.short_description.clone());
                (d.headline_len, d.description_len, text)
            })
            .collect();
        let totals = (index.total_headline_len, index.total_description_len);
        (index.postings.clone(), totals, docs)
    }

    fn build(articles: &[Article]) -> Index {
        let mut index = Index::default();
        for a in articles {
            index.insert(a.clone());
        }
        index
    }

    #[test]
    fn upsert_matches_fresh_index() {
        let a = article("a", "alpha shared", "one");
        let b = article("b", "beta gamma shared", "two two gamma");
        let c = article("c", "gamma", "three shared");
        let b2 = article("b", "beta delta", "two");
        let a2 = article("a", "alpha alpha", "four");
        let a3 = article("a", "omega shared", "");

        let updated = build(&[a.clone(), b.clone(), c.clone(), b2.clone()]);
        let fresh = build(&[a.clone(), b2.clone(), c.clone()]);
        assert_eq!(snapshot(&updated), snapshot(&fresh));

        let mut index = build(&[a.clone(), b, c.clone()]);
        let id_a = index.docs[0].id;
        for x in [a2, a3.clone(), b2.clone()] {
            index.insert(x);
        }
        assert_eq!(snapshot(&index), snapshot(&build(&[a3, b2, c])));
        let doc = index.document_by_id(id_a).unwrap();
        assert_eq!(doc.article.headline, "omega shared");
    }

    #[test]
    fn update_keeps_id_and_doc_id() {
        let mut index = Index::default();
        let id = index.insert(article("a", "oldterm shared", ""));
        let again = index.insert(article("a", "newterm shared", ""));

        assert_eq!(id, again);
        assert_eq!(index.len(), 1);
        let doc = index.document_by_id(id).unwrap();
        assert_eq!(doc.article.headline, "newterm shared");
        assert!(index.postings("oldterm").is_empty());
        assert!(index.contains_link("a"));
        assert!(!index.contains_link("zzz"));
        assert_eq!(index.postings("newterm")[0].doc_id, 0);
    }

    #[test]
    fn source_extracts_host() {
        let host = |l: &str| article(l, "", "").source();
        assert_eq!(host("https://www.huffpost.com/entry/x"), "huffpost.com");
        assert_eq!(host("http://example.org:8080/a?b"), "example.org");
        assert_eq!(host("https://user@WWW.Example.com/a"), "example.com");
    }
}
