//! Makes one GitHub team match a `TeamSpec`: settings first, then
//! maintainers and members.

use super::{Error, Gate, failure, gate_new_login};
use crate::crd::{NotificationSetting, Privacy, TeamSpec, UserIssue};
use crate::github::{self, GhTeam, Role, TeamParams};
use crate::membership::{self, Actual, Change, Desired};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub team: GhTeam,
    pub created: bool,
    pub updated: bool,
    pub maintainers: usize,
    pub members: usize,
    pub pending: Vec<String>,
    pub waiting: Vec<UserIssue>,
    pub failed: Vec<UserIssue>,
    pub added: usize,
    pub removed: usize,
}

const fn privacy(p: Privacy) -> &'static str {
    match p {
        Privacy::Closed => "closed",
        Privacy::Secret => "secret",
    }
}

const fn notification(n: NotificationSetting) -> &'static str {
    match n {
        NotificationSetting::Enabled => "notifications_enabled",
        NotificationSetting::Disabled => "notifications_disabled",
    }
}

/// The slug GitHub derives from a team name, used as the first guess when
/// looking up a team this resource has not claimed yet.
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Every field to send on create. A missing parent is left out.
fn create_params(spec: &TeamSpec, name: &str, parent_id: Option<i64>) -> TeamParams {
    TeamParams {
        name: Some(name.to_string()),
        description: spec.description.clone(),
        privacy: Some(privacy(spec.privacy)),
        notification_setting: spec.notification_setting.map(notification),
        parent_team_id: parent_id.map(Some),
    }
}

/// Only the fields that differ from the team on GitHub.
fn update_params(spec: &TeamSpec, name: &str, parent_id: Option<i64>, team: &GhTeam) -> TeamParams {
    let mut p = TeamParams::default();
    if team.name != name {
        p.name = Some(name.to_string());
    }
    if let Some(d) = &spec.description
        && team.description.as_deref().unwrap_or_default() != d
    {
        p.description = Some(d.clone());
    }
    let want = privacy(spec.privacy);
    if team.privacy.as_deref() != Some(want) {
        p.privacy = Some(want);
    }
    if let Some(n) = spec.notification_setting.map(notification)
        && team.notification_setting.as_deref() != Some(n)
    {
        p.notification_setting = Some(n);
    }
    if team.parent.as_ref().map(|t| t.id) != parent_id {
        p.parent_team_id = Some(parent_id);
    }
    p
}

async fn find_team(
    gh: &github::Client,
    org: &str,
    name: &str,
    known_slug: Option<&str>,
) -> Result<Option<GhTeam>, github::Error> {
    if let Some(slug) = known_slug
        && let Some(t) = gh.get_team(org, slug).await?
    {
        return Ok(Some(t));
    }
    let guess = slugify(name);
    if !guess.is_empty()
        && known_slug != Some(guess.as_str())
        && let Some(t) = gh.get_team(org, &guess).await?
    {
        return Ok(Some(t));
    }
    gh.find_team_by_name(org, name).await
}

/// Creates or updates the team, then adds, re-roles, and removes logins
/// until the team matches the spec. A login without an account yet waits for
/// a later pass. A login GitHub rejects is reported in the outcome and does
/// not stop the others.
pub async fn apply(
    gh: &github::Client,
    spec: &TeamSpec,
    name: &str,
    known_slug: Option<&str>,
) -> Result<Outcome, Error> {
    let org = spec.organization.as_str();

    let parent_id = match &spec.parent_team {
        Some(p) => Some(
            gh.get_team(org, p)
                .await?
                .ok_or_else(|| Error::ParentNotFound(p.clone()))?
                .id,
        ),
        None => None,
    };

    let (team, created, updated) = match find_team(gh, org, name, known_slug).await? {
        None => (
            gh.create_team(org, &create_params(spec, name, parent_id))
                .await?,
            true,
            false,
        ),
        Some(team) => {
            let params = update_params(spec, name, parent_id, &team);
            if params.is_empty() {
                (team, false, false)
            } else {
                (gh.update_team(org, &team.slug, &params).await?, false, true)
            }
        }
    };
    let slug = team.slug.as_str();

    let mut actual = Actual::new(
        gh.list_members(org, slug, Role::Maintainer).await?,
        gh.list_members(org, slug, Role::Member).await?,
        gh.list_invitations(org, slug).await?,
    );
    let desired = Desired::from_spec(&spec.maintainers, &spec.members);

    let mut failed = Vec::new();
    let mut waiting = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for change in membership::plan(&desired, &actual) {
        match change {
            Change::Add { login, role } => {
                let known = actual.maintainers.contains(&login) || actual.members.contains(&login);
                if !known {
                    match gate_new_login(gh, org, &login, true).await? {
                        Gate::Ready => {}
                        Gate::Waiting(issue) => {
                            waiting.push(issue);
                            continue;
                        }
                        Gate::Failed(issue) => {
                            failed.push(issue);
                            continue;
                        }
                    }
                }
                match gh.set_membership(org, slug, &login, role).await {
                    Ok(m) => {
                        added += 1;
                        actual.maintainers.remove(&login);
                        actual.members.remove(&login);
                        if m.state == "pending" {
                            actual.pending.insert(login);
                        } else if m.role == Role::Maintainer.as_str() {
                            actual.maintainers.insert(login);
                        } else {
                            actual.members.insert(login);
                        }
                    }
                    Err(e) if e.is_user_scoped() => failed.push(failure(&login, &e)),
                    Err(e) => return Err(e.into()),
                }
            }
            Change::Remove { login } => match gh.remove_membership(org, slug, &login).await {
                Ok(()) => {
                    removed += 1;
                    actual.maintainers.remove(&login);
                    actual.members.remove(&login);
                    actual.pending.remove(&login);
                }
                Err(e) if e.is_user_scoped() => failed.push(failure(&login, &e)),
                Err(e) => return Err(e.into()),
            },
        }
    }

    Ok(Outcome {
        team,
        created,
        updated,
        maintainers: actual.maintainers.len(),
        members: actual.members.len(),
        pending: actual.pending.into_iter().collect(),
        waiting,
        failed,
        added,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::DeletionPolicy;
    use crate::github::testing;
    use serde_json::{Value, json};
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const BASE: &str = "/api/v3/orgs/acme/teams";

    fn spec() -> TeamSpec {
        TeamSpec {
            organization: "acme".into(),
            name: None,
            description: Some("Platform engineers".into()),
            privacy: Privacy::Closed,
            notification_setting: Some(NotificationSetting::Enabled),
            parent_team: None,
            maintainers: vec!["Alice".into()],
            members: vec!["bob".into(), "unknown".into()],
            deletion_policy: DeletionPolicy::Orphan,
        }
    }

    fn team(slug: &str, parent: Option<i64>) -> Value {
        json!({
            "id": 11, "slug": slug, "name": "Platform Team",
            "description": "Platform engineers", "privacy": "closed",
            "notification_setting": "notifications_enabled",
            "html_url": format!("https://github.example.com/orgs/acme/teams/{slug}"),
            "parent": parent.map(|id| json!({"id": id, "slug": "eng"})),
        })
    }

    async fn mock_lists(server: &MockServer, slug: &str, maint: Value, mem: Value, inv: Value) {
        for (role, body) in [("maintainer", maint), ("member", mem)] {
            Mock::given(method("GET"))
                .and(path(format!("{BASE}/{slug}/members")))
                .and(query_param("role", role))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/{slug}/invitations")))
            .respond_with(ResponseTemplate::new(200).set_body_json(inv))
            .mount(server)
            .await;
    }

    /// Active accounts that already belong to the organization, and logins
    /// with no account yet.
    async fn accounts(server: &MockServer, active: &[&str], missing: &[&str]) {
        for login in active {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/users/{login}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": login})))
                .mount(server)
                .await;
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/orgs/acme/memberships/{login}")))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"state": "active", "role": "member"})),
                )
                .mount(server)
                .await;
        }
        for login in missing {
            Mock::given(method("GET"))
                .and(path(format!("/api/v3/users/{login}")))
                .respond_with(ResponseTemplate::new(404))
                .mount(server)
                .await;
        }
    }

    async fn not_found(server: &MockServer, p: String) {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(404))
            .mount(server)
            .await;
    }

    #[test]
    fn slugify_matches_github() {
        assert_eq!(slugify("Platform Team"), "platform-team");
        assert_eq!(slugify("  SRE / On-call!! "), "sre-on-call");
        assert_eq!(slugify("***"), "");
    }

    #[test]
    fn update_params_only_carries_differences() {
        let t: GhTeam = serde_json::from_value(team("platform-team", Some(3))).unwrap();
        let p = update_params(&spec(), "Platform Team", Some(3), &t);
        assert!(p.is_empty(), "{p:?}");

        let mut s = spec();
        s.privacy = Privacy::Secret;
        s.description = Some("new".into());
        s.notification_setting = Some(NotificationSetting::Disabled);
        let p = update_params(&s, "Renamed", None, &t);
        assert_eq!(p.name.as_deref(), Some("Renamed"));
        assert_eq!(p.description.as_deref(), Some("new"));
        assert_eq!(p.privacy, Some("secret"));
        assert_eq!(p.notification_setting, Some("notifications_disabled"));
        assert_eq!(p.parent_team_id, Some(None));

        s.description = None;
        s.notification_setting = None;
        let p = update_params(&s, "Platform Team", Some(3), &t);
        assert!(p.description.is_none() && p.notification_setting.is_none());
    }

    #[test]
    fn create_params_skip_missing_parent() {
        let p = create_params(&spec(), "Platform Team", None);
        assert_eq!(p.parent_team_id, None);
        assert_eq!(p.privacy, Some("closed"));
        let p = create_params(&spec(), "Platform Team", Some(3));
        assert_eq!(p.parent_team_id, Some(Some(3)));
    }

    #[tokio::test]
    async fn creates_a_missing_team_and_syncs_members() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());

        not_found(&server, format!("{BASE}/platform-team")).await;
        Mock::given(method("GET"))
            .and(path(BASE))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(BASE))
            .and(body_json(json!({
                "name": "Platform Team", "description": "Platform engineers",
                "privacy": "closed", "notification_setting": "notifications_enabled"
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(team("platform-team", None)))
            .expect(1)
            .mount(&server)
            .await;
        mock_lists(
            &server,
            "platform-team",
            json!([{"login": "token-user"}]),
            json!([]),
            json!([]),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path(format!("{BASE}/platform-team/memberships/alice")))
            .and(body_json(json!({"role": "maintainer"})))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"state": "active", "role": "maintainer"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path(format!("{BASE}/platform-team/memberships/bob")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"state": "pending", "role": "member"})),
            )
            .mount(&server)
            .await;
        accounts(&server, &["alice", "bob"], &["unknown"]).await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/platform-team/memberships/token-user")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        let out = apply(&gh, &spec(), "Platform Team", None).await.unwrap();
        assert!(out.created && !out.updated);
        assert_eq!(out.team.slug, "platform-team");
        assert_eq!(out.maintainers, 1);
        assert_eq!(out.members, 0);
        assert_eq!(out.pending, vec!["bob"]);
        assert_eq!(out.failed, vec![]);
        assert_eq!(
            out.waiting,
            vec![UserIssue {
                login: "unknown".into(),
                reason: "NotFound".into()
            }]
        );
        assert_eq!((out.added, out.removed), (2, 1));
    }

    #[tokio::test]
    async fn renames_a_claimed_team_and_attaches_the_parent() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());

        Mock::given(method("GET"))
            .and(path(format!("{BASE}/eng")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": 3, "slug": "eng", "name": "Eng"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/old-slug")))
            .respond_with(ResponseTemplate::new(200).set_body_json(team("old-slug", None)))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path(format!("{BASE}/old-slug")))
            .and(body_json(json!({"name": "Renamed", "parent_team_id": 3})))
            .respond_with(ResponseTemplate::new(200).set_body_json(team("renamed", Some(3))))
            .expect(1)
            .mount(&server)
            .await;
        mock_lists(
            &server,
            "renamed",
            json!([{"login": "alice"}]),
            json!([{"login": "bob"}, {"login": "Mallory"}]),
            json!([{"login": "unknown"}]),
        )
        .await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/renamed/memberships/mallory")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        let mut s = spec();
        s.parent_team = Some("eng".into());
        let out = apply(&gh, &s, "Renamed", Some("old-slug")).await.unwrap();
        assert!(!out.created && out.updated);
        assert_eq!(out.team.slug, "renamed");
        assert_eq!((out.maintainers, out.members), (1, 1));
        assert_eq!(out.pending, vec!["unknown"]);
        assert_eq!(out.failed, vec![]);
        assert_eq!((out.added, out.removed), (0, 1));
    }

    #[tokio::test]
    async fn missing_parent_stops_before_any_write() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        not_found(&server, format!("{BASE}/eng")).await;

        let mut s = spec();
        s.parent_team = Some("eng".into());
        let err = apply(&gh, &s, "Platform Team", None).await.unwrap_err();
        assert!(
            matches!(err, Error::ParentNotFound(ref p) if p == "eng"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn credential_errors_abort_the_membership_sync() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/platform-team")))
            .respond_with(ResponseTemplate::new(200).set_body_json(team("platform-team", None)))
            .mount(&server)
            .await;
        mock_lists(
            &server,
            "platform-team",
            json!([]),
            json!([{"login": "eve"}]),
            json!([]),
        )
        .await;
        accounts(&server, &["alice"], &[]).await;
        Mock::given(method("PUT"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({"message": "Bad credentials"})),
            )
            .mount(&server)
            .await;

        let err = apply(&gh, &spec(), "Platform Team", None)
            .await
            .unwrap_err();
        assert_eq!(err.reason(), "GitHubError");
        assert!(err.to_string().contains("Bad credentials"), "{err}");
    }

    #[tokio::test]
    async fn removal_failures_are_reported_per_login() {
        crate::install_crypto_provider();
        let server = MockServer::start().await;
        let gh = testing::client(&server.uri());
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/platform-team")))
            .respond_with(ResponseTemplate::new(200).set_body_json(team("platform-team", None)))
            .mount(&server)
            .await;
        mock_lists(
            &server,
            "platform-team",
            json!([{"login": "alice"}]),
            json!([{"login": "bob"}, {"login": "unknown"}, {"login": "sticky"}]),
            json!([]),
        )
        .await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/platform-team/memberships/sticky")))
            .respond_with(
                ResponseTemplate::new(422).set_body_json(json!({"message": "synced team"})),
            )
            .mount(&server)
            .await;

        let out = apply(&gh, &spec(), "Platform Team", None).await.unwrap();
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].login, "sticky");
        assert_eq!(out.members, 3);
    }
}
