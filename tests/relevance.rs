use std::collections::HashSet;
use std::path::Path;

use agentic_search::index::Index;
use agentic_search::load::load;
use agentic_search::search::search;

#[derive(serde::Deserialize)]
struct Judgments {
    queries: Vec<Judged>,
}

#[derive(serde::Deserialize)]
struct Judged {
    query: String,
    relevant: Vec<String>,
}

fn fixtures() -> (Judgments, Index) {
    let judgments = serde_json::from_str(include_str!("relevance.json")).unwrap();
    let index = load(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/sample.jsonl"
    )))
    .unwrap();
    (judgments, index)
}

#[test]
fn judgments_are_well_formed() {
    let (judgments, index) = fixtures();
    let links: HashSet<&str> = (0..index.len() as u32)
        .map(|i| index.document(i).article.link.as_str())
        .collect();

    assert!((15..=20).contains(&judgments.queries.len()));
    for judged in &judgments.queries {
        let query = &judged.query;
        assert!(
            !judged.relevant.is_empty(),
            "no relevant links for {query:?}"
        );
        let unique: HashSet<&String> = judged.relevant.iter().collect();
        assert_eq!(
            unique.len(),
            judged.relevant.len(),
            "duplicates in {query:?}"
        );
        for link in &judged.relevant {
            assert!(
                links.contains(link.as_str()),
                "{query:?}: unknown link {link}"
            );
        }
    }
}

// Measured baseline: recall@10 0.848, MRR 0.907. Floors sit 0.05 below.
const MIN_RECALL: f64 = 0.79;
const MIN_MRR: f64 = 0.85;

#[test]
fn ranking_meets_baseline() {
    let (judgments, index) = fixtures();
    let (mut recall_sum, mut rr_sum) = (0.0, 0.0);
    for judged in &judgments.queries {
        let results = search(&index, &judged.query, 10, 0);
        let top: Vec<&str> = results
            .hits
            .iter()
            .map(|hit| hit.doc.article.link.as_str())
            .collect();
        let found = judged
            .relevant
            .iter()
            .filter(|link| top.contains(&link.as_str()))
            .count();
        let recall = found as f64 / judged.relevant.len() as f64;
        let rr = top
            .iter()
            .position(|link| judged.relevant.iter().any(|r| r == link))
            .map_or(0.0, |pos| 1.0 / (pos + 1) as f64);
        println!("{:<32} recall {recall:.3} rr {rr:.3}", judged.query);
        recall_sum += recall;
        rr_sum += rr;
    }
    let n = judgments.queries.len() as f64;
    let (recall, mrr) = (recall_sum / n, rr_sum / n);
    println!("mean recall@10 {recall:.3}, MRR {mrr:.3}");
    assert!(
        recall >= MIN_RECALL,
        "recall@10 {recall:.3} < {MIN_RECALL} (MRR {mrr:.3})"
    );
    assert!(
        mrr >= MIN_MRR,
        "MRR {mrr:.3} < {MIN_MRR} (recall@10 {recall:.3})"
    );
}
