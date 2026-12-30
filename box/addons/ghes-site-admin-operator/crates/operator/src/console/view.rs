//! Turns the custom resources into the summaries and tables the console
//! shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::ResourceExt as _;
use serde::Serialize;
use utoipa::ToSchema;

use super::activity::{Entry, Phase};
use super::migration::{self, Level, Migration, Stage};
use super::search::Search;
use super::{Kind, Settings};
use crate::controller::READY;
use crate::crd::{
    ActionsSync, Organization, ProjectIssue, ProjectMirror, PushMirror, Team, UserIssue,
};
use crate::github;
use crate::sync::ci::{self, Files, Found};
use crate::sync::push_mirror::{Excluded, OnGhes, exclusion};
use crate::sync::team::slugify;

const WAITING_FOR_USERS: &str = "WaitingForUsers";
const MAX_TEAM_DEPTH: usize = 16;
const NO_ACCOUNT: &str = "NotFound";
const NOT_SYNCED: &str = "Not synced yet";

/// Web addresses of the systems the resources point at.
#[derive(Clone, Debug)]
pub struct Links {
    ghes: String,
    gitlab: Option<String>,
    actions_source: String,
}

impl Links {
    pub fn new(s: &Settings) -> Self {
        let trim = |url: &str| url.trim_end_matches('/').to_string();
        Self {
            ghes: github::web_root(&s.ghes_url),
            gitlab: s.gitlab_url.as_deref().map(trim),
            actions_source: trim(&s.actions_source_url),
        }
    }

    fn ghes(&self, path: &str) -> String {
        format!("{}/{path}", self.ghes)
    }

    pub fn gitlab(&self, path: &str) -> Option<String> {
        self.gitlab.as_ref().map(|root| format!("{root}/{path}"))
    }

    fn actions_source(&self, path: &str) -> String {
        format!("{}/{path}", self.actions_source)
    }
}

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
    /// Push mirrors only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration: Option<Migration>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub label: &'static str,
    pub value: String,
    /// The page the value names, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The repository on GHES that `name` is pushed or copied into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub tone: Tone,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// `PushMirror` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<Stage>,
    /// The CI/CD files of `name`, unset until read. `PushMirror` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ci: Option<CiFiles>,
    /// The CI/CD files of `target`, unset until read. `PushMirror` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_ci: Option<CiFiles>,
}

/// The CI/CD files in the default branch of a project or repository.
#[derive(Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CiFiles {
    /// The path of the GitLab CI file, unset without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gitlab_ci: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gitlab_ci_url: Option<String>,
    /// The names of the GitHub Actions workflow files.
    pub workflows: Vec<String>,
    /// The workflow file, or the directory when there are several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflows_url: Option<String>,
}

/// A page of a repository. Percent-encodes the segments of `path`.
fn page(repo: &str, at: &str, path: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(&format!("{repo}/{at}")).ok()?;
    url.path_segments_mut().ok()?.extend(path.split('/'));
    Some(url.into())
}

/// Where a GitLab CI/CD configuration outside the repository lives: a URL, or
/// `<file>@<project>` with an optional `:<ref>`.
fn external_ci(links: &Links, path: &str) -> Option<String> {
    if path.contains("://") {
        let web = path.starts_with("https://") || path.starts_with("http://");
        return web.then(|| path.to_string());
    }
    let (file, project) = path.split_once('@')?;
    let (project, branch) = project.split_once(':').unwrap_or((project, "HEAD"));
    page(
        &links.gitlab(project)?,
        "-/blob",
        &format!("{branch}/{file}"),
    )
}

/// `repo` is the web page of the repository. `blob` and `tree` are the paths
/// under it that show a file and a directory of the default branch.
fn ci_files(links: &Links, found: &Found, repo: Option<&str>, blob: &str, tree: &str) -> CiFiles {
    let Files {
        gitlab_ci,
        workflows,
    } = found.files.clone();
    let gitlab_ci_url = gitlab_ci.as_deref().and_then(|path| {
        if ci::is_external(path) {
            external_ci(links, path)
        } else {
            page(repo?, blob, path)
        }
    });
    let workflows_url = repo.and_then(|repo| match workflows.as_slice() {
        [] => None,
        [only] => page(repo, blob, &format!("{}/{only}", ci::WORKFLOWS)),
        _ => page(repo, tree, ci::WORKFLOWS),
    });
    CiFiles {
        gitlab_ci,
        gitlab_ci_url,
        workflows,
        workflows_url,
    }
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
    /// The GitLab group the rows come from. Push mirrors only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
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
    fn migration(&self, _entry: &Entry) -> Option<Migration> {
        None
    }
    fn settings(&self, links: &Links) -> Vec<Meta>;
    fn columns() -> Columns;
    fn rows(&self, entry: &Entry, links: &Links) -> Vec<Row>;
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
        url: None,
    }
}

fn linked(label: &'static str, value: &str, url: Option<String>) -> Meta {
    Meta {
        url,
        ..meta(label, value)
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
        migration: r.migration(entry),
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

/// Which rows of a resource to return.
#[derive(Default)]
pub struct Filter {
    pub search: Search,
    /// Only projects of this GitLab group. Push mirrors only.
    pub group: Option<String>,
    /// Only projects at this stage. Push mirrors only.
    pub stage: Option<Stage>,
    pub limit: usize,
}

pub fn detail<R: View>(r: &R, entry: &Entry, links: &Links, filter: &Filter) -> Detail {
    let mut rows = r.rows(entry, links);
    let rows_total = rows.len();
    let summary = summary(r, entry);
    let level = summary.migration.as_ref().map(|m| {
        let flat = filter.stage.is_some() || !matches!(filter.search, Search::All);
        migration::drill(&mut rows, &m.root, filter.group.as_deref(), flat, links)
    });
    rows.retain(|row| filter.stage.is_none() || row.stage == filter.stage);
    rows.retain(|row| {
        filter.search.matches([
            row.name.as_str(),
            row.target.as_deref().unwrap_or_default(),
            row.role.as_deref().unwrap_or_default(),
            row.detail.as_deref().unwrap_or_default(),
        ])
    });
    rows.sort_by(|a, b| {
        (a.tone, a.stage, a.name.as_str()).cmp(&(b.tone, b.stage, b.name.as_str()))
    });
    let rows_matched = rows.len();
    rows.truncate(filter.limit);
    Detail {
        summary,
        meta: r.settings(links),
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
        level,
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

/// Whether the last pass found an account for the login. A suspended one
/// counts.
fn has_account(u: &Users<'_>, login: &str) -> bool {
    !u.waiting
        .iter()
        .any(|i| i.reason == NO_ACCOUNT && i.login.eq_ignore_ascii_case(login))
}

/// One row per login in the spec, with what the last pass found for it.
/// Logins with an account link to their profile.
fn user_rows(groups: &[(&str, &[String])], synced: Option<&Users<'_>>, links: &Links) -> Vec<Row> {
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
                url: synced
                    .filter(|u| has_account(u, login))
                    .map(|_| links.ghes(login)),
                target: None,
                target_url: None,
                role: Some(role.to_string()),
                tone,
                detail,
                time: None,
                stage: None,
                ci: None,
                target_ci: None,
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

    fn settings(&self, links: &Links) -> Vec<Meta> {
        let mut m = vec![
            linked(
                "Organization",
                &self.spec.organization,
                Some(links.ghes(&self.spec.organization)),
            ),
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

    fn rows(&self, _entry: &Entry, links: &Links) -> Vec<Row> {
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
            links,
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

    fn settings(&self, links: &Links) -> Vec<Meta> {
        let mut m = vec![linked(
            "Organization",
            &self.spec.organization,
            Some(links.ghes(&self.spec.organization)),
        )];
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

    fn rows(&self, _entry: &Entry, links: &Links) -> Vec<Row> {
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
            links,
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

/// One source project of a `PushMirror`.
struct Project<'a> {
    path: &'a str,
    /// Unset while GHES holds no copy.
    repository: Option<&'a str>,
    stage: Stage,
    tone: Tone,
    detail: Option<String>,
    time: Option<String>,
}

fn mirrored<'a>(m: &PushMirror, p: &'a ProjectMirror, issue: Option<&ProjectIssue>) -> Project<'a> {
    let status = p.last_update_status.as_deref();
    let tone = mirror_tone(status);
    let (stage, tone) = if issue.is_some() || tone == Tone::Danger {
        (Stage::Failed, Tone::Danger)
    } else if p.last_successful_update_at.is_none() && tone != Tone::Ok {
        (Stage::Pending, tone)
    } else if m.spec.enabled {
        (Stage::Synced, tone)
    } else {
        (Stage::Paused, Tone::Idle)
    };
    Project {
        path: &p.project,
        repository: Some(&p.repository),
        stage,
        tone,
        detail: issue
            .map(|i| i.reason.clone())
            .or_else(|| p.last_error.clone())
            .or_else(|| p.last_update_status.clone()),
        time: p.last_successful_update_at.clone(),
    }
}

fn left_out<'a>(m: &PushMirror, e: &'a Excluded) -> Project<'a> {
    let mut detail = exclusion(&m.spec.gitlab.exclude, &e.project).map_or_else(
        || "Excluded".to_string(),
        |entry| format!("Excluded by {entry}"),
    );
    let (stage, repository, time) = match &e.on_ghes {
        OnGhes::Present { pushed_at } => {
            detail.push_str(", exists on GHES");
            (
                Stage::Migrated,
                Some(e.repository.as_str()),
                pushed_at.clone(),
            )
        }
        OnGhes::Missing => (Stage::Excluded, None, None),
        OnGhes::Taken => {
            detail.push_str(", the GHES repository of this name belongs to another project");
            (Stage::Excluded, None, None)
        }
        OnGhes::Unknown => {
            detail.push_str(", GHES could not be checked");
            (Stage::Excluded, None, None)
        }
    };
    Project {
        path: &e.project,
        repository,
        stage,
        tone: Tone::Idle,
        detail: Some(detail),
        time,
    }
}

/// Every source project once. A failure wins over the mirror a project still
/// has and over its exclusion.
fn projects<'a>(m: &'a PushMirror, entry: &'a Entry) -> Vec<Project<'a>> {
    let status = m.status.as_ref();
    let mirrors = status.map_or(&[][..], |s| &s.mirrors);
    let issues = status.map_or(&[][..], |s| &s.failed_projects);
    let known: HashSet<&str> = mirrors.iter().map(|p| p.project.as_str()).collect();
    let failed: HashMap<&str, &ProjectIssue> =
        issues.iter().map(|i| (i.project.as_str(), i)).collect();
    let with_mirror = mirrors
        .iter()
        .map(|p| mirrored(m, p, failed.get(p.project.as_str()).copied()));
    let without_mirror = issues
        .iter()
        .filter(|i| !known.contains(i.project.as_str()))
        .map(|i| Project {
            path: &i.project,
            repository: None,
            stage: Stage::Failed,
            tone: Tone::Danger,
            detail: Some(i.reason.clone()),
            time: None,
        });
    let excluded = entry
        .excluded
        .iter()
        .flat_map(|e| e.iter())
        .filter(|e| !known.contains(e.project.as_str()) && !failed.contains_key(e.project.as_str()))
        .map(|e| left_out(m, e));
    with_mirror.chain(without_mirror).chain(excluded).collect()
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

    fn migration(&self, entry: &Entry) -> Option<Migration> {
        Some(Migration {
            root: self.spec.gitlab.group.clone().unwrap_or_default(),
            organization: self.spec.ghes.organization.clone(),
            stages: projects(self, entry).iter().map(|p| p.stage).collect(),
            complete: entry.excluded.is_some(),
        })
    }

    fn settings(&self, links: &Links) -> Vec<Meta> {
        let s = &self.spec;
        let mut m = vec![
            s.gitlab.group.as_deref().map_or_else(
                || meta("Source", "Every group"),
                |g| linked("Source", g, links.gitlab(g)),
            ),
            linked(
                "Organization",
                &s.ghes.organization,
                Some(links.ghes(&s.ghes.organization)),
            ),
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
            m.push(meta("Exclude rules", s.gitlab.exclude.len().to_string()));
        }
        m
    }

    fn columns() -> Columns {
        Columns {
            name: "GitLab project",
            target: Some("GHES repository"),
            role: None,
            time: Some("Last push"),
        }
    }

    fn rows(&self, entry: &Entry, links: &Links) -> Vec<Row> {
        let org = &self.spec.ghes.organization;
        projects(self, entry)
            .into_iter()
            .map(|p| {
                let target = p.repository.map(|r| format!("{org}/{r}"));
                let ci = entry.ci.get(p.path);
                let url = links.gitlab(p.path);
                let target_url = target.as_deref().map(|t| links.ghes(t));
                let source_ci = ci.and_then(|c| c.gitlab.as_ref()).map(|found| {
                    ci_files(links, found, url.as_deref(), "-/blob/HEAD", "-/tree/HEAD")
                });
                let target_ci = ci.and_then(|c| c.ghes.as_ref()).map(|found| {
                    ci_files(
                        links,
                        found,
                        target_url.as_deref(),
                        "blob/HEAD",
                        "tree/HEAD",
                    )
                });
                Row {
                    name: p.path.to_string(),
                    url,
                    target_url,
                    target,
                    role: None,
                    tone: p.tone,
                    detail: p.detail,
                    time: p.time,
                    stage: Some(p.stage),
                    ci: source_ci,
                    target_ci,
                }
            })
            .collect()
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

    fn settings(&self, _links: &Links) -> Vec<Meta> {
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
            target: Some("GHES repository"),
            role: None,
            time: Some("Last update"),
        }
    }

    fn rows(&self, _entry: &Entry, links: &Links) -> Vec<Row> {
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
                    url: Some(links.actions_source(&r.name)),
                    target: Some(destination.to_string()),
                    target_url: Some(links.ghes(destination)),
                    role: None,
                    tone,
                    detail,
                    time,
                    stage: None,
                    ci: None,
                    target_ci: None,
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

    fn all(limit: usize) -> Filter {
        Filter {
            limit,
            ..Filter::default()
        }
    }

    fn links() -> Links {
        Links::new(&Settings {
            ghes_url: "https://github.example.com/api/v3/".into(),
            gitlab_url: Some("https://gitlab.example.com/".into()),
            actions_source_url: "https://github.com".into(),
            manual_sync: true,
        })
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
            "waitingUsers": [{"login": "Dave", "reason": "NotFound"}],
            "pendingInvitations": ["bob"],
            "conditions": [ready_condition("False", "UsersNotApplied")],
        }));
        let d = detail(&t, &Entry::default(), &links(), &all(100));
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
        let profiles: Vec<_> = d.rows.iter().map(|r| r.url.as_deref()).collect();
        assert_eq!(
            profiles,
            [
                Some("https://github.example.com/carol"),
                Some("https://github.example.com/bob"),
                None,
                Some("https://github.example.com/alice")
            ]
        );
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
            &links(),
            &Filter {
                search: Search::parse(Some("maint")).unwrap(),
                ..all(100)
            },
        );
        assert_eq!(d.rows_matched, 1);
        let d = detail(&t, &Entry::default(), &links(), &all(2));
        assert_eq!((d.rows.len(), d.rows_matched), (2, 4));
    }

    #[test]
    fn unsynced_users_are_idle() {
        let d = detail(&team(&json!({})), &Entry::default(), &links(), &all(10));
        assert!(
            d.rows
                .iter()
                .all(|r| r.tone == Tone::Idle && r.url.is_none())
        );
    }

    fn push_mirror(enabled: bool) -> PushMirror {
        serde_json::from_value(json!({
            "apiVersion": "ghes-site-admin-operator.sh/v1alpha1", "kind": "PushMirror",
            "metadata": {"name": "platform"},
            "spec": {"gitlab": {"group": "platform", "exclude": ["platform/old"]},
                     "ghes": {"organization": "acme"}, "enabled": enabled},
            "status": {
                "projects": 5, "mirrored": 4, "pushFailed": 1,
                "mirrors": [
                    {"project": "platform/a", "projectId": 1, "mirrorId": 1, "repository": "a", "lastUpdateStatus": "finished"},
                    {"project": "platform/b", "projectId": 2, "mirrorId": 2, "repository": "b", "lastUpdateStatus": "failed", "lastError": "denied"},
                    {"project": "platform/new", "projectId": 3, "mirrorId": 3, "repository": "new", "lastUpdateStatus": "started"},
                    {"project": "platform/old/stuck", "projectId": 4, "mirrorId": 4, "repository": "stuck", "lastUpdateStatus": "finished"}
                ],
                "failedProjects": [
                    {"project": "platform/c", "reason": "name taken"},
                    {"project": "platform/old/stuck", "reason": "could not remove"}
                ]
            }
        }))
        .unwrap()
    }

    fn found(gitlab_ci: Option<&str>, workflows: &[&str]) -> Found {
        let files = ci::Files {
            gitlab_ci: gitlab_ci.map(str::to_string),
            workflows: workflows.iter().map(|w| (*w).to_string()).collect(),
        };
        Found::new(files, None)
    }

    fn after_a_pass() -> Entry {
        let excluded = |project: &str, on_ghes| Excluded {
            project: project.into(),
            repository: project.rsplit('/').next().unwrap().into(),
            on_ghes,
        };
        Entry {
            excluded: Some(
                [
                    excluded(
                        "platform/old/done",
                        OnGhes::Present {
                            pushed_at: Some("2026-12-01T00:00:00Z".into()),
                        },
                    ),
                    excluded("platform/old/never", OnGhes::Missing),
                    excluded("platform/old/stuck", OnGhes::Unknown),
                    excluded("platform/lost", OnGhes::Unknown),
                ]
                .into(),
            ),
            ci: Arc::new(
                [(
                    "platform/a".to_string(),
                    ci::Sides {
                        gitlab: Some(found(Some(".gitlab-ci.yml"), &[])),
                        ghes: Some(found(None, &["ci.yml", "release.yml"])),
                    },
                )]
                .into(),
            ),
            ..Entry::default()
        }
    }

    #[test]
    fn ci_files_link_to_where_they_live() {
        let repo = "https://gitlab.example.com/platform/a";
        let of = |gitlab_ci, workflows: &[&str]| {
            let found = found(gitlab_ci, workflows);
            ci_files(&links(), &found, Some(repo), "-/blob/HEAD", "-/tree/HEAD")
        };
        let url = |path| of(Some(path), &[]).gitlab_ci_url;
        assert_eq!(
            url("ci/a #1.yml").unwrap(),
            format!("{repo}/-/blob/HEAD/ci/a%20%231.yml")
        );
        assert_eq!(
            url("main.yml@platform/ci").unwrap(),
            "https://gitlab.example.com/platform/ci/-/blob/HEAD/main.yml"
        );
        assert_eq!(
            url("main.yml@platform/ci:v1").unwrap(),
            "https://gitlab.example.com/platform/ci/-/blob/v1/main.yml"
        );
        assert_eq!(
            url("https://ci.example.com/main.yml").unwrap(),
            "https://ci.example.com/main.yml"
        );
        assert_eq!(url("ftp://ci.example.com/main.yml"), None);
        assert_eq!(
            of(None, &["ci.yml"]).workflows_url.unwrap(),
            format!("{repo}/-/blob/HEAD/.github/workflows/ci.yml")
        );
    }

    #[test]
    fn push_mirror_projects_carry_their_stage_once() {
        let m = push_mirror(true);
        assert_eq!(m.target(), "platform → acme");
        let flat = Filter {
            search: Search::parse(Some("platform")).unwrap(),
            ..all(20)
        };
        let d = detail(&m, &after_a_pass(), &links(), &flat);
        let rows: Vec<_> = d
            .rows
            .iter()
            .map(|r| (r.name.as_str(), r.stage.unwrap(), r.detail.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("platform/b", Stage::Failed, Some("denied")),
                ("platform/c", Stage::Failed, Some("name taken")),
                (
                    "platform/old/stuck",
                    Stage::Failed,
                    Some("could not remove")
                ),
                ("platform/new", Stage::Pending, Some("started")),
                (
                    "platform/lost",
                    Stage::Excluded,
                    Some("Excluded, GHES could not be checked")
                ),
                (
                    "platform/old/never",
                    Stage::Excluded,
                    Some("Excluded by platform/old")
                ),
                (
                    "platform/old/done",
                    Stage::Migrated,
                    Some("Excluded by platform/old, exists on GHES")
                ),
                ("platform/a", Stage::Synced, Some("finished")),
            ]
        );
        let targets: Vec<_> = d.rows.iter().map(|r| r.target.as_deref()).collect();
        assert_eq!(targets[5], None);
        assert_eq!(targets[6], Some("acme/done"));
        let synced = &d.rows[7];
        let source = synced.ci.as_ref().unwrap();
        assert_eq!(
            source.gitlab_ci_url.as_deref(),
            Some("https://gitlab.example.com/platform/a/-/blob/HEAD/.gitlab-ci.yml")
        );
        assert_eq!(source.workflows_url, None);
        let copy = synced.target_ci.as_ref().unwrap();
        assert_eq!(copy.gitlab_ci_url, None);
        assert_eq!(
            copy.workflows_url.as_deref(),
            Some("https://github.example.com/acme/a/tree/HEAD/.github/workflows")
        );
        assert_eq!(d.rows[0].ci, None);
        assert_eq!(
            synced.url.as_deref(),
            Some("https://gitlab.example.com/platform/a")
        );
        assert_eq!(
            synced.target_url.as_deref(),
            Some("https://github.example.com/acme/a")
        );
        assert!(d.meta.iter().any(|m| m.label == "Source"
            && m.url.as_deref() == Some("https://gitlab.example.com/platform")));
        assert_eq!(mirror_tone(Some("started")), Tone::Running);
        assert_eq!(mirror_tone(None), Tone::Idle);
    }

    #[test]
    fn push_mirrors_drill_down_by_group_and_stage() {
        let m = push_mirror(true);
        let d = detail(&m, &after_a_pass(), &links(), &all(20));
        let level = d.level.unwrap();
        assert_eq!(level.groups.len(), 1);
        assert_eq!(level.groups[0].stages.migrated, 1);
        assert_eq!(d.rows.len(), 5);
        let migration = d.summary.migration.unwrap();
        assert!(migration.complete);
        assert_eq!(migration.stages, level.stages);

        let migrated = Filter {
            stage: Some(Stage::Migrated),
            ..all(20)
        };
        let d = detail(&m, &after_a_pass(), &links(), &migrated);
        assert_eq!(d.rows.len(), 1);
        assert_eq!(d.rows[0].name, "platform/old/done");

        let restarted = summary(&m, &Entry::default()).migration.unwrap();
        assert!(!restarted.complete);
        assert_eq!(restarted.stages.migrated, 0);
        let paused = summary(&push_mirror(false), &Entry::default());
        assert_eq!(paused.migration.unwrap().stages.paused, 1);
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
        let d = detail(&a, &Entry::default(), &links(), &all(10));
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
        assert_eq!(
            d.rows[0].url.as_deref(),
            Some("https://github.com/actions/cache")
        );
        assert_eq!(
            d.rows[0].target_url.as_deref(),
            Some("https://github.example.com/mirror/cache")
        );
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
        let d = detail(&o, &Entry::default(), &links(), &all(10));
        assert_eq!(d.summary.state, State::Deleting);
        assert!(
            d.meta
                .iter()
                .any(|m| m.value == "security_manager to bob, team sec")
        );
    }
}
