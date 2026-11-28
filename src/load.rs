use std::fmt::Display;
use std::fs::File;
use std::io::{self, BufRead, BufReader, ErrorKind};
use std::path::Path;

use crate::index::{Article, Index};

pub fn validate(article: &Article) -> Result<(), String> {
    if article.link.trim().is_empty() {
        return Err("link must not be empty".into());
    }
    if article.headline.trim().is_empty() {
        return Err("headline must not be empty".into());
    }
    if !is_date(&article.date) {
        return Err("date must be YYYY-MM-DD".into());
    }
    Ok(())
}

pub(crate) fn is_date(date: &str) -> bool {
    let b = date.as_bytes();
    if b.len() != 10 {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b[4] != b'-' || b[7] != b'-' || !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let year: u32 = date[0..4].parse().unwrap_or(0);
    let month: u32 = date[5..7].parse().unwrap_or(0);
    let day: u32 = date[8..10].parse().unwrap_or(0);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=days).contains(&day)
}

pub fn load(path: &Path) -> io::Result<Index> {
    let file = File::open(path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    let invalid = |n: usize, err: &dyn Display| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("{}:{n}: {err}", path.display()),
        )
    };
    let mut index = Index::default();
    for (i, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let article: Article = serde_json::from_str(&line).map_err(|e| invalid(i + 1, &e))?;
        validate(&article).map_err(|e| invalid(i + 1, &e))?;
        index.insert(article);
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn article() -> Article {
        Article {
            link: "https://www.huffpost.com/entry/x".into(),
            headline: "Headline".into(),
            category: String::new(),
            short_description: String::new(),
            authors: String::new(),
            date: "2022-09-23".into(),
        }
    }

    #[test]
    fn accepts_good_article() {
        assert!(validate(&article()).is_ok());
    }

    #[test]
    fn rejects_bad_articles() {
        let bad = [
            Article {
                headline: " ".into(),
                ..article()
            },
            Article {
                link: String::new(),
                ..article()
            },
            Article {
                date: "2022/09/23".into(),
                ..article()
            },
            Article {
                date: "2022-13-01".into(),
                ..article()
            },
            Article {
                date: "2022-01-32".into(),
                ..article()
            },
        ];
        for a in &bad {
            assert!(validate(a).is_err(), "{a:?}");
        }
    }

    #[test]
    fn checks_days_per_month_and_leap_years() {
        let ok = |date: &str| {
            validate(&Article {
                date: date.into(),
                ..article()
            })
            .is_ok()
        };
        for date in ["2022-02-31", "2021-02-29", "2022-04-31", "1900-02-29"] {
            assert!(!ok(date), "{date}");
        }
        for date in ["2024-02-29", "2000-02-29"] {
            assert!(ok(date), "{date}");
        }
    }

    #[test]
    fn loads_sample() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/sample.jsonl");
        assert_eq!(load(Path::new(path)).unwrap().len(), 1500);
    }

    #[test]
    fn duplicate_links_keep_last_line() {
        let path = std::env::temp_dir().join(format!("dup-links-{}.jsonl", std::process::id()));
        let line = |h: &str| {
            format!(
                r#"{{"link":"l","headline":"{h}","category":"","short_description":"","authors":"","date":"2022-09-23"}}"#
            )
        };
        std::fs::write(&path, format!("{}\n{}\n", line("First"), line("Second"))).unwrap();
        let index = load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(index.document(0).article.headline, "Second");
    }

    #[test]
    fn missing_file_names_path() {
        let err = load(Path::new("/nope/missing.jsonl")).err().unwrap();
        assert!(err.to_string().contains("/nope/missing.jsonl"));
    }
}
