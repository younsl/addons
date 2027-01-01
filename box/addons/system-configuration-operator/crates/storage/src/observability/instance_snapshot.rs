//! Per-instance root volume gauges served from the last completed reconcile
//! pass. Measuring takes an SSM round trip, so a pass fills a pending set and
//! publishing swaps it in whole. A terminated instance has no series from the
//! first pass after it leaves discovery.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use prometheus_client::collector::Collector;
use prometheus_client::encoding::{DescriptorEncoder, EncodeMetric as _};
use prometheus_client::metrics::MetricType;
use prometheus_client::metrics::gauge::ConstGauge;

/// The shared identity label set of the per-instance gauges. Keeping it
/// identical across both gauges lets dashboards join them without relabeling.
const INSTANCE_LABELS: [&str; 4] = ["instance_id", "device", "volume_id", "name"];

const USAGE_NAME: &str = "volume_autoscaler_root_usage_percent";
const USAGE_HELP: &str = "Root filesystem usage percent per instance, measured in the last completed reconcile pass and cached until the next one";
const SIZE_NAME: &str = "volume_autoscaler_root_volume_size_gib";
const SIZE_HELP: &str = "Root EBS volume size in GiB per instance, observed in the last completed reconcile pass and cached until the next one. Size is a gauge value, not a label, so the series identity survives resizes";

/// `[instance_id, device, volume_id, name]`, in `INSTANCE_LABELS` order.
type SeriesKey = [String; 4];

#[derive(Debug, Default)]
struct Readings {
    usage: HashMap<SeriesKey, f64>,
    size: HashMap<SeriesKey, f64>,
}

#[derive(Debug, Default)]
struct Inner {
    pending: Mutex<Readings>,
    published: RwLock<Readings>,
}

/// Collects readings during a pass and serves the last published pass.
/// Clones share state, so one clone is registered and another records.
#[derive(Clone, Debug, Default)]
pub struct InstanceSnapshot {
    inner: Arc<Inner>,
}

impl InstanceSnapshot {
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

fn encode_gauge(
    encoder: &mut DescriptorEncoder,
    name: &str,
    help: &str,
    values: &HashMap<SeriesKey, f64>,
) -> std::fmt::Result {
    let mut metric = encoder.encode_descriptor(name, help, None, MetricType::Gauge)?;
    for (key, value) in values {
        let mut labels: [(&str, &str); 4] =
            std::array::from_fn(|i| (INSTANCE_LABELS[i], key[i].as_str()));
        labels.sort_unstable();
        ConstGauge::new(*value).encode(metric.encode_family(&labels)?)?;
    }
    Ok(())
}

impl Collector for InstanceSnapshot {
    fn encode(&self, mut encoder: DescriptorEncoder) -> std::fmt::Result {
        let published = self.inner.published.read().unwrap();
        encode_gauge(&mut encoder, USAGE_NAME, USAGE_HELP, &published.usage)?;
        encode_gauge(&mut encoder, SIZE_NAME, SIZE_HELP, &published.size)
    }
}
