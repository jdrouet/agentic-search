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
    total_headline_len: u64,
    total_description_len: u64,
}

impl Index {
    pub fn insert(&mut self, article: Article) -> Uuid {
        let doc_id = self.docs.len() as u32;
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
            self.postings
                .entry(term.to_owned())
                .or_default()
                .push(Posting {
                    doc_id,
                    tf_headline,
                    tf_description,
                });
        }

        let id = Uuid::new_v4();
        self.by_id.insert(id, doc_id);
        self.total_headline_len += headline.len() as u64;
        self.total_description_len += description.len() as u64;
        self.docs.push(Document {
            id,
            article,
            headline_len: headline.len() as u32,
            description_len: description.len() as u32,
        });
        id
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

    #[test]
    fn source_extracts_host() {
        let host = |l: &str| article(l, "", "").source();
        assert_eq!(host("https://www.huffpost.com/entry/x"), "huffpost.com");
        assert_eq!(host("http://example.org:8080/a?b"), "example.org");
        assert_eq!(host("https://user@WWW.Example.com/a"), "example.com");
    }
}
