use std::time::Duration;

use super::Resizer;
use crate::recstore::{ACTION_INCREASE, Entry};

const STALE_FACTOR: u32 = 2;

pub const APPLY_RESULT_APPLIED: &str = "applied";
pub const APPLY_RESULT_FALLBACK: &str = "fallback_size_only";
pub const APPLY_SKIP_NO_RECOMMENDATION: &str = "no_recommendation";
pub const APPLY_SKIP_STALE: &str = "stale";
pub const APPLY_SKIP_NOT_INCREASE: &str = "not_increase";

#[must_use]
pub fn recommendation_max_age(interval: Duration) -> Duration {
    interval * STALE_FACTOR
}

impl Resizer {
    /// Never a decrease, which would cut bandwidth while the instance is busy filling its disk.
    pub(super) fn throughput_piggyback(&self, volume_id: &str) -> (Option<Entry>, &'static str) {
        let tr = &self.cfg.throughput_recommendation;
        let Some(recs) = &self.recs else {
            return (None, "");
        };
        if !tr.apply_on_resize {
            return (None, "");
        }
        let Some(rec) = recs.lookup(volume_id, recommendation_max_age(tr.interval)) else {
            return if recs.node_ref(volume_id).is_some() {
                (None, APPLY_SKIP_STALE)
            } else {
                (None, APPLY_SKIP_NO_RECOMMENDATION)
            };
        };
        // Checked again here, so a mislabeled entry can never lower the throughput.
        if rec.action != ACTION_INCREASE || rec.throughput_mibps <= rec.current_mibps {
            return (None, APPLY_SKIP_NOT_INCREASE);
        }
        (Some(rec), "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_age_is_two_intervals() {
        assert_eq!(
            recommendation_max_age(Duration::from_mins(30)),
            Duration::from_hours(1)
        );
    }
}
