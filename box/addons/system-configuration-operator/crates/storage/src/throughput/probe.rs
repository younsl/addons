use std::time::{Duration, Instant};

use super::Recommender;
use super::query::NODE_BATCH;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub query: String,
    pub cluster_nodes: usize,
    pub eligible_nodes: usize,
    pub series: usize,
    pub nodes: usize,
    pub dropped: usize,
    pub backend_series: usize,
    pub latency: Duration,
    pub max_node: String,
    pub max_peak_mibps: f64,
}

impl Recommender {
    #[allow(clippy::result_large_err)]
    pub async fn probe(&self) -> Result<Probe, (Probe, String)> {
        let mut p = Probe::default();
        let node_list = self.nodes.list("").await.map_err(|e| (p.clone(), e))?;
        p.cluster_nodes = node_list.len();
        let (mut names, _) = self.split_by_age(&node_list);
        p.eligible_nodes = names.len();
        names.truncate(NODE_BATCH);
        p.query = self.query.peak(&names);
        if names.is_empty() {
            return Ok(p);
        }

        let start = Instant::now();
        let samples = match self.prom.query(&p.query).await {
            Ok(s) => s,
            Err(err) => {
                p.latency = start.elapsed();
                return Err((p, err.message));
            }
        };
        p.latency = start.elapsed();
        p.series = samples.len();
        for s in &samples {
            let Some(name) = s
                .labels
                .get(&self.query.node_label)
                .filter(|n| !n.is_empty())
            else {
                continue;
            };
            p.nodes += 1;
            // The reported peak has to be a number to compare against a dashboard.
            if !s.value.is_finite() {
                continue;
            }
            if p.max_node.is_empty() || s.value > p.max_peak_mibps {
                p.max_node.clone_from(name);
                p.max_peak_mibps = s.value;
            }
        }
        p.dropped = p.series - p.nodes;

        // A wrong label and a missing series look the same, and one cheap query tells them apart.
        if p.series == 0 {
            p.backend_series = self.count_backend_series().await;
        }
        Ok(p)
    }

    async fn count_backend_series(&self) -> usize {
        let Ok(samples) = self.prom.query(&self.query.presence()).await else {
            return 0;
        };
        let value = samples.iter().map(|s| s.value).fold(f64::NAN, f64::max);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        if value.is_finite() && value >= 0.0 {
            value as usize
        } else {
            0
        }
    }
}
