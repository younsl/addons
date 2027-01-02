use std::io;

use serde::Serialize;

use crate::crd::{NodeConfigurationSpec, Rules};

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentPayload<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<&'a str>,
    pub priority: i32,
    pub dry_run: bool,
    pub interval_seconds: u32,
    pub rules: &'a Rules,
}

/// The standard hasher may change with the toolchain, and with it every revision.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    fold(FNV_OFFSET, bytes)
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn fold(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Takes the JSON as it is produced, so up to 900 KiB of rules is never copied.
struct Digest {
    hash: u64,
    len: usize,
}

impl io::Write for Digest {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.hash = fold(self.hash, bytes);
        self.len += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> AgentPayload<'a> {
    pub fn of(spec: &'a NodeConfigurationSpec) -> Self {
        Self {
            group: spec.group.as_deref(),
            priority: spec.priority,
            dry_run: spec.dry_run,
            interval_seconds: spec.interval_seconds,
            rules: &spec.rules,
        }
    }

    fn digest(&self) -> Digest {
        let mut digest = Digest {
            hash: FNV_OFFSET,
            len: 0,
        };
        serde_json::to_writer(&mut digest, self).expect("a payload serializes");
        digest
    }

    /// The length of the payload as JSON.
    pub fn size(&self) -> usize {
        self.digest().len
    }

    pub fn revision(&self) -> String {
        format!("{:016x}", self.digest().hash)[..10].to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::testing::spec;
    use crate::crd::{FailurePolicy, FileRule, NamedRule};

    #[test]
    fn fnv1a_matches_the_reference_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn revision_follows_what_the_agent_runs_only() {
        let mut s = spec(Rules::default());
        let base = AgentPayload::of(&s).revision();
        assert_eq!(base.len(), 10);

        s.paused = true;
        s.min_ready_seconds = 30;
        s.target.node_groups = vec!["system".into()];
        s.target.exclude_nodes = vec!["node-1".into()];
        assert_eq!(AgentPayload::of(&s).revision(), base);

        let mut ordered = s.clone();
        ordered.group = Some("hardening".into());
        ordered.priority = 10;
        let grouped = AgentPayload::of(&ordered).revision();
        assert_ne!(grouped, base);
        ordered.dry_run = true;
        assert_ne!(AgentPayload::of(&ordered).revision(), grouped);

        s.interval_seconds = 60;
        let interval = AgentPayload::of(&s).revision();
        assert_ne!(interval, base);

        s.rules.push(NamedRule::file(
            "motd",
            FileRule {
                path: "/etc/motd".into(),
                content: "hi\n".into(),
                mode: "0644".into(),
            },
        ));
        let required = AgentPayload::of(&s);
        let json = serde_json::to_string(&required).unwrap();
        assert!(!json.contains("failurePolicy"));
        assert_eq!(required.size(), json.len());
        let required = required.revision();
        assert_ne!(required, interval);

        s.rules[0].failure_policy = FailurePolicy::Ignore;
        assert_ne!(AgentPayload::of(&s).revision(), required);
    }

    /// A new value here rolls every node out again on upgrade.
    #[test]
    fn revisions_are_stable_across_releases() {
        let mut s = spec(Rules::default());
        let empty = AgentPayload::of(&s).revision();
        s.group = Some("hardening".into());
        s.priority = 10;
        s.rules.push(NamedRule::file(
            "motd",
            FileRule {
                path: "/etc/motd".into(),
                content: "\"안녕\"\n".into(),
                mode: "0644".into(),
            },
        ));
        let payload = AgentPayload::of(&s);
        assert_eq!(
            (empty.as_str(), payload.revision().as_str()),
            ("bce696b295", "92877e889d")
        );
    }
}
