//! Copies action repositories into GHES the way the `actions-sync` tool
//! does: the organization and repository when missing, then every branch and
//! tag of the source, force-updated, then the source's default branch.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use k8s_openapi::jiff::Timestamp;

use super::Error;
use crate::crd::{
    ActionRepository, ActionVisibility, ActionsSyncSpec, ActionsSyncStatus, RepositoryIssue,
    SyncedRepository,
};
use crate::git::{self, Command, PushReport, SourceRefs, ZERO_OID};
use crate::github::{self, Viewer};

/// GHES rejects a push that changes `.github/workflows` without `workflow`.
const PUSH_SCOPES: [&str; 2] = ["repo", "workflow"];
const LISTED: usize = 3;

/// The source and GHES Git remotes, and the GHES token's user.
#[derive(Debug)]
pub struct Syncing {
    source: git::Remote,
    destination: git::Remote,
    viewer: Viewer,
}

impl Syncing {
    pub const fn new(source: git::Remote, destination: git::Remote, viewer: Viewer) -> Self {
        Self {
            source,
            destination,
            viewer,
        }
    }

    fn has_scope(&self, scope: &str) -> Option<bool> {
        self.viewer
            .scopes
            .as_ref()
            .map(|s| s.iter().any(|x| x == scope))
    }

    /// Scopes the GHES token lacks to push actions. Empty when its scopes
    /// are unknown, as for a fine-grained token.
    pub fn missing_scopes(&self) -> Vec<&'static str> {
        PUSH_SCOPES
            .into_iter()
            .filter(|s| self.has_scope(s) == Some(false))
            .collect()
    }

    /// Why the GHES token cannot create an organization, if it cannot.
    fn cannot_create_orgs(&self) -> Option<String> {
        if !self.viewer.site_admin {
            Some(format!(
                "the GHES token's user {} is not a site administrator who could create it",
                self.viewer.login
            ))
        } else if self.has_scope("site_admin") == Some(false) {
            Some("the GHES token lacks the site_admin scope to create it".into())
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub repositories: Vec<SyncedRepository>,
    pub failed: Vec<RepositoryIssue>,
    /// Repositories that match their source.
    pub synced: usize,
    pub organizations_created: usize,
    pub repositories_created: usize,
    pub refs_updated: usize,
}

/// Why one repository was not copied: a reason to report, or an error that
/// stops the pass.
enum Skip {
    Issue(String),
    Stop(Error),
}

impl From<github::Error> for Skip {
    fn from(e: github::Error) -> Self {
        if matches!(e.status(), Some(403 | 404 | 422)) {
            Self::Issue(e.to_string())
        } else {
            Self::Stop(e.into())
        }
    }
}

/// The updates that make `dest` hold every source ref. Refs only on the
/// destination stay, as with `actions-sync`.
fn plan(source: &BTreeMap<String, String>, dest: &BTreeMap<String, String>) -> Vec<Command> {
    source
        .iter()
        .filter(|(name, oid)| dest.get(*name) != Some(*oid))
        .map(|(name, oid)| Command {
            old: dest.get(name).cloned().unwrap_or_else(|| ZERO_OID.into()),
            new: oid.clone(),
            name: name.clone(),
        })
        .collect()
}

fn listing(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    let mut out = items
        .iter()
        .take(LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > LISTED {
        let _ = write!(out, " and {} more", items.len() - LISTED);
    }
    out
}

fn rejection(report: &PushReport) -> String {
    let mut out = format!(
        "GHES rejected {}",
        listing(
            report
                .rejected
                .iter()
                .map(|(name, reason)| format!("{name} ({reason})"))
        )
    );
    for e in &report.remote_errors {
        out.push_str(", ");
        out.push_str(e);
    }
    out
}

fn source_error(e: &git::Error) -> String {
    if matches!(e.status(), Some(401 | 403 | 404)) {
        format!("read the source: {e}, it does not exist or the source token cannot read it")
    } else {
        format!("read the source: {e}")
    }
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Destinations two entries share, lowercased. CEL rejects them in new
/// specs, and a spec stored before the CRD had the rule is checked here.
fn colliding(repositories: &[ActionRepository]) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for r in repositories {
        *seen
            .entry(r.destination().to_ascii_lowercase())
            .or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(k, _)| k)
        .collect()
}

struct Pass<'a> {
    s: &'a Syncing,
    gh: &'a github::Client,
    spec: &'a ActionsSyncSpec,
    now: Timestamp,
    /// Whether each organization seen in this pass can receive repositories.
    orgs: BTreeMap<String, Result<(), String>>,
    out: Outcome,
}

impl Pass<'_> {
    async fn create_org(&mut self, org: &str) -> Result<Result<(), String>, Skip> {
        if !self.spec.create_organizations {
            return Ok(Err(format!(
                "organization {org} does not exist and createOrganizations is false"
            )));
        }
        if let Some(reason) = self.s.cannot_create_orgs() {
            return Ok(Err(format!(
                "organization {org} does not exist, and {reason}"
            )));
        }
        match self.gh.create_org(org, &self.s.viewer.login).await {
            Ok(()) => {
                self.out.organizations_created += 1;
                Ok(Ok(()))
            }
            Err(e) => match Skip::from(e) {
                Skip::Issue(m) => Ok(Err(format!("create organization {org}: {m}"))),
                stop @ Skip::Stop(_) => Err(stop),
            },
        }
    }

    async fn ensure_org(&mut self, org: &str) -> Result<(), Skip> {
        let key = org.to_ascii_lowercase();
        if let Some(known) = self.orgs.get(&key) {
            return known.clone().map_err(Skip::Issue);
        }
        let known = if self.gh.org_exists(org).await? {
            Ok(())
        } else {
            self.create_org(org).await?
        };
        self.orgs.insert(key, known.clone());
        known.map_err(Skip::Issue)
    }

    /// Makes sure the repository exists and may receive pushes, and returns
    /// whether it was created. An existing repository is used only when this
    /// resource recorded it, it is empty, or the spec adopts existing
    /// repositories, so an unrelated repository with the same name is never
    /// overwritten.
    async fn ensure_repo(
        &mut self,
        org: &str,
        name: &str,
        source: &str,
        recorded: bool,
    ) -> Result<bool, Skip> {
        if self.gh.get_repo(org, name).await?.is_some() {
            if recorded
                || self.spec.adopt_existing_repositories
                || self.gh.is_empty_repo(org, name).await?
            {
                return Ok(false);
            }
            return Err(Skip::Issue(format!(
                "repository {org}/{name} already has content that this ActionsSync did not push, set adoptExistingRepositories to sync into it"
            )));
        }
        if !self.spec.create_repositories {
            return Err(Skip::Issue(format!(
                "repository {org}/{name} does not exist and createRepositories is false"
            )));
        }
        self.ensure_org(org).await?;
        let description = format!("Synced from {}/{source}", self.s.source.base());
        self.gh
            .create_org_repo(org, name, self.spec.visibility.as_str(), Some(&description))
            .await?;
        self.out.repositories_created += 1;
        Ok(true)
    }

    /// Pushes every source ref that differs on GHES, and returns how many.
    async fn copy(&self, source: &SourceRefs, dest: &str) -> Result<usize, String> {
        let adv = self
            .s
            .destination
            .receive_refs(dest)
            .await
            .map_err(|e| format!("read the GHES refs: {e}"))?;
        let commands = plan(&source.refs, &adv.refs);
        if commands.is_empty() {
            return Ok(0);
        }
        let wants: BTreeSet<&str> = commands.iter().map(|c| c.new.as_str()).collect();
        let haves: BTreeSet<&str> = adv.refs.values().map(String::as_str).collect();
        let pack = self
            .s
            .source
            .fetch(
                source,
                &wants.into_iter().collect::<Vec<_>>(),
                &haves.into_iter().collect::<Vec<_>>(),
                adv.has("ofs-delta"),
            )
            .await
            .map_err(|e| format!("fetch from the source: {e}"))?;
        let report = self
            .s
            .destination
            .push(&adv, &commands, pack)
            .await
            .map_err(|e| format!("push to GHES: {e}"))?;
        if report.rejected.is_empty() {
            Ok(commands.len())
        } else {
            Err(rejection(&report))
        }
    }

    /// Gives the GHES repository the source's default branch, which GHES
    /// would otherwise pick from the first push. Checked again only when the
    /// source's default branch changes.
    async fn default_branch(
        &self,
        org: &str,
        name: &str,
        want: Option<&str>,
        recorded: Option<&str>,
    ) -> Result<Option<String>, Skip> {
        let Some(want) = want else {
            return Ok(recorded.map(str::to_string));
        };
        if recorded == Some(want) {
            return Ok(Some(want.to_string()));
        }
        let Some(repo) = self.gh.get_repo(org, name).await? else {
            return Ok(None);
        };
        if repo.default_branch.as_deref() != Some(want) {
            match self.gh.set_default_branch(org, name, want).await {
                Ok(()) => {}
                Err(e) if matches!(e.status(), Some(404 | 409 | 422)) => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Some(want.to_string()))
    }

    /// Copies one repository. Once the repository is known to be this
    /// resource's, it is recorded even when a later step fails, so the next
    /// pass may push into it again.
    async fn repository(
        &mut self,
        r: &ActionRepository,
        prev: Option<&SyncedRepository>,
    ) -> Result<(SyncedRepository, Option<String>), Skip> {
        let dest = r.destination();
        let Some((org, name)) = dest.split_once('/') else {
            return Err(Skip::Issue(format!("{dest} is not owner/name")));
        };
        let source = self
            .s
            .source
            .ls_refs(&r.name)
            .await
            .map_err(|e| Skip::Issue(source_error(&e)))?;
        if source.refs.is_empty() {
            return Err(Skip::Issue("the source has no branches or tags".into()));
        }
        let created = self.ensure_repo(org, name, &r.name, prev.is_some()).await?;
        let mut entry = SyncedRepository {
            source: r.name.clone(),
            repository: dest.to_string(),
            refs: prev.map_or(0, |p| p.refs),
            default_branch: prev.and_then(|p| p.default_branch.clone()),
            last_update_time: prev.and_then(|p| p.last_update_time.clone()),
        };
        if created
            && self.spec.visibility == ActionVisibility::Internal
            && let Err(e) = self.gh.set_actions_access(org, name, "enterprise").await
        {
            return match Skip::from(e) {
                Skip::Issue(m) => Ok((
                    entry,
                    Some(format!("open the actions to the enterprise: {m}")),
                )),
                stop @ Skip::Stop(_) => Err(stop),
            };
        }
        match self.copy(&source, dest).await {
            Ok(updated) => {
                if updated > 0 {
                    entry.last_update_time = Some(Time(self.now));
                    self.out.refs_updated += updated;
                }
                entry.refs = count(source.refs.len());
            }
            Err(reason) => return Ok((entry, Some(reason))),
        }
        match self
            .default_branch(
                org,
                name,
                source.head.as_deref(),
                entry.default_branch.as_deref(),
            )
            .await
        {
            Ok(branch) => entry.default_branch = branch,
            Err(Skip::Issue(m)) => return Ok((entry, Some(m))),
            Err(stop) => return Err(stop),
        }
        Ok((entry, None))
    }
}

/// Copies every listed repository. A repository the source, Git, or GitHub
/// rejects is reported in the outcome and does not stop the others.
/// `claimed` maps lowercased destinations to the older `ActionsSync` that
/// copies into them, and those are skipped. Repositories dropped from the
/// spec leave the status and stay on GHES.
pub async fn apply(
    s: &Syncing,
    gh: &github::Client,
    spec: &ActionsSyncSpec,
    prev: &ActionsSyncStatus,
    claimed: &BTreeMap<String, String>,
    now: Timestamp,
) -> Result<Outcome, Error> {
    let recorded: BTreeMap<String, &SyncedRepository> = prev
        .repositories
        .iter()
        .map(|r| (r.repository.to_ascii_lowercase(), r))
        .collect();
    let clashes = colliding(&spec.repositories);
    let mut pass = Pass {
        s,
        gh,
        spec,
        now,
        orgs: BTreeMap::new(),
        out: Outcome::default(),
    };
    for r in &spec.repositories {
        let key = r.destination().to_ascii_lowercase();
        let failed = |reason: String| RepositoryIssue {
            repository: r.name.clone(),
            reason,
        };
        if clashes.contains(&key) {
            pass.out.failed.push(failed(format!(
                "another entry also copies into {}",
                r.destination()
            )));
            continue;
        }
        if let Some(owner) = claimed.get(&key) {
            pass.out.failed.push(failed(format!(
                "ActionsSync {owner} already copies into {}",
                r.destination()
            )));
            continue;
        }
        let prev_entry = recorded.get(&key).copied();
        match pass.repository(r, prev_entry).await {
            Ok((entry, None)) => {
                pass.out.synced += 1;
                pass.out.repositories.push(entry);
            }
            Ok((entry, Some(reason))) => {
                pass.out.repositories.push(entry);
                pass.out.failed.push(failed(reason));
            }
            Err(Skip::Issue(reason)) => {
                if let Some(p) = prev_entry {
                    pass.out.repositories.push(p.clone());
                }
                pass.out.failed.push(failed(reason));
            }
            Err(Skip::Stop(e)) => return Err(e),
        }
    }
    Ok(pass.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testing;
    use crate::github;
    use serde_json::{Value, json};
    use wiremock::matchers::{body_json, body_partial_json, body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const GH: &str = "/api/v3";
    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const T: &str = "3333333333333333333333333333333333333333";

    struct Env {
        server: MockServer,
        s: Syncing,
        gh: github::Client,
    }

    fn viewer(site_admin: bool, scopes: Option<&[&str]>) -> Viewer {
        Viewer {
            login: "site-admin".into(),
            site_admin,
            scopes: scopes.map(|s| s.iter().map(|x| (*x).to_string()).collect()),
        }
    }

    async fn env_as(viewer: Viewer) -> Env {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let remote = |url: String| {
            git::Remote::new(git::Config {
                url,
                username: "site-admin".into(),
                token: Some("t".into()),
                ca_file: None,
            })
            .unwrap()
        };
        let s = Syncing::new(
            remote(format!("{}/src", server.uri())),
            remote(server.uri()),
            viewer,
        );
        let gh = github::testing::client(&server.uri());
        Env { server, s, gh }
    }

    async fn env() -> Env {
        env_as(viewer(
            true,
            Some(&["admin:org", "repo", "workflow", "site_admin"]),
        ))
        .await
    }

    fn spec(extra: Value) -> ActionsSyncSpec {
        let mut base =
            json!({"repositories": [{"name": "actions/checkout", "destination": "acme/checkout"}]});
        if let (Value::Object(b), Value::Object(o)) = (&mut base, extra) {
            b.extend(o);
        }
        serde_json::from_value(base).unwrap()
    }

    fn now() -> Timestamp {
        Timestamp::from_second(1_000).unwrap()
    }

    async fn source(e: &Env, repo: &str, refs: &[(&str, &str)]) {
        Mock::given(method("GET"))
            .and(path(format!("/src/{repo}.git/info/refs")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(testing::v2_capabilities()))
            .mount(&e.server)
            .await;
        let mut lines = vec![format!("{A} HEAD symref-target:refs/heads/main\n")];
        lines.extend(refs.iter().map(|(n, o)| format!("{o} {n}\n")));
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        Mock::given(method("POST"))
            .and(path(format!("/src/{repo}.git/git-upload-pack")))
            .and(body_string_contains("command=ls-refs"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(testing::lines(&lines)))
            .mount(&e.server)
            .await;
    }

    async fn fetch(e: &Env, repo: &str, times: u64) {
        Mock::given(method("POST"))
            .and(path(format!("/src/{repo}.git/git-upload-pack")))
            .and(body_string_contains("command=fetch"))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(testing::fetch_response(b"PACK")),
            )
            .expect(times)
            .mount(&e.server)
            .await;
    }

    async fn dest(e: &Env, repo: &str, refs: &[(&str, &str)]) {
        Mock::given(method("GET"))
            .and(path(format!("/{repo}.git/info/refs")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(testing::advertisement(refs)))
            .mount(&e.server)
            .await;
    }

    async fn push(e: &Env, repo: &str, results: &[(&str, Option<&str>)], times: u64) {
        Mock::given(method("POST"))
            .and(path(format!("/{repo}.git/git-receive-pack")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(testing::report(results)))
            .expect(times)
            .mount(&e.server)
            .await;
    }

    async fn repo(e: &Env, name: &str, body: Option<Value>) {
        let resp = body.map_or_else(
            || ResponseTemplate::new(404),
            |b| ResponseTemplate::new(200).set_body_json(b),
        );
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/{name}")))
            .respond_with(resp)
            .mount(&e.server)
            .await;
    }

    async fn org(e: &Env, name: &str, exists: bool) {
        Mock::given(method("GET"))
            .and(path(format!("{GH}/orgs/{name}")))
            .respond_with(ResponseTemplate::new(if exists { 200 } else { 404 }))
            .mount(&e.server)
            .await;
    }

    fn recorded(dest: &str, branch: Option<&str>) -> SyncedRepository {
        SyncedRepository {
            source: "actions/checkout".into(),
            repository: dest.into(),
            refs: 2,
            default_branch: branch.map(str::to_string),
            last_update_time: None,
        }
    }

    fn status(repositories: Vec<SyncedRepository>) -> ActionsSyncStatus {
        ActionsSyncStatus {
            repositories,
            ..ActionsSyncStatus::default()
        }
    }

    async fn run(e: &Env, spec: &ActionsSyncSpec, prev: &ActionsSyncStatus) -> Outcome {
        apply(&e.s, &e.gh, spec, prev, &BTreeMap::new(), now())
            .await
            .unwrap()
    }

    #[test]
    fn plan_updates_only_what_differs() {
        let source: BTreeMap<String, String> = [
            ("refs/heads/main", A),
            ("refs/tags/v1", T),
            ("refs/tags/v2", B),
        ]
        .into_iter()
        .map(|(n, o)| (n.to_string(), o.to_string()))
        .collect();
        let dest: BTreeMap<String, String> = [
            ("refs/heads/main", B),
            ("refs/tags/v1", T),
            ("refs/heads/gone", A),
        ]
        .into_iter()
        .map(|(n, o)| (n.to_string(), o.to_string()))
        .collect();
        let p = plan(&source, &dest);
        assert_eq!(
            p,
            [
                Command {
                    old: B.into(),
                    new: A.into(),
                    name: "refs/heads/main".into()
                },
                Command {
                    old: ZERO_OID.into(),
                    new: B.into(),
                    name: "refs/tags/v2".into()
                }
            ]
        );
    }

    #[test]
    fn scopes_and_site_admin_gate_the_work() {
        let s = |v: Viewer| {
            crate::install_crypto_provider();
            let r = git::Remote::new(git::Config {
                url: "https://github.com".into(),
                username: "x".into(),
                token: None,
                ca_file: None,
            })
            .unwrap();
            Syncing::new(r.clone(), r, v)
        };
        assert_eq!(
            s(viewer(true, Some(&["repo"]))).missing_scopes(),
            ["workflow"]
        );
        assert_eq!(s(viewer(true, None)).missing_scopes(), Vec::<&str>::new());
        assert!(s(viewer(true, None)).cannot_create_orgs().is_none());
        let m = s(viewer(false, None)).cannot_create_orgs().unwrap();
        assert!(m.contains("not a site administrator"), "{m}");
        let m = s(viewer(true, Some(&["repo"])))
            .cannot_create_orgs()
            .unwrap();
        assert!(m.contains("site_admin scope"), "{m}");
    }

    #[test]
    fn messages_list_a_few_then_count() {
        let report = PushReport {
            rejected: (1..=5)
                .map(|i| (format!("refs/heads/b{i}"), "locked".to_string()))
                .collect(),
            remote_errors: vec!["remote: error: GH006".into()],
        };
        let m = rejection(&report);
        assert!(m.starts_with("GHES rejected refs/heads/b1 (locked)"), "{m}");
        assert!(m.contains("and 2 more, remote: error: GH006"), "{m}");
        let e = git::Error::Status {
            service: "ls-refs",
            repo: "a/b".into(),
            status: 404,
        };
        assert!(source_error(&e).contains("does not exist"));
    }

    #[tokio::test]
    async fn creates_the_organization_and_repository_then_pushes() {
        let e = env().await;
        source(
            &e,
            "actions/checkout",
            &[("refs/heads/main", A), ("refs/tags/v4", T)],
        )
        .await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/checkout")))
            .respond_with(ResponseTemplate::new(404))
            .up_to_n_times(1)
            .mount(&e.server)
            .await;
        repo(
            &e,
            "acme/checkout",
            Some(json!({"full_name": "acme/checkout", "default_branch": "v4-branch"})),
        )
        .await;
        org(&e, "acme", false).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/admin/organizations")))
            .and(body_json(json!({"login": "acme", "admin": "site-admin"})))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
            .expect(1)
            .mount(&e.server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .and(body_partial_json(
                json!({"name": "checkout", "visibility": "public", "private": false}),
            ))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/checkout"})),
            )
            .expect(1)
            .mount(&e.server)
            .await;
        dest(&e, "acme/checkout", &[]).await;
        fetch(&e, "actions/checkout", 1).await;
        push(
            &e,
            "acme/checkout",
            &[("refs/heads/main", None), ("refs/tags/v4", None)],
            1,
        )
        .await;
        Mock::given(method("PATCH"))
            .and(path(format!("{GH}/repos/acme/checkout")))
            .and(body_json(json!({"default_branch": "main"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&e.server)
            .await;

        let out = run(&e, &spec(json!({})), &ActionsSyncStatus::default()).await;
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(
            (out.organizations_created, out.repositories_created),
            (1, 1)
        );
        assert_eq!((out.synced, out.refs_updated), (1, 2));
        let r = &out.repositories[0];
        assert_eq!(r.repository, "acme/checkout");
        assert_eq!(r.refs, 2);
        assert_eq!(r.default_branch.as_deref(), Some("main"));
        assert_eq!(r.last_update_time, Some(Time(now())));
    }

    #[tokio::test]
    async fn an_unchanged_repository_needs_no_push() {
        let e = env().await;
        source(&e, "actions/checkout", &[("refs/heads/main", A)]).await;
        repo(
            &e,
            "acme/checkout",
            Some(json!({"full_name": "acme/checkout"})),
        )
        .await;
        dest(&e, "acme/checkout", &[("refs/heads/main", A)]).await;
        fetch(&e, "actions/checkout", 0).await;
        push(&e, "acme/checkout", &[], 0).await;

        let mut prev = recorded("acme/checkout", Some("main"));
        prev.last_update_time = Some(Time(Timestamp::from_second(5).unwrap()));
        let out = run(&e, &spec(json!({})), &status(vec![prev.clone()])).await;
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(out.refs_updated, 0);
        prev.refs = 1;
        assert_eq!(out.repositories, vec![prev]);
    }

    #[tokio::test]
    async fn never_pushes_into_an_unrelated_repository() {
        let e = env().await;
        source(&e, "actions/checkout", &[("refs/heads/main", A)]).await;
        repo(
            &e,
            "acme/checkout",
            Some(json!({"full_name": "acme/checkout", "default_branch": "main"})),
        )
        .await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/checkout/branches")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"name": "main"}])))
            .mount(&e.server)
            .await;
        dest(&e, "acme/checkout", &[("refs/heads/main", B)]).await;
        fetch(&e, "actions/checkout", 1).await;
        push(&e, "acme/checkout", &[("refs/heads/main", None)], 1).await;

        let out = run(&e, &spec(json!({})), &ActionsSyncStatus::default()).await;
        assert_eq!(out.repositories, Vec::<SyncedRepository>::new());
        assert!(
            out.failed[0].reason.contains("adoptExistingRepositories"),
            "{:?}",
            out.failed
        );

        let out = run(
            &e,
            &spec(json!({"adoptExistingRepositories": true})),
            &ActionsSyncStatus::default(),
        )
        .await;
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(out.refs_updated, 1);
        assert_eq!(out.repositories[0].default_branch.as_deref(), Some("main"));
    }

    #[tokio::test]
    async fn a_missing_organization_needs_a_site_admin() {
        let e = env_as(viewer(false, Some(&["admin:org", "repo", "workflow"]))).await;
        source(&e, "actions/checkout", &[("refs/heads/main", A)]).await;
        source(&e, "actions/cache", &[("refs/heads/main", A)]).await;
        repo(&e, "acme/checkout", None).await;
        repo(&e, "acme/cache", None).await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/orgs/acme")))
            .respond_with(ResponseTemplate::new(404))
            .expect(2)
            .mount(&e.server)
            .await;

        let s = spec(json!({"repositories": [
            {"name": "actions/checkout", "destination": "acme/checkout"},
            {"name": "actions/cache", "destination": "acme/cache"}
        ]}));
        let out = run(&e, &s, &ActionsSyncStatus::default()).await;
        assert_eq!(out.failed.len(), 2);
        assert!(
            out.failed[1].reason.contains("not a site administrator"),
            "{:?}",
            out.failed
        );

        let out = run(
            &e,
            &spec(json!({"createOrganizations": false})),
            &ActionsSyncStatus::default(),
        )
        .await;
        assert!(
            out.failed[0]
                .reason
                .contains("createOrganizations is false")
        );
        let out = run(
            &e,
            &spec(json!({"createRepositories": false})),
            &ActionsSyncStatus::default(),
        )
        .await;
        assert!(out.failed[0].reason.contains("createRepositories is false"));
    }

    #[tokio::test]
    async fn internal_repositories_open_their_actions_to_the_enterprise() {
        let e = env().await;
        source(&e, "actions/checkout", &[("refs/heads/main", A)]).await;
        repo(&e, "acme/checkout", None).await;
        org(&e, "acme", true).await;
        Mock::given(method("POST"))
            .and(path(format!("{GH}/orgs/acme/repos")))
            .and(body_partial_json(json!({"visibility": "internal"})))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(json!({"full_name": "acme/checkout"})),
            )
            .mount(&e.server)
            .await;
        Mock::given(method("PUT"))
            .and(path(format!(
                "{GH}/repos/acme/checkout/actions/permissions/access"
            )))
            .respond_with(
                ResponseTemplate::new(422).set_body_json(json!({"message": "not internal"})),
            )
            .expect(1)
            .mount(&e.server)
            .await;

        let out = run(
            &e,
            &spec(json!({"visibility": "Internal"})),
            &ActionsSyncStatus::default(),
        )
        .await;
        assert_eq!(out.repositories_created, 1);
        assert_eq!(out.repositories.len(), 1);
        assert!(
            out.failed[0].reason.contains("enterprise"),
            "{:?}",
            out.failed
        );
    }

    #[tokio::test]
    async fn rejected_refs_are_reported_and_the_repository_stays_recorded() {
        let e = env().await;
        source(
            &e,
            "actions/checkout",
            &[("refs/heads/main", A), ("refs/tags/v4", T)],
        )
        .await;
        repo(
            &e,
            "acme/checkout",
            Some(json!({"full_name": "acme/checkout"})),
        )
        .await;
        dest(&e, "acme/checkout", &[("refs/heads/main", B)]).await;
        fetch(&e, "actions/checkout", 1).await;
        push(
            &e,
            "acme/checkout",
            &[
                ("refs/heads/main", Some("protected branch hook declined")),
                ("refs/tags/v4", None),
            ],
            1,
        )
        .await;

        let prev = recorded("acme/checkout", Some("main"));
        let out = run(&e, &spec(json!({})), &status(vec![prev.clone()])).await;
        assert_eq!(out.repositories, vec![prev]);
        assert_eq!(out.synced, 0);
        assert!(
            out.failed[0].reason.contains("protected branch"),
            "{:?}",
            out.failed
        );
    }

    #[tokio::test]
    async fn a_missing_source_keeps_the_recorded_repository() {
        let e = env().await;
        Mock::given(method("GET"))
            .and(path("/src/actions/checkout.git/info/refs"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&e.server)
            .await;
        let prev = recorded("acme/checkout", Some("main"));
        let out = run(&e, &spec(json!({})), &status(vec![prev.clone()])).await;
        assert_eq!(out.repositories, vec![prev]);
        assert!(
            out.failed[0].reason.contains("does not exist"),
            "{:?}",
            out.failed
        );
    }

    #[tokio::test]
    async fn conflicts_and_shared_destinations_are_skipped() {
        let e = env().await;
        let s = spec(json!({"repositories": [
            {"name": "actions/checkout", "destination": "acme/checkout"},
            {"name": "acme/checkout"},
            {"name": "actions/cache", "destination": "acme/cache"}
        ]}));
        let claimed = BTreeMap::from([("acme/cache".to_string(), "older".to_string())]);
        let out = apply(
            &e.s,
            &e.gh,
            &s,
            &ActionsSyncStatus::default(),
            &claimed,
            now(),
        )
        .await
        .unwrap();
        let reasons: Vec<&str> = out.failed.iter().map(|f| f.reason.as_str()).collect();
        assert_eq!(
            reasons,
            [
                "another entry also copies into acme/checkout",
                "another entry also copies into acme/checkout",
                "ActionsSync older already copies into acme/cache"
            ]
        );
        assert_eq!(out.repositories, Vec::<SyncedRepository>::new());
    }

    #[tokio::test]
    async fn ghes_server_errors_stop_the_pass() {
        let e = env().await;
        source(&e, "actions/checkout", &[("refs/heads/main", A)]).await;
        Mock::given(method("GET"))
            .and(path(format!("{GH}/repos/acme/checkout")))
            .respond_with(ResponseTemplate::new(502))
            .mount(&e.server)
            .await;
        let err = apply(
            &e.s,
            &e.gh,
            &spec(json!({})),
            &ActionsSyncStatus::default(),
            &BTreeMap::new(),
            now(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason(), "GitHubError");
    }
}
