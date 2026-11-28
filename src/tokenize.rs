use std::sync::LazyLock;

use rust_stemmers::{Algorithm, Stemmer};

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "had", "has", "have",
    "he", "her", "his", "in", "is", "it", "its", "of", "on", "or", "she", "that", "the", "to",
    "was", "were", "will", "with",
];

static STEMMER: LazyLock<Stemmer> = LazyLock::new(|| Stemmer::create(Algorithm::English));

pub fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !STOPWORDS.contains(t))
        .map(|t| STEMMER.stem(t).into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::tokenize;

    #[test]
    fn lowercases_and_strips_punctuation() {
        assert_eq!(tokenize("Hello, World!"), ["hello", "world"]);
    }

    #[test]
    fn drops_stopwords() {
        assert_eq!(tokenize("the cat and the dog"), ["cat", "dog"]);
    }

    #[test]
    fn stems_plurals() {
        assert_eq!(tokenize("elections"), tokenize("election"));
    }

    #[test]
    fn splits_abbreviations_and_digits() {
        assert_eq!(tokenize("U.S."), ["u", "s"]);
        assert_eq!(tokenize("covid-19"), ["covid", "19"]);
    }

    #[test]
    fn empty_results() {
        assert!(tokenize("").is_empty());
        assert!(tokenize("the and of").is_empty());
    }
}
