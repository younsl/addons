use std::time::Duration;

use super::decide::{GP3_MAX_THROUGHPUT_MIBPS, GP3_MIN_THROUGHPUT_MIBPS, Settings};
use super::query::Query;

pub const ANNOTATION_PREFIX: &str = crate::annotations::PREFIX;

const DEVICE_REGEX: &str = "nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+";

/// At least two scrapes of every common interval (15s, 30s, 60s).
const RATE_WINDOW: &str = "1m";

const QUERY_STEP: &str = "1m";

/// 1.0 would let a single spike set the recommendation.
const QUANTILE: f64 = 0.99;

const HEADROOM_PERCENT: i32 = 30;

const STEP_MIBPS: i32 = 125;

const MIN_SAMPLE_COVERAGE: f64 = 0.3;

/// A multi-day subquery over every node is expensive.
pub const QUERY_TIMEOUT: Duration = Duration::from_mins(1);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub metric_node_name_label: String,
    pub lookback: String,
    pub lookback_duration: Duration,
    pub dry_run: bool,
    pub label_selector: std::collections::BTreeMap<String, String>,
}

impl Config {
    #[must_use]
    pub fn query(&self) -> Query {
        Query {
            node_label: self.metric_node_name_label.clone(),
            device_regex: DEVICE_REGEX.into(),
            rate_window: RATE_WINDOW.into(),
            lookback: self.lookback.clone(),
            step: QUERY_STEP.into(),
            quantile: QUANTILE,
            scope: crate::promql::matchers(&self.label_selector),
        }
    }

    #[must_use]
    pub fn settings(&self) -> Settings {
        Settings {
            headroom_percent: HEADROOM_PERCENT,
            step_mibps: STEP_MIBPS,
            min_throughput_mibps: GP3_MIN_THROUGHPUT_MIBPS,
            max_throughput_mibps: GP3_MAX_THROUGHPUT_MIBPS,
            min_samples: min_samples(self.lookback_duration),
        }
    }

    #[must_use]
    pub fn min_node_age(&self) -> Duration {
        self.lookback_duration.mul_f64(MIN_SAMPLE_COVERAGE)
    }

    #[must_use]
    pub fn window(&self) -> String {
        format!("{}/p99", self.lookback)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn min_samples(lookback: Duration) -> usize {
    if lookback.is_zero() {
        return 2;
    }
    let full = lookback.as_secs_f64() / 60.0;
    ((full * MIN_SAMPLE_COVERAGE).ceil() as usize).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(lookback: &str, secs: u64) -> Config {
        Config {
            metric_node_name_label: "node".into(),
            lookback: lookback.into(),
            lookback_duration: Duration::from_secs(secs),
            dry_run: false,
            label_selector: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn settings_scale_with_the_window() {
        let week = cfg("7d", 7 * 24 * 3600);
        assert_eq!(week.settings().min_samples, 3024);
        assert_eq!(cfg("12h", 12 * 3600).settings().min_samples, 216);
        assert_eq!(cfg("1m", 60).settings().min_samples, 2);
        assert_eq!(cfg("", 0).settings().min_samples, 2);
        assert_eq!(week.window(), "7d/p99");
        assert_eq!(week.query().node_label, "node");
        assert_eq!(week.query().lookback, "7d");
        assert!((week.query().quantile - 0.99).abs() < f64::EPSILON);
    }

    #[test]
    fn min_node_age_matches_the_sample_gate() {
        let c = cfg("7d", 7 * 24 * 3600);
        let age = c.min_node_age();
        let minutes = age.as_secs_f64() / 60.0;
        assert!((minutes - 3024.0).abs() < 0.001, "{minutes}");
    }
}
