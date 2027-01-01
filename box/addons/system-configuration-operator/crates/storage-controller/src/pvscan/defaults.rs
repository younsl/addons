use std::time::Duration;

/// The Event also has to be renewed before `--event-ttl` expires, one hour by default.
pub const INTERVAL: Duration = Duration::from_hours(1);

/// Most of what one pass sees as unused is a workload between two Pods.
pub const MIN_UNUSED_AGE: Duration = Duration::from_hours(24);
