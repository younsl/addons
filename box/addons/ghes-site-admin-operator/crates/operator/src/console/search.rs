//! One search box: plain text is a case-insensitive substring, `/pattern/`
//! a case-insensitive regex.

use regex::{Regex, RegexBuilder};

const MAX_PATTERN: usize = 256;

#[derive(Debug, Default)]
pub enum Search {
    #[default]
    All,
    Text(String),
    Pattern(Regex),
}

impl Search {
    pub fn parse(q: Option<&str>) -> Result<Self, String> {
        let q = q.map_or("", str::trim);
        if q.is_empty() {
            return Ok(Self::All);
        }
        if let Some(pattern) = q
            .strip_prefix('/')
            .and_then(|p| p.strip_suffix('/'))
            .filter(|p| !p.is_empty())
        {
            if pattern.len() > MAX_PATTERN {
                return Err(format!(
                    "the pattern is longer than {MAX_PATTERN} characters"
                ));
            }
            return RegexBuilder::new(pattern)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map(Self::Pattern)
                .map_err(|e| {
                    let text = e.to_string();
                    let reason = text
                        .lines()
                        .rev()
                        .find_map(|l| l.trim().strip_prefix("error: "))
                        .unwrap_or_else(|| text.trim());
                    format!("invalid pattern, {reason}")
                });
        }
        Ok(Self::Text(q.to_lowercase()))
    }

    pub fn matches<'a>(&self, fields: impl IntoIterator<Item = &'a str>) -> bool {
        match self {
            Self::All => true,
            Self::Text(t) => fields.into_iter().any(|f| f.to_lowercase().contains(t)),
            Self::Pattern(r) => fields.into_iter().any(|f| r.is_match(f)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_matches_everything() {
        assert!(Search::parse(None).unwrap().matches(["x"]));
        assert!(Search::parse(Some("  ")).unwrap().matches(["x"]));
    }

    #[test]
    fn text_is_a_case_insensitive_substring() {
        let s = Search::parse(Some("Plat")).unwrap();
        assert!(s.matches(["acme", "platform"]));
        assert!(!s.matches(["acme"]));
    }

    #[test]
    fn slashes_make_a_case_insensitive_regex() {
        let s = Search::parse(Some("/^ACME-(a|b)$/")).unwrap();
        assert!(s.matches(["acme-b"]));
        assert!(!s.matches(["acme-c"]));
        assert_eq!(
            Search::parse(Some("/(/")).unwrap_err(),
            "invalid pattern, unclosed group"
        );
        let long = format!("/{}/", "a".repeat(MAX_PATTERN + 1));
        assert!(Search::parse(Some(&long)).is_err());
        assert!(matches!(
            Search::parse(Some("//")).unwrap(),
            Search::Text(_)
        ));
    }
}
