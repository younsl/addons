pub const PREFIX: &str = "volume-autoscaler.sh";

pub const LEGACY_PREFIX: &str = "volume-autoscaler";

#[must_use]
pub fn key(suffix: &str) -> String {
    format!("{PREFIX}/{suffix}")
}

#[must_use]
pub fn legacy_key(suffix: &str) -> String {
    format!("{LEGACY_PREFIX}/{suffix}")
}

#[must_use]
pub fn legacy_present(
    existing: &std::collections::BTreeMap<String, String>,
    suffixes: &[&str],
) -> Vec<String> {
    suffixes
        .iter()
        .map(|s| legacy_key(s))
        .filter(|k| existing.contains_key(k))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_joins_prefix() {
        assert_eq!(key("unused"), "volume-autoscaler.sh/unused");
        assert_eq!(legacy_key("unused"), "volume-autoscaler/unused");
    }

    #[test]
    fn legacy_present_lists_only_carried_keys() {
        let existing = std::collections::BTreeMap::from([
            ("volume-autoscaler/unused".to_string(), "true".to_string()),
            (
                "volume-autoscaler.sh/unused".to_string(),
                "true".to_string(),
            ),
        ]);
        assert_eq!(
            legacy_present(&existing, &["unused", "unused-since"]),
            vec!["volume-autoscaler/unused"]
        );
    }
}
