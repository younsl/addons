use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub tags: BTreeMap<String, String>,
    pub root_device_name: String,
    pub root_volume_id: String,
    pub root_volume_size_gib: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Volume {
    pub id: String,
    pub kind: String,
    pub device: String,
    pub instance_id: String,
    pub size_gib: i32,
    pub throughput_mibps: i32,
    pub iops: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EbsCaps {
    pub baseline_mbps: f64,
    pub maximum_mbps: f64,
}

/// One request for every dimension, because EBS allows four modifications per volume in 24 hours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModifySpec {
    pub size_gib: i32,
    pub throughput_mibps: i32,
    pub iops: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VolumeModification {
    pub state: String,
    pub start_time: Option<DateTime<Utc>>,
    pub target_gib: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandResult {
    pub status: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}
