//! Turns the custom resources into the summaries and tables the console
//! shows.

use std::collections::HashMap;
use std::sync::Arc;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::ResourceExt as _;
use serde::Serialize;
use utoipa::ToSchema;

use super::Kind;
use super::activity::{Entry, Phase};
use super::search::Search;
use crate::controller::READY;
use crate::crd::{ActionsSync, Organization, PushMirror, Team, UserIssue};
use crate::sync::team::slugify;

const WAITING_FOR_USERS: &str = "WaitingForUsers";
const MAX_TEAM_DEPTH: usize = 16;
const NOT_SYNCED: &str = "Not synced yet";

/// The resource as a whole, from its `Ready` condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Ready,
    /// Ready except for users that have no account yet.
    Waiting,
    Failed,
    /// Not synced yet.
    Pending,
    Deleting,
}

/// One row of a resource's table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Danger,
    Warn,
    Running,
    Idle,
    Ok,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Count {
    pub label: &'static str,
    pub value: i64,
    /// Set when a non-zero value needs attention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivityView {
    pub phase: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    /// The error of the last pass, when it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A team in the GHES hierarchy, with the `Team` resource that manages it
/// when there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamNode {
    pub slug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

/// Where a team sits among the teams of its organization, from the
/// `parentTeam` of each `Team` resource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamPath {
    pub organization: String,
    pub slug: String,
    /// Parent teams from the top-level team down. A parent no `Team`
    /// resource manages ends the chain.
    pub ancestors: Vec<TeamNode>,
    /// Teams whose `parentTeam` is this one.
    pub children: Vec<TeamNode>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub kind: Kind,
    pub name: String,
    /// The organization, or where a mirror or copy lands.
    pub target: String,
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    pub counts: Vec<Count>,
    pub activity: ActivityView,
    /// Teams only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team: Option<TeamPath>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub label: &'static str,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub tone: Tone,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

/// Headers of the row table. An absent column is not shown.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Columns {
    pub name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<&'static str>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConditionView {
    #[serde(rename = "type")]
    pub type_: String,
    pub status: String,
    pub reason: String,
    pub message: String,
    pub last_transition_time: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub summary: Summary,
    pub meta: Vec<Meta>,
    pub conditions: Vec<ConditionView>,
    pub columns: Columns,
    /// The rows matching the search, problems first, at most `limit`.
    pub rows: Vec<Row>,
    /// Rows matching the search.
    pub rows_matched: usize,
    /// Rows before the search.
    pub rows_total: usize,
    #[schema(value_type = Object)]
    pub spec: serde_json::Value,
}

/// What every custom resource shows in the console.
pub trait View: kube::Resource<DynamicType = ()> + Serialize {
    const KIND: Kind;
    fn target(&self) -> String;
    fn conditions(&self) -> &[Condition];
    fn last_sync_time(&self) -> Option<&Time>;
    fn observed_generation(&self) -> Option<i64>;
    fn counts(&self) -> Vec<Count>;
    fn settings(&self) -> Vec<Meta>;
    fn columns() -> Columns;
    fn rows(&self) -> Vec<Row>;
    fn spec(&self) -> serde_json::Value;
}

fn time(t: &Time) -> String {
    t.0.to_string()
}

fn text(v: impl Serialize) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

fn count(label: &'static str, value: impl Into<i64>) -> Count {
    Count {
        label,
        value: value.into(),
        tone: None,
    }
}

fn alarm(label: &'static str, value: usize, tone: Tone) -> Count {
    let value = i64::try_from(value).unwrap_or(i64::MAX);
    Count {
        label,
        value,
        tone: (value > 0).then_some(tone),
    }
}

fn meta(label: &'static str, value: impl Into<String>) -> Meta {
    Meta {
        label,
        value: value.into(),
    }
}

fn ready(conditions: &[Condition]) -> Option<&Condition> {
    conditions.iter().find(|c| c.type_ == READY)
}

fn state(deleting: bool, ready: Option<&Condition>) -> State {
    match ready {
        _ if deleting => State::Deleting,
        None => State::Pending,
        Some(c) if c.status == "True" && c.reason == WAITING_FOR_USERS => State::Waiting,
        Some(c) if c.status == "True" => State::Ready,
        Some(_) => State::Failed,
    }
}

fn activity(e: &Entry) -> ActivityView {
    let s = |t: Option<k8s_openapi::jiff::Timestamp>| t.map(|t| t.to_string());
    ActivityView {
        phase: e.phase(),
        requested_at: s(e.requested),
        started_at: s(e.started),
        finished_at: s(e.finished),
        error: e.error.clone(),
    }
}

pub fn summary<R: View>(r: &R, entry: &Entry) -> Summary {
    let ready = ready(r.conditions());
    Summary {
        kind: R::KIND,
        name: r.name_any(),
        target: r.target(),
        state: state(r.meta().deletion_timestamp.is_some(), ready),
        reason: ready.map(|c| c.reason.clone()),
        message: ready.map(|c| c.message.clone()).filter(|m| !m.is_empty()),
        last_sync_time: r.last_sync_time().map(time),
        created: r.meta().creation_timestamp.as_ref().map(time),
        generation: r.meta().generation,
        observed_generation: r.observed_generation(),
        counts: r.counts(),
        activity: activity(entry),
        team: None,
    }
}

/// The slug on GHES once synced, until then the one GitHub derives from the
/// team name.
fn team_slug(t: &Team) -> String {
    t.status
        .as_ref()
        .and_then(|s| s.slug.clone())
        .unwrap_or_else(|| slugify(&t.spec.name.clone().unwrap_or_else(|| t.name_any())))
}

/// The place of every team in its organization's hierarchy, by resource name.
pub fn team_paths(teams: &[Arc<Team>]) -> HashMap<String, TeamPath> {
    let key = |org: &str, slug: &str| (org.to_ascii_lowercase(), slug.to_string());
    let by_slug: HashMap<(String, String), &Team> = teams
        .iter()
        .map(|t| (key(&t.spec.organization, &team_slug(t)), t.as_ref()))
        .collect();
    let node = |org: &str, slug: &str| TeamNode {
        slug: slug.to_string(),
        resource: by_slug.get(&key(org, slug)).map(|t| t.name_any()),
    };
    teams
        .iter()
        .map(|t| {
            let org = t.spec.organization.as_str();
            let slug = team_slug(t);
            let mut ancestors: Vec<TeamNode> = Vec::new();
            let mut parent = t.spec.parent_team.clone();
            while let Some(p) = parent {
                if p == slug
                    || ancestors.iter().any(|a| a.slug == p)
                    || ancestors.len() >= MAX_TEAM_DEPTH
                {
                    break;
                }
                parent = by_slug
                    .get(&key(org, &p))
                    .and_then(|pt| pt.spec.parent_team.clone());
                ancestors.push(node(org, &p));
            }
            ancestors.reverse();
            let mut children: Vec<TeamNode> = teams
                .iter()
                .filter(|c| {
                    c.spec.organization.eq_ignore_ascii_case(org)
                        && c.spec.parent_team.as_deref() == Some(slug.as_str())
                })
                .map(|c| node(org, &team_slug(c)))
                .collect();
            children.sort_by(|a, b| a.slug.cmp(&b.slug));
            (
                t.name_any(),
                TeamPath {
                    organization: org.to_string(),
                    slug,
                    ancestors,
                    children,
                },
            )
        })
        .collect()
}

impl Summary {
    pub fn matches(&self, search: &Search) -> bool {
        search.matches([
            self.name.as_str(),
            self.target.as_str(),
            self.reason.as_deref().unwrap_or_default(),
        ])
    }
}

pub fn detail<R: View>(r: &R, entry: &Entry, search: &Search, limit: usize) -> Detail {
    let mut rows = r.rows();
    let rows_total = rows.len();
    rows.retain(|row| {
        search.matches([
            row.name.as_str(),
            row.target.as_deref().unwrap_or_default(),
            row.role.as_deref().unwrap_or_default(),
            row.detail.as_deref().unwrap_or_default(),
        ])
    });
    rows.sort_by(|a, b| a.tone.cmp(&b.tone).then_with(|| a.name.cmp(&b.name)));
    let rows_matched = rows.len();
    rows.truncate(limit);
    Detail {
        summary: summary(r, entry),
        meta: r.settings(),
        conditions: r
            .conditions()
            .iter()
            .map(|c| ConditionView {
                type_: c.type_.clone(),
                status: c.status.clone(),
                reason: c.reason.clone(),
                message: c.message.clone(),
                last_transition_time: time(&c.last_transition_time),
            })
            .collect(),
        columns: R::columns(),
        rows,
        rows_matched,
        rows_total,
        spec: r.spec(),
    }
}

struct Users<'a> {
    failed: &'a [UserIssue],
    waiting: &'a [UserIssue],
    pending: &'a [String],
}

fn user_state(u: &Users<'_>, login: &str) -> (Tone, Option<String>) {
    let find = |issues: &[UserIssue]| {
        issues
            .iter()
            .find(|i| i.login.eq_ignore_ascii_case(login))
            .map(|i| i.reason.clone())
    };
    find(u.failed)
        .map(|r| (Tone::Danger, Some(r)))
        .or_else(|| find(u.waiting).map(|r| (Tone::Warn, Some(r))))
        .or_else(|| {
            u.pending
                .iter()
                .any(|p| p.eq_ignore_ascii_case(login))
                .then(|| (Tone::Warn, Some("Invitation pending".to_string())))
        })
        .unwrap_or((Tone::Ok, None))
}

/// One row per login in the spec, with what the last pass found for it.
fn user_rows(groups: &[(&str, &[String])], synced: Option<&Users<'_>>) -> Vec<Row> {
    groups
        .iter()
        .flat_map(|(role, logins)| logins.iter().map(move |l| (*role, l)))
        .map(|(role, login)| {
            let (tone, detail) = synced.map_or_else(
                || (Tone::Idle, Some(NOT_SYNCED.to_string())),
                |u| user_state(u, login),
            );
            Row {
                name: login.clone(),
                target: None,
                role: Some(role.to_string()),
                tone,
                detail,
                time: None,
            }
        })
        .collect()
}

impl View for Team {
    const KIND: Kind = Kind::Team;

    fn target(&self) -> String {
        self.spec.organization.clone()
    }

    fn conditions(&self) -> &[Condition] {
        self.status.as_ref().map_or(&[], |s| &s.conditions)
    }

    fn last_sync_time(&self) -> Option<&Time> {
        self.status.as_ref()?.last_sync_time.as_ref()
    }

    fn observed_generation(&self) -> Option<i64> {
        self.status.as_ref()?.observed_generation
    }

    fn counts(&self) -> Vec<Count> {
        let s = self.status.clone().unwrap_or_default();
        vec![
            count("Maintainers", s.maintainers),
            count("Members", s.members),
            alarm("Waiting", s.waiting_users.len(), Tone::Warn),
            alarm("Failed", s.failed_users.len(), Tone::Danger),
        ]
    }

    fn settings(&self) -> Vec<Meta> {
        let mut m = vec![
            meta("Organization", &self.spec.organization),
            meta(
                "Team",
                self.spec.name.clone().unwrap_or_else(|| self.name_any()),
            ),
            meta("Privacy", text(self.spec.privacy)),
        ];
        if let Some(parent) = &self.spec.parent_team {
            m.push(meta("Parent", parent));
        }
        if let Some(n) = self.spec.notification_setting {
            m.push(meta("Notifications", text(n)));
        }
        m.push(meta("Deletion", text(self.spec.deletion_policy)));
        if let Some(s) = &self.status {
            if let Some(slug) = &s.slug {
                m.push(meta("Slug", slug));
            }
            if let Some(url) = &s.url {
                m.push(meta("URL", url));
            }
        }
        m
    }

    fn columns() -> Columns {
        Columns {
            name: "Login",
            target: None,
            role: Some("Role"),
            time: None,
        }
    }

    fn rows(&self) -> Vec<Row> {
        user_rows(
            &[
                ("maintainer", &self.spec.maintainers),
                ("member", &self.spec.members),
            ],
            self.status
                .as_ref()
                .filter(|s| s.last_sync_time.is_some())
                .map(|s| Users {
                    failed: &s.failed_users,
                    waiting: &s.waiting_users,
                    pending: &s.pending_invitations,
                })
                .as_ref(),
        )
    }

    fn spec(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }
}

impl View for Organization {
    const KIND: Kind = Kind::Organization;

    fn target(&self) -> String {
        self.spec.organization.clone()
    }

    fn conditions(&self) -> &[Condition] {
        self.status.as_ref().map_or(&[], |s| &s.conditions)
    }

    fn last_sync_time(&self) -> Option<&Time> {
        self.status.as_ref()?.last_sync_time.as_ref()
    }

    fn observed_generation(&self) -> Option<i64> {
        self.status.as_ref()?.observed_generation
    }

    fn counts(&self) -> Vec<Count> {
        let s = self.status.clone().unwrap_or_default();
        vec![
            count("Owners", s.owners),
            count("Members", s.members),
            alarm("Waiting", s.waiting_users.len(), Tone::Warn),
            alarm("Failed", s.failed_users.len(), Tone::Danger),
        ]
    }

    fn settings(&self) -> Vec<Meta> {
        let mut m = vec![meta("Organization", &self.spec.organization)];
        for grant in &self.spec.organization_roles {
            let holders: Vec<String> = grant
                .users
                .iter()
                .cloned()
                .chain(grant.teams.iter().map(|t| format!("team {t}")))
                .collect();
            m.push(meta(
                "Role",
                format!("{} to {}", grant.role, holders.join(", ")),
            ));
        }
        m
    }

    fn columns() -> Columns {
        Columns {
            name: "Login",
            target: None,
            role: Some("Role"),
            time: None,
        }
    }

    fn rows(&self) -> Vec<Row> {
        user_rows(
            &[("owner", &self.spec.owners), ("member", &self.spec.members)],
            self.status
                .as_ref()
                .filter(|s| s.last_sync_time.is_some())
                .map(|s| Users {
                    failed: &s.failed_users,
                    waiting: &s.waiting_users,
                    pending: &s.pending_invitations,
                })
                .as_ref(),
        )
    }

    fn spec(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }
}

fn mirror_tone(status: Option<&str>) -> Tone {
    match status {
        Some("finished") => Tone::Ok,
        Some("failed") => Tone::Danger,
        Some("started" | "scheduled" | "to_retry") => Tone::Running,
        _ => Tone::Idle,
    }
}

impl View for PushMirror {
    const KIND: Kind = Kind::PushMirror;

    fn target(&self) -> String {
        let source = self.spec.gitlab.group.as_deref().unwrap_or("every group");
        format!("{source} → {}", self.spec.ghes.organization)
    }

    fn conditions(&self) -> &[Condition] {
        self.status.as_ref().map_or(&[], |s| &s.conditions)
    }

    fn last_sync_time(&self) -> Option<&Time> {
        self.status.as_ref()?.last_sync_time.as_ref()
    }

    fn observed_generation(&self) -> Option<i64> {
        self.status.as_ref()?.observed_generation
    }

    fn counts(&self) -> Vec<Count> {
        let s = self.status.clone().unwrap_or_default();
        vec![
            count("Projects", s.projects),
            count("Mirrored", s.mirrored),
            alarm(
                "Push failed",
                usize::try_from(s.push_failed).unwrap_or_default(),
                Tone::Danger,
            ),
            alarm("Failed", s.failed_projects.len(), Tone::Danger),
        ]
    }

    fn settings(&self) -> Vec<Meta> {
        let s = &self.spec;
        let mut m = vec![
            meta(
                "Source",
                s.gitlab
                    .group
                    .clone()
                    .unwrap_or_else(|| "Every group".to_string()),
            ),
            meta("Organization", &s.ghes.organization),
            meta("Visibility", text(s.ghes.visibility)),
            meta("Interval", format!("{}s", s.resync_interval_seconds)),
        ];
        if !s.enabled {
            m.push(meta("Mirrors", "Disabled"));
        }
        if s.only_protected_branches {
            m.push(meta("Branches", "Protected only"));
        }
        if !s.gitlab.exclude.is_empty() {
            m.push(meta("Excluded", s.gitlab.exclude.len().to_string()));
        }
        m
    }

    fn columns() -> Columns {
        Columns {
            name: "Project",
            target: Some("Repository"),
            role: None,
            time: Some("Last success"),
        }
    }

    fn rows(&self) -> Vec<Row> {
        let Some(s) = &self.status else {
            return Vec::new();
        };
        let mirrors = s.mirrors.iter().map(|p| Row {
            name: p.project.clone(),
            target: Some(p.repository.clone()),
            role: None,
            tone: mirror_tone(p.last_update_status.as_deref()),
            detail: p
                .last_error
                .clone()
                .or_else(|| p.last_update_status.clone()),
            time: p.last_successful_update_at.clone(),
        });
        let failed = s.failed_projects.iter().map(|p| Row {
            name: p.project.clone(),
            target: None,
            role: None,
            tone: Tone::Danger,
            detail: Some(p.reason.clone()),
            time: None,
        });
        mirrors.chain(failed).collect()
    }

    fn spec(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }
}

impl View for ActionsSync {
    const KIND: Kind = Kind::ActionsSync;

    fn target(&self) -> String {
        let mut orgs: Vec<&str> = self
            .spec
            .repositories
            .iter()
            .filter_map(|r| r.destination().split('/').next())
            .collect();
        orgs.sort_unstable();
        orgs.dedup();
        orgs.join(", ")
    }

    fn conditions(&self) -> &[Condition] {
        self.status.as_ref().map_or(&[], |s| &s.conditions)
    }

    fn last_sync_time(&self) -> Option<&Time> {
        self.status.as_ref()?.last_sync_time.as_ref()
    }

    fn observed_generation(&self) -> Option<i64> {
        self.status.as_ref()?.observed_generation
    }

    fn counts(&self) -> Vec<Count> {
        let s = self.status.clone().unwrap_or_default();
        vec![
            alarm("Repositories", self.spec.repositories.len(), Tone::Ok),
            count("Synced", s.synced),
            alarm("Failed", s.failed_repositories.len(), Tone::Danger),
        ]
        .into_iter()
        .map(|c| Count {
            tone: c.tone.filter(|t| *t != Tone::Ok),
            ..c
        })
        .collect()
    }

    fn settings(&self) -> Vec<Meta> {
        let s = &self.spec;
        vec![
            meta("Visibility", text(s.visibility)),
            meta("Interval", format!("{}s", s.resync_interval_seconds)),
            meta(
                "Create organizations",
                if s.create_organizations { "Yes" } else { "No" },
            ),
            meta(
                "Create repositories",
                if s.create_repositories { "Yes" } else { "No" },
            ),
        ]
    }

    fn columns() -> Columns {
        Columns {
            name: "Source",
            target: Some("Repository"),
            role: None,
            time: Some("Last update"),
        }
    }

    fn rows(&self) -> Vec<Row> {
        let status = self.status.clone().unwrap_or_default();
        self.spec
            .repositories
            .iter()
            .map(|r| {
                let destination = r.destination();
                let failed = status
                    .failed_repositories
                    .iter()
                    .find(|f| f.repository == destination || f.repository == r.name);
                let synced = status.repositories.iter().find(|s| s.source == r.name);
                let (tone, detail, time) = match (failed, synced) {
                    (Some(f), _) => (Tone::Danger, Some(f.reason.clone()), None),
                    (None, Some(s)) => (
                        Tone::Ok,
                        Some(s.default_branch.as_ref().map_or_else(
                            || format!("{} refs", s.refs),
                            |b| format!("{} refs, default {b}", s.refs),
                        )),
                        s.last_update_time.as_ref().map(time),
                    ),
                    (None, None) => (Tone::Idle, Some(NOT_SYNCED.to_string()), None),
                };
                Row {
                    name: r.name.clone(),
                    target: Some(destination.to_string()),
                    role: None,
                    tone,
                    detail,
                    time,
                }
            })
            .collect()
    }

    fn spec(&self) -> serde_json::Value {
        serde_json::to_value(&self.spec).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn team(status: &serde_json::Value) -> Team {
        serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Team",
            "metadata": {"name": "platform", "generation": 2},
            "spec": {"organization": "acme", "maintainers": ["alice"], "members": ["bob", "carol", "dave"]},
            "status": status,
        }))
        .unwrap()
    }

    fn ready_condition(status: &str, reason: &str) -> serde_json::Value {
        json!({"type": "Ready", "status": status, "reason": reason, "message": "m",
               "lastTransitionTime": "2026-12-18T00:00:00Z"})
    }

    #[test]
    fn state_comes_from_the_ready_condition() {
        let t = team(&json!({}));
        assert_eq!(summary(&t, &Entry::default()).state, State::Pending);
        let t = team(&json!({"conditions": [ready_condition("True", "Synced")]}));
        assert_eq!(summary(&t, &Entry::default()).state, State::Ready);
        let t = team(&json!({"conditions": [ready_condition("True", WAITING_FOR_USERS)]}));
        assert_eq!(summary(&t, &Entry::default()).state, State::Waiting);
        let t = team(&json!({"conditions": [ready_condition("False", "NotFound")]}));
        let s = summary(&t, &Entry::default());
        assert_eq!(s.state, State::Failed);
        assert_eq!(s.reason.as_deref(), Some("NotFound"));
        assert_eq!(s.generation, Some(2));
    }

    #[test]
    fn team_rows_put_problems_first_and_honor_the_search() {
        let t = team(&json!({
            "lastSyncTime": "2026-12-18T00:00:00Z",
            "failedUsers": [{"login": "Carol", "reason": "not a member"}],
            "waitingUsers": [{"login": "dave", "reason": "no account"}],
            "pendingInvitations": ["bob"],
            "conditions": [ready_condition("False", "UsersNotApplied")],
        }));
        let d = detail(&t, &Entry::default(), &Search::All, 100);
        let names: Vec<_> = d.rows.iter().map(|r| (r.name.as_str(), r.tone)).collect();
        assert_eq!(
            names,
            [
                ("carol", Tone::Danger),
                ("bob", Tone::Warn),
                ("dave", Tone::Warn),
                ("alice", Tone::Ok)
            ]
        );
        assert_eq!(d.rows_total, 4);
        let failed = d
            .summary
            .counts
            .iter()
            .find(|c| c.label == "Failed")
            .unwrap();
        assert_eq!((failed.value, failed.tone), (1, Some(Tone::Danger)));

        let d = detail(
            &t,
            &Entry::default(),
            &Search::parse(Some("maint")).unwrap(),
            100,
        );
        assert_eq!(d.rows_matched, 1);
        let d = detail(&t, &Entry::default(), &Search::All, 2);
        assert_eq!((d.rows.len(), d.rows_matched), (2, 4));
    }

    #[test]
    fn unsynced_users_are_idle() {
        let d = detail(&team(&json!({})), &Entry::default(), &Search::All, 10);
        assert!(d.rows.iter().all(|r| r.tone == Tone::Idle));
    }

    #[test]
    fn push_mirror_rows_follow_gitlab_status() {
        let m: PushMirror = serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "PushMirror",
            "metadata": {"name": "platform"},
            "spec": {"gitlab": {"group": "platform"}, "ghes": {"organization": "acme"}},
            "status": {
                "projects": 3, "mirrored": 2, "pushFailed": 1,
                "mirrors": [
                    {"project": "platform/a", "projectId": 1, "mirrorId": 1, "repository": "a", "lastUpdateStatus": "finished"},
                    {"project": "platform/b", "projectId": 2, "mirrorId": 2, "repository": "b", "lastUpdateStatus": "failed", "lastError": "denied"}
                ],
                "failedProjects": [{"project": "platform/c", "reason": "name taken"}]
            }
        }))
        .unwrap();
        assert_eq!(m.target(), "platform → acme");
        let d = detail(&m, &Entry::default(), &Search::All, 10);
        let rows: Vec<_> = d
            .rows
            .iter()
            .map(|r| (r.name.as_str(), r.tone, r.detail.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("platform/b", Tone::Danger, Some("denied")),
                ("platform/c", Tone::Danger, Some("name taken")),
                ("platform/a", Tone::Ok, Some("finished")),
            ]
        );
        assert_eq!(mirror_tone(Some("started")), Tone::Running);
        assert_eq!(mirror_tone(None), Tone::Idle);
    }

    #[test]
    fn actions_sync_rows_cover_every_spec_repository() {
        let a: ActionsSync = serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "ActionsSync",
            "metadata": {"name": "actions"},
            "spec": {"repositories": [
                {"name": "actions/checkout"},
                {"name": "actions/cache", "destination": "mirror/cache"},
                {"name": "actions/setup-go"}
            ]},
            "status": {
                "synced": 1, "failed": 1,
                "repositories": [{"source": "actions/checkout", "repository": "actions/checkout", "refs": 12, "defaultBranch": "main"}],
                "failedRepositories": [{"repository": "mirror/cache", "reason": "exists"}]
            }
        }))
        .unwrap();
        assert_eq!(a.target(), "actions, mirror");
        let d = detail(&a, &Entry::default(), &Search::All, 10);
        let rows: Vec<_> = d.rows.iter().map(|r| (r.name.as_str(), r.tone)).collect();
        assert_eq!(
            rows,
            [
                ("actions/cache", Tone::Danger),
                ("actions/setup-go", Tone::Idle),
                ("actions/checkout", Tone::Ok),
            ]
        );
        assert_eq!(d.rows[2].detail.as_deref(), Some("12 refs, default main"));
        assert!(d.summary.counts.iter().all(|c| c.tone != Some(Tone::Ok)));
    }

    fn named_team(name: &str, org: &str, parent: Option<&str>, slug: Option<&str>) -> Arc<Team> {
        Arc::new(
            serde_json::from_value(json!({
                "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Team",
                "metadata": {"name": name},
                "spec": {"organization": org, "parentTeam": parent},
                "status": slug.map_or_else(|| json!({}), |s| json!({"slug": s})),
            }))
            .unwrap(),
        )
    }

    #[test]
    fn team_paths_follow_parent_teams_across_resources() {
        let teams = vec![
            named_team("eng", "acme", None, Some("engineering")),
            named_team("platform", "acme", Some("engineering"), None),
            named_team("sre", "acme", Some("platform"), None),
            named_team("data", "acme", Some("unmanaged"), None),
            named_team("other-eng", "globex", Some("engineering"), None),
            named_team("loop-a", "acme", Some("loop-b"), None),
            named_team("loop-b", "acme", Some("loop-a"), None),
        ];
        let paths = team_paths(&teams);
        let sre = &paths["sre"];
        let chain: Vec<_> = sre
            .ancestors
            .iter()
            .map(|a| (a.slug.as_str(), a.resource.as_deref()))
            .collect();
        assert_eq!(
            chain,
            [("engineering", Some("eng")), ("platform", Some("platform"))]
        );
        assert_eq!(paths["eng"].slug, "engineering");
        assert_eq!(
            paths["eng"].children,
            [TeamNode {
                slug: "platform".into(),
                resource: Some("platform".into())
            }]
        );
        assert_eq!(
            paths["data"].ancestors,
            [TeamNode {
                slug: "unmanaged".into(),
                resource: None
            }]
        );
        assert_eq!(paths["other-eng"].ancestors[0].resource, None);
        assert_eq!(paths["loop-a"].ancestors.len(), 1);
    }

    #[test]
    fn organization_meta_lists_role_grants() {
        let o: Organization = serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "Organization",
            "metadata": {"name": "acme", "deletionTimestamp": "2026-12-18T00:00:00Z"},
            "spec": {"organization": "acme", "owners": ["alice"],
                     "organizationRoles": [{"role": "security_manager", "users": ["bob"], "teams": ["sec"]}]}
        }))
        .unwrap();
        let d = detail(&o, &Entry::default(), &Search::All, 10);
        assert_eq!(d.summary.state, State::Deleting);
        assert!(
            d.meta
                .iter()
                .any(|m| m.value == "security_manager to bob, team sec")
        );
    }
}
