use std::collections::HashSet;
use std::path::Path;

use agentic_search::load::load;

#[derive(serde::Deserialize)]
struct Judgments {
    queries: Vec<Judged>,
}

#[derive(serde::Deserialize)]
struct Judged {
    query: String,
    relevant: Vec<String>,
}

#[test]
fn judgments_are_well_formed() {
    let judgments: Judgments = serde_json::from_str(include_str!("relevance.json")).unwrap();
    let index = load(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/sample.jsonl"
    )))
    .unwrap();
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
