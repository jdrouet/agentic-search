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
    let mut index = Index::default();
    let mut skipped = 0usize;
    for (i, line) in BufReader::new(file).lines().enumerate() {
        let line = line
            .map_err(|e| io::Error::new(e.kind(), format!("{}:{}: {e}", path.display(), i + 1)))?;
        if line.trim().is_empty() {
            continue;
        }
        let parsed = serde_json::from_str::<Article>(&line)
            .map_err(|e| e.to_string())
            .and_then(|a| validate(&a).map(|()| a));
        match parsed {
            Ok(article) => {
                index.insert(article);
            }
            Err(reason) => {
                skipped += 1;
                tracing::debug!(line = i + 1, %reason, "skipped invalid row");
            }
        }
    }
    if skipped > 0 {
        tracing::warn!(skipped, data = %path.display(), "skipped invalid rows");
    }
    if index.is_empty() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("{}: no valid row", path.display()),
        ));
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

    fn row(link: &str, headline: &str) -> String {
        format!(
            r#"{{"link":"{link}","headline":"{headline}","category":"","short_description":"","authors":"","date":"2022-09-23"}}"#
        )
    }

    #[test]
    fn skips_invalid_rows() {
        let path = std::env::temp_dir().join(format!("skip-rows-{}.jsonl", std::process::id()));
        let content = format!(
            "{}\n{}\n{{not json\n\n{}\n",
            row("a", "A"),
            row("b", ""),
            row("c", "C")
        );
        std::fs::write(&path, content).unwrap();
        let index = load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(index.len(), 2);
    }

    #[test]
    fn no_valid_row_is_an_error() {
        let path = std::env::temp_dir().join(format!("no-valid-{}.jsonl", std::process::id()));
        std::fs::write(&path, format!("{}\n", row("a", ""))).unwrap();
        let err = load(&path).err().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
        assert!(err.to_string().contains("no valid row"));
    }

    #[test]
    fn missing_file_names_path() {
        let err = load(Path::new("/nope/missing.jsonl")).err().unwrap();
        assert!(err.to_string().contains("/nope/missing.jsonl"));
    }
}
