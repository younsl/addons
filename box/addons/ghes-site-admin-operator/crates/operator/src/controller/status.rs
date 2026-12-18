//! Builds `TeamStatus`, `OrganizationStatus`, `PushMirrorStatus`, and
//! `ActionsSyncStatus` from a sync result.

use std::fmt::Write as _;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use k8s_openapi::jiff::Timestamp;

use crate::crd::{ActionsSyncStatus, OrganizationStatus, PushMirrorStatus, TeamStatus, UserIssue};
use crate::sync;

pub const READY: &str = "Ready";

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn logins(issues: &[UserIssue]) -> String {
    issues
        .iter()
        .map(|i| i.login.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The `Ready` condition, keeping the previous transition time when the
/// status did not flip.
fn ready(
    prev: &[Condition],
    ok: bool,
    reason: &str,
    message: String,
    generation: Option<i64>,
    now: Timestamp,
) -> Condition {
    let status = if ok { "True" } else { "False" };
    let last_transition_time = prev
        .iter()
        .find(|c| c.type_ == READY && c.status == status)
        .map_or_else(|| Time(now), |c| c.last_transition_time.clone());
    Condition {
        type_: READY.to_string(),
        status: status.to_string(),
        reason: reason.to_string(),
        message,
        observed_generation: generation,
        last_transition_time,
    }
}

/// A rejected login makes the resource not ready. A login waiting for its
/// first sign-in does not: everything that can be applied is.
fn summary(
    failed: &[UserIssue],
    waiting: &[UserIssue],
    what: &str,
) -> (bool, &'static str, String) {
    if !failed.is_empty() {
        (
            false,
            "UsersNotApplied",
            format!("could not apply {}: see status.failedUsers", logins(failed)),
        )
    } else if !waiting.is_empty() {
        (
            true,
            "WaitingForUsers",
            format!(
                "{what} matches the spec except {}, which have no active account yet and are retried",
                logins(waiting)
            ),
        )
    } else {
        (true, "Synced", format!("{what} matches the spec"))
    }
}

pub fn team_synced(
    prev: &TeamStatus,
    outcome: &sync::team::Outcome,
    generation: Option<i64>,
    now: Timestamp,
) -> TeamStatus {
    let (ok, reason, message) = summary(&outcome.failed, &outcome.waiting, "team");
    TeamStatus {
        observed_generation: generation,
        id: Some(outcome.team.id),
        slug: Some(outcome.team.slug.clone()),
        url: outcome.team.html_url.clone(),
        maintainers: count(outcome.maintainers),
        members: count(outcome.members),
        pending_invitations: outcome.pending.clone(),
        waiting: count(outcome.waiting.len()),
        waiting_users: outcome.waiting.clone(),
        failed_users: outcome.failed.clone(),
        last_sync_time: Some(Time(now)),
        conditions: vec![ready(
            &prev.conditions,
            ok,
            reason,
            message,
            generation,
            now,
        )],
    }
}

/// Keeps what is known about the team and reports why the sync stopped.
pub fn team_failed(
    prev: &TeamStatus,
    reason: &str,
    message: String,
    generation: Option<i64>,
    now: Timestamp,
) -> TeamStatus {
    TeamStatus {
        observed_generation: generation,
        conditions: vec![ready(
            &prev.conditions,
            false,
            reason,
            message,
            generation,
            now,
        )],
        ..prev.clone()
    }
}

pub fn org_synced(
    prev: &OrganizationStatus,
    outcome: &sync::organization::Outcome,
    generation: Option<i64>,
    now: Timestamp,
) -> OrganizationStatus {
    let (ok, reason, message) = summary(&outcome.failed, &outcome.waiting, "organization");
    OrganizationStatus {
        observed_generation: generation,
        owners: count(outcome.owners),
        members: count(outcome.members),
        applied_owners: outcome.applied_owners.clone(),
        pending_invitations: outcome.pending.clone(),
        organization_roles: outcome.organization_roles.clone(),
        waiting: count(outcome.waiting.len()),
        waiting_users: outcome.waiting.clone(),
        failed_users: outcome.failed.clone(),
        last_sync_time: Some(Time(now)),
        conditions: vec![ready(
            &prev.conditions,
            ok,
            reason,
            message,
            generation,
            now,
        )],
    }
}

pub fn org_failed(
    prev: &OrganizationStatus,
    reason: &str,
    message: String,
    generation: Option<i64>,
    now: Timestamp,
) -> OrganizationStatus {
    OrganizationStatus {
        observed_generation: generation,
        conditions: vec![ready(
            &prev.conditions,
            false,
            reason,
            message,
            generation,
            now,
        )],
        ..prev.clone()
    }
}

const LISTED: usize = 5;

/// Names for a condition message: the first few, then a count of the rest.
fn listing<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    let mut out = names
        .iter()
        .take(LISTED)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > LISTED {
        let _ = write!(out, " and {} more", names.len() - LISTED);
    }
    out
}

pub fn mirror_synced(
    prev: &PushMirrorStatus,
    outcome: &sync::push_mirror::Outcome,
    source: &str,
    fingerprint: String,
    generation: Option<i64>,
    now: Timestamp,
) -> PushMirrorStatus {
    let push_failed: Vec<&str> = outcome
        .mirrors
        .iter()
        .filter(|m| m.last_update_status.as_deref() == Some("failed"))
        .map(|m| m.project.as_str())
        .collect();
    let (ok, reason, message) = if !outcome.failed.is_empty() {
        (
            false,
            "ProjectsNotMirrored",
            format!(
                "could not mirror {}: see status.failedProjects",
                listing(outcome.failed.iter().map(|f| f.project.as_str()))
            ),
        )
    } else if !push_failed.is_empty() {
        (
            false,
            "PushFailed",
            format!(
                "the last push of {} failed: see status.mirrors",
                listing(push_failed.iter().copied())
            ),
        )
    } else {
        (
            true,
            "Synced",
            format!("every project in {source} has a push mirror"),
        )
    };
    PushMirrorStatus {
        observed_generation: generation,
        group_id: outcome.group_id,
        projects: count(outcome.projects),
        mirrored: count(outcome.mirrors.len()),
        push_failed: count(push_failed.len()),
        credential_fingerprint: Some(fingerprint),
        mirrors: outcome.mirrors.clone(),
        failed_projects: outcome.failed.clone(),
        last_sync_time: Some(Time(now)),
        conditions: vec![ready(
            &prev.conditions,
            ok,
            reason,
            message,
            generation,
            now,
        )],
    }
}

pub fn mirror_failed(
    prev: &PushMirrorStatus,
    reason: &str,
    message: String,
    generation: Option<i64>,
    now: Timestamp,
) -> PushMirrorStatus {
    PushMirrorStatus {
        observed_generation: generation,
        conditions: vec![ready(
            &prev.conditions,
            false,
            reason,
            message,
            generation,
            now,
        )],
        ..prev.clone()
    }
}

pub fn actions_synced(
    prev: &ActionsSyncStatus,
    outcome: &sync::actions_sync::Outcome,
    generation: Option<i64>,
    now: Timestamp,
) -> ActionsSyncStatus {
    let (ok, reason, message) = if outcome.failed.is_empty() {
        (
            true,
            "Synced",
            "every repository matches its source".to_string(),
        )
    } else {
        (
            false,
            "RepositoriesNotSynced",
            format!(
                "could not sync {}: see status.failedRepositories",
                listing(outcome.failed.iter().map(|f| f.repository.as_str()))
            ),
        )
    };
    ActionsSyncStatus {
        observed_generation: generation,
        synced: count(outcome.synced),
        failed: count(outcome.failed.len()),
        repositories: outcome.repositories.clone(),
        failed_repositories: outcome.failed.clone(),
        last_sync_time: Some(Time(now)),
        conditions: vec![ready(
            &prev.conditions,
            ok,
            reason,
            message,
            generation,
            now,
        )],
    }
}

pub fn actions_failed(
    prev: &ActionsSyncStatus,
    reason: &str,
    message: String,
    generation: Option<i64>,
    now: Timestamp,
) -> ActionsSyncStatus {
    ActionsSyncStatus {
        observed_generation: generation,
        conditions: vec![ready(
            &prev.conditions,
            false,
            reason,
            message,
            generation,
            now,
        )],
        ..prev.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::GhTeam;

    fn issue(login: &str) -> UserIssue {
        UserIssue {
            login: login.into(),
            reason: "r".into(),
        }
    }

    fn team_outcome(failed: Vec<UserIssue>, waiting: Vec<UserIssue>) -> sync::team::Outcome {
        sync::team::Outcome {
            team: GhTeam {
                id: 9,
                slug: "platform".into(),
                name: "Platform".into(),
                description: None,
                privacy: None,
                notification_setting: None,
                html_url: Some("https://github.example.com/orgs/acme/teams/platform".into()),
                parent: None,
            },
            created: false,
            updated: false,
            maintainers: 2,
            members: 3,
            pending: vec!["carol".into()],
            waiting,
            failed,
            added: 0,
            removed: 0,
        }
    }

    fn org_outcome(waiting: Vec<UserIssue>) -> sync::organization::Outcome {
        sync::organization::Outcome {
            owners: 1,
            members: 4,
            applied_owners: vec!["alice".into()],
            pending: vec![],
            organization_roles: vec![crate::crd::RoleGrantStatus {
                role: "security_manager".into(),
                role_id: Some(8),
                users: vec!["alice".into()],
                teams: vec![],
            }],
            waiting,
            failed: vec![],
            changed: 0,
        }
    }

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(s).unwrap()
    }

    #[test]
    fn synced_team_reports_counts() {
        let s = team_synced(
            &TeamStatus::default(),
            &team_outcome(vec![], vec![]),
            Some(4),
            at(100),
        );
        assert_eq!(s.slug.as_deref(), Some("platform"));
        assert_eq!((s.maintainers, s.members, s.waiting), (2, 3, 0));
        assert_eq!(s.pending_invitations, vec!["carol"]);
        assert_eq!(s.observed_generation, Some(4));
        let c = &s.conditions[0];
        assert_eq!((c.status.as_str(), c.reason.as_str()), ("True", "Synced"));
        assert_eq!(c.last_transition_time, Time(at(100)));
    }

    #[test]
    fn failed_users_make_it_not_ready() {
        let s = team_synced(
            &TeamStatus::default(),
            &team_outcome(vec![issue("blocked")], vec![issue("ghost")]),
            Some(1),
            at(1),
        );
        let c = &s.conditions[0];
        assert_eq!(
            (c.status.as_str(), c.reason.as_str()),
            ("False", "UsersNotApplied")
        );
        assert!(c.message.contains("blocked"));
        assert_eq!(s.waiting, 1);
    }

    #[test]
    fn waiting_users_stay_ready() {
        let s = team_synced(
            &TeamStatus::default(),
            &team_outcome(vec![], vec![issue("ghost")]),
            Some(1),
            at(1),
        );
        let c = &s.conditions[0];
        assert_eq!(
            (c.status.as_str(), c.reason.as_str()),
            ("True", "WaitingForUsers")
        );
        assert!(c.message.contains("ghost"), "{}", c.message);
    }

    #[test]
    fn transition_time_moves_only_on_flips() {
        let first = team_synced(
            &TeamStatus::default(),
            &team_outcome(vec![], vec![]),
            Some(1),
            at(100),
        );
        let again = team_synced(&first, &team_outcome(vec![], vec![]), Some(1), at(200));
        assert_eq!(again.conditions[0].last_transition_time, Time(at(100)));
        let broken = team_failed(&again, "GitHubError", "boom".into(), Some(2), at(300));
        assert_eq!(broken.conditions[0].last_transition_time, Time(at(300)));
        assert_eq!(broken.slug.as_deref(), Some("platform"));
        assert_eq!(broken.observed_generation, Some(2));
        assert_eq!(broken.conditions.len(), 1);
    }

    #[test]
    fn org_status_round_trip() {
        let s = org_synced(
            &OrganizationStatus::default(),
            &org_outcome(vec![issue("ghost")]),
            Some(3),
            at(10),
        );
        assert_eq!((s.owners, s.members, s.waiting), (1, 4, 1));
        assert_eq!(s.applied_owners, vec!["alice"]);
        assert_eq!(s.conditions[0].reason, "WaitingForUsers");
        let f = org_failed(&s, "RateLimited", "slow".into(), Some(3), at(20));
        assert_eq!(f.applied_owners, vec!["alice"]);
        assert_eq!(f.organization_roles, s.organization_roles);
        assert_eq!(f.conditions[0].status, "False");
        assert_eq!(f.conditions[0].last_transition_time, Time(at(20)));
    }

    fn mirror_outcome(
        failed: Vec<crate::crd::ProjectIssue>,
        statuses: &[&str],
    ) -> sync::push_mirror::Outcome {
        sync::push_mirror::Outcome {
            group_id: Some(9),
            mirrors: statuses
                .iter()
                .enumerate()
                .map(|(i, s)| crate::crd::ProjectMirror {
                    project: format!("platform/p{i}"),
                    project_id: i64::try_from(i).unwrap(),
                    mirror_id: 1,
                    repository: format!("p{i}"),
                    last_update_status: Some((*s).to_string()),
                    ..Default::default()
                })
                .collect(),
            projects: statuses.len() + failed.len(),
            failed,
            ..Default::default()
        }
    }

    #[test]
    fn mirror_status_reasons() {
        let prev = PushMirrorStatus::default();
        let s = mirror_synced(
            &prev,
            &mirror_outcome(vec![], &["finished", "none"]),
            "platform",
            "fp".into(),
            Some(2),
            at(5),
        );
        assert_eq!((s.projects, s.mirrored), (2, 2));
        assert_eq!(s.push_failed, 0);
        assert_eq!(s.group_id, Some(9));
        assert_eq!(s.credential_fingerprint.as_deref(), Some("fp"));
        assert_eq!(s.conditions[0].reason, "Synced");
        assert_eq!(s.conditions[0].status, "True");

        let statuses = ["failed"; 7];
        let s = mirror_synced(
            &prev,
            &mirror_outcome(vec![], &statuses),
            "platform",
            "fp".into(),
            Some(2),
            at(5),
        );
        assert_eq!(s.push_failed, 7);
        assert_eq!(s.conditions[0].reason, "PushFailed");
        assert!(
            s.conditions[0].message.contains("and 2 more"),
            "{}",
            s.conditions[0].message
        );

        let failed = vec![crate::crd::ProjectIssue {
            project: "platform/x".into(),
            reason: "r".into(),
        }];
        let s = mirror_synced(
            &prev,
            &mirror_outcome(failed, &["failed"]),
            "platform",
            "fp".into(),
            Some(2),
            at(5),
        );
        assert_eq!(s.conditions[0].reason, "ProjectsNotMirrored");
        assert_eq!(s.conditions[0].status, "False");
        assert_eq!(s.failed_projects.len(), 1);

        let f = mirror_failed(&s, "GitLabError", "down".into(), Some(3), at(6));
        assert_eq!(f.mirrors, s.mirrors);
        assert_eq!(f.observed_generation, Some(3));
        assert_eq!(f.conditions[0].reason, "GitLabError");
    }

    #[test]
    fn actions_status_reasons() {
        let synced = crate::crd::SyncedRepository {
            source: "actions/checkout".into(),
            repository: "actions/checkout".into(),
            refs: 3,
            ..Default::default()
        };
        let outcome = sync::actions_sync::Outcome {
            repositories: vec![synced],
            synced: 1,
            ..Default::default()
        };
        let s = actions_synced(&ActionsSyncStatus::default(), &outcome, Some(2), at(5));
        assert_eq!((s.synced, s.failed), (1, 0));
        assert_eq!(s.conditions[0].reason, "Synced");
        assert_eq!(s.conditions[0].status, "True");

        let mut outcome = outcome;
        outcome.failed = vec![crate::crd::RepositoryIssue {
            repository: "actions/cache".into(),
            reason: "r".into(),
        }];
        let s = actions_synced(&s, &outcome, Some(2), at(6));
        assert_eq!(s.failed, 1);
        assert_eq!(s.conditions[0].reason, "RepositoriesNotSynced");
        assert!(s.conditions[0].message.contains("actions/cache"));
        assert_eq!(s.conditions[0].last_transition_time, Time(at(6)));

        let f = actions_failed(&s, "MissingScopes", "m".into(), Some(3), at(7));
        assert_eq!(f.repositories, s.repositories);
        assert_eq!(f.observed_generation, Some(3));
        assert_eq!(f.conditions[0].last_transition_time, Time(at(6)));
    }
}
