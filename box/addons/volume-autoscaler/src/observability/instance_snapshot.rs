//! Per-instance root volume gauges served from the last completed reconcile
//! pass. Measuring takes an SSM round trip, so a pass fills a pending set and
//! publishing swaps it in whole. A terminated instance has no series from the
//! first pass after it leaves discovery.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use prometheus::core::{Collector, Desc};
use prometheus::proto::MetricFamily;
use prometheus::{GaugeVec, Opts};

/// The shared identity label set of the per-instance gauges. Keeping it
/// identical across both gauges lets dashboards join them without relabeling.
const INSTANCE_LABELS: [&str; 4] = ["instance_id", "device", "volume_id", "name"];

const USAGE_NAME: &str = "volume_autoscaler_root_usage_percent";
const USAGE_HELP: &str = "Root filesystem usage percent per instance, measured in the last completed reconcile pass and cached until the next one.";
const SIZE_NAME: &str = "volume_autoscaler_root_volume_size_gib";
const SIZE_HELP: &str = "Root EBS volume size in GiB per instance, observed in the last completed reconcile pass and cached until the next one. Size is a gauge value, not a label, so the series identity survives resizes.";

/// `[instance_id, device, volume_id, name]`, in `INSTANCE_LABELS` order.
type SeriesKey = [String; 4];

#[derive(Default)]
struct Readings {
    usage: HashMap<SeriesKey, f64>,
    size: HashMap<SeriesKey, f64>,
}

struct Inner {
    descs: Vec<Desc>,
    pending: Mutex<Readings>,
    published: RwLock<Readings>,
}

/// Collects readings during a pass and serves the last published pass.
/// Clones share state, so one clone is registered and another records.
#[derive(Clone)]
pub struct InstanceSnapshot {
    inner: Arc<Inner>,
}

impl Default for InstanceSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

impl InstanceSnapshot {
    #[must_use]
    pub fn new() -> Self {
        let labels: Vec<String> = INSTANCE_LABELS.iter().map(ToString::to_string).collect();
        let desc = |name: &str, help: &str| {
            Desc::new(name.into(), help.into(), labels.clone(), HashMap::new())
                .expect("valid instance gauge desc")
        };
        Self {
            inner: Arc::new(Inner {
                descs: vec![desc(USAGE_NAME, USAGE_HELP), desc(SIZE_NAME, SIZE_HELP)],
                pending: Mutex::default(),
                published: RwLock::default(),
            }),
        }
    }

    fn key(instance_id: &str, device: &str, volume_id: &str, name: &str) -> SeriesKey {
        [
            instance_id.to_string(),
            device.to_string(),
            volume_id.to_string(),
            name.to_string(),
        ]
    }

    /// Records a usage reading for the pass in progress.
    pub fn record_usage(
        &self,
        instance_id: &str,
        device: &str,
        volume_id: &str,
        name: &str,
        percent: f64,
    ) {
        self.inner
            .pending
            .lock()
            .unwrap()
            .usage
            .insert(Self::key(instance_id, device, volume_id, name), percent);
    }

    /// Records a root volume size for the pass in progress. A later call for
    /// the same series, such as the size after a resize, replaces it.
    pub fn record_size(
        &self,
        instance_id: &str,
        device: &str,
        volume_id: &str,
        name: &str,
        gib: f64,
    ) {
        self.inner
            .pending
            .lock()
            .unwrap()
            .size
            .insert(Self::key(instance_id, device, volume_id, name), gib);
    }

    /// Ends a pass: the pending readings of the `live` instances replace the
    /// published set whole. An instance with no reading this pass has no
    /// series, the way an exporter drops a target it failed to read.
    pub fn publish(&self, live: &HashSet<String>) {
        let mut pending = std::mem::take(&mut *self.inner.pending.lock().unwrap());
        pending.usage.retain(|k, _| live.contains(&k[0]));
        pending.size.retain(|k, _| live.contains(&k[0]));
        *self.inner.published.write().unwrap() = pending;
    }
}

fn family(name: &str, help: &str, values: &HashMap<SeriesKey, f64>) -> Vec<MetricFamily> {
    let gauge = GaugeVec::new(Opts::new(name, help), &INSTANCE_LABELS).expect("valid gauge vec");
    for (k, v) in values {
        gauge
            .with_label_values(&[k[0].as_str(), k[1].as_str(), k[2].as_str(), k[3].as_str()])
            .set(*v);
    }
    gauge.collect()
}

impl Collector for InstanceSnapshot {
    fn desc(&self) -> Vec<&Desc> {
        self.inner.descs.iter().collect()
    }

    fn collect(&self) -> Vec<MetricFamily> {
        let published = self.inner.published.read().unwrap();
        let mut out = family(USAGE_NAME, USAGE_HELP, &published.usage);
        out.extend(family(SIZE_NAME, SIZE_HELP, &published.size));
        out
    }
}
