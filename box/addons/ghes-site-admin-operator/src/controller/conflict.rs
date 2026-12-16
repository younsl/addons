//! Two resources that name the same GitHub object would fight over it. The
//! oldest one owns it, and the others wait with a `Conflict` condition.

use std::collections::BTreeMap;
use std::sync::Arc;

use kube::{Resource as _, ResourceExt};

use crate::crd::{ActionsSync, Organization, PushMirror, Team};

pub fn team_key(team: &Team) -> String {
    format!(
        "{}/{}",
        team.spec.organization.to_ascii_lowercase(),
        team.team_name().to_ascii_lowercase()
    )
}

pub fn org_key(org: &Organization) -> String {
    org.spec.organization.to_ascii_lowercase()
}

/// Two groups mirrored into one organization could claim the same
/// repository name, so one `PushMirror` owns each organization.
pub fn mirror_key(mirror: &PushMirror) -> String {
    mirror.spec.ghes.organization.to_ascii_lowercase()
}

/// Destinations an older `ActionsSync` already lists, lowercased, each with
/// the name of the oldest one. One `ActionsSync` may list many repositories,
/// so ownership is decided per repository.
pub fn claimed_repositories(
    me: &ActionsSync,
    all: &[Arc<ActionsSync>],
) -> BTreeMap<String, String> {
    let age = |s: &ActionsSync| (s.meta().creation_timestamp.clone(), s.name_any());
    let mine = age(me);
    let mut older: Vec<&ActionsSync> = all
        .iter()
        .map(AsRef::as_ref)
        .filter(|o| age(o) < mine)
        .collect();
    older.sort_by_key(|o| age(o));
    let mut out = BTreeMap::new();
    for o in older {
        for r in &o.spec.repositories {
            out.entry(r.destination().to_ascii_lowercase())
                .or_insert_with(|| o.name_any());
        }
    }
    out
}

/// The name of the resource that owns `me`'s target, when it is another one.
pub fn owner_other_than<K: ResourceExt>(
    me: &K,
    all: &[Arc<K>],
    key: impl Fn(&K) -> String,
) -> Option<String> {
    let mine = key(me);
    let owner = all
        .iter()
        .map(AsRef::as_ref)
        .chain(std::iter::once(me))
        .filter(|t| key(t) == mine)
        .min_by(|a, b| {
            a.meta()
                .creation_timestamp
                .cmp(&b.meta().creation_timestamp)
                .then_with(|| a.name_any().cmp(&b.name_any()))
        })?;
    let owner = owner.name_any();
    (owner != me.name_any()).then_some(owner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::{DeletionPolicy, Privacy, TeamSpec};
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
    use k8s_openapi::jiff::Timestamp;

    fn team(name: &str, org: &str, team_name: Option<&str>, created: i64) -> Arc<Team> {
        let mut t = Team::new(
            name,
            TeamSpec {
                organization: org.into(),
                name: team_name.map(str::to_string),
                description: None,
                privacy: Privacy::Closed,
                notification_setting: None,
                parent_team: None,
                maintainers: vec![],
                members: vec![],
                deletion_policy: DeletionPolicy::Orphan,
            },
        );
        t.metadata.creation_timestamp = Some(Time(Timestamp::from_second(created).unwrap()));
        Arc::new(t)
    }

    fn owner_other_than_team(me: &Team, all: &[Arc<Team>]) -> Option<String> {
        owner_other_than(me, all, team_key)
    }

    #[test]
    fn organizations_conflict_by_login() {
        let mk = |name: &str, org: &str, created: i64| {
            let mut o = Organization::new(
                name,
                crate::crd::OrganizationSpec {
                    organization: org.into(),
                    owners: vec![],
                    members: vec![],
                    organization_roles: vec![],
                },
            );
            o.metadata.creation_timestamp = Some(Time(Timestamp::from_second(created).unwrap()));
            Arc::new(o)
        };
        let a = mk("a", "Acme", 1);
        let b = mk("b", "acme", 2);
        let c = mk("c", "other", 0);
        let all = vec![a.clone(), b.clone(), c];
        assert_eq!(
            owner_other_than(b.as_ref(), &all, org_key),
            Some("a".into())
        );
        assert_eq!(owner_other_than(a.as_ref(), &all, org_key), None);
    }

    #[test]
    fn push_mirrors_conflict_by_organization() {
        let mk = |name: &str, group: &str, org: &str, created: i64| {
            let spec: crate::crd::PushMirrorSpec = serde_json::from_value(serde_json::json!({
                "gitlab": {"group": group},
                "ghes": {"organization": org}
            }))
            .unwrap();
            let mut m = PushMirror::new(name, spec);
            m.metadata.creation_timestamp = Some(Time(Timestamp::from_second(created).unwrap()));
            Arc::new(m)
        };
        let a = mk("a", "platform", "Acme", 1);
        let b = mk("b", "backend", "acme", 2);
        let all = vec![a.clone(), b.clone()];
        assert_eq!(
            owner_other_than(b.as_ref(), &all, mirror_key),
            Some("a".into())
        );
        assert_eq!(owner_other_than(a.as_ref(), &all, mirror_key), None);
    }

    #[test]
    fn actions_syncs_conflict_per_repository() {
        let mk = |name: &str, repos: serde_json::Value, created: i64| {
            let spec: crate::crd::ActionsSyncSpec =
                serde_json::from_value(serde_json::json!({ "repositories": repos })).unwrap();
            let mut s = ActionsSync::new(name, spec);
            s.metadata.creation_timestamp = Some(Time(Timestamp::from_second(created).unwrap()));
            Arc::new(s)
        };
        let a = mk("a", serde_json::json!([{"name": "actions/checkout"}]), 1);
        let b = mk(
            "b",
            serde_json::json!([{"name": "actions/checkout"}, {"name": "actions/cache"}]),
            2,
        );
        let c = mk(
            "c",
            serde_json::json!([{"name": "fork/cache", "destination": "Actions/Cache"}]),
            3,
        );
        let all = vec![c.clone(), b.clone(), a.clone()];
        assert!(claimed_repositories(&a, &all).is_empty());
        assert_eq!(
            claimed_repositories(&b, &all),
            BTreeMap::from([("actions/checkout".to_string(), "a".to_string())])
        );
        assert_eq!(
            claimed_repositories(&c, &all)
                .get("actions/cache")
                .map(String::as_str),
            Some("b")
        );
    }

    #[test]
    fn a_lone_team_owns_itself() {
        let a = team("a", "acme", None, 10);
        assert_eq!(owner_other_than_team(&a, std::slice::from_ref(&a)), None);
        assert_eq!(owner_other_than_team(&a, &[]), None);
    }

    #[test]
    fn the_oldest_claim_wins() {
        let old = team("old", "acme", Some("Platform"), 10);
        let new = team("new", "ACME", Some("platform"), 20);
        let other = team("other", "acme", Some("SRE"), 1);
        let all = vec![old.clone(), new.clone(), other];
        assert_eq!(owner_other_than_team(&new, &all), Some("old".into()));
        assert_eq!(owner_other_than_team(&old, &all), None);
    }

    #[test]
    fn same_age_breaks_ties_by_name() {
        let b = team("b", "acme", Some("x"), 10);
        let a = team("a", "acme", Some("x"), 10);
        let all = vec![a, b.clone()];
        assert_eq!(owner_other_than_team(&b, &all), Some("a".into()));
    }

    #[test]
    fn metadata_name_is_the_default_team_name() {
        let a = team("platform", "acme", None, 10);
        let b = team("b", "acme", Some("Platform"), 20);
        assert_eq!(
            owner_other_than_team(&b, &[a, b.clone()]),
            Some("platform".into())
        );
    }
}
