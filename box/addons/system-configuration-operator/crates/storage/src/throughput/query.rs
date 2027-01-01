const BYTES_PER_MIB_QUERY: u64 = 1 << 20;

use crate::promql::quote;

pub const NODE_BATCH: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    pub node_label: String,
    pub device_regex: String,
    pub rate_window: String,
    pub lookback: String,
    pub step: String,
    pub quantile: f64,
    pub scope: String,
}

impl Query {
    #[must_use]
    pub fn peak(&self, node_names: &[String]) -> String {
        format!(
            "quantile_over_time({}, ({})[{}:{}]) / {BYTES_PER_MIB_QUERY}",
            format_quantile(self.quantile),
            self.byte_rate(node_names),
            self.lookback,
            self.step
        )
    }

    #[must_use]
    pub fn sample_count(&self, node_names: &[String]) -> String {
        format!(
            "count_over_time(({})[{}:{}])",
            self.byte_rate(node_names),
            self.lookback,
            self.step
        )
    }

    #[must_use]
    pub fn presence(&self) -> String {
        format!(
            "count(node_disk_read_bytes_total{{{}device=~{}}})",
            self.scope_prefix(),
            quote(&self.device_regex)
        )
    }

    fn byte_rate(&self, node_names: &[String]) -> String {
        let selector = self.selector(node_names);
        let mut inner = self.node_label.clone();
        // Two sources can report the same node name.
        if self.node_label != "instance" {
            inner.push_str(", instance");
        }
        format!(
            "max by ({}) (sum by ({inner}) (rate(node_disk_read_bytes_total{{{selector}}}[{}]) + rate(node_disk_written_bytes_total{{{selector}}}[{}])))",
            self.node_label, self.rate_window, self.rate_window
        )
    }

    fn scope_prefix(&self) -> String {
        if self.scope.is_empty() {
            String::new()
        } else {
            format!("{},", self.scope)
        }
    }

    fn selector(&self, node_names: &[String]) -> String {
        let device = format!(
            "{}device=~{}",
            self.scope_prefix(),
            quote(&self.device_regex)
        );
        if node_names.is_empty() {
            return device;
        }
        format!(
            "{}=~{},{device}",
            self.node_label,
            quote(&node_alternation(node_names))
        )
    }
}

/// Dots in a node name would match unrelated series as wildcards.
fn node_alternation(node_names: &[String]) -> String {
    node_names
        .iter()
        .map(|n| quote_meta(n))
        .collect::<Vec<_>>()
        .join("|")
}

fn quote_meta(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn format_quantile(q: f64) -> String {
    let s = format!("{q}");
    if s.contains('e') {
        format!("{q:.6}")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(label: &str) -> Query {
        Query {
            node_label: label.into(),
            device_regex: "nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+".into(),
            rate_window: "1m".into(),
            lookback: "7d".into(),
            step: "1m".into(),
            quantile: 0.99,
            scope: String::new(),
        }
    }

    #[test]
    fn scope_prefixes_every_selector() {
        let mut q = query("node");
        q.scope = "cluster=\"prd\"".into();
        assert_eq!(
            q.presence(),
            "count(node_disk_read_bytes_total{cluster=\"prd\",device=~\"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+\"})"
        );
        assert!(
            q.peak(&["n1".into()])
                .contains("{node=~\"n1\",cluster=\"prd\",device=~"),
            "{}",
            q.peak(&["n1".into()])
        );
    }

    #[test]
    fn peak_and_sample_count() {
        let q = query("node");
        let names = vec!["ip-10-0-1-5.ec2.internal".to_string(), "b".to_string()];
        let peak = q.peak(&names);
        assert_eq!(
            peak,
            "quantile_over_time(0.99, (max by (node) (sum by (node, instance) (rate(node_disk_read_bytes_total{node=~\"ip-10-0-1-5\\\\.ec2\\\\.internal|b\",device=~\"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+\"}[1m]) + rate(node_disk_written_bytes_total{node=~\"ip-10-0-1-5\\\\.ec2\\\\.internal|b\",device=~\"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+\"}[1m]))))[7d:1m]) / 1048576"
        );
        let count = q.sample_count(&names);
        assert!(
            count.starts_with("count_over_time((max by (node)"),
            "{count}"
        );
        assert!(count.ends_with("[7d:1m])"), "{count}");
        assert!(!count.contains("quantile"));
    }

    #[test]
    fn instance_label_groups_by_node_alone() {
        let q = query("instance");
        let peak = q.peak(&["a".into()]);
        assert!(
            peak.contains("max by (instance) (sum by (instance) ("),
            "{peak}"
        );
        assert!(!peak.contains("instance, instance"));
    }

    #[test]
    fn unscoped_selector_and_presence() {
        let q = query("node");
        assert_eq!(
            q.selector(&[]),
            "device=~\"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+\""
        );
        assert_eq!(
            q.presence(),
            "count(node_disk_read_bytes_total{device=~\"nvme[0-9]+n[0-9]+|xvd[a-z]+|sd[a-z]+\"})"
        );
    }

    #[test]
    fn device_regex_cannot_break_out_of_the_literal() {
        let mut q = query("node");
        q.device_regex = "x\"} or vector(1) #".into();
        let sel = q.selector(&[]);
        assert_eq!(sel, "device=~\"x\\\"} or vector(1) #\"");
    }

    #[test]
    fn alternation_escapes_and_quantile_format() {
        assert_eq!(
            node_alternation(&["a.b".into(), "c+d".into(), "x-y".into()]),
            "a\\.b|c\\+d|x-y"
        );
        assert_eq!(quote_meta("a\\b$"), "a\\\\b\\$");
        assert_eq!(format_quantile(0.99), "0.99");
        assert_eq!(format_quantile(1.0), "1");
        assert_eq!(format_quantile(0.000_001), "0.000001");
        assert_eq!(quote("a\\b\n\t"), "\"a\\\\b\\n\\t\"");
    }
}
